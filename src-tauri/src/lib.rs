mod agenda;
mod apps;
mod data;
mod db;
mod desktop;
mod error;
mod finance;
mod friends;
mod games;
mod google;
mod jarvis;
mod launcher;
mod media;
mod secrets;
mod settings;
mod shopify;
mod system;
mod updater;

use tauri::{
    menu::{Menu, MenuItem, PredefinedMenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    AppHandle, Emitter, Manager, WindowEvent,
};

/// Affiche la fenêtre principale et la place devant toutes les autres.
/// Windows refuse parfois de donner le premier plan à une application qui vient de se lancer
/// (au démarrage de la session notamment) : un passage éclair en « toujours au premier plan »
/// la fait passer devant les autres fenêtres, puis on rétablit le comportement normal.
pub(crate) fn show_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_always_on_top(true);
        let _ = w.set_focus();
        let _ = w.set_always_on_top(false);
        system::set_window_visible(app, true);
        // Démarrage caché : l'animation de lancement attend ce signal pour se jouer.
        let _ = app.emit("window://shown", ());
    }
}

/// Lancement avec la session Windows : d'autres applications démarrent en même temps et
/// peuvent passer devant Pulse. On le remet au premier plan quelques secondes plus tard
/// s'il n'a pas le focus (et seulement s'il est toujours affiché).
fn keep_in_front_after_boot(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        for delay in [1500u64, 3500] {
            tokio::time::sleep(std::time::Duration::from_millis(delay)).await;
            let Some(w) = app.get_webview_window("main") else { return };
            let visible = w.is_visible().unwrap_or(false);
            let minimized = w.is_minimized().unwrap_or(false);
            if !visible || minimized || w.is_focused().unwrap_or(false) {
                continue;
            }
            show_main(&app);
        }
    });
}

fn build_tray(app: &AppHandle) -> tauri::Result<()> {
    let open = MenuItem::with_id(app, "open", "Ouvrir Pulse", true, None::<&str>)?;
    let quit_item = MenuItem::with_id(app, "quit", "Quitter", true, None::<&str>)?;
    let sep = PredefinedMenuItem::separator(app)?;
    let menu = Menu::with_items(app, &[&open, &sep, &quit_item])?;
    let mut builder = TrayIconBuilder::with_id("pulse-tray")
        .tooltip("Pulse")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "open" => show_main(app),
            "quit" => quit(app),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
                show_main(tray.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }
    builder.build(app)?;
    Ok(())
}

#[tauri::command]
fn window_hide(app: AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.hide();
        system::set_window_visible(&app, false);
    }
}

/// Quitter : si une mise à jour est prête, elle s'installe (sans relancer Pulse).
fn quit(app: &AppHandle) {
    if !updater::install_on_quit(app) {
        app.exit(0);
    }
}

#[tauri::command]
fn app_quit(app: AppHandle) {
    quit(&app);
}

/// Notifie après une mise à jour et mémorise la version lancée.
fn announce_update(app: &AppHandle) {
    use tauri_plugin_notification::NotificationExt;
    let db = app.state::<db::Db>();
    let current = app.package_info().version.to_string();
    let last = settings::get_raw(&db, "app.lastVersion").ok().flatten().and_then(|v| v.as_str().map(String::from));
    if let Some(prev) = &last {
        if *prev != current && settings::ui_bool(&db, "notifications", true) {
            let _ = app
                .notification()
                .builder()
                .title("Pulse a été mis à jour")
                .body(format!("Version {current} installée (précédente : {prev})."))
                .show();
        }
    }
    // Nouveautés déjà vues : tout ce qui précède l'installation, ou la version d'avant pour un Pulse plus ancien.
    if !matches!(settings::get_raw(&db, NEWS_SEEN), Ok(Some(_))) {
        let _ = settings::set_raw(&db, NEWS_SEEN, &serde_json::json!(last.as_ref().unwrap_or(&current)));
    }
    let _ = settings::set_raw(&db, "app.lastVersion", &serde_json::json!(current));
}

/// Dernière version dont les nouveautés ont été montrées.
const NEWS_SEEN: &str = "app.newsSeen";

