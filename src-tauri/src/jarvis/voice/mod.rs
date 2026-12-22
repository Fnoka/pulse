//! La voix de Jarvis : maintenir le raccourci pour parler, relâcher pour envoyer.
//!
//! Tout se passe sur ce PC, sur le processeur. Le son du micro vit en mémoire le temps d'être
//! compris, puis il est effacé ; rien n'est écrit sur le disque. La question comprise suit le même
//! chemin qu'une question tapée : la barre l'affiche et appelle `jarvis_ask`.
mod audio;
mod engine;
mod heard;
mod models;
mod online;
mod spoken;
mod wake;
mod welcome;

pub use heard::distance;

use super::window;
use crate::{
    db::Db,
    error::{AppError, AppResult},
    games, media, settings,
};
use audio::{Player, Recorder, Sound};
use engine::{Ears, Mouth};
use models::{EARS, MOUTH};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager, State};

const CONFIG: &str = "jarvis.voice";
/// En dessous, c'est un appui court : la barre s'ouvre sans écouter.
const HOLD: Duration = Duration::from_millis(220);
/// Les modèles occupent près d'un gigaoctet de mémoire : on les libère après ce délai.
const UNLOAD_AFTER: Duration = Duration::from_secs(5 * 60);

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Config {
    pub enabled: bool,
    /// Écouter « OK Jarvis » en continu. Désactivé par défaut : le micro reste alors ouvert.
    pub wake: bool,
    /// Y compris pendant une partie.
    pub wake_in_game: bool,
    /// Identifiant du micro ; vide : celui de Windows.
    pub mic: String,
    /// Répondre à voix haute aux questions posées à la voix.
    pub reply: bool,
    pub voice: u8,
    pub speed: f32,
    pub volume: f32,
    /// Baisser la musique pendant l'écoute et la réponse.
    pub duck: bool,
    pub online: bool,
    pub online_voice: String,
    /// Saluer au lancement de Pulse.
    pub welcome: bool,
}

impl Default for Config {
    fn default() -> Self {
        Config { enabled: true, wake: false, wake_in_game: true, mic: String::new(), reply: true, voice: 6, speed: 1.0, volume: 0.9, duck: true, online: false, online_voice: String::new(), welcome: true }
    }
}

impl Config {
    fn checked(mut self) -> Self {
        self.voice = self.voice.min(9);
        self.speed = self.speed.clamp(0.7, 1.4);
        self.volume = self.volume.clamp(0.0, 1.0);
        self
    }
}

/// Touche d'un raccourci global.
pub struct Key {
    pub escape: bool,
    pub pressed: bool,
}

pub struct VoiceState {
    keys: Mutex<Option<Sender<Key>>>,
    ears: Mutex<Option<Arc<Ears>>>,
    mouth: Mutex<Option<Arc<Mouth>>>,
    used: Mutex<Instant>,
    recorder: Mutex<Option<Recorder>>,
    /// Numéro de l'appui en cours : un relâchement ou un nouvel appui l'invalide.
    press: AtomicU64,
    down: AtomicBool,
    /// L'appui a duré assez longtemps pour devenir une écoute.
    held: AtomicBool,
    /// Appui qui n'a servi qu'à couper la voix.
    muted_only: AtomicBool,
    /// Dernière question comprise, en attente d'être prise par la barre.
    question: Mutex<Option<String>>,
    player: Mutex<Option<Player>>,
    /// Numéro de la lecture en cours.
    speech: AtomicU64,
    installing: AtomicBool,
    /// Échap pendant la réflexion : la réponse à venir s'affichera sans être lue.
    quiet: AtomicBool,
    /// Réglages modifiés : l'écoute continue redémarre avec les nouveaux.
    changes: AtomicU64,
    /// Essai du micro en cours : l'écoute continue se met en retrait.
    testing: AtomicBool,
    /// Question en cours après « OK Jarvis », et demande de l'abandonner.
    waking: AtomicBool,
    dismiss: AtomicBool,
    /// État de l'écoute continue : active, ou raison de l'arrêt.
    wake_on: AtomicBool,
    wake_error: Mutex<Option<String>>,
}

