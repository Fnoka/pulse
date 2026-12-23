//! La barre de Jarvis : une petite fenêtre au-dessus des autres, ouverte par un raccourci
//! clavier même quand Pulse est caché.
use crate::error::{AppError, AppResult};
use crate::games;
use parking_lot::Mutex;
use serde_json::json;
use std::sync::atomic::{AtomicBool, Ordering};
use tauri::{AppHandle, Emitter, LogicalSize, Manager, PhysicalPosition, WebviewUrl, WebviewWindow, WebviewWindowBuilder};
use tauri_plugin_global_shortcut::{Code, GlobalShortcutExt, Shortcut, ShortcutState};

pub const LABEL: &str = "jarvis";
const WIDTH: f64 = 720.0;
const MIN_HEIGHT: f64 = 104.0;
const MAX_HEIGHT: f64 = 680.0;
/// Pendant un appel, la barre rangée devient une pastille : un micro ouvert doit toujours se voir.
const PILL: LogicalSize<f64> = LogicalSize { width: 404.0, height: 78.0 };

/// Milieu du bord haut de la barre, une fois rangée en pastille. L'utilisateur peut la déplacer.
static ANCHOR: Mutex<Option<(i32, i32)>> = Mutex::new(None);
static TUCKED: AtomicBool = AtomicBool::new(false);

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
        if !w.is_visible().unwrap_or(false) && ANCHOR.lock().is_none() {
            place(&app, &w);
        }
        if focus {
            let _ = w.show();
            let _ = w.set_focus();
        } else {
            reveal(&w);
        }
        let fresh = super::on_open(&app);
        let _ = app.emit_to(LABEL, "jarvis://opened", json!({ "fresh": fresh, "voice": !focus }));
    });
}

fn conceal(w: &WebviewWindow) {
    let _ = w.hide();
    // Affichée sans la main, la fenêtre échappe au suivi de Tauri : on la cache aussi directement.
    #[cfg(windows)]
    if let Ok(h) = w.hwnd() {
        crate::desktop::hide_window(h.0 as isize);
    }
}

pub fn hide(app: &AppHandle) {
    if let Some(w) = app.get_webview_window(LABEL) {
        conceal(&w);
    }
    super::on_hide(app);
}

pub fn toggle(app: &AppHandle) {
    let active = app.get_webview_window(LABEL).map(|w| is_active(&w)).unwrap_or(false);
    if is_open(app) && active { tuck(app) } else { open(app) }
}

/// Range la barre. Pendant un appel, elle se réduit en pastille ; en partie, rien ne reste par-dessus le jeu.
pub fn tuck(app: &AppHandle) {
    if !super::voice::in_call(app) || games::is_playing(app) {
        return hide(app);
    }
    let Some(w) = app.get_webview_window(LABEL) else { return };
    let mut anchor = ANCHOR.lock();
    if anchor.is_none() {
        // En haut de l'écran, au milieu.
        *anchor = w.current_monitor().ok().flatten().map(|m| (m.position().x + m.size().width as i32 / 2, m.position().y + (6.0 * m.scale_factor()) as i32));
    }
    drop(anchor);
    // Cachée un instant, elle rend la main à la fenêtre d'avant. La barre se redessine, puis demande sa nouvelle taille.
    if is_active(&w) {
        conceal(&w);
    }
    let _ = app.emit_to(LABEL, "jarvis://tuck", ());
}

/// Plus rien de nouveau : la barre se range d'elle-même, sauf si on est en train de s'en servir.
pub fn rest(app: &AppHandle) {
    if app.get_webview_window(LABEL).map(|w| !is_active(&w)).unwrap_or(false) && is_open(app) {
        tuck(app);
    }
}

/// Affiche la barre au premier plan, sans lui donner la main.
fn reveal(w: &WebviewWindow) {
    #[cfg(windows)]
    if let Ok(h) = w.hwnd() {
        crate::desktop::show_inactive(h.0 as isize);
    }
    #[cfg(not(windows))]
    {
        let _ = w.show();
        let _ = w.set_always_on_top(true);
    }
}

/// Fin de l'appel : la prochaine ouverture reprend sa place habituelle.
pub fn undock() {
    *ANCHOR.lock() = None;
    TUCKED.store(false, Ordering::Relaxed);
}

/// Pastille déplacée à la souris.
pub fn on_moved(app: &AppHandle, x: i32, y: i32) {
    let Some(w) = app.get_webview_window(LABEL) else { return };
    let mut anchor = ANCHOR.lock();
    if TUCKED.load(Ordering::Relaxed) && anchor.is_some() && is_active(&w) {
        if let Ok(s) = w.outer_size() {
            *anchor = Some((x + s.width as i32 / 2, y));
        }
    }
}

/// Donne sa taille à la barre. Une fois rangée en pastille, elle s'agrandit et se réduit sur place, sans sortir de l'écran.
fn fit(w: &WebviewWindow, size: LogicalSize<f64>) {
    let anchor = *ANCHOR.lock();
    if let (Some((x, y)), Ok(Some(m))) = (anchor, w.current_monitor()) {
        let s = size.to_physical::<i32>(m.scale_factor());
        let (left, top) = (m.position().x, m.position().y);
        let (right, bottom) = (left + m.size().width as i32, top + m.size().height as i32);
        let _ = w.set_position(PhysicalPosition::new((x - s.width / 2).min(right - s.width).max(left), y.min(bottom - s.height).max(top)));
    }
    let _ = w.set_size(size);
}

/// Clic ailleurs : on range la barre, sauf si le focus n'a fait que changer à l'intérieur.
pub fn on_blur(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(150)).await;
        rest(&app);
    });
}

pub fn resize(app: &AppHandle, height: f64, pill: bool) {
    if let Some(w) = app.get_webview_window(LABEL) {
        TUCKED.store(pill, Ordering::Relaxed);
        fit(&w, if pill { PILL } else { LogicalSize::new(WIDTH, height.clamp(MIN_HEIGHT, MAX_HEIGHT)) });
        if pill && super::voice::in_call(app) && !games::is_playing(app) && !w.is_visible().unwrap_or(true) {
            reveal(&w);
        }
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
/// Le système appelle cette fonction depuis le fil qui gère les raccourcis : y poser ou retirer un
/// raccourci le bloquerait sur lui-même. Tout est donc traité ailleurs, dans l'ordre.
pub fn on_shortcut(app: &AppHandle, s: &Shortcut, state: ShortcutState) {
    app.state::<super::voice::VoiceState>().key(super::voice::Key {
        escape: s.key == Code::Escape && s.mods.is_empty(),
        pressed: state == ShortcutState::Pressed,
    });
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
