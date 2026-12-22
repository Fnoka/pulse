//! Optimisation : analyse le PC, explique ce qui peut être amélioré, et ne change rien sans un clic.
//!
//! Pas de note inventée ni de « nettoyage de la mémoire » : seulement des points mesurables,
//! et chaque réglage modifié peut être remis comme avant.
mod network;
mod parts;
mod storage;
#[cfg(windows)]
mod win;

use crate::{
    db::Db,
    error::{AppError, AppResult},
    settings,
    system,
};
use parking_lot::Mutex;
use serde::Serialize;
use serde_json::{json, Map, Value};
use tauri::{AppHandle, Manager, State as Managed};

const UNDO: &str = "optimize.undo";
const SAVER: &str = "a1841308-3541-4fab-bc81-f71556f20b4a";
const BALANCED: &str = "381b4222-f694-41f0-9685-ff5bb260df2e";
const GAME_BAR: &str = "Software\\Microsoft\\GameBar";
const GAME_DVR: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\GameDVR";

#[derive(Serialize, Clone, Copy, Debug, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum State {
    Ok,
    Info,
    Advice,
    Alert,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Fix {
    pub id: String,
    pub label: String,
    /// Question posée avant d'agir.
    pub confirm: Option<String>,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Finding {
    pub id: String,
    pub state: State,
    pub title: String,
    pub detail: String,
    pub value: Option<String>,
    pub fix: Option<Fix>,
    /// Bouton qui ouvre un réglage de Windows ou une page officielle : (texte, adresse).
    pub link: Option<(String, String)>,
}

impl Finding {
    fn new(id: &str, state: State, title: &str, detail: &str) -> Self {
        Finding { id: id.into(), state, title: title.into(), detail: detail.into(), value: None, fix: None, link: None }
    }
    fn value(mut self, v: impl Into<String>) -> Self {
        self.value = Some(v.into());
        self
    }
    fn fix(mut self, f: Fix) -> Self {
        self.fix = Some(f);
        self
    }
    fn link(mut self, label: &str, url: &str) -> Self {
        self.link = Some((label.into(), url.into()));
        self
    }
}

/// Application lancée avec Windows.
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Startup {
    pub id: String,
    pub title: String,
    pub on: bool,
    /// Installée pour tous les utilisateurs : se règle dans Windows.
    pub editable: bool,
}

#[derive(Default)]
pub struct OptimizeState {
    /// Dernier résultat : seuls ces fichiers peuvent être montrés dans l'Explorateur.
    big: Mutex<Vec<storage::Big>>,
}

// ---------------- Analyse de Windows ----------------

struct Settings {
    power: Option<(String, String)>,
    game_mode: Option<u32>,
    recording: Option<u32>,
    uptime: u64,
}

fn windows_findings(s: &Settings) -> Vec<Finding> {
    let mut out = vec![];
    if let Some((id, name)) = &s.power {
        out.push(if id == SAVER {
            Finding::new("win:power", State::Advice, "Mode d'alimentation : économies d'énergie", "Le processeur est bridé en permanence. Le mode équilibré lui rend sa puissance quand il faut, et économise le reste du temps.").value(name.clone()).fix(Fix { id: "power".into(), label: "Équilibré".into(), confirm: None })
        } else {
            Finding::new("win:power", State::Ok, "Mode d'alimentation adapté", "Le processeur peut utiliser toute sa puissance quand c'est utile. « Performances élevées » n'apporte presque rien de plus sur un PC récent.").value(name.clone())
        });
    }
    // Absent : Windows active le mode Jeu de lui-même.
    out.push(if s.game_mode == Some(0) {
        Finding::new("win:game", State::Advice, "Mode Jeu désactivé", "Pendant une partie, Windows donne la priorité au jeu et retient les mises à jour.").fix(Fix { id: "game-mode".into(), label: "Activer".into(), confirm: None })
    } else {
        Finding::new("win:game", State::Ok, "Mode Jeu activé", "Pendant une partie, Windows donne la priorité au jeu.")
    });
    out.push(if s.recording == Some(1) {
        Finding::new("win:record", State::Advice, "Vos parties sont filmées en continu", "Windows enregistre en permanence pour pouvoir garder « ce qui vient de se passer ». Cela occupe la carte graphique et le disque.").fix(Fix { id: "recording".into(), label: "Arrêter".into(), confirm: None })
    } else {
        Finding::new("win:record", State::Ok, "Pas d'enregistrement en arrière-plan", "Windows ne filme pas vos parties à votre insu.")
    });
    let days = s.uptime / 86_400;
    if days >= 7 {
        out.push(Finding::new("win:uptime", State::Advice, "Pas de vrai redémarrage depuis longtemps", "Choisissez « Redémarrer » dans le menu Démarrer : « Arrêter » ne remet pas tout à zéro. Cela règle beaucoup de lenteurs et termine les mises à jour.").value(format!("{days} jours")));
    }
    out
}

// ---------------- Accès à Windows, ou réponses vides ailleurs ----------------

#[cfg(windows)]
mod os {
    use super::*;
    pub use win::{bin_size, empty_bin, flush_dns, link, set_dns, set_power, set_startup, startup};
    pub fn parts() -> Value {
        win::read(parts::SCRIPT)
    }
    pub fn settings() -> Settings {
        Settings { power: win::power(), game_mode: win::dword(GAME_BAR, "AutoGameModeEnabled"), recording: win::dword(GAME_DVR, "HistoricalCaptureEnabled"), uptime: sysinfo::System::uptime() }
    }
    pub fn set(key: &str, name: &str, v: Option<u32>) -> AppResult<()> {
        win::set_dword(key, name, v)
    }
}

#[cfg(not(windows))]
mod os {
    use super::*;
    fn no<T>() -> AppResult<T> {
        Err(AppError::msg("Disponible uniquement sous Windows."))
    }
    pub fn bin_size() -> Option<(u64, u64)> {
        None
    }
    pub fn empty_bin() -> AppResult<()> {
        no()
    }
    pub fn flush_dns() -> AppResult<()> {
        no()
    }
    pub fn link() -> Option<network::Link> {
        None
    }
    pub fn set_dns(_: u32, _: &[String]) -> AppResult<()> {
        no()
    }
    pub fn set_power(_: &str) -> AppResult<()> {
        no()
    }
    pub fn set_startup(_: &str, _: bool) -> AppResult<()> {
        no()
    }
    pub fn startup() -> Vec<Startup> {
        vec![]
    }
    pub fn parts() -> Value {
        Value::Null
    }
    pub fn settings() -> Settings {
        Settings { power: None, game_mode: None, recording: None, uptime: sysinfo::System::uptime() }
    }
    pub fn set(_: &str, _: &str, _: Option<u32>) -> AppResult<()> {
        no()
    }
}

async fn away<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> AppResult<T> {
    tauri::async_runtime::spawn_blocking(f).await.map_err(|e| AppError::msg(e.to_string()))
}

// ---------------- Retour en arrière ----------------

fn undo_list(db: &Db) -> Map<String, Value> {
    settings::get_raw(db, UNDO).ok().flatten().and_then(|v| v.as_object().cloned()).unwrap_or_default()
}

/// Garde l'état d'origine ; un second changement ne l'écrase pas.
fn remember(db: &Db, id: &str, before: Value) -> AppResult<()> {
    let mut u = undo_list(db);
    u.entry(id.to_string()).or_insert(before);
    settings::set_raw(db, UNDO, &Value::Object(u))
}

/// Réglages modifiés par Pulse, pour le bouton « Remettre comme avant ».
fn undo_label(id: &str) -> Option<&'static str> {
    Some(match id {
        "power" => "Mode d'alimentation",
        "game-mode" => "Mode Jeu",
        "recording" => "Enregistrement en arrière-plan",
        "dns" => "Serveur DNS",
        _ => return None,
    })
}