impl VoiceState {
    pub fn new() -> Self {
        VoiceState {
            keys: Mutex::new(None),
            ears: Mutex::new(None),
            mouth: Mutex::new(None),
            used: Mutex::new(Instant::now()),
            recorder: Mutex::new(None),
            press: AtomicU64::new(0),
            down: AtomicBool::new(false),
            held: AtomicBool::new(false),
            muted_only: AtomicBool::new(false),
            question: Mutex::new(None),
            player: Mutex::new(None),
            speech: AtomicU64::new(0),
            installing: AtomicBool::new(false),
            quiet: AtomicBool::new(false),
            changes: AtomicU64::new(0),
            testing: AtomicBool::new(false),
            waking: AtomicBool::new(false),
            dismiss: AtomicBool::new(false),
            wake_on: AtomicBool::new(false),
            wake_error: Mutex::new(None),
        }
    }

    pub fn key(&self, k: Key) {
        if let Some(tx) = self.keys.lock().as_ref() {
            let _ = tx.send(k);
        }
    }
}

fn config(app: &AppHandle) -> Config {
    settings::get_raw(&app.state::<Db>(), CONFIG).ok().flatten().and_then(|v| serde_json::from_value::<Config>(v).ok()).unwrap_or_default().checked()
}

fn root(app: &AppHandle) -> AppResult<PathBuf> {
    app.path().app_local_data_dir().map(|d| d.join("voix")).map_err(|e| AppError::msg(e.to_string()))
}

fn installed(app: &AppHandle) -> bool {
    root(app).map(|r| EARS.installed(&r) && MOUTH.installed(&r)).unwrap_or(false)
}

/// État affiché par la barre : listening, understanding, speaking, idle, error.
fn emit(app: &AppHandle, state: &str, detail: Value) {
    let _ = app.emit("voice://state", json!({ "state": state, "detail": detail }));
}

/// Traite les raccourcis dans l'ordre, et libère les modèles inutilisés.
pub fn start(app: &AppHandle) {
    let (tx, rx) = channel::<Key>();
    *app.state::<VoiceState>().keys.lock() = Some(tx);
    let keys = app.clone();
    std::thread::spawn(move || {
        for k in rx {
            match k {
                Key { escape: true, pressed: true } => escape(&keys),
                Key { escape: true, .. } => {}
                Key { pressed: true, .. } => key_down(&keys),
                _ => key_up(&keys),
            }
        }
    });
    let live = app.clone();
    std::thread::Builder::new().name("pulse-wake".into()).spawn(move || wake_loop(&live)).ok();
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(60)).await;
            let st = app.state::<VoiceState>();
            let busy = st.down.load(Ordering::Relaxed) || st.player.lock().is_some();
            if !busy && st.used.lock().elapsed() > UNLOAD_AFTER {
                *st.ears.lock() = None;
                *st.mouth.lock() = None;
            }
        }
    });
}

fn ears(app: &AppHandle) -> AppResult<Arc<Ears>> {
    let st = app.state::<VoiceState>();
    *st.used.lock() = Instant::now();
    let mut e = st.ears.lock();
    if e.is_none() {
        *e = Some(Arc::new(Ears::load(&root(app)?)?));
    }
    Ok(e.clone().unwrap())
}

fn mouth(app: &AppHandle) -> AppResult<Arc<Mouth>> {
    let st = app.state::<VoiceState>();
    *st.used.lock() = Instant::now();
    let mut m = st.mouth.lock();
    if m.is_none() {
        *m = Some(Arc::new(Mouth::load(&root(app)?)?));
    }
    Ok(m.clone().unwrap())
}

fn duck(app: &AppHandle, on: bool) {
    if !on || config(app).duck {
        media::duck(app, on);
    }
}

