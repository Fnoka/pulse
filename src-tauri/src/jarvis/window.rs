//! La barre de Jarvis : une petite fenêtre au-dessus des autres, ouverte par un raccourci
//! clavier même quand Pulse est caché.
use crate::error::{AppError, AppResult};
use serde_json::json;
use tauri::{AppHandle, Emitter, LogicalSize, Manager, PhysicalPosition, WebviewUrl, WebviewWindow, WebviewWindowBuilder};
use tauri_plugin_global_shortcut::{Code, GlobalShortcutExt, Shortcut, ShortcutState};

pub const LABEL: &str = "jarvis";
const WIDTH: f64 = 720.0;
const MIN_HEIGHT: f64 = 104.0;
const MAX_HEIGHT: f64 = 680.0;

pub fn is_open(app: &AppHandle) -> bool {
    app.get_webview_window(LABEL).and_then(|w| w.is_visible().ok()).unwrap_or(false)
}

/// La barre est-elle la fenêtre active ? (Le focus peut être sur la page qu'elle contient.)
fn is_active(w: &WebviewWindow) -> bool {
    #[cfg(windows)]
    return w.hwnd().map(|h| crate::desktop::is_foreground(h.0 as isize)).unwrap_or(false);
    #[cfg(not(windows))]
    w.is_focused().unwrap_or(false)
}

fn create(app: &AppHandle) -> tauri::Result<WebviewWindow> {
    WebviewWindowBuilder::new(app, LABEL, WebviewUrl::App("jarvis.html".into()))
        .title("Jarvis")
        .inner_size(WIDTH, MIN_HEIGHT)
        .decorations(false)
        .transparent(true)
        .shadow(false)
        .resizable(false)
        .maximizable(false)
        .minimizable(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .visible(false)
        .build()
}

/// En haut de l'écran où se trouve la souris, centrée.
fn place(app: &AppHandle, w: &WebviewWindow) {
    let monitor = app.cursor_position().ok().and_then(|p| app.monitor_from_point(p.x, p.y).ok().flatten()).or_else(|| w.primary_monitor().ok().flatten());
    if let Some(m) = monitor {
        let (pos, size) = (m.position(), m.size());
        let width = WIDTH * m.scale_factor();
        let _ = w.set_position(PhysicalPosition::new(pos.x + ((size.width as f64 - width) / 2.0) as i32, pos.y + (size.height as f64 * 0.16) as i32));
    }
}

pub fn open(app: &AppHandle) {
    show(app, true);
}

/// Pour une question à la voix : la barre s'affiche sans prendre la main.
pub fn open_quiet(app: &AppHandle) {
    show(app, false);
}

fn show(app: &AppHandle, focus: bool) {
    let app = app.clone();
    // Hors du fil principal : Windows bloque la création d'une fenêtre depuis un raccourci.
    tauri::async_runtime::spawn(async move {
        let w = match app.get_webview_window(LABEL) {
            Some(w) => w,
            None => match create(&app) {
                Ok(w) => w,
                Err(e) => return log::warn!("barre Jarvis : {e}"),
            },
        };
        if !w.is_visible().unwrap_or(false) {
            place(&app, &w);
        }
        #[cfg(windows)]
        if focus {
            let _ = w.show();
            let _ = w.set_focus();
        } else if let Ok(h) = w.hwnd() {
            crate::desktop::show_inactive(h.0 as isize);
        }
        #[cfg(not(windows))]
        {
            let _ = w.show();
            let _ = w.set_always_on_top(true);
            if focus {
                let _ = w.set_focus();
            }
        }
        let fresh = super::on_open(&app);
        let _ = app.emit_to(LABEL, "jarvis://opened", json!({ "fresh": fresh, "voice": !focus }));
    });
}

pub fn hide(app: &AppHandle) {
    if let Some(w) = app.get_webview_window(LABEL) {
        let _ = w.hide();
        // Affichée sans la main, la fenêtre échappe au suivi de Tauri : on la cache aussi directement.
        #[cfg(windows)]
        if let Ok(h) = w.hwnd() {
            crate::desktop::hide_window(h.0 as isize);
        }
    }
    super::on_hide(app);
}

pub fn toggle(app: &AppHandle) {
    let active = app.get_webview_window(LABEL).map(|w| is_active(&w)).unwrap_or(false);
    if is_open(app) && active { hide(app) } else { open(app) }
}

/// Clic ailleurs : on cache la barre, sauf si le focus n'a fait que changer à l'intérieur.
pub fn on_blur(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(150)).await;
        if app.get_webview_window(LABEL).map(|w| !is_active(&w)).unwrap_or(false) && is_open(&app) {
            hide(&app);
        }
    });
}

pub fn resize(app: &AppHandle, height: f64) {
    if let Some(w) = app.get_webview_window(LABEL) {
        let _ = w.set_size(LogicalSize::new(WIDTH, height.clamp(MIN_HEIGHT, MAX_HEIGHT)));
    }
}

const ESCAPE: &str = "Escape";

/// Pendant que Jarvis parle, Échap le fait taire partout ; sauf en partie, où il sert au jeu.
pub fn grab_escape(app: &AppHandle) {
    if !crate::games::is_playing(app) {
        let _ = app.global_shortcut().register(ESCAPE);
    }
}

pub fn release_escape(app: &AppHandle) {
    let keys = app.global_shortcut();
    if keys.is_registered(ESCAPE) {
        let _ = keys.unregister(ESCAPE);
    }
}

/// Raccourcis globaux : celui de Jarvis (appui court ou maintenu), et Échap quand il parle.
pub fn on_shortcut(app: &AppHandle, s: &Shortcut, state: ShortcutState) {
    let pressed = state == ShortcutState::Pressed;
    if s.key == Code::Escape && s.mods.is_empty() {
        if pressed {
            // Hors du gestionnaire : il ne peut pas retirer un raccourci pendant qu'il en traite un.
            let app = app.clone();
            std::thread::spawn(move || super::voice::hush(&app));
        }
    } else if pressed {
        super::voice::key_down(app);
    } else {
        super::voice::key_up(app);
    }
}

/// Remplace le raccourci actif. En cas d'échec, l'ancien est remis.
pub fn set_shortcut(app: &AppHandle, old: Option<&str>, new: Option<&str>) -> AppResult<()> {
    let keys = app.global_shortcut();
    if let Some(o) = old {
        let _ = keys.unregister(o);
    }
    let Some(n) = new else { return Ok(()) };
    keys.register(n).map_err(|e| {
        if let Some(o) = old {
            let _ = keys.register(o);
        }
        log::warn!("raccourci {n} : {e}");
        AppError::msg(format!("Le raccourci {n} est déjà utilisé par une autre application, ou n'est pas valide."))
    })
}
