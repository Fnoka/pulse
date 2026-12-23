//! Mode jeu : repère un jeu en plein écran et enregistre la session (durée, usage, températures).
//!
//! - Un jeu = une fenêtre en plein écran depuis 10 s, rangée dans une bibliothèque connue
//!   (Steam, Epic…) ou qui sollicite vraiment la carte graphique. Navigateurs et lecteurs vidéo exclus.
//! - La session dure tant que le jeu tourne ; les mesures ne comptent que lorsqu'il est au premier plan.
//! - Elle est enregistrée dès 2 minutes puis chaque minute : rien n'est perdu si le PC s'éteint.
use crate::{db::Db, desktop, error::AppResult, settings, system};
use parking_lot::Mutex;
use rusqlite::params;
use serde::Serialize;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager, State};

const TICK: Duration = Duration::from_secs(2);
const CONFIRM_AFTER: Duration = Duration::from_secs(10);
const MIN_GPU: f32 = 15.0;
const MIN_SESSION_SECS: f64 = 120.0;
const SAVE_EVERY: Duration = Duration::from_secs(60);
const IGNORED_KEY: &str = "games.ignored";

#[derive(Serialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct GameSession {
    pub id: String,
    pub path: String,
    pub name: String,
    /// ms epoch
    pub started_at: i64,
    pub duration_secs: i64,
    pub cpu_avg: Option<f64>,
    pub gpu_avg: Option<f64>,
    pub gpu_temp_max: Option<f64>,
    pub ram_max: Option<i64>,
    pub vram_max: Option<i64>,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct GamesReport {
    pub enabled: bool,
    pub active: Option<GameSession>,
    pub sessions: Vec<GameSession>,
    pub week_secs: i64,
    pub ignored: usize,
}

#[derive(Default)]
pub struct GamesState {
    active: Mutex<Option<GameSession>>,
    playing: AtomicBool,
}

/// Un jeu est en cours : on évite alors toute interruption (mise à jour automatique).
pub fn is_playing(app: &AppHandle) -> bool {
    app.state::<GamesState>().playing.load(Ordering::Relaxed)
}

// ---------------- Reconnaissance ----------------

const LIBRARIES: &[&str] = &[
    "\\steamapps\\common\\",
    "\\epic games\\",
    "\\xboxgames\\",
    "\\riot games\\",
    "\\gog games\\",
    "\\gog galaxy\\games\\",
    "\\ubisoft game launcher\\games\\",
    "\\ea games\\",
    "\\origin games\\",
    "\\rockstar games\\",
];

/// Programmes souvent en plein écran, parfois gourmands, qui ne sont pas des jeux.
const NOT_GAMES: &[&str] = &[
    "chrome", "msedge", "firefox", "opera", "brave", "vivaldi", "arc", "zen", "librewolf", "waterfox", "chromium", "iexplore",
    "msedgewebview2", "vlc", "mpv", "mpc-hc", "mpc-hc64", "mpc-be64", "potplayer", "potplayermini64", "plex", "kodi", "stremio",
    "spotify", "netflix", "primevideo", "disney+", "applicationframehost", "video.ui", "microsoft.media.player", "discord", "slack",
    "teams", "ms-teams", "zoom", "webex", "skype", "whatsapp", "telegram", "obs64", "obs32", "streamlabs obs", "powerpnt", "winword",
    "excel", "acrobat", "acrord32", "code", "devenv", "idea64", "blender", "photoshop", "illustrator", "afterfx",
    "adobe premiere pro", "resolve", "unity", "unrealeditor", "godot", "mstsc", "anydesk", "teamviewer", "parsecd", "vmware", "vmconnect",
    "virtualboxvm", "steam", "steamwebhelper", "epicgameslauncher", "galaxyclient", "battle.net", "wallpaper32", "wallpaper64",
    "ui32", "vrmonitor", "photos", "nvidia app", "nvidia share", "pulse", "lockapp",
];

/// Rangé dans une bibliothèque de jeux connue (Steam, Epic…).
fn from_library(path: &str) -> bool {
    let p = path.to_lowercase();
    LIBRARIES.iter().any(|l| p.contains(l))
}

fn looks_like_game(path: &str, gpu: Option<f32>, ignored: &[String]) -> bool {
    let p = path.to_lowercase();
    if desktop::is_windows_component(&p) || NOT_GAMES.contains(&desktop::file_stem(&p)) || ignored.iter().any(|i| i.eq_ignore_ascii_case(path)) {
        return false;
    }
    from_library(&p) || gpu.map(|g| g >= MIN_GPU).unwrap_or(false)
}