// ---------------- « OK Jarvis » ----------------

fn wake_loop(app: &AppHandle) {
    let st = app.state::<VoiceState>();
    loop {
        let c = config(app);
        if c.enabled && c.wake && installed(app) && (c.wake_in_game || !games::is_playing(app)) {
            let r = wake_session(app, &c);
            st.wake_on.store(false, Ordering::Relaxed);
            if st.waking.swap(false, Ordering::Relaxed) {
                window::release_escape(app);
                duck(app, false);
                emit(app, "idle", Value::Null);
            }
            let failed = r.err().map(|e| e.to_string());
            if let Some(e) = &failed {
                log::warn!("écoute continue : {e}");
            }
            let wait = if failed.is_some() { 5 } else { 0 };
            *st.wake_error.lock() = failed;
            std::thread::sleep(Duration::from_secs(wait));
        } else {
            *st.wake_error.lock() = None;
        }
        std::thread::sleep(Duration::from_millis(700));
    }
}

/// Écoute jusqu'à un changement de réglage, une partie (si demandé) ou une panne du micro.
fn wake_session(app: &AppHandle, c: &Config) -> AppResult<()> {
    let st = app.state::<VoiceState>();
    let version = st.changes.load(Ordering::Relaxed);
    let ears = ears(app)?;
    let mut wake = wake::Wake::new(&root(app)?)?;
    let live = audio::Live::open(&c.mic)?;
    let resampler = sherpa_onnx::LinearResampler::create(live.rate as i32, wake::RATE as i32).ok_or_else(|| AppError::msg("Format de micro non pris en charge."))?;
    st.wake_on.store(true, Ordering::Relaxed);
    *st.wake_error.lock() = None;
    let hear = |s: &[f32]| ears.hear(&Sound { samples: s.to_vec(), rate: wake::RATE });
    let mut rest: Vec<f32> = vec![];
    let mut last_sound = Instant::now();
    loop {
        std::thread::sleep(Duration::from_millis(60));
        if st.changes.load(Ordering::Relaxed) != version || (!c.wake_in_game && games::is_playing(app)) {
            return Ok(());
        }
        let raw = live.take();
        if !raw.is_empty() {
            last_sound = Instant::now();
        }
        if live.is_broken() || last_sound.elapsed() > Duration::from_secs(8) {
            return Err(AppError::msg("Le micro ne répond plus. Nouvel essai dans quelques secondes."));
        }
        // Les modèles restent chargés tant que l'écoute est active.
        *st.used.lock() = Instant::now();
        // Raccourci maintenu, essai du micro, ou Jarvis qui parle : on n'écoute pas par-dessus.
        let taken = st.down.load(Ordering::Relaxed) || st.recorder.lock().is_some() || st.testing.load(Ordering::Relaxed);
        if taken || st.player.lock().is_some() || st.dismiss.load(Ordering::Relaxed) {
            st.dismiss.store(false, Ordering::Relaxed);
            wake.reset();
            rest.clear();
            if st.waking.swap(false, Ordering::Relaxed) && !taken {
                duck(app, false);
                emit(app, "idle", Value::Null);
            }
            continue;
        }
        rest.extend(resampler.resample(&raw, false));
        if wake.listening() {
            emit(app, "listening", json!(audio::meter(&raw)));
        }
        let ready = rest.len() / wake::BLOCK * wake::BLOCK;
        let blocks: Vec<f32> = rest.drain(..ready).collect();
        for block in blocks.chunks(wake::BLOCK) {
            match wake.feed(block, hear) {
                wake::Step::Nothing => {}
                wake::Step::Woke => {
                    st.quiet.store(false, Ordering::Relaxed);
                    st.waking.store(true, Ordering::Relaxed);
                    window::open_quiet(app);
                    window::grab_escape(app);
                    duck(app, true);
                    emit(app, "listening", json!(0.0));
                    if c.reply && !c.online {
                        let warm = app.clone();
                        std::thread::spawn(move || mouth(&warm).map(|_| ()));
                    }
                }
                wake::Step::Question(q) => {
                    st.waking.store(false, Ordering::Relaxed);
                    emit(app, "understanding", Value::Null);
                    let result = fix(app, &q);
                    let app = app.clone();
                    std::thread::spawn(move || deliver(&app, result));
                }
                wake::Step::GaveUp => {
                    st.waking.store(false, Ordering::Relaxed);
                    window::release_escape(app);
                    duck(app, false);
                    emit(app, "error", json!("Je n'ai pas entendu de question. Dites « OK Jarvis », puis votre question."));
                }
            }
        }
    }
}

