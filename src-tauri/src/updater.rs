//! Mises à jour automatiques signées (tauri-plugin-updater).
//!
//! - Vérifie la présence d'une nouvelle version 15 s après le lancement, puis toutes les 3 h.
//! - Télécharge en arrière-plan ; la signature est vérifiée avec la clé publique embarquée.
//! - Installe automatiquement : tout de suite si la fenêtre est cachée (zone de notification),
//!   sinon après un compte à rebours d'une minute (reportable depuis l'interface).
//! - Après une installation faite en arrière-plan, Pulse redémarre discrètement, réduit.
use crate::{db::Db, settings, system};
use parking_lot::Mutex;
use serde::Serialize;
use serde_json::json;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_updater::{Update, UpdaterExt};

const FIRST_CHECK: Duration = Duration::from_secs(15);
const CHECK_EVERY: Duration = Duration::from_secs(3 * 3600);
const COUNTDOWN_MS: i64 = 60_000;
pub const START_HIDDEN_KEY: &str = "updater.startHidden";

#[derive(Serialize, Clone, Default)]
#[serde(rename_all = "camelCase")]
pub struct UpdateStatus {
    /// idle | checking | uptodate | downloading | ready | installing | error
    pub state: String,
    pub current_version: String,
    pub available_version: Option<String>,
    pub notes: Option<String>,
    pub progress: Option<f32>,
    pub last_check: Option<String>,
    pub error: Option<String>,
    /// Heure (ms epoch) de l'installation automatique prévue
    pub install_at: Option<i64>,
    pub postponed: bool,
}

pub struct UpdaterState {
    status: Mutex<UpdateStatus>,
    pending: Mutex<Option<(Update, Vec<u8>)>>,
    busy: AtomicBool,
    check_requested: AtomicBool,
}

impl UpdaterState {
    pub fn new(current_version: String) -> Self {
        UpdaterState {
            status: Mutex::new(UpdateStatus { state: "idle".into(), current_version, ..Default::default() }),
            pending: Mutex::new(None),
            busy: AtomicBool::new(false),
            check_requested: AtomicBool::new(false),
        }
    }
}

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

fn update_status(app: &AppHandle, f: impl FnOnce(&mut UpdateStatus)) {
    let st = app.state::<UpdaterState>();
    let snapshot = {
        let mut s = st.status.lock();
        f(&mut s);
        s.clone()
    };
    let _ = app.emit("update://status", &snapshot);
}

async fn check_and_download(app: &AppHandle) {
    let st = app.state::<UpdaterState>();
    if st.pending.lock().is_some() || st.busy.swap(true, Ordering::SeqCst) {
        return;
    }
    update_status(app, |s| {
        s.state = "checking".into();
        s.error = None;
    });
    let result: Result<Option<(Update, Vec<u8>)>, String> = async {
        let updater = app.updater().map_err(|e| e.to_string())?;
        let Some(update) = updater.check().await.map_err(|e| e.to_string())? else {
            return Ok(None);
        };
        let version = update.version.clone();
        let notes = update.body.clone();
        update_status(app, |s| {
            s.state = "downloading".into();
            s.available_version = Some(version);
            s.notes = notes;
            s.progress = Some(0.0);
        });
        let mut done = 0usize;
        let mut last_emit = Instant::now();
        let bytes = update
            .download(
                |chunk, total| {
                    done += chunk;
                    if let Some(t) = total.filter(|t| *t > 0) {
                        if last_emit.elapsed() > Duration::from_millis(300) {
                            last_emit = Instant::now();
                            let p = (done as f32 / t as f32).min(1.0);
                            update_status(app, |s| s.progress = Some(p));
                        }
                    }
                },
                || {},
            )
            .await
            .map_err(|e| e.to_string())?;
        Ok(Some((update, bytes)))
    }
    .await;

    let stamp = chrono::Local::now().to_rfc3339();
    match result {
        Ok(Some(pending)) => {
            *st.pending.lock() = Some(pending);
            update_status(app, |s| {
                s.state = "ready".into();
                s.progress = Some(1.0);
                s.last_check = Some(stamp);
                s.install_at = Some(now_ms() + COUNTDOWN_MS);
                s.postponed = false;
            });
        }
        Ok(None) => update_status(app, |s| {
            s.state = "uptodate".into();
            s.last_check = Some(stamp);
            s.available_version = None;
            s.progress = None;
        }),
        Err(e) => {
            log::warn!("mise à jour : {e}");
            update_status(app, |s| {
                s.state = "error".into();
                s.error = Some(e);
                s.last_check = Some(stamp);
                s.progress = None;
            })
        }
    }
    st.busy.store(false, Ordering::SeqCst);
}