/// Nom du jeu : dossier de la bibliothèque, sinon description du programme, titre de la fenêtre ou nom du fichier.
fn game_name(path: &str, description: Option<String>, title: &str) -> String {
    let lower = path.to_lowercase();
    // Les deux textes n'ont la même longueur que si les minuscules n'ont rien changé aux tailles.
    if lower.len() == path.len() {
        for lib in ["\\steamapps\\common\\", "\\xboxgames\\", "\\epic games\\", "\\gog games\\", "\\ea games\\"] {
            if let Some(i) = lower.find(lib) {
                if let Some((folder, _)) = path[i + lib.len()..].split_once('\\') {
                    if !folder.is_empty() {
                        return folder.to_string();
                    }
                }
            }
        }
    }
    let generic = |s: &str| {
        let l = s.to_lowercase();
        l.is_empty() || l.contains("ue4") || l.contains("unreal") || l.contains("bootstrap") || l.contains("unity") || l.contains("shipping") || l == "game"
    };
    [description.as_deref().unwrap_or(""), title, desktop::file_stem(path)]
        .into_iter()
        .map(str::trim)
        .find(|s| !generic(s))
        .unwrap_or(desktop::file_stem(path))
        .to_string()
}

// ---------------- Session en cours ----------------

#[derive(Default)]
struct Average {
    sum: f64,
    count: u32,
}

impl Average {
    fn add(&mut self, v: Option<f64>) {
        if let Some(v) = v {
            self.sum += v;
            self.count += 1;
        }
    }
    fn get(&self) -> Option<f64> {
        (self.count > 0).then(|| (self.sum / self.count as f64 * 10.0).round() / 10.0)
    }
}

fn keep_max<T: PartialOrd>(slot: &mut Option<T>, v: Option<T>) {
    if let Some(v) = v {
        if slot.as_ref().map(|s| v > *s).unwrap_or(true) {
            *slot = Some(v);
        }
    }
}

struct Tracker {
    pid: u32,
    session: GameSession,
    seconds: f64,
    cpu: Average,
    gpu: Average,
    last_sample: i64,
    last_save: Option<Instant>,
}

impl Tracker {
    fn new(pid: u32, path: String, name: String, seconds: f64) -> Self {
        let session = GameSession {
            id: uuid::Uuid::new_v4().to_string(),
            path,
            name,
            started_at: chrono::Utc::now().timestamp_millis() - (seconds * 1000.0) as i64,
            duration_secs: seconds as i64,
            ..Default::default()
        };
        Tracker { pid, session, seconds, cpu: Average::default(), gpu: Average::default(), last_sample: 0, last_save: None }
    }

    /// Un écart anormal (PC en veille) n'est pas compté comme du temps de jeu.
    fn advance(&mut self, elapsed: Duration) {
        self.seconds += elapsed.as_secs_f64().min(10.0);
        self.session.duration_secs = self.seconds as i64;
    }

    fn sample(&mut self, s: &system::Snapshot) {
        if s.ts == self.last_sample {
            return;
        }
        self.last_sample = s.ts;
        // Carte qui travaille le plus : celle du jeu quand le processeur a aussi une puce graphique.
        let gpu = s.gpus.iter().max_by(|a, b| a.usage.unwrap_or(-1.0).total_cmp(&b.usage.unwrap_or(-1.0)));
        self.cpu.add(Some(s.cpu.usage as f64));
        self.gpu.add(gpu.and_then(|g| g.usage).map(f64::from));
        self.session.cpu_avg = self.cpu.get();
        self.session.gpu_avg = self.gpu.get();
        keep_max(&mut self.session.gpu_temp_max, gpu.and_then(|g| g.temperature_c).map(f64::from));
        keep_max(&mut self.session.ram_max, Some(s.memory.used as i64));
        keep_max(&mut self.session.vram_max, gpu.and_then(|g| g.vram_used).map(|v| v as i64));
    }

    fn long_enough(&self) -> bool {
        self.seconds >= MIN_SESSION_SECS
    }
}

fn save(db: &Db, s: &GameSession) -> AppResult<()> {
    db.0.lock().execute(
        "INSERT OR REPLACE INTO game_sessions(id, path, name, started_at, duration_secs, cpu_avg, gpu_avg, gpu_temp_max, ram_max, vram_max)
         VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        params![s.id, s.path, s.name, s.started_at, s.duration_secs, s.cpu_avg, s.gpu_avg, s.gpu_temp_max, s.ram_max, s.vram_max],
    )?;
    Ok(())
}