// ---------------- Raccourci ----------------

/// Touche enfoncée.
fn key_down(app: &AppHandle) {
    let st = app.state::<VoiceState>();
    if st.down.swap(true, Ordering::Relaxed) {
        return;
    }
    let id = st.press.fetch_add(1, Ordering::Relaxed) + 1;
    st.held.store(false, Ordering::Relaxed);
    // Il parle : l'appui le fait taire. Le maintenir permet d'enchaîner une question.
    st.muted_only.store(hush(app), Ordering::Relaxed);
    if !config(app).enabled {
        return;
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(HOLD).await;
        let st = app.state::<VoiceState>();
        if st.press.load(Ordering::Relaxed) != id || !st.down.load(Ordering::Relaxed) {
            return;
        }
        st.held.store(true, Ordering::Relaxed);
        st.quiet.store(false, Ordering::Relaxed);
        window::open_quiet(&app);
        if !installed(&app) {
            return emit(&app, "error", json!("La voix n'est pas encore installée. Ouvrez Paramètres, Voix dans Pulse."));
        }
        // Le chargement commence pendant que la question se pose.
        let warm = app.clone();
        std::thread::spawn(move || {
            let _ = ears(&warm);
            if config(&warm).reply {
                let _ = mouth(&warm);
            }
        });
        listen(&app, id);
    });
}

fn listen(app: &AppHandle, id: u64) {
    let st = app.state::<VoiceState>();
    let meter = app.clone();
    match Recorder::start(&config(app).mic, move |l| emit(&meter, "listening", json!(l))) {
        Err(e) => emit(app, "error", json!(e.to_string())),
        Ok(r) => {
            *st.recorder.lock() = Some(r);
            // Relâché pendant l'ouverture du micro : personne d'autre ne le refermerait.
            if st.press.load(Ordering::Relaxed) != id || !st.down.load(Ordering::Relaxed) {
                return understand(app);
            }
            duck(app, true);
            emit(app, "listening", json!(0.0));
            let app = app.clone();
            tauri::async_runtime::spawn(async move {
                tokio::time::sleep(Duration::from_secs(audio::MAX_SECONDS as u64)).await;
                if app.state::<VoiceState>().press.load(Ordering::Relaxed) == id {
                    understand(&app);
                }
            });
        }
    }
}

/// Touche relâchée.
fn key_up(app: &AppHandle) {
    let st = app.state::<VoiceState>();
    if !st.down.swap(false, Ordering::Relaxed) {
        return;
    }
    if st.recorder.lock().is_some() {
        return understand(app);
    }
    // Appui court : ouvre ou ferme la barre, sauf s'il vient de couper la voix.
    if !st.held.load(Ordering::Relaxed) && !st.muted_only.load(Ordering::Relaxed) {
        window::toggle(app);
    }
}

/// Fin de l'écoute : le son est compris, puis oublié.
fn understand(app: &AppHandle) {
    let st = app.state::<VoiceState>();
    let Some(rec) = st.recorder.lock().take() else { return };
    let app = app.clone();
    std::thread::spawn(move || {
        let sound = rec.finish();
        emit(&app, "understanding", Value::Null);
        let result = if sound.seconds() < 0.35 || sound.is_silent() { Ok(String::new()) } else { hear(&app, &sound) };
        drop(sound);
        deliver(&app, result);
    });
}