/// Lance l'installateur (Windows ferme alors l'application).
/// `restart` : relancer Pulse après l'installation. `hidden` : la relancer réduite.
fn install(app: &AppHandle, restart: bool, hidden: bool) -> bool {
    let st = app.state::<UpdaterState>();
    let Some((update, bytes)) = st.pending.lock().take() else { return false };
    update_status(app, |s| {
        s.state = "installing".into();
        s.install_at = None;
    });
    if restart && hidden {
        let _ = settings::set_raw(&app.state::<Db>(), START_HIDDEN_KEY, &json!(true));
    }
    let update = update.restart_after_install(restart);
    if let Err(e) = update.install(bytes) {
        let _ = settings::set_raw(&app.state::<Db>(), START_HIDDEN_KEY, &json!(false));
        update_status(app, |s| {
            s.state = "error".into();
            s.error = Some(format!("Installation impossible : {e}"));
        });
        return false;
    }
    true
}

/// Appelé quand l'utilisateur quitte Pulse : une mise à jour prête est installée sans relancer l'app.
pub fn install_on_quit(app: &AppHandle) -> bool {
    install(app, false, false)
}

pub fn start(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(FIRST_CHECK).await;
        let mut next_check = Instant::now();
        loop {
            let auto = settings::ui_bool(&app.state::<Db>(), "autoUpdate", true);
            let st = app.state::<UpdaterState>();
            let requested = st.check_requested.swap(false, Ordering::SeqCst);
            if requested || (auto && Instant::now() >= next_check) {
                check_and_download(&app).await;
                next_check = Instant::now() + CHECK_EVERY;
            }
            let has_pending = st.pending.lock().is_some();
            // Jamais pendant une partie (l'installateur ferait sortir le jeu du plein écran) ni pendant une question à Jarvis.
            if has_pending && auto && !crate::games::is_playing(&app) && !crate::jarvis::window::is_open(&app) {
                let visible = system::is_window_visible(&app);
                let (postponed, install_at) = {
                    let s = st.status.lock();
                    (s.postponed, s.install_at)
                };
                if !visible {
                    install(&app, true, true);
                } else if !postponed && install_at.map(|t| now_ms() >= t).unwrap_or(false) {
                    install(&app, true, false);
                }
            }
            tokio::time::sleep(Duration::from_secs(2)).await;
        }
    });
}

#[tauri::command]
pub fn updater_status(state: State<'_, UpdaterState>) -> UpdateStatus {
    state.status.lock().clone()
}

#[tauri::command]
pub fn updater_check(state: State<'_, UpdaterState>) {
    state.check_requested.store(true, Ordering::SeqCst);
}

#[tauri::command]
pub fn updater_install_now(app: AppHandle) -> Result<(), String> {
    if install(&app, true, false) {
        Ok(())
    } else {
        Err("Aucune mise à jour prête à installer.".into())
    }
}

/// Reporte l'installation : elle se fera dès que la fenêtre sera masquée ou à la fermeture.
#[tauri::command]
pub fn updater_postpone(app: AppHandle) {
    update_status(&app, |s| {
        s.postponed = true;
        s.install_at = None;
    });
}
