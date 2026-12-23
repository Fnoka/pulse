//! La voix de Jarvis : maintenir le raccourci pour parler, relâcher pour envoyer.
//!
//! L'écoute se passe sur ce PC, sur le processeur. Le son du micro vit en mémoire le temps d'être
//! compris, puis il est effacé ; rien n'est écrit sur le disque. La réponse est dite par ElevenLabs. La question comprise suit le même
//! chemin qu'une question tapée : la barre l'affiche et appelle `jarvis_ask`.
mod audio;
mod call;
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
use parking_lot::{Condvar, Mutex};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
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

/// Appel en cours, tel que la barre l'affiche.
#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct CallState {
    /// Début, en millisecondes.
    since: i64,
    /// Le micro est ouvert et tout est prêt.
    live: bool,
    muted: bool,
    /// Jarvis répond « Je vous écoute. » en décrochant.
    #[serde(skip)]
    greet: bool,
}

/// Question comprise, à prendre par la barre.
#[derive(Serialize, Clone, Debug)]
pub struct Heard {
    text: String,
    /// Dite dans la foulée de la précédente, avant toute réponse : elle la complète sans doute.
    follows: bool,
}

/// Ce que Jarvis a dit, et quand : de quoi reconnaître sa voix si le micro l'entend.
struct Spoken {
    text: String,
    from: Instant,
    to: Option<Instant>,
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
    question: Mutex<Option<Heard>>,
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
    /// Appel en cours. `None` : raccroché.
    call: Mutex<Option<CallState>>,
    /// Quelqu'un parle pendant l'appel : la réponse attend son tour.
    talking: AtomicBool,
    spoken: Mutex<VecDeque<Spoken>>,
    /// Réveille le fil d'écoute quand un appel commence.
    bell: (Mutex<()>, Condvar),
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
            call: Mutex::new(None),
            talking: AtomicBool::new(false),
            spoken: Mutex::default(),
            bell: Default::default(),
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

/// Baisse ou remonte la musique. Pendant un appel, elle reste basse du début à la fin.
fn duck(app: &AppHandle, on: bool) {
    if if on { config(app).duck } else { !in_call(app) } {
        media::duck(app, on);
    }
}

// ---------------- « OK Jarvis » ----------------

fn wake_loop(app: &AppHandle) {
    let st = app.state::<VoiceState>();
    loop {
        if in_call(app) {
            let error = call_session(app).err().map(|e| e.to_string());
            call_ended(app, error);
            continue;
        }
        let mut wait = Duration::from_millis(700);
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
            if failed.is_some() {
                wait = Duration::from_secs(5);
            }
            *st.wake_error.lock() = failed;
        } else {
            *st.wake_error.lock() = None;
        }
        let mut g = st.bell.0.lock();
        if !in_call(app) {
            st.bell.1.wait_for(&mut g, wait);
        }
    }
}