/// Remet la question comprise à la barre, qui la pose à Jarvis.
fn deliver(app: &AppHandle, result: AppResult<String>) {
    match result {
        Ok(t) if t.is_empty() => {
            window::release_escape(app);
            duck(app, false);
            emit(app, "error", json!("Je n'ai rien entendu. Maintenez le raccourci pendant que vous parlez."));
        }
        Err(e) => {
            window::release_escape(app);
            duck(app, false);
            emit(app, "error", json!(e.to_string()));
        }
        Ok(t) => {
            *app.state::<VoiceState>().question.lock() = Some(t);
            emit(app, "heard", Value::Null);
            if !config(app).reply {
                window::release_escape(app);
                duck(app, false);
            } else {
                window::grab_escape(app);
                // Sans réponse vocale sous 20 s, la musique reprend son volume.
                std::thread::sleep(Duration::from_secs(20));
                let st = app.state::<VoiceState>();
                if st.player.lock().is_none() && st.recorder.lock().is_none() && !st.waking.load(Ordering::Relaxed) {
                    window::release_escape(app);
                    duck(app, false);
                }
            }
        }
    }
}

fn hear(app: &AppHandle, sound: &Sound) -> AppResult<String> {
    let raw = ears(app)?.hear(sound);
    fix(app, &raw)
}

/// Corrige les erreurs d'écoute, avec les noms des jeux connus.
fn fix(app: &AppHandle, raw: &str) -> AppResult<String> {
    let mut known: Vec<String> = games::between(&app.state::<Db>(), 0, i64::MAX)?.into_iter().map(|s| s.name).collect();
    known.sort();
    known.dedup();
    Ok(heard::correct(raw, &known))
}

// ---------------- Réponse vocale ----------------

/// Fait taire Jarvis. Renvoie `true` s'il parlait.
fn hush(app: &AppHandle) -> bool {
    let st = app.state::<VoiceState>();
    st.speech.fetch_add(1, Ordering::Relaxed);
    let player = st.player.lock().take();
    let speaking = player.is_some();
    if let Some(p) = player {
        p.stop();
    }
    if speaking {
        window::release_escape(app);
        duck(app, false);
        emit(app, "idle", Value::Null);
    }
    speaking
}

/// Échap : silence maintenant, et pour la réponse en préparation.
fn escape(app: &AppHandle) {
    let st = app.state::<VoiceState>();
    st.quiet.store(true, Ordering::Relaxed);
    if st.waking.load(Ordering::Relaxed) {
        st.dismiss.store(true, Ordering::Relaxed);
    }
    if !hush(app) {
        window::release_escape(app);
        duck(app, false);
    }
}

/// Lit un texte, phrase par phrase. Un nouvel appel, Échap ou le raccourci l'interrompt.
async fn say(app: &AppHandle, text: &str, c: &Config) -> AppResult<()> {
    hush(app);
    let st = app.state::<VoiceState>();
    let id = st.speech.load(Ordering::Relaxed);
    let current = |app: &AppHandle| app.state::<VoiceState>().speech.load(Ordering::Relaxed) == id;
    let parts = spoken::sentences(text).iter().map(|s| spoken::spoken(s)).filter(|s| !s.is_empty()).collect::<Vec<_>>();
    if parts.is_empty() {
        return Ok(());
    }
    let mut player: Option<Player> = None;
    let mut online = c.online && online::has_key();
    for part in parts {
        let sound = if online {
            match async { online::say(online::URL, &online::key()?, &c.online_voice, &part, c.speed).await }.await {
                Ok(s) => Ok(s),
                Err(e) => {
                    // La voix locale prend le relais, et on le dit à l'écran.
                    online = false;
                    emit(app, "warning", json!(format!("{e} La voix locale prend le relais.")));
                    local(app, &part, c).await
                }
            }
        } else {
            local(app, &part, c).await
        }?;
        if !current(app) {
            return Ok(());
        }
        if player.is_none() {
            let p = Player::new()?;
            *st.player.lock() = Some(p.clone());
            duck(app, true);
            window::grab_escape(app);
            emit(app, "speaking", Value::Null);
            player = Some(p);
        }
        if let Some(p) = &player {
            p.push(&sound, c.volume);
        }
    }
    if let Some(p) = player {
        let _ = tauri::async_runtime::spawn_blocking(move || p.finish()).await;
        if current(app) {
            hush(app);
        }
    }
    Ok(())
}

