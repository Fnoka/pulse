//! Contrôle des sessions multimédias Windows (Spotify, navigateurs, lecteurs compatibles)
//! via GlobalSystemMediaTransportControls, et du volume via Core Audio.
//! Tout le travail COM/WinRT se fait dans un thread dédié ; l'UI envoie des commandes.

#[cfg(windows)]
mod win;

use serde::{Deserialize, Serialize};
use std::sync::mpsc::Sender;
use parking_lot::Mutex;
use tauri::{AppHandle, State};

#[derive(Serialize, Clone, Default, PartialEq, Debug)]
#[serde(rename_all = "camelCase")]
pub struct SessionSummary {
    pub id: String,
    pub app_name: String,
    pub title: String,
    pub playing: bool,
}

#[derive(Serialize, Clone, Default, PartialEq, Debug)]
#[serde(rename_all = "camelCase")]
pub struct MediaState {
    /// false si l'API n'est pas disponible sur ce système
    pub supported: bool,
    pub active: bool,
    pub session_id: String,
    pub app_id: String,
    pub app_name: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    /// "playing" | "paused" | "stopped" | "changing" | "closed" | "unknown"
    pub status: String,
    pub position_ms: Option<i64>,
    pub duration_ms: Option<i64>,
    /// horodatage (ms epoch) de la position, pour extrapoler côté UI
    pub position_updated_at: Option<i64>,
    pub can_play: bool,
    pub can_pause: bool,
    pub can_next: bool,
    pub can_previous: bool,
    pub can_seek: bool,
    /// image de la pochette en data URL (base64)
    pub thumbnail: Option<String>,
    pub volume: Option<f32>,
    pub muted: Option<bool>,
    /// "app" si le volume pilote l'application, "system" s'il pilote la sortie globale
    pub volume_scope: Option<String>,
    pub sessions: Vec<SessionSummary>,
    pub error: Option<String>,
}

#[derive(Deserialize, Debug, Clone)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
#[cfg_attr(not(windows), allow(dead_code))]
pub enum MediaCommand {
    PlayPause,
    Play,
    Pause,
    Next,
    Previous,
    Seek { position_ms: i64 },
    SetVolume { value: f32 },
    ToggleMute,
    SelectSession { id: Option<String> },
    Refresh,
    /// Baisse la musique et les vidéos pendant que Jarvis écoute ou parle, puis les rétablit.
    /// Interne à Pulse : l'interface ne peut pas l'envoyer.
    #[serde(skip)]
    Duck { on: bool },
}

pub struct MediaHandle {
    pub tx: Mutex<Option<Sender<MediaCommand>>>,
    pub state: Mutex<MediaState>,
}

impl MediaHandle {
    pub fn new() -> Self {
        MediaHandle {
            tx: Mutex::new(None),
            state: Mutex::new(MediaState::default()),
        }
    }
}

pub fn start(app: AppHandle) {
    #[cfg(windows)]
    win::start(app);
    #[cfg(not(windows))]
    {
        use tauri::Manager;
        let h = app.state::<MediaHandle>();
        *h.state.lock() = MediaState {
            supported: false,
            error: Some("Le contrôle multimédia nécessite Windows 10/11.".into()),
            ..Default::default()
        };
    }
}

pub fn duck(app: &AppHandle, on: bool) {
    use tauri::Manager;
    if let Some(tx) = app.state::<MediaHandle>().tx.lock().as_ref() {
        let _ = tx.send(MediaCommand::Duck { on });
    }
}

pub fn current(app: &AppHandle) -> MediaState {
    use tauri::Manager;
    app.state::<MediaHandle>().state.lock().clone()
}

pub fn send(app: &AppHandle, command: MediaCommand) -> crate::error::AppResult<()> {
    use tauri::Manager;
    media_command(app.state(), command).map_err(crate::error::AppError::msg)
}

#[tauri::command]
pub fn media_state(h: State<'_, MediaHandle>) -> MediaState {
    h.state.lock().clone()
}

#[tauri::command]
pub fn media_command(h: State<'_, MediaHandle>, command: MediaCommand) -> Result<(), String> {
    match h.tx.lock().as_ref() {
        Some(tx) => tx.send(command).map_err(|e| e.to_string()),
        None => Err("Contrôle multimédia indisponible sur ce système.".into()),
    }
}