/// Écoute jusqu'à un changement de réglage, une partie (si demandé) ou une panne du micro.
fn wake_session(app: &AppHandle, c: &Config) -> AppResult<()> {
    let st = app.state::<VoiceState>();
    let version = st.changes.load(Ordering::Relaxed);
    let ears = ears(app)?;
    let mut wake = wake::Wake::new(&root(app)?)?;
    let mut mic = Mic::open(&c.mic)?;
    st.wake_on.store(true, Ordering::Relaxed);
    *st.wake_error.lock() = None;
    let hear = |s: &[f32]| ears.hear(&Sound { samples: s.to_vec(), rate: wake::RATE });
    loop {
        std::thread::sleep(Duration::from_millis(60));
        if st.changes.load(Ordering::Relaxed) != version || (!c.wake_in_game && games::is_playing(app)) {
            return Ok(());
        }
        let raw = mic.take().ok_or_else(|| AppError::msg("Le micro ne répond plus. Nouvel essai dans quelques secondes."))?;
        // Les modèles restent chargés tant que l'écoute est active.
        *st.used.lock() = Instant::now();
        // Raccourci maintenu, essai du micro, ou Jarvis qui parle : on n'écoute pas par-dessus.
        let taken = st.down.load(Ordering::Relaxed) || st.recorder.lock().is_some() || st.testing.load(Ordering::Relaxed);
        if taken || st.player.lock().is_some() || st.dismiss.load(Ordering::Relaxed) {
            st.dismiss.store(false, Ordering::Relaxed);
            wake.reset();
            if st.waking.swap(false, Ordering::Relaxed) && !taken {
                duck(app, false);
                emit(app, "idle", Value::Null);
            }
            continue;
        }
        if wake.listening() {
            emit(app, "listening", json!(audio::meter(&raw)));
        }
        for block in raw.chunks(wake::BLOCK) {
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

/// Micro ouvert, rendu par blocs entiers à la fréquence des modèles.
struct Mic {
    live: audio::Live,
    resampler: sherpa_onnx::LinearResampler,
    rest: Vec<f32>,
    last_sound: Instant,
}

impl Mic {
    fn open(id: &str) -> AppResult<Self> {
        let live = audio::Live::open(id)?;
        let resampler = sherpa_onnx::LinearResampler::create(live.rate as i32, wake::RATE as i32).ok_or_else(|| AppError::msg("Format de micro non pris en charge."))?;
        Ok(Mic { live, resampler, rest: vec![], last_sound: Instant::now() })
    }
    /// Son reçu depuis la dernière fois. `None` : le micro ne répond plus.
    fn take(&mut self) -> Option<Vec<f32>> {
        let raw = self.live.take();
        if !raw.is_empty() {
            self.last_sound = Instant::now();
            self.rest.extend(self.resampler.resample(&raw, false));
        }
        let ready = self.rest.len() / wake::BLOCK * wake::BLOCK;
        (!self.live.is_broken() && self.last_sound.elapsed() < Duration::from_secs(8)).then(|| self.rest.drain(..ready).collect())
    }
}

// ---------------- Appel ----------------

/// Suite d'une phrase : dite dans ce délai, et avant toute réponse.
const SAME_BREATH: Duration = Duration::from_millis(2500);
/// La voix de Jarvis s'entend encore un peu après la fin : carte son, écho de la pièce.
const TAIL: Duration = Duration::from_millis(350);

pub fn in_call(app: &AppHandle) -> bool {
    app.state::<VoiceState>().call.lock().is_some()
}

fn emit_call(app: &AppHandle, error: Option<String>) {
    let call = app.state::<VoiceState>().call.lock().clone();
    let _ = app.emit("voice://call", json!({ "call": call, "error": error }));
}

/// Décroche. `greet` : Jarvis répond « Je vous écoute. »
pub fn call_start(app: &AppHandle, greet: bool) -> AppResult<()> {
    if !config(app).enabled {
        return Err(AppError::msg("La commande vocale est désactivée. Ouvrez Paramètres, Voix dans Pulse."));
    }
    if !installed(app) {
        return Err(AppError::msg(MISSING));
    }
    let st = app.state::<VoiceState>();
    {
        let mut call = st.call.lock();
        if call.is_some() {
            return Ok(());
        }
        *call = Some(CallState { since: chrono::Utc::now().timestamp_millis(), live: false, muted: false, greet });
    }
    st.quiet.store(false, Ordering::Relaxed);
    emit_call(app, None);
    // L'écoute de « OK Jarvis » rend le micro, et l'appel le prend.
    st.changes.fetch_add(1, Ordering::Relaxed);
    let _g = st.bell.0.lock();
    st.bell.1.notify_all();
    Ok(())
}

/// Raccroche. Le micro se ferme aussitôt.
pub fn call_stop(app: &AppHandle) {
    if app.state::<VoiceState>().call.lock().take().is_some() {
        hush(app);
        emit_call(app, None);
    }
}

fn call_ended(app: &AppHandle, error: Option<String>) {
    let st = app.state::<VoiceState>();
    st.talking.store(false, Ordering::Relaxed);
    if let Some(e) = &error {
        log::warn!("appel : {e}");
        st.call.lock().take();
        hush(app);
        emit_call(app, error);
    }
    window::undock();
    window::release_escape(app);
    duck(app, false);
    chime(app, false);
}

/// Deux notes : on sait que l'appel commence ou finit sans regarder l'écran.
fn chime(app: &AppHandle, up: bool) {
    let volume = config(app).volume;
    std::thread::spawn(move || {
        if let Ok(p) = Player::new() {
            p.push(&audio::chime(up), volume);
            p.finish();
        }
    });
}

/// Ce que Jarvis disait à cet instant.
fn saying(st: &VoiceState, at: Instant) -> Option<String> {
    st.spoken.lock().iter().rev().find(|s| at >= s.from && s.to.map(|t| at <= t + TAIL).unwrap_or(true)).map(|s| s.text.clone())
}

/// Écoute, du décroché au raccroché.
fn call_session(app: &AppHandle) -> AppResult<()> {
    let st = app.state::<VoiceState>();
    let mut c = config(app);
    let mut version = st.changes.load(Ordering::Relaxed);
    // Le micro s'ouvre en premier : rien n'est perdu pendant que les modèles se chargent.
    let mut mic = Mic::open(&c.mic)?;
    chime(app, true);
    duck(app, true);
    if st.call.lock().as_ref().map(|x| x.greet).unwrap_or(false) && c.reply && !c.voice_id.is_empty() {
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            if let Err(e) = say(&app, "Je vous écoute.", &config(&app)).await {
                hush(&app);
                emit(&app, "error", json!(e.to_string()));
            }
        });
    }
    let ears = ears(app)?;
    let mut call = call::Call::new(&root(app)?)?;
    let hear = |s: &[f32]| ears.hear(&Sound { samples: s.to_vec(), rate: wake::RATE });
    if let Some(x) = st.call.lock().as_mut() {
        x.live = true;
    }
    emit_call(app, None);
    let mut playing = games::is_playing(app);
    let (mut began, mut last) = (Instant::now(), None::<Instant>);
    let (mut level, mut failures) = (0.0f32, 0);
    loop {
        std::thread::sleep(Duration::from_millis(40));
        let Some(now) = st.call.lock().clone() else { return Ok(()) };
        if st.changes.load(Ordering::Relaxed) != version {
            version = st.changes.load(Ordering::Relaxed);
            let old = std::mem::replace(&mut c, config(app));
            if !c.enabled || !installed(app) {
                call_stop(app);
                return Ok(());
            }
            if c.mic != old.mic {
                call.reset();
                mic = Mic::open(&c.mic)?;
            }
        }
        // En partie, seule la voix compte : rien ne s'affiche par-dessus le jeu.
        if games::is_playing(app) != playing {
            playing = !playing;
            if playing { window::hide(app) } else { window::open_quiet(app) }
        }
        *st.used.lock() = Instant::now();
        let Some(raw) = mic.take() else {
            // Casque rebranché, sortie de veille : le micro revient souvent tout de suite.
            failures += 1;
            if failures > 3 {
                return Err(AppError::msg("Le micro ne répond plus : l'appel est terminé."));
            }
            call.reset();
            std::thread::sleep(Duration::from_secs(1));
            mic = Mic::open(&c.mic)?;
            continue;
        };
        if now.muted || st.testing.load(Ordering::Relaxed) {
            call.reset();
            st.talking.store(false, Ordering::Relaxed);
            continue;
        }
        let heard = Instant::now();
        for (i, block) in raw.chunks(wake::BLOCK).enumerate() {
            // Moment où ce son a été capté : le traitement peut avoir pris du retard.
            let late = Duration::from_secs_f32(raw.len().saturating_sub((i + 1) * wake::BLOCK) as f32 / wake::RATE as f32);
            let at = heard.checked_sub(late).unwrap_or(heard);
            let script = saying(&st, at);
            match call.feed(block, call::Moment { script: script.as_deref(), asking: super::is_waiting(app) }, hear) {
                call::Step::Nothing => {}
                call::Step::Talking => {
                    began = at;
                    st.talking.store(true, Ordering::Relaxed);
                }
                call::Step::Silence => st.talking.store(false, Ordering::Relaxed),
                call::Step::Hush => {
                    hush(app);
                    st.talking.store(false, Ordering::Relaxed);
                }
                call::Step::Interrupt => {
                    began = at;
                    st.talking.store(true, Ordering::Relaxed);
                    hush(app);
                }
                call::Step::Said(q) => {
                    // Une réponse encore en préparation ne vaut plus : la question a continué, ou changé.
                    let answered = last.map(|l| st.spoken.lock().iter().any(|s| s.from > l)).unwrap_or(true);
                    let follows = !answered && last.map(|l| began.saturating_duration_since(l) < SAME_BREATH).unwrap_or(false);
                    last = Some(at);
                    failures = 0;
                    hush(app);
                    st.talking.store(false, Ordering::Relaxed);
                    st.quiet.store(false, Ordering::Relaxed);
                    let text = fix(app, &q).unwrap_or(q);
                    *st.question.lock() = Some(Heard { text, follows });
                    emit(app, "heard", Value::Null);
                }
            }
        }
        // Niveau du micro : inutile si personne ne le voit.
        let l = audio::meter(&raw);
        if (l - level).abs() > 0.04 && st.player.lock().is_none() && window::is_open(app) {
            level = l;
            emit(app, "listening", json!(l));
        }
    }
}

#[tauri::command]
pub fn voice_call_start(app: AppHandle) -> AppResult<()> {
    call_start(&app, true)
}

#[tauri::command]
pub fn voice_call_stop(app: AppHandle) {
    call_stop(&app);
}

#[tauri::command]
pub fn voice_call_mute(app: AppHandle, muted: bool) {
    if let Some(c) = app.state::<VoiceState>().call.lock().as_mut() {
        c.muted = muted;
    }
    emit_call(&app, None);
}

#[tauri::command]
pub fn voice_call_state(state: State<'_, VoiceState>) -> Option<CallState> {
    state.call.lock().clone()
}

// ---------------- Raccourci ----------------

const MISSING: &str = "La reconnaissance vocale n'est pas installée. Ouvrez Paramètres, Voix dans Pulse.";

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
    // En appel, il écoute déjà : le raccourci ne sert qu'à montrer ou ranger la barre.
    if !config(app).enabled || in_call(app) {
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
            return emit(&app, "error", json!(MISSING));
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
            *app.state::<VoiceState>().question.lock() = Some(Heard { text: t, follows: false });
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

/// Fait taire Jarvis, et abandonne ce qu'il préparait. Renvoie `true` s'il parlait.
fn hush(app: &AppHandle) -> bool {
    app.state::<VoiceState>().speech.fetch_add(1, Ordering::Relaxed);
    silence(app)
}

fn silence(app: &AppHandle) -> bool {
    let st = app.state::<VoiceState>();
    let player = st.player.lock().take();
    let speaking = player.is_some();
    if let Some(p) = player {
        p.stop();
    }
    if let Some(s) = st.spoken.lock().back_mut() {
        s.to.get_or_insert_with(Instant::now);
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

/// Demande une phrase à ElevenLabs, ou la reprend si elle vient d'être dite. `each` reçoit la voix à mesure qu'elle arrive.
async fn fetch(app: &AppHandle, text: &str, c: &Config, mut each: impl FnMut(&[f32], u32)) -> AppResult<Arc<Sound>> {
    if c.voice_id.is_empty() {
        return Err(AppError::msg("Choisissez une voix ElevenLabs dans Paramètres, Voix."));
    }
    let st = app.state::<VoiceState>();
    let id = format!("{}|{}|{:.2}|{text}", c.voice_id, c.fast, if c.fast { c.speed } else { 1.0 });
    let known = st.said.lock().iter().find(|(k, _)| *k == id).map(|(_, s)| s.clone());
    if let Some(s) = known {
        each(&s.samples, s.rate);
        return Ok(s);
    }
    let sound = Arc::new(Service::saved()?.say(&c.voice_id, text, Style { fast: c.fast, speed: c.speed }, |s| each(s, eleven::RATE)).await?);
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

/// Voix reçue d'avance avant de commencer : une connexion irrégulière ne s'entend pas.
const AHEAD: usize = eleven::RATE as usize / 4;

/// Une nouvelle réponse, Échap ou le raccourci interrompt la lecture.
async fn perform(app: &AppHandle, parts: Vec<String>, c: &Config) -> AppResult<()> {
    hush(app);
    let st = app.state::<VoiceState>();
    let id = st.speech.load(Ordering::Relaxed);
    let script = tone::words(&parts.join(" "));
    // Les morceaux arrivent d'un côté ; ce fil les joue, dès qu'il y en a assez et que personne ne parle.
    let (tx, rx) = channel::<(Vec<f32>, u32)>();
    let (player, volume) = (app.clone(), c.volume);
    let playing = tauri::async_runtime::spawn_blocking(move || play(&player, id, script, volume, rx));
    let mut result = Ok(());
    for part in parts {
        let sent = tx.clone();
        let r = fetch(app, &part, c, |s, rate| {
            let _ = sent.send((s.to_vec(), rate));
        });
        // Interrompu : inutile d'attendre la fin de la voix.
        let r = tokio::select! {
            r = r => r,
            _ = stopped(app, id) => return Ok(()),
        };
        if let Err(e) = r {
            result = Err(e);
            break;
        }
    }
    drop(tx);
    let played = playing.await.unwrap_or(Ok(()));
    // Une autre réponse a pu commencer entre-temps : celle-ci ne doit pas la faire taire.
    if st.speech.compare_exchange(id, id + 1, Ordering::Relaxed, Ordering::Relaxed).is_ok() {
        silence(app);
    }
    result.and(played)
}

/// Se termine quand cette lecture n'est plus d'actualité.
async fn stopped(app: &AppHandle, id: u64) {
    while app.state::<VoiceState>().speech.load(Ordering::Relaxed) == id {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

fn play(app: &AppHandle, id: u64, script: String, volume: f32, voice: Receiver<(Vec<f32>, u32)>) -> AppResult<()> {
    let st = app.state::<VoiceState>();
    let current = || st.speech.load(Ordering::Relaxed) == id;
    let mut ready: Vec<f32> = vec![];
    let mut rate = eleven::RATE;
    for (s, r) in voice.iter() {
        ready.extend(s);
        rate = r;
        if ready.len() >= AHEAD {
            break;
        }
    }
    // Quelqu'un parle : on le laisse finir. S'il pose une question, cette réponse est abandonnée.
    let limit = Instant::now() + Duration::from_secs(10);
    while st.talking.load(Ordering::Relaxed) && current() && Instant::now() < limit {
        std::thread::sleep(Duration::from_millis(40));
    }
    if ready.is_empty() || !current() {
        return Ok(());
    }
    let p = Player::new()?;
    {
        // Interrompu juste avant : personne d'autre ne l'arrêterait. Ensuite, `silence` trouvera ce lecteur.
        let mut player = st.player.lock();
        if !current() {
            p.stop();
            return Ok(());
        }
        let mut spoken = st.spoken.lock();
        spoken.push_back(Spoken { text: script, from: Instant::now(), to: None });
        let extra = spoken.len().saturating_sub(6);
        spoken.drain(..extra);
        *player = Some(p.clone());
    }
    duck(app, true);
    window::grab_escape(app);
    emit(app, "speaking", Value::Null);
    let mut pour = p.pour(rate, volume);
    pour(&ready);
    for (s, _) in voice.iter() {
        pour(&s);
    }
    p.finish();
    Ok(())
}

// ---------------- Commandes ----------------

/// La barre récupère la question comprise (une seule fois).
#[tauri::command]
pub fn voice_take(state: State<'_, VoiceState>) -> Option<Heard> {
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
        fetch(&app, part, &c, |_, _| {}).await?;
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