// ---------------- Commandes ----------------

fn running(apps: &[&str]) -> bool {
    use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System};
    let mut s = System::new();
    s.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing());
    s.processes().values().any(|p| apps.iter().any(|a| p.name().eq_ignore_ascii_case(a)))
}

fn spots(app: &AppHandle) -> AppResult<Vec<storage::Spot>> {
    let dir = |r: tauri::Result<std::path::PathBuf>| r.map_err(|e| AppError::msg(e.to_string()));
    Ok(storage::spots(&dir(app.path().local_data_dir())?, &dir(app.path().data_dir())?))
}

#[tauri::command]
pub async fn optimize_storage(app: AppHandle) -> AppResult<Value> {
    away(move || {
        let mut items = vec![];
        for s in spots(&app)? {
            let size = storage::size(&s);
            // Sous 1 Mo, cela ne vaut pas un clic.
            if size.bytes >= 1 << 20 {
                let busy = running(s.apps).then(|| s.label.trim_start_matches("Cache de ").trim_start_matches("Cache d'").to_string());
                items.push(storage::Item { id: s.id.into(), label: s.label.into(), detail: s.detail.into(), bytes: size.bytes, files: size.files, selected: s.selected && busy.is_none(), busy });
            }
        }
        if let Some((bytes, files)) = os::bin_size().filter(|b| b.1 > 0) {
            items.push(storage::Item { id: "bin".into(), label: "Corbeille".into(), detail: "Suppression définitive : vérifiez que vous n'avez plus besoin de son contenu.".into(), bytes, files, selected: false, busy: None });
        }
        let p = app.path();
        let folders: Vec<_> = [p.download_dir(), p.desktop_dir(), p.document_dir(), p.video_dir(), p.audio_dir(), p.picture_dir()].into_iter().flatten().collect();
        let big = storage::biggest(&folders);
        *app.state::<OptimizeState>().big.lock() = big.clone();
        let disks: Vec<Value> = system::latest(&app).map(|s| s.disks.iter().filter(|d| !d.removable).map(|d| json!({ "mount": d.mount, "total": d.total, "available": d.available })).collect()).unwrap_or_default();
        Ok(json!({ "items": items, "big": big, "disks": disks }))
    })
    .await?
}