fn ignored(db: &Db) -> Vec<String> {
    settings::get_raw(db, IGNORED_KEY).ok().flatten().and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default()
}

fn duration_text(secs: i64) -> String {
    let (h, m) = (secs / 3600, secs % 3600 / 60);
    if h > 0 { format!("{h} h {m:02}") } else { format!("{m} min") }
}

fn summary(s: &GameSession) -> String {
    let part = |label: &str, avg: Option<f64>, temp: Option<f64>| {
        let v: Vec<String> = [avg.map(|a| format!("{a:.0} % en moyenne")), temp.map(|t| format!("{t:.0} °C max"))].into_iter().flatten().collect();
        (!v.is_empty()).then(|| format!("{label} : {}", v.join(", ")))
    };
    [Some(duration_text(s.duration_secs)), part("Carte graphique", s.gpu_avg, s.gpu_temp_max), part("Processeur", s.cpu_avg, None)]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join("\n")
}

struct Candidate {
    pid: u32,
    since: Instant,
}

pub fn start(app: AppHandle) {
    std::thread::Builder::new().name("pulse-games".into()).spawn(move || run(app)).ok();
}

fn run(app: AppHandle) {
    let mut candidate: Option<Candidate> = None;
    let mut tracker: Option<Tracker> = None;
    let mut last = Instant::now();
    // Programme au premier plan, et s'il vient d'une bibliothèque de jeux.
    let mut front = (0u32, false);
    loop {
        std::thread::sleep(TICK);
        let elapsed = last.elapsed();
        last = Instant::now();
        let db = app.state::<Db>();
        let state = app.state::<GamesState>();
        let enabled = settings::ui_bool(&db, "gameMode", true);

        if let Some(t) = tracker.as_mut() {
            // L'utilisateur a pu écarter la session (« Ce n'est pas un jeu »).
            let dismissed = state.active.lock().is_none();
            let running = desktop::process_path(t.pid).map(|p| p.eq_ignore_ascii_case(&t.session.path)).unwrap_or(false);
            if running && enabled && !dismissed {
                t.advance(elapsed);
                if desktop::foreground_pid() == Some(t.pid) {
                    if let Some(s) = system::latest(&app) {
                        t.sample(&s);
                    }
                }
                if t.long_enough() && t.last_save.map(|i| i.elapsed() >= SAVE_EVERY).unwrap_or(true) {
                    if let Err(e) = save(&db, &t.session) {
                        log::warn!("mode jeu : {e}");
                    }
                    t.last_save = Some(Instant::now());
                }
                // Ne pas réactiver une session écartée entre-temps.
                if let Some(a) = state.active.lock().as_mut() {
                    *a = t.session.clone();
                }
                continue;
            }
            let t = tracker.take().unwrap();
            *state.active.lock() = None;
            state.playing.store(false, Ordering::Relaxed);
            desktop::yield_cpu(false);
            system::set_fast(&app, false);
            if !dismissed && t.long_enough() {
                finish(&app, &t.session);
            }
            continue;
        }

        let full = enabled.then(desktop::fullscreen_foreground).flatten().filter(|f| f.pid != std::process::id());
        let Some(full) = full else {
            if candidate.take().is_some() {
                system::set_fast(&app, false);
            }
            // Jeu en fenêtre : pas de session, mais l'IA lui rend aussi la carte graphique.
            let pid = desktop::foreground_pid().unwrap_or(0);
            if pid != front.0 {
                front = (pid, enabled && desktop::process_path(pid).map(|p| from_library(&p) && looks_like_game(&p, None, &ignored(&db))).unwrap_or(false));
            }
            if front.1 {
                crate::jarvis::free_gpu(&app);
            }
            continue;
        };
        if candidate.as_ref().map(|c| c.pid != full.pid).unwrap_or(true) {
            candidate = Some(Candidate { pid: full.pid, since: Instant::now() });
            // Mesures plus fréquentes, le temps de savoir si la carte graphique travaille.
            system::set_fast(&app, true);
            continue;
        }
        let since = candidate.as_ref().map(|c| c.since.elapsed()).unwrap_or_default();
        if since < CONFIRM_AFTER {
            continue;
        }
        let Some(path) = desktop::process_path(full.pid) else { continue };
        let gpu = system::gpu_by_pid(&app).get(&full.pid).copied();
        if !looks_like_game(&path, gpu, &ignored(&db)) {
            continue;
        }
        let name = game_name(&path, desktop::file_description(&path), &full.title);
        let t = Tracker::new(full.pid, path, name, since.as_secs_f64());
        *state.active.lock() = Some(t.session.clone());
        state.playing.store(true, Ordering::Relaxed);
        desktop::yield_cpu(true);
        crate::jarvis::on_game_start(&app);
        tracker = Some(t);
        candidate = None;
    }
}

