//! Applications les plus gourmandes (processeur, mémoire, carte graphique) et leur fermeture.
//! Les mesures ne sont faites qu'à la demande de l'interface, jamais en arrière-plan.
use crate::{
    desktop,
    error::{AppError, AppResult},
    system,
};
use parking_lot::Mutex;
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};
use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
use tauri::{AppHandle, Manager};

const TOP: usize = 5;
/// Moteur web partagé : ses processus appartiennent à l'application qui les a lancés.
const WEBVIEW: &str = "msedgewebview2.exe";

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AppUsage {
    pub id: String,
    pub name: String,
    pub processes: usize,
    pub cpu: f32,
    pub memory: u64,
    pub gpu: Option<f32>,
    /// L'application a une fenêtre et peut être fermée sans risque pour Windows.
    pub closable: bool,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct AppsReport {
    pub cpu: Vec<AppUsage>,
    pub memory: Vec<AppUsage>,
    pub gpu: Vec<AppUsage>,
}

#[derive(Clone, Debug)]
struct Proc {
    pid: u32,
    parent: Option<u32>,
    started: u64,
    name: String,
    path: Option<String>,
    /// Pourcentage du processeur entier (0 à 100).
    cpu: f32,
    memory: u64,
}

#[derive(Clone, Debug)]
struct Group {
    id: String,
    exe: String,
    path: Option<String>,
    pids: HashSet<u32>,
    cpu: f32,
    memory: u64,
}

pub struct AppsState(Mutex<Inner>);

struct Inner {
    sys: System,
    last: Option<Instant>,
    names: HashMap<String, String>,
    /// Applications auxquelles on a déjà demandé de se fermer : condition pour pouvoir forcer.
    asked: HashSet<String>,
}

impl AppsState {
    pub fn new() -> Self {
        AppsState(Mutex::new(Inner { sys: System::new(), last: None, names: HashMap::new(), asked: HashSet::new() }))
    }
}

/// Regroupe les processus par application (un navigateur en a souvent plusieurs dizaines).
fn group(procs: &[Proc]) -> Vec<Group> {
    let by_pid: HashMap<u32, &Proc> = procs.iter().map(|p| (p.pid, p)).collect();
    let mut groups: HashMap<String, Group> = HashMap::new();
    for p in procs {
        let mut owner = p;
        for _ in 0..8 {
            if !owner.name.eq_ignore_ascii_case(WEBVIEW) {
                break;
            }
            // Un numéro de processus peut être réutilisé : un vrai parent a démarré avant son enfant.
            match owner.parent.and_then(|id| by_pid.get(&id)).filter(|q| q.pid != owner.pid && q.started <= owner.started) {
                Some(q) => owner = *q,
                None => break,
            }
        }
        let id = owner.path.as_deref().unwrap_or(&owner.name).to_lowercase();
        let g = groups.entry(id.clone()).or_insert_with(|| Group {
            id,
            exe: owner.name.clone(),
            path: owner.path.clone(),
            pids: HashSet::new(),
            cpu: 0.0,
            memory: 0,
        });
        g.pids.insert(p.pid);
        g.cpu += p.cpu;
        g.memory += p.memory;
    }
    groups.into_values().collect()
}

/// Jamais proposé à la fermeture : Pulse lui-même, Windows et ses composants.
fn is_protected(g: &Group, own_pid: u32) -> bool {
    g.pids.contains(&own_pid)
        || match &g.path {
            // Sans chemin lisible, c'est un processus du système ou d'un autre utilisateur.
            None => true,
            Some(p) => desktop::is_windows_component(p),
        }
}

fn read_processes(inner: &mut Inner) -> Vec<Proc> {
    let kind = ProcessRefreshKind::nothing().with_cpu().with_memory().with_exe(UpdateKind::OnlyIfNotSet);
    // L'usage du processeur se mesure entre deux lectures rapprochées.
    let stale = inner.last.map(|t| t.elapsed() > Duration::from_secs(15)).unwrap_or(true);
    if stale {
        inner.sys.refresh_processes_specifics(ProcessesToUpdate::All, true, kind);
        std::thread::sleep(Duration::from_millis(400));
    }
    inner.sys.refresh_processes_specifics(ProcessesToUpdate::All, true, kind);
    inner.last = Some(Instant::now());
    let cores = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1) as f32;
    inner
        .sys
        .processes()
        .values()
        .filter(|p| p.pid().as_u32() != 0 && p.thread_kind().is_none())
        .map(|p| Proc {
            pid: p.pid().as_u32(),
            parent: p.parent().map(|x| x.as_u32()),
            started: p.start_time(),
            name: p.name().to_string_lossy().to_string(),
            path: p.exe().map(|e| e.to_string_lossy().to_string()).filter(|e| !e.is_empty()),
            cpu: (p.cpu_usage() / cores).clamp(0.0, 100.0),
            memory: p.memory(),
        })
        .collect()
}