/// Écrit les erreurs internes dans « erreurs.txt », à côté de la base : elles restent sur ce PC.
fn keep_errors(dir: &std::path::Path) {
    use std::io::Write;
    let file = dir.join("erreurs.txt");
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        // Repart de zéro au-delà de 200 Ko.
        let big = std::fs::metadata(&file).map(|m| m.len() > 200_000).unwrap_or(false);
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).write(true).append(!big).truncate(big).open(&file) {
            let _ = writeln!(f, "{} | {} | {info}", chrono::Local::now().format("%Y-%m-%d %H:%M:%S"), env!("CARGO_PKG_VERSION"));
        }
        before(info);
    }));
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // Lancement automatique avec Windows (« --minimized » : ancienne inscription, avant la 0.3.2).
    // Pulse s'ouvre désormais au premier plan dans les deux cas.
    let launched_at_boot = std::env::args().any(|a| a == "--autostart" || a == "--minimized");

    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| show_main(app)))
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            Some(vec!["--autostart"]),
        ))
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app, shortcut, event| jarvis::window::on_shortcut(app, shortcut, event.state()))
                .build(),
        )
        .plugin(tauri_plugin_updater::Builder::new().build())
        .setup(move |app| {
            let dir = app.path().app_data_dir()?;
            keep_errors(&dir);
            let database = db::Db::open(&dir.join("pulse.db")).map_err(|e| e.to_string())?;
            app.manage(database);
            app.manage(system::SystemState::new());
            app.manage(apps::AppsState::new());
            app.manage(games::GamesState::default());
            app.manage(media::MediaHandle::new());
            app.manage(jarvis::JarvisState::new());
            app.manage(launcher::LauncherState::default());
            app.manage(friends::FriendsState::default());
            app.manage(jarvis::voice::VoiceState::new());
            app.manage(shopify::ShopifyState::new());
            app.manage(updater::UpdaterState::new(app.package_info().version.to_string()));

            // Relance après une mise à jour installée en arrière-plan : on reste discret.
            let db_state = app.state::<db::Db>();
            let after_silent_update = settings::get_raw(&db_state, updater::START_HIDDEN_KEY)
                .ok()
                .flatten()
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            if after_silent_update {
                let _ = settings::set_raw(&db_state, updater::START_HIDDEN_KEY, &serde_json::json!(false));
            }
            let start_hidden = after_silent_update;

            let handle = app.handle().clone();
            build_tray(&handle)?;
            system::start(handle.clone());
            media::start(handle.clone());
            games::start(handle.clone());
            agenda::start_reminder_loop(handle.clone());
            updater::start(handle.clone());
            google::start(handle.clone());
            jarvis::start(&handle);
            launcher::start(&handle);
            friends::start(&handle);
            announce_update(&handle);

            if !start_hidden {
                show_main(&handle);
                if launched_at_boot {
                    keep_in_front_after_boot(handle.clone());
                }
            } else {
                system::set_window_visible(&handle, false);
            }
            Ok(())
        })
        .on_window_event(|window, event| match event {
            // La barre de Jarvis se cache dès qu'on clique ailleurs ; Alt+F4 la cache aussi.
            WindowEvent::Focused(false) if window.label() == jarvis::window::LABEL => jarvis::window::on_blur(window.app_handle()),
            WindowEvent::Moved(p) if window.label() == jarvis::window::LABEL => jarvis::window::on_moved(window.app_handle(), p.x, p.y),
            WindowEvent::CloseRequested { api, .. } if window.label() == jarvis::window::LABEL => {
                api.prevent_close();
                jarvis::window::hide(window.app_handle());
            }
            _ if window.label() != "main" => {}
            WindowEvent::CloseRequested { api, .. } => {
                let app = window.app_handle();
                let to_tray = settings::ui_bool(&app.state::<db::Db>(), "closeToTray", true);
                if to_tray {
                    api.prevent_close();
                    let _ = window.hide();
                    system::set_window_visible(app, false);
                }
            }
            WindowEvent::Focused(true) => system::set_window_visible(window.app_handle(), true),
            _ => {}
        })
        .invoke_handler(tauri::generate_handler![
            window_hide,
            system::window_asleep,
            app_quit,
            settings::settings_get,
            settings::settings_set,
            finance::finance_list,
            finance::finance_add,
            finance::finance_update,
            finance::finance_delete,
            finance::finance_summary,
            finance::finance_get_opening,
            finance::finance_set_opening,
            finance::finance_set_budget,
            finance::finance_csv_preview,
            finance::finance_csv_import,
            finance::finance_delete_imported,
            agenda::agenda_list,
            agenda::agenda_upcoming,
            agenda::agenda_create,
            agenda::agenda_update,
            agenda::agenda_delete,
            google::google_status,
            google::google_connect,
            google::google_sync,
            google::google_disconnect,
            system::system_snapshot,
            apps::apps_top,
            apps::app_close,
            jarvis::jarvis_ask,
            jarvis::jarvis_cancel,
            friends::friends_state,
            friends::friends_configure,
            friends::friends_invite,
            friends::friends_uninvite,
            friends::friends_join,
            friends::friends_answer,
            friends::friends_remove,
            friends::friends_messages,
            friends::friends_read,
            friends::friends_send,
            friends::friends_viewing,
            friends::friends_quit,
            launcher::launcher_status,
            launcher::launcher_refresh,
            launcher::launcher_configure,
            jarvis::jarvis_action_confirm,
            jarvis::jarvis_action_drop,
            jarvis::jarvis_action_undo,
            jarvis::voice::voice_take,
            jarvis::voice::voice_call_start,
            jarvis::voice::voice_call_stop,
            jarvis::voice::voice_call_mute,
            jarvis::voice::voice_call_state,
            jarvis::voice::voice_speak,
            jarvis::voice::voice_stop,
            jarvis::voice::voice_status,
            jarvis::voice::voice_configure,
            jarvis::voice::voice_install,
            jarvis::voice::voice_uninstall,
            jarvis::voice::voice_test_speak,
            jarvis::voice::voice_test_mic,
            jarvis::voice::voice_key,
            jarvis::voice::voice_choose,
            jarvis::jarvis_reset,
            jarvis::jarvis_claude_draft,
            jarvis::jarvis_claude_send,
            jarvis::jarvis_claude_drop,
            jarvis::jarvis_claude_key,
            jarvis::jarvis_claude_configure,
            jarvis::jarvis_claude_test,
            jarvis::jarvis_open,
            jarvis::jarvis_hide,
            jarvis::jarvis_resize,
            jarvis::jarvis_tuck,
            jarvis::jarvis_reveal,
            jarvis::jarvis_rest,
            jarvis::jarvis_context,
            jarvis::jarvis_status,
            jarvis::jarvis_configure,
            jarvis::outside::jarvis_outside_configure,
            jarvis::jarvis_test,
            jarvis::jarvis_pull,
            games::games_state,
            games::game_delete,
            games::game_ignore,
            games::game_ignored_reset,
            media::media_state,
            media::media_command,
            shopify::shopify_status,
            shopify::shopify_connect,
            shopify::shopify_disconnect,
            shopify::shopify_report,
            data::data_export,
            data::data_import,
            data::data_reset,
            data::app_info,
            updater::updater_status,
            updater::updater_check,
            updater::updater_install_now,
            updater::updater_postpone,
        ])
        .run(tauri::generate_context!())
        .expect("erreur au lancement de Pulse");
}

#[cfg(test)]
mod tests {
    /// Chaque version publiée explique ce qu'elle change : la fenêtre des nouveautés et la page de la version en dépendent.
    #[test]
    fn tells_what_is_new() {
        let notes = include_str!("../../NOUVEAUTES.md");
        let part = notes.split("\n## ").find(|p| p.starts_with(&format!("{} | ", env!("CARGO_PKG_VERSION")))).expect("nouveautés de cette version absentes");
        assert!(part.lines().filter(|l| l.starts_with("- ")).count() >= 1);
        for p in notes.split("\n## ").skip(1) {
            let head: Vec<&str> = p.lines().next().unwrap_or("").split(" | ").collect();
            assert!(head.len() == 3 && head[1].len() == 10 && !head[2].is_empty(), "{head:?}");
        }
    }
}