async fn local(app: &AppHandle, text: &str, c: &Config) -> AppResult<Sound> {
    let (app, text, voice, speed) = (app.clone(), text.to_string(), c.voice, c.speed);
    tauri::async_runtime::spawn_blocking(move || mouth(&app)?.say(&text, voice, speed)).await.map_err(|e| AppError::msg(e.to_string()))?
}

// ---------------- Message de bienvenue ----------------

/// Le logo apparaît à ce moment de l'animation.
const WELCOME_AT: Duration = Duration::from_millis(1100);
/// Pas encore préparé et trop long à créer : on se tait plutôt que de parler après l'animation.
const WELCOME_LIMIT: Duration = Duration::from_millis(3200);

async fn synthesize(app: &AppHandle, text: &str, c: &Config, online: bool) -> AppResult<Sound> {
    let text = spoken::spoken(text);
    if online {
        online::say(online::URL, &online::key()?, &c.online_voice, &text, c.speed).await
    } else {
        local(app, &text, c).await
    }
}

/// Crée les messages manquants (matin, après-midi, soir) et retire les anciens.
async fn prepare_welcome(app: &AppHandle) {
    let c = config(app);
    let online = c.online && online::has_key();
    let Ok(folder) = root(app).map(|r| r.join("accueil")) else { return };
    if !c.welcome || !(online || installed(app)) || games::is_playing(app) {
        return;
    }
    let mut keep = vec![];
    for m in welcome::MOMENTS {
        let text = welcome::text(m, &user_name(app));
        let file = welcome::file(&folder, &text, &c, online);
        if !file.exists() {
            match synthesize(app, &text, &c, online).await.and_then(|s| welcome::save(&file, &s)) {
                Ok(()) => {}
                Err(e) => return log::warn!("message de bienvenue : {e}"),
            }
        }
        keep.push(file);
    }
    welcome::prune(&folder, &keep);
}

fn user_name(app: &AppHandle) -> String {
    settings::get_raw(&app.state::<Db>(), "ui").ok().flatten().and_then(|v| v["userName"].as_str().map(String::from)).unwrap_or_default()
}

/// Dit bonjour. `test` : essai depuis les réglages, sans contrainte de temps.
#[tauri::command]
pub async fn voice_welcome(app: AppHandle, test: Option<bool>) -> AppResult<()> {
    let started = Instant::now();
    let test = test.unwrap_or(false);
    let c = config(&app);
    let online = c.online && online::has_key();
    if !(online || installed(&app)) {
        return if test { Err(AppError::msg("La voix de Jarvis n'est pas installée.")) } else { Ok(()) };
    }
    if !test && (!c.welcome || games::is_playing(&app)) {
        return Ok(());
    }
    let text = welcome::text(welcome::moment(chrono::Timelike::hour(&chrono::Local::now())), &user_name(&app));
    let file = welcome::file(&root(&app)?.join("accueil"), &text, &c, online);
    let sound = match welcome::load(&file) {
        Ok(s) => s,
        Err(_) => {
            let s = synthesize(&app, &text, &c, online).await?;
            let _ = welcome::save(&file, &s);
            s
        }
    };
    if test || started.elapsed() < WELCOME_LIMIT {
        if !test {
            tokio::time::sleep(WELCOME_AT.saturating_sub(started.elapsed())).await;
        }
        hush(&app);
        let st = app.state::<VoiceState>();
        let id = st.speech.load(Ordering::Relaxed);
        let p = Player::new()?;
        *st.player.lock() = Some(p.clone());
        duck(&app, true);
        p.push(&sound, c.volume);
        let _ = tauri::async_runtime::spawn_blocking(move || p.finish()).await;
        if st.speech.load(Ordering::Relaxed) == id {
            hush(&app);
        }
    }
    prepare_welcome(&app).await;
    Ok(())
}

