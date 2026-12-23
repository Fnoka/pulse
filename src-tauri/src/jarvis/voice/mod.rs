//! La voix de Jarvis : maintenir le raccourci pour parler, relâcher pour envoyer.
//!
//! L'écoute se passe sur ce PC, sur le processeur. Le son du micro vit en mémoire le temps d'être
//! compris, puis il est effacé ; rien n'est écrit sur le disque. La réponse est dite par ElevenLabs. La question comprise suit le même
//! chemin qu'une question tapée : la barre l'affiche et appelle `jarvis_ask`.
mod audio;
mod eleven;
mod engine;
pub(crate) mod heard;
mod models;
mod spoken;
mod tone;
mod wake;

pub use heard::distance;

use super::window;
use crate::{
    db::Db,
    error::{AppError, AppResult},
    games, media, settings,
};
use audio::{Player, Recorder, Sound};
use eleven::{Service, Style};
use engine::Ears;
use models::EARS;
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
    /// Voix ElevenLabs : identifiant, et nom affiché.
    #[serde(alias = "onlineVoice")]
    pub voice_id: String,
    pub voice_name: String,
    /// Modèle rapide plutôt que le plus naturel.
    pub fast: bool,
    /// Respirations, pauses et ton selon le propos (modèle naturel seulement).
    pub expressive: bool,
    pub speed: f32,
    pub volume: f32,
    /// Baisser la musique pendant l'écoute et la réponse.
    pub duck: bool,
}

impl Default for Config {
    fn default() -> Self {
        Config { enabled: true, wake: false, wake_in_game: true, mic: String::new(), reply: true, voice_id: String::new(), voice_name: String::new(), fast: false, expressive: true, speed: 1.0, volume: 0.9, duck: true }
    }
}