fn display_name(names: &mut HashMap<String, String>, g: &Group) -> String {
    match g.exe.to_lowercase().as_str() {
        "svchost.exe" => return "Services Windows".into(),
        "system" => return "Système Windows".into(),
        "memcompression" | "memory compression" => return "Mémoire compressée".into(),
        _ => {}
    }
    names
        .entry(g.id.clone())
        .or_insert_with(|| {
            g.path
                .as_deref()
                .and_then(desktop::file_description)
                .unwrap_or_else(|| desktop::file_stem(&g.exe).to_string())
        })
        .clone()
}

fn top(list: &[AppUsage], value: impl Fn(&AppUsage) -> f64) -> Vec<AppUsage> {
    let mut v: Vec<AppUsage> = list.iter().filter(|a| value(a) > 0.0).cloned().collect();
    v.sort_by(|a, b| value(b).total_cmp(&value(a)).then_with(|| a.name.cmp(&b.name)));
    v.truncate(TOP);
    v
}

pub fn report(app: &AppHandle) -> AppsReport {
    let state = app.state::<AppsState>();
    let gpu = system::gpu_by_pid(app);
    let mut inner = state.0.lock();
    let procs = read_processes(&mut inner);
    let groups = group(&procs);
    let windowed = desktop::windowed_pids();
    let own = std::process::id();
    let apps: Vec<AppUsage> = groups
        .iter()
        .map(|g| {
            let used: Vec<f32> = g.pids.iter().filter_map(|p| gpu.get(p).copied()).collect();
            AppUsage {
                id: g.id.clone(),
                name: display_name(&mut inner.names, g),
                processes: g.pids.len(),
                cpu: g.cpu.min(100.0),
                memory: g.memory,
                gpu: (!used.is_empty()).then(|| used.iter().sum::<f32>().min(100.0)),
                closable: !is_protected(g, own) && !g.pids.is_disjoint(&windowed),
            }
        })
        .collect();
    AppsReport {
        cpu: top(&apps, |a| if a.cpu >= 0.05 { a.cpu as f64 } else { 0.0 }),
        memory: top(&apps, |a| a.memory as f64),
        gpu: top(&apps, |a| a.gpu.filter(|g| *g >= 0.05).unwrap_or(0.0) as f64),
    }
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> AppResult<T> {
    tauri::async_runtime::spawn_blocking(f).await.map_err(|e| AppError::msg(e.to_string()))
}

/// `None` quand la fenêtre est cachée : inutile de mesurer ce que personne ne regarde.
#[tauri::command]
pub async fn apps_top(app: AppHandle) -> AppResult<Option<AppsReport>> {
    if !system::is_window_visible(&app) {
        return Ok(None);
    }
    blocking(move || Some(report(&app))).await
}

/// Ferme une application. `force` : l'arrêter de force, seulement après une demande normale restée sans effet.
/// Renvoie `true` si l'application est encore ouverte quelques secondes plus tard.
#[tauri::command]
pub async fn app_close(app: AppHandle, id: String, force: bool) -> AppResult<bool> {
    blocking(move || {
        let state = app.state::<AppsState>();
        let find = |inner: &mut Inner| group(&read_processes(inner)).into_iter().find(|g| g.id == id);
        {
            let mut inner = state.0.lock();
            let Some(g) = find(&mut inner) else { return Ok(false) };
            if is_protected(&g, std::process::id()) {
                return Err(AppError::msg("Cette application fait partie de Windows ou de Pulse : elle ne peut pas être fermée ici."));
            }
            if force {
                if !inner.asked.remove(&id) {
                    return Err(AppError::msg("Demandez d'abord la fermeture normale de l'application."));
                }
                let killed = g.pids.iter().filter(|p| inner.sys.process(sysinfo::Pid::from_u32(**p)).map(|p| p.kill()).unwrap_or(false)).count();
                if killed == 0 {
                    return Err(AppError::msg("Windows a refusé l'arrêt : l'application tourne sans doute en administrateur."));
                }
            } else {
                if desktop::close_windows(&g.pids) == 0 {
                    return Err(AppError::msg("Aucune fenêtre à fermer, ou l'application tourne en administrateur."));
                }
                inner.asked.insert(id.clone());
            }
        }
        // L'état n'est pas verrouillé pendant l'attente : l'interface continue de se mettre à jour.
        for _ in 0..8 {
            std::thread::sleep(Duration::from_millis(500));
            let mut inner = state.0.lock();
            if find(&mut inner).is_none() {
                inner.asked.remove(&id);
                return Ok(false);
            }
        }
        Ok(true)
    })
    .await?
}

#[cfg(test)]
mod tests {
    use super::*;

    fn proc(pid: u32, parent: Option<u32>, started: u64, path: Option<&str>, name: &str) -> Proc {
        Proc { pid, parent, started, name: name.into(), path: path.map(String::from), cpu: 2.0, memory: 100 }
    }

    #[test]
    fn groups_processes_by_application() {
        let chrome = "C:\\Program Files\\Google\\Chrome\\chrome.exe";
        let wv = "C:\\Program Files (x86)\\Microsoft\\EdgeWebView\\msedgewebview2.exe";
        let procs = [
            proc(10, Some(1), 5, Some(chrome), "chrome.exe"),
            proc(11, Some(10), 6, Some(&chrome.to_uppercase()), "chrome.exe"),
            proc(20, Some(1), 5, Some("C:\\Apps\\Pulse\\pulse.exe"), "pulse.exe"),
            proc(21, Some(20), 6, Some(wv), "msedgewebview2.exe"),
            proc(22, Some(21), 7, Some(wv), "msedgewebview2.exe"),
            // Parent plus récent que l'enfant : numéro de processus réutilisé, on ne remonte pas.
            proc(30, Some(10), 1, Some(wv), "msedgewebview2.exe"),
        ];
        let mut g = group(&procs);
        g.sort_by_key(|g| std::cmp::Reverse(g.pids.len()));
        assert_eq!(g.len(), 3);
        assert_eq!((g[0].exe.as_str(), g[0].pids.len(), g[0].memory), ("pulse.exe", 3, 300));
        assert_eq!((g[1].exe.as_str(), g[1].pids.len(), g[1].cpu), ("chrome.exe", 2, 4.0));
        assert_eq!(g[2].pids, HashSet::from([30]));
    }

    #[test]
    fn protects_windows_and_pulse() {
        let check = |path: Option<&str>| is_protected(&group(&[proc(7, None, 0, path, "x.exe")])[0], 99);
        assert!(check(Some("C:\\Windows\\explorer.exe")));
        assert!(check(Some("c:\\WINDOWS\\System32\\svchost.exe")));
        assert!(check(None));
        assert!(!check(Some("C:\\Program Files\\Google\\Chrome\\chrome.exe")));
        assert!(!check(Some("D:\\Jeux\\Windows\\jeu.exe")));
        assert!(is_protected(&group(&[proc(99, None, 0, Some("C:\\Pulse\\pulse.exe"), "pulse.exe")])[0], 99));
    }
}