// ---------------- Commandes ----------------

/// La barre récupère la question comprise (une seule fois).
#[tauri::command]
pub fn voice_take(state: State<'_, VoiceState>) -> Option<String> {
    state.question.lock().take()
}

#[tauri::command]
pub async fn voice_speak(app: AppHandle, text: String) -> AppResult<()> {
    let c = config(&app);
    let st = app.state::<VoiceState>();
    // Une nouvelle question est en train d'être posée : on ne parle pas par-dessus.
    if st.down.load(Ordering::Relaxed) || st.recorder.lock().is_some() {
        return Ok(());
    }
    if !c.enabled || !c.reply || st.quiet.load(Ordering::Relaxed) {
        window::release_escape(&app);
        duck(&app, false);
        return Ok(());
    }
    let r = say(&app, &text, &c).await;
    if r.is_err() {
        hush(&app);
        window::release_escape(&app);
        duck(&app, false);
    }
    r
}

#[tauri::command]
pub fn voice_stop(app: AppHandle) -> bool {
    hush(&app)
}

#[tauri::command]
pub async fn voice_status(app: AppHandle) -> AppResult<Value> {
    let mics = tauri::async_runtime::spawn_blocking(audio::mics).await.unwrap_or_default();
    Ok(json!({
        "config": config(&app),
        "installed": installed(&app),
        "installing": app.state::<VoiceState>().installing.load(Ordering::Relaxed),
        "bytes": EARS.bytes + MOUTH.bytes,
        "mics": mics,
        "onlineKey": online::has_key(),
        "wakeOn": app.state::<VoiceState>().wake_on.load(Ordering::Relaxed),
        "wakeError": app.state::<VoiceState>().wake_error.lock().clone(),
    }))
}

#[tauri::command]
pub fn voice_configure(app: AppHandle, value: Config) -> AppResult<()> {
    let value = value.checked();
    if value.online && !online::has_key() {
        return Err(AppError::msg("Enregistrez d'abord votre clé ElevenLabs."));
    }
    if !value.enabled || !value.reply {
        hush(&app);
    }
    let old = config(&app);
    let listens = |c: &Config| (c.enabled, c.wake, c.wake_in_game, c.mic.clone(), c.reply, c.duck, c.online);
    let restart = listens(&old) != listens(&value);
    settings::set_raw(&app.state::<Db>(), CONFIG, &serde_json::to_value(value)?)?;
    if restart {
        app.state::<VoiceState>().changes.fetch_add(1, Ordering::Relaxed);
    }
    // Voix ou vitesse changée : les messages de bienvenue sont refaits en arrière-plan.
    tauri::async_runtime::spawn(async move { prepare_welcome(&app).await });
    Ok(())
}

/// Change un seul réglage de la voix et renvoie l'ancienne valeur.
pub fn set_option(app: &AppHandle, key: &str, value: Value) -> AppResult<Value> {
    let mut c = serde_json::to_value(config(app))?;
    let old = c.get(key).cloned().ok_or_else(|| AppError::msg("Réglage inconnu"))?;
    if key == "wake" && value == true && !installed(app) {
        return Err(AppError::msg("La voix n'est pas encore installée : ouvrez Paramètres, Voix."));
    }
    c[key] = value;
    voice_configure(app.clone(), serde_json::from_value(c)?)?;
    let _ = app.emit("jarvis://changed", "voice");
    Ok(old)
}