#[tauri::command]
pub async fn optimize_clean(app: AppHandle, ids: Vec<String>) -> AppResult<Value> {
    away(move || {
        let (mut freed, mut kept, mut skipped) = (0, 0, vec![]);
        for s in spots(&app)?.iter().filter(|s| ids.iter().any(|i| i == s.id)) {
            // Rouvert depuis l'analyse : on n'y touche pas.
            if running(s.apps) {
                skipped.push(s.label);
                continue;
            }
            let (f, k) = storage::clean(s);
            freed += f;
            kept += k;
        }
        if ids.iter().any(|i| i == "bin") {
            let size = os::bin_size().map(|b| b.0).unwrap_or(0);
            os::empty_bin()?;
            freed += size;
        }
        Ok(json!({ "freed": freed, "kept": kept, "skipped": skipped }))
    })
    .await?
}

#[tauri::command]
pub fn optimize_reveal(app: AppHandle, path: String) -> AppResult<()> {
    use tauri_plugin_opener::OpenerExt;
    if !app.state::<OptimizeState>().big.lock().iter().any(|b| b.path == path) {
        return Err(AppError::msg("Fichier inconnu : relancez l'analyse."));
    }
    app.opener().reveal_item_in_dir(&path).map_err(|e| AppError::msg(e.to_string()))
}

/// Réglages de Windows et pages officielles que l'interface peut ouvrir.
const PAGES: &[&str] = &[
    "ms-settings:storagesense",
    "ms-settings:startupapps",
    "ms-settings:network-status",
    "ms-settings:display-advanced",
    "ms-settings:disksandvolumes",
    parts::NVIDIA,
    parts::AMD,
    parts::INTEL,
];

#[tauri::command]
pub fn optimize_open(app: AppHandle, url: String) -> AppResult<()> {
    use tauri_plugin_opener::OpenerExt;
    if !PAGES.contains(&url.as_str()) {
        return Err(AppError::msg("Page inconnue"));
    }
    if url.starts_with("https://") {
        return crate::launcher::browse(&app, &url).map(|_| ());
    }
    app.opener().open_url(url, None::<&str>).map_err(|e| AppError::msg(e.to_string()))
}

#[tauri::command]
pub async fn optimize_windows(app: AppHandle) -> AppResult<Value> {
    let (findings, startup) = away(|| (windows_findings(&os::settings()), os::startup())).await?;
    let undo: Vec<Value> = undo_list(&app.state::<Db>()).keys().filter_map(|k| Some(json!({ "id": k, "label": undo_label(k)? }))).collect();
    Ok(json!({ "findings": findings, "startup": startup, "undo": undo }))
}

#[tauri::command]
pub async fn optimize_network() -> AppResult<Vec<Finding>> {
    let link = away(os::link).await?;
    Ok(network::findings(&network::measure(link).await))
}

#[tauri::command]
pub async fn optimize_parts() -> AppResult<Vec<Finding>> {
    away(|| parts::findings(&os::parts(), &parts::screens(), chrono::Local::now().date_naive())).await
}

#[tauri::command]
pub async fn optimize_startup(id: String, on: bool) -> AppResult<()> {
    away(move || os::set_startup(&id, on)).await?
}