impl Config {
    fn checked(mut self) -> Self {
        self.voice_id = eleven::voice_id(&self.voice_id).unwrap_or_default();
        self.speed = self.speed.clamp(0.7, 1.2);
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
    /// Petites phrases déjà dites (« C'est noté. ») : rejouées sans dépenser de crédits.
    said: Mutex<Vec<(String, Arc<Sound>)>>,
    /// Façon de dire la prochaine réponse.
    take: AtomicU64,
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
            said: Mutex::new(vec![]),
            take: AtomicU64::new(0),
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
    root(app).map(|r| EARS.installed(&r)).unwrap_or(false)
}

/// État affiché par la barre : listening, understanding, speaking, idle, error.
fn emit(app: &AppHandle, state: &str, detail: Value) {
    let _ = app.emit("voice://state", json!({ "state": state, "detail": detail }));
}

/// Traite les raccourcis dans l'ordre, et libère les modèles inutilisés.
pub fn start(app: &AppHandle) {
    // Messages de bienvenue de la 1.0.0 et ancienne voix locale : retirés depuis.
    if let Ok(r) = root(app) {
        for old in ["accueil", models::RETIRED] {
            let _ = std::fs::remove_dir_all(r.join(old));
        }
    }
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
                    emit(app, "error", json!("Je n'ai pas entendu la suite."));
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
            return emit(&app, "error", json!("La reconnaissance vocale n'est pas installée. Ouvrez Paramètres, Voix dans Pulse."));
        }
        // Le chargement commence pendant que la question se pose.
        let warm = app.clone();
        std::thread::spawn(move || {
            let _ = ears(&warm);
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
            emit(app, "error", json!("Je n'ai rien entendu. Gardez le raccourci appuyé en parlant."));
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

/// Au-delà, une réponse est lue en plusieurs fois.
const CHUNK: usize = 300;

/// Demande une phrase à ElevenLabs, ou la reprend si elle vient d'être dite.
async fn fetch(app: &AppHandle, text: &str, c: &Config) -> AppResult<Arc<Sound>> {
    if c.voice_id.is_empty() {
        return Err(AppError::msg("Choisissez une voix ElevenLabs dans Paramètres, Voix."));
    }
    let st = app.state::<VoiceState>();
    let id = format!("{}|{}|{:.2}|{text}", c.voice_id, c.fast, if c.fast { c.speed } else { 1.0 });
    if let Some((_, s)) = st.said.lock().iter().find(|(k, _)| *k == id) {
        return Ok(s.clone());
    }
    let sound = Arc::new(Service::saved()?.say(&c.voice_id, text, Style { fast: c.fast, speed: c.speed }).await?);
    if text.chars().count() <= 110 {
        let mut said = st.said.lock();
        if said.len() >= 30 {
            said.remove(0);
        }
        said.push((id, sound.clone()));
    }
    Ok(sound)
}

/// Ce qui est envoyé à ElevenLabs, en morceaux. Lues ensemble, les phrases gardent une intonation naturelle.
fn script(text: &str, c: &Config, take: usize) -> Vec<String> {
    let mut parts: Vec<String> = vec![];
    let ready = |s: &String| if c.fast { spoken::spoken(s) } else { spoken::plain(s) };
    for s in spoken::sentences(text).iter().map(ready).filter(|s| !s.is_empty()) {
        match parts.last_mut() {
            Some(p) if p.chars().count() + s.chars().count() < CHUNK => *p += &format!(" {s}"),
            _ => parts.push(s),
        }
    }
    if c.expressive && !c.fast {
        parts.iter_mut().for_each(|p| *p = tone::direct(p, take));
    }
    parts
}

/// Lit un texte, à chaque fois un peu différemment.
async fn say(app: &AppHandle, text: &str, c: &Config) -> AppResult<()> {
    let take = app.state::<VoiceState>().take.fetch_add(1, Ordering::Relaxed) as usize % tone::TAKES;
    perform(app, script(text, c, take), c).await
}

/// Un nouvel appel, Échap ou le raccourci interrompt la lecture.
async fn perform(app: &AppHandle, parts: Vec<String>, c: &Config) -> AppResult<()> {
    hush(app);
    let st = app.state::<VoiceState>();
    let id = st.speech.load(Ordering::Relaxed);
    let current = |app: &AppHandle| app.state::<VoiceState>().speech.load(Ordering::Relaxed) == id;
    let mut player: Option<Player> = None;
    for part in parts {
        let sound = fetch(app, &part, c).await?;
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
        "bytes": EARS.bytes,
        "mics": mics,
        "hasKey": eleven::has_key(),
        "wakeOn": app.state::<VoiceState>().wake_on.load(Ordering::Relaxed),
        "wakeError": app.state::<VoiceState>().wake_error.lock().clone(),
    }))
}

#[tauri::command]
pub fn voice_configure(app: AppHandle, value: Config) -> AppResult<()> {
    let value = value.checked();
    if !value.enabled || !value.reply {
        hush(&app);
    }
    let old = config(&app);
    let listens = |c: &Config| (c.enabled, c.wake, c.wake_in_game, c.mic.clone(), c.duck);
    let restart = listens(&old) != listens(&value);
    settings::set_raw(&app.state::<Db>(), CONFIG, &serde_json::to_value(value)?)?;
    if restart {
        app.state::<VoiceState>().changes.fetch_add(1, Ordering::Relaxed);
    }
    Ok(())
}

/// Change un seul réglage de la voix et renvoie l'ancienne valeur.
pub fn set_option(app: &AppHandle, key: &str, value: Value) -> AppResult<Value> {
    let mut c = serde_json::to_value(config(app))?;
    let old = c.get(key).cloned().ok_or_else(|| AppError::msg("Réglage inconnu"))?;
    if key == "wake" && value == true && !installed(app) {
        return Err(AppError::msg("La reconnaissance vocale n'est pas installée : ouvrez Paramètres, Voix."));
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
        if EARS.installed(&root) {
            return Ok(());
        }
        let mut last: Option<Instant> = None;
        EARS.install(&root, |got| match got {
            Some(g) if last.map(|l| l.elapsed() > Duration::from_millis(250)).unwrap_or(true) => {
                last = Some(Instant::now());
                let _ = app.emit("voice://install", json!({ "progress": g as f64 / EARS.bytes as f64 }));
            }
            Some(_) => {}
            None => {
                let _ = app.emit("voice://install", json!({ "progress": 1.0, "unpacking": true }));
            }
        })
        .await
    }
    .await;
    st.installing.store(false, Ordering::Relaxed);
    result
}

/// Supprime la reconnaissance vocale du disque.
#[tauri::command]
pub fn voice_uninstall(app: AppHandle) -> AppResult<()> {
    hush(&app);
    let st = app.state::<VoiceState>();
    *st.ears.lock() = None;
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
    let r = say(&app, "Bonjour, c'est Jarvis. Il est 14:05, et il vous reste 12,50 € pour les restos.", &config(&app)).await;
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
pub async fn voice_key(key: Option<String>) -> AppResult<()> {
    if let Some(k) = &key {
        Service::new(k).check().await?;
    }
    eleven::set_key(key.as_deref())
}

/// Choisit la voix par son identifiant : elle dit une courte phrase, seule preuve qu'elle fonctionne.
/// Renvoie son nom, vide s'il n'est pas connu.
#[tauri::command]
pub async fn voice_choose(app: AppHandle, id: String) -> AppResult<String> {
    let id = eleven::voice_id(&id).ok_or_else(|| AppError::msg("Identifiant non reconnu : il contient 20 lettres et chiffres."))?;
    let name = Service::saved()?.name(&id).await?.unwrap_or_default();
    let mut c = Config { voice_id: id, voice_name: name.clone(), ..config(&app) };
    let hello = script("Bonjour, c'est Jarvis.", &c, 0);
    for part in &hello {
        fetch(&app, part, &c).await?;
    }
    // Réglages relus : ils ont pu changer pendant l'essai.
    c = Config { voice_id: c.voice_id, voice_name: c.voice_name, ..config(&app) };
    settings::set_raw(&app.state::<Db>(), CONFIG, &serde_json::to_value(&c)?)?;
    tauri::async_runtime::spawn(async move {
        if let Err(e) = perform(&app, hello, &c).await {
            log::warn!("essai de la voix : {e}");
        }
    });
    Ok(name)
}