#[tauri::command]
pub async fn voice_install(app: AppHandle) -> AppResult<()> {
    let st = app.state::<VoiceState>();
    if st.installing.swap(true, Ordering::Relaxed) {
        return Ok(());
    }
    let result = async {
        let root = root(&app)?;
        let total = (EARS.bytes + MOUTH.bytes) as f64;
        let mut before = 0u64;
        for m in [&MOUTH, &EARS] {
            if !m.installed(&root) {
                let mut last = Instant::now() - Duration::from_secs(1);
                m.install(&root, |got| match got {
                    Some(g) if last.elapsed() > Duration::from_millis(250) => {
                        last = Instant::now();
                        let _ = app.emit("voice://install", json!({ "progress": (before + g) as f64 / total }));
                    }
                    Some(_) => {}
                    None => {
                        let _ = app.emit("voice://install", json!({ "progress": (before + m.bytes) as f64 / total, "unpacking": true }));
                    }
                })
                .await?;
            }
            before += m.bytes;
        }
        Ok(())
    }
    .await;
    st.installing.store(false, Ordering::Relaxed);
    if result.is_ok() {
        let app = app.clone();
        tauri::async_runtime::spawn(async move { prepare_welcome(&app).await });
    }
    result
}

/// Supprime les modèles du disque.
#[tauri::command]
pub fn voice_uninstall(app: AppHandle) -> AppResult<()> {
    hush(&app);
    let st = app.state::<VoiceState>();
    *st.ears.lock() = None;
    *st.mouth.lock() = None;
    let root = root(&app)?;
    if root.exists() {
        std::fs::remove_dir_all(root)?;
    }
    st.changes.fetch_add(1, Ordering::Relaxed);
    Ok(())
}

/// Essai de la voix avec les réglages affichés.
#[tauri::command]
pub async fn voice_test_speak(app: AppHandle) -> AppResult<()> {
    let r = say(&app, "Bonjour. Je suis Jarvis, à votre service. Il est 14:05, et votre budget restaurants tient encore à 12,50 €.", &config(&app)).await;
    if r.is_err() {
        hush(&app);
        duck(&app, false);
    }
    r
}

/// Essai du micro : cinq secondes d'écoute, puis ce qui a été compris.
#[tauri::command]
pub async fn voice_test_mic(app: AppHandle) -> AppResult<String> {
    hush(&app);
    app.state::<VoiceState>().testing.store(true, Ordering::Relaxed);
    let tester = app.clone();
    let result = tauri::async_runtime::spawn_blocking(move || {
        let app = tester;
        let ears = ears(&app)?;
        let meter = app.clone();
        let rec = Recorder::start(&config(&app).mic, move |l| {
            let _ = meter.emit("voice://level", l);
        })?;
        std::thread::sleep(Duration::from_secs(5));
        let sound = rec.finish();
        if sound.is_silent() {
            return Err(AppError::msg("Aucun son reçu : vérifiez le micro choisi et son volume dans Windows."));
        }
        let t = ears.hear(&sound);
        if t.is_empty() { Err(AppError::msg("J'ai entendu un son, mais aucun mot.")) } else { Ok(heard::correct(&t, &[])) }
    })
    .await;
    app.state::<VoiceState>().testing.store(false, Ordering::Relaxed);
    result.map_err(|e| AppError::msg(e.to_string()))?
}

/// Enregistre (ou supprime) la clé ElevenLabs. Une clé refusée n'est pas gardée.
#[tauri::command]
pub async fn voice_online_key(app: AppHandle, key: Option<String>) -> AppResult<()> {
    if let Some(k) = &key {
        online::voices(online::URL, k.trim()).await?;
    }
    online::set_key(key.as_deref())?;
    if key.is_none() {
        let mut c = config(&app);
        c.online = false;
        settings::set_raw(&app.state::<Db>(), CONFIG, &serde_json::to_value(c)?)?;
    }
    Ok(())
}

#[tauri::command]
pub async fn voice_online_voices() -> AppResult<Vec<online::Voice>> {
    online::voices(online::URL, &online::key()?).await
}