#[tauri::command]
pub async fn optimize_fix(app: AppHandle, id: String) -> AppResult<String> {
    away(move || {
        let db: Managed<'_, Db> = app.state();
        let s = os::settings();
        let done = match id.as_str() {
            "power" => {
                let before = s.power.map(|p| p.0).ok_or_else(|| AppError::msg("Mode d'alimentation illisible"))?;
                os::set_power(BALANCED)?;
                remember(&db, "power", json!(before))?;
                "Mode équilibré activé."
            }
            "game-mode" => {
                os::set(GAME_BAR, "AutoGameModeEnabled", Some(1))?;
                remember(&db, "game-mode", json!(s.game_mode))?;
                "Mode Jeu activé."
            }
            "recording" => {
                os::set(GAME_DVR, "HistoricalCaptureEnabled", Some(0))?;
                remember(&db, "recording", json!(s.recording))?;
                "Enregistrement en arrière-plan arrêté."
            }
            "dns-cache" => {
                os::flush_dns()?;
                "Mémoire des adresses vidée."
            }
            _ => {
                let d = id.strip_prefix("dns:").and_then(|k| network::DNS.iter().find(|d| d.id == k)).ok_or_else(|| AppError::msg("Réglage inconnu"))?;
                let link = os::link().ok_or_else(|| AppError::msg("Connexion introuvable"))?;
                os::set_dns(link.index, &d.servers.map(String::from))?;
                remember(&db, "dns", json!({ "index": link.index, "fixed": link.fixed }))?;
                "Serveur DNS changé."
            }
        };
        Ok(done.to_string())
    })
    .await?
}

/// Remet le réglage tel qu'il était avant Pulse.
#[tauri::command]
pub async fn optimize_undo(app: AppHandle, id: String) -> AppResult<()> {
    away(move || {
        let db: Managed<'_, Db> = app.state();
        let mut list = undo_list(&db);
        let before = list.get(&id).cloned().ok_or_else(|| AppError::msg("Rien à remettre en place."))?;
        let number = before.as_u64().map(|v| v as u32);
        match id.as_str() {
            "power" => os::set_power(before.as_str().unwrap_or(BALANCED))?,
            "game-mode" => os::set(GAME_BAR, "AutoGameModeEnabled", number)?,
            "recording" => os::set(GAME_DVR, "HistoricalCaptureEnabled", number)?,
            "dns" => {
                let fixed: Vec<String> = serde_json::from_value(before["fixed"].clone()).unwrap_or_default();
                os::set_dns(before["index"].as_u64().unwrap_or(0) as u32, &fixed)?
            }
            _ => return Err(AppError::msg("Réglage inconnu")),
        }
        list.remove(&id);
        settings::set_raw(&db, UNDO, &Value::Object(list))
    })
    .await?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reviews_windows_settings() {
        let s = Settings { power: Some((SAVER.into(), "Économies d'énergie".into())), game_mode: Some(0), recording: Some(1), uptime: 9 * 86_400 };
        let f = windows_findings(&s);
        assert_eq!(f.iter().filter(|f| f.state == State::Advice).count(), 4);
        assert_eq!(f.iter().filter_map(|f| f.fix.as_ref()).map(|f| f.id.as_str()).collect::<Vec<_>>(), ["power", "game-mode", "recording"]);
        // Réglages d'origine : rien à redire.
        let f = windows_findings(&Settings { power: Some((BALANCED.into(), "Équilibré".into())), game_mode: None, recording: None, uptime: 3600 });
        assert!(f.iter().all(|f| f.state == State::Ok && f.fix.is_none()));
        // Tous les boutons proposés mènent à une page autorisée.
        let v = json!({ "disks": [{"name": "a", "health": 2}], "gpus": [{"name": "NVIDIA", "date": "2020-01-01"}, {"name": "AMD", "date": "2020-01-01"}, {"name": "Intel", "date": "2020-01-01"}] });
        let mut all = parts::findings(&v, &[parts::Screen { name: "a".into(), hz: 60, max: 144 }], chrono::NaiveDate::from_ymd_opt(2026, 12, 22).unwrap());
        all.extend(network::findings(&network::Measures { link: None, gateway: None, internet: None, dns: None, others: vec![] }));
        let urls: Vec<_> = all.iter().filter_map(|f| f.link.as_ref()).map(|l| l.1.as_str()).collect();
        assert_eq!(urls.len(), 6);
        assert!(urls.iter().all(|u| PAGES.contains(u)));
    }

    #[test]
    fn remembers_the_first_state() {
        let dir = std::env::temp_dir().join(format!("pulse-opti-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let db = Db::open(&dir.join("t.db")).unwrap();
        remember(&db, "power", json!(SAVER)).unwrap();
        remember(&db, "power", json!(BALANCED)).unwrap();
        assert_eq!(undo_list(&db)["power"], SAVER);
        drop(db);
        let _ = std::fs::remove_dir_all(dir);
    }
}
