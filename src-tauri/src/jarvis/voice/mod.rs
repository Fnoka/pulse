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
}

impl Default for Config {
    fn default() -> Self {
        Config { enabled: true, mic: String::new(), reply: true, voice: 6, speed: 1.0, volume: 0.9, duck: true, online: false, online_voice: String::new() }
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
        let reply = config(&app).reply;
        match result {
            Ok(t) if t.is_empty() => {
                duck(&app, false);
                emit(&app, "error", json!("Je n'ai rien entendu. Maintenez le raccourci pendant que vous parlez."));
            }
            Err(e) => {
                duck(&app, false);
                emit(&app, "error", json!(e.to_string()));
            }
            Ok(t) => {
                *app.state::<VoiceState>().question.lock() = Some(t);
                emit(&app, "heard", Value::Null);
                if !reply {
                    duck(&app, false);
                } else {
                    window::grab_escape(&app);
                    // Sans réponse vocale sous 20 s, la musique reprend son volume.
                    std::thread::sleep(Duration::from_secs(20));
                    let st = app.state::<VoiceState>();
                    if st.player.lock().is_none() && st.recorder.lock().is_none() {
                        window::release_escape(&app);
                        duck(&app, false);
                    }
                }
            }
        }
    });
}

fn hear(app: &AppHandle, sound: &Sound) -> AppResult<String> {
    let raw = ears(app)?.hear(sound);
    let mut known: Vec<String> = games::between(&app.state::<Db>(), 0, i64::MAX)?.into_iter().map(|s| s.name).collect();
    known.sort();
    known.dedup();
    Ok(heard::correct(&raw, &known))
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
    app.state::<VoiceState>().quiet.store(true, Ordering::Relaxed);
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
    settings::set_raw(&app.state::<Db>(), CONFIG, &serde_json::to_value(value)?)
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
    tauri::async_runtime::spawn_blocking(move || {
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
    .await
    .map_err(|e| AppError::msg(e.to_string()))?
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