fn finish(app: &AppHandle, s: &GameSession) {
    use tauri_plugin_notification::NotificationExt;
    let db = app.state::<Db>();
    if let Err(e) = save(&db, s) {
        log::warn!("mode jeu : {e}");
    }
    let _ = app.emit("game://ended", s);
    if settings::ui_bool(&db, "notifications", true) {
        let _ = app.notification().builder().title(format!("{} : session terminée", s.name)).body(summary(s)).show();
    }
}

fn read(conn: &rusqlite::Connection, filter: &str, args: &[&dyn rusqlite::ToSql]) -> AppResult<Vec<GameSession>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT id, path, name, started_at, duration_secs, cpu_avg, gpu_avg, gpu_temp_max, ram_max, vram_max
         FROM game_sessions WHERE {filter}"
    ))?;
    let rows = stmt
        .query_map(args, |r| {
            Ok(GameSession {
                id: r.get(0)?,
                path: r.get(1)?,
                name: r.get(2)?,
                started_at: r.get(3)?,
                duration_secs: r.get(4)?,
                cpu_avg: r.get(5)?,
                gpu_avg: r.get(6)?,
                gpu_temp_max: r.get(7)?,
                ram_max: r.get(8)?,
                vram_max: r.get(9)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

/// Sessions commencées entre deux instants (ms), de la plus récente à la plus ancienne.
pub fn between(db: &Db, from: i64, to: i64) -> AppResult<Vec<GameSession>> {
    read(&db.0.lock(), "started_at >= ?1 AND started_at < ?2 ORDER BY started_at DESC", params![from, to])
}

pub fn active(app: &AppHandle) -> Option<GameSession> {
    app.state::<GamesState>().active.lock().clone()
}

// ---------------- Commandes ----------------

#[tauri::command]
pub fn games_state(db: State<'_, Db>, state: State<'_, GamesState>) -> AppResult<GamesReport> {
    let active = state.active.lock().clone();
    let current = active.as_ref().map(|a| a.id.clone()).unwrap_or_default();
    let week = chrono::Utc::now().timestamp_millis() - 7 * 86_400_000;
    let (sessions, saved_week) = {
        let conn = db.0.lock();
        let rows = read(&conn, "id != ?1 ORDER BY started_at DESC LIMIT 20", params![current])?;
        let total: i64 = conn.query_row(
            "SELECT COALESCE(SUM(duration_secs), 0) FROM game_sessions WHERE started_at >= ?1 AND id != ?2",
            params![week, current],
            |r| r.get(0),
        )?;
        (rows, total)
    };
    Ok(GamesReport {
        enabled: settings::ui_bool(&db, "gameMode", true),
        week_secs: saved_week + active.as_ref().map(|a| a.duration_secs).unwrap_or(0),
        active,
        sessions,
        ignored: ignored(&db).len(),
    })
}

#[tauri::command]
pub fn game_delete(db: State<'_, Db>, id: String) -> AppResult<()> {
    db.0.lock().execute("DELETE FROM game_sessions WHERE id = ?1", params![id])?;
    Ok(())
}

/// « Ce n'est pas un jeu » : efface ses sessions et ne le détecte plus.
#[tauri::command]
pub fn game_ignore(db: State<'_, Db>, state: State<'_, GamesState>, path: String) -> AppResult<()> {
    let mut list = ignored(&db);
    if !list.iter().any(|p| p.eq_ignore_ascii_case(&path)) {
        list.push(path.clone());
        settings::set_raw(&db, IGNORED_KEY, &serde_json::json!(list))?;
    }
    {
        let mut active = state.active.lock();
        if active.as_ref().map(|a| a.path.eq_ignore_ascii_case(&path)).unwrap_or(false) {
            *active = None;
        }
    }
    db.0.lock().execute("DELETE FROM game_sessions WHERE path = ?1 COLLATE NOCASE", params![path])?;
    Ok(())
}

#[tauri::command]
pub fn game_ignored_reset(db: State<'_, Db>) -> AppResult<()> {
    settings::set_raw(&db, IGNORED_KEY, &serde_json::json!([]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognises_games() {
        let steam = "D:\\SteamLibrary\\steamapps\\common\\Hades II\\Ship\\Hades2.exe";
        assert!(looks_like_game(steam, None, &[]));
        assert!(!looks_like_game(steam, Some(90.0), &[steam.to_uppercase()]), "application écartée par l'utilisateur");
        assert!(looks_like_game("C:\\Jeux\\MonJeu\\jeu.exe", Some(40.0), &[]));
        assert!(!looks_like_game("C:\\Jeux\\MonJeu\\jeu.exe", Some(3.0), &[]));
        assert!(!looks_like_game("C:\\Jeux\\MonJeu\\jeu.exe", None, &[]));
        // Vidéo en plein écran, même si la carte graphique travaille.
        assert!(!looks_like_game("C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe", Some(60.0), &[]));
        assert!(!looks_like_game("C:\\Program Files\\VideoLAN\\VLC\\VLC.EXE", Some(60.0), &[]));
        assert!(!looks_like_game("C:\\Windows\\System32\\LogonUI.exe", Some(60.0), &[]));
        assert!(!looks_like_game("C:\\Program Files (x86)\\Epic Games\\Launcher\\EpicGamesLauncher.exe", Some(30.0), &[]));
    }

    #[test]
    fn names_games() {
        let n = |p: &str, d: Option<&str>, t: &str| game_name(p, d.map(String::from), t);
        assert_eq!(n("D:\\SteamLibrary\\steamapps\\common\\Hades II\\Ship\\Hades2.exe", Some("x"), "y"), "Hades II");
        assert_eq!(n("C:\\Jeux\\a.exe", Some("Mon Jeu"), "Fenêtre"), "Mon Jeu");
        assert_eq!(n("C:\\Jeux\\a-Win64-Shipping.exe", Some("BootstrapPackagedGame"), "Mon Jeu "), "Mon Jeu");
        assert_eq!(n("C:\\Jeux\\MonJeu.exe", None, ""), "MonJeu");
        assert_eq!(n("C:\\Jeux\\X-Shipping.exe", None, ""), "X-Shipping");
    }

    fn snap(ts: i64, cpu: f32, gpus: &[(f32, f32)]) -> system::Snapshot {
        let mut s = system::Snapshot { ts, ..Default::default() };
        s.cpu.usage = cpu;
        s.memory.used = ts as u64;
        s.gpus = gpus
            .iter()
            .map(|(u, t)| system::GpuInfo { usage: Some(*u), temperature_c: Some(*t), vram_used: Some(5), ..Default::default() })
            .collect();
        s
    }

    #[test]
    fn measures_a_session() {
        let mut t = Tracker::new(1, "p".into(), "Jeu".into(), 10.0);
        assert!(!t.long_enough());
        t.advance(Duration::from_secs(2));
        t.advance(Duration::from_secs(3600)); // mise en veille : 10 s au plus
        assert_eq!(t.session.duration_secs, 22);
        t.sample(&snap(1, 40.0, &[(2.0, 80.0), (90.0, 65.0)]));
        t.sample(&snap(1, 99.0, &[(99.0, 99.0)])); // même mesure : ignorée
        t.sample(&snap(2, 60.0, &[(1.0, 80.0), (100.0, 71.0)]));
        let s = &t.session;
        assert_eq!((s.cpu_avg, s.gpu_avg, s.gpu_temp_max), (Some(50.0), Some(95.0), Some(71.0)));
        assert_eq!((s.ram_max, s.vram_max), (Some(2), Some(5)));
    }

    #[test]
    fn saves_and_summarises() {
        let dir = std::env::temp_dir().join(format!("pulse-games-{}", uuid::Uuid::new_v4()));
        let db = Db::open(&dir.join("t.db")).unwrap();
        let mut s = GameSession { id: "a".into(), name: "Jeu".into(), duration_secs: 5040, gpu_avg: Some(92.4), gpu_temp_max: Some(71.0), cpu_avg: Some(48.0), ..Default::default() };
        save(&db, &s).unwrap();
        s.duration_secs = 5100;
        save(&db, &s).unwrap(); // même session : mise à jour, pas de doublon
        let (n, d): (i64, i64) = db.0.lock().query_row("SELECT COUNT(*), MAX(duration_secs) FROM game_sessions", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        assert_eq!((n, d), (1, 5100));
        assert_eq!(summary(&s), "1 h 25\nCarte graphique : 92 % en moyenne, 71 °C max\nProcesseur : 48 % en moyenne");
        drop(db);
        let _ = std::fs::remove_dir_all(dir);
    }
}
