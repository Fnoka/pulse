//! Surveillance matérielle en temps réel.
//! - Multiplateforme (sysinfo) : CPU, RAM, disques, réseau, uptime.
//! - Windows (module `win`) : GPU (PDH + DXGI + D3DKMT), fréquence CPU réelle.
//! - Températures CPU/disques : LibreHardwareMonitor via WMI (module `lhm`).
//! Une valeur absente est envoyée comme `null` — jamais estimée.

#[cfg(windows)]
mod lhm;
mod sensors;
#[cfg(windows)]
mod win;

use crate::{db::Db, settings};
use parking_lot::Mutex;
use serde::Serialize;
use std::collections::HashMap;
use std::sync::{
    atomic::{AtomicBool, AtomicU64, Ordering},
    Arc,
};
use std::time::{Duration, Instant};
use sysinfo::{CpuRefreshKind, Disks, MemoryRefreshKind, Networks, RefreshKind, System};
use tauri::{AppHandle, Emitter, Manager, State};

#[derive(Serialize, Clone, Default)]
#[serde(rename_all = "camelCase")]
pub struct CpuInfo {
    pub name: String,
    pub usage: f32,
    pub per_core: Vec<f32>,
    pub frequency_mhz: Option<u64>,
    pub base_mhz: Option<u64>,
    pub temperature_c: Option<f32>,
    pub physical_cores: Option<usize>,
    pub logical_cores: usize,
}

#[derive(Serialize, Clone, Default)]
#[serde(rename_all = "camelCase")]
pub struct MemoryInfo {
    pub total: u64,
    pub used: u64,
    pub available: u64,
    pub usage: f32,
}

#[derive(Serialize, Clone, Default)]
#[serde(rename_all = "camelCase")]
pub struct GpuInfo {
    pub name: String,
    pub usage: Option<f32>,
    pub temperature_c: Option<f32>,
    pub vram_used: Option<u64>,
    pub vram_total: Option<u64>,
    pub core_mhz: Option<u64>,
    pub memory_mhz: Option<u64>,
}

#[derive(Serialize, Clone, Default)]
#[serde(rename_all = "camelCase")]
pub struct DiskInfo {
    pub name: String,
    pub mount: String,
    pub kind: String,
    pub file_system: String,
    pub total: u64,
    pub available: u64,
    pub used: u64,
    pub removable: bool,
}

#[derive(Serialize, Clone, Default)]
#[serde(rename_all = "camelCase")]
pub struct PhysicalDiskTemp {
    pub name: String,
    pub temperature_c: f32,
}

#[derive(Serialize, Clone, Default)]
#[serde(rename_all = "camelCase")]
pub struct NetworkInfo {
    pub rx_per_sec: u64,
    pub tx_per_sec: u64,
    pub total_rx: u64,
    pub total_tx: u64,
}

#[derive(Serialize, Clone, Default)]
#[serde(rename_all = "camelCase")]
pub struct SensorStatus {
    /// "librehardwaremonitor" | "none" | "unsupported"
    pub source: String,
    pub message: String,
}

#[derive(Serialize, Clone, Default)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub ts: i64,
    pub hostname: String,
    pub os: String,
    pub cpu: CpuInfo,
    pub memory: MemoryInfo,
    pub gpus: Vec<GpuInfo>,
    pub disks: Vec<DiskInfo>,
    pub disk_temps: Vec<PhysicalDiskTemp>,
    pub network: NetworkInfo,
    pub uptime_secs: u64,
    pub sensors: SensorStatus,
}

/// Identité matérielle d'une carte graphique : (fabricant, modèle, sous-système, révision).
#[cfg(any(windows, test))]
type HardwareId = (u32, u32, u32, u32);

/// Écarte les doublons de cartes graphiques et renvoie les indices à garder.
///
/// Les pilotes d'écran virtuel (bureau à distance, casque VR, écran sans fil…) font apparaître
/// plusieurs fois la même carte dans DXGI, avec un identifiant de session différent. Windows ne
/// publie des compteurs que pour la vraie : parmi des cartes au matériel identique, on garde donc
/// celles qui sont mesurées. Deux vraies cartes du même modèle restent ainsi toutes les deux
/// visibles. Si aucune n'est mesurée (compteurs indisponibles), on garde la première.
#[cfg(any(windows, test))]
fn physical_adapters(candidates: &[(HardwareId, bool)]) -> Vec<usize> {
    (0..candidates.len())
        .filter(|&i| {
            let (hardware, measured) = candidates[i];
            let twin_measured = candidates.iter().any(|(h, m)| *h == hardware && *m);
            let first = !candidates[..i].iter().any(|(h, _)| *h == hardware);
            measured || (!twin_measured && first)
        })
        .collect()
}

pub struct SystemState {
    latest: Mutex<Option<Snapshot>>,
    interval_ms: AtomicU64,
    window_visible: AtomicBool,
    /// Garder un rythme soutenu même fenêtre cachée (mode jeu).
    fast: AtomicBool,
    /// Usage de la carte graphique par processus (0 à 100).
    gpu_by_pid: Mutex<HashMap<u32, f32>>,
    wake: Arc<(std::sync::Mutex<bool>, std::sync::Condvar)>,
}

impl SystemState {
    pub fn new() -> Self {
        SystemState {
            latest: Mutex::new(None),
            interval_ms: AtomicU64::new(1000),
            window_visible: AtomicBool::new(true),
            fast: AtomicBool::new(false),
            gpu_by_pid: Mutex::new(HashMap::new()),
            wake: Arc::new((std::sync::Mutex::new(false), std::sync::Condvar::new())),
        }
    }
    fn notify(&self) {
        let (m, c) = &*self.wake;
        *m.lock().unwrap() = true;
        c.notify_all();
    }
}

pub fn set_window_visible(app: &AppHandle, visible: bool) {
    let st = app.state::<SystemState>();
    st.window_visible.store(visible, Ordering::Relaxed);
    if visible {
        st.notify();
    }
}

pub fn is_window_visible(app: &AppHandle) -> bool {
    app.state::<SystemState>().window_visible.load(Ordering::Relaxed)
}

pub fn set_fast(app: &AppHandle, fast: bool) {
    let st = app.state::<SystemState>();
    if st.fast.swap(fast, Ordering::Relaxed) != fast && fast {
        st.notify();
    }
}

pub fn latest(app: &AppHandle) -> Option<Snapshot> {
    app.state::<SystemState>().latest.lock().clone()
}

pub fn gpu_by_pid(app: &AppHandle) -> HashMap<u32, f32> {
    app.state::<SystemState>().gpu_by_pid.lock().clone()
}

pub fn on_settings_changed(app: &AppHandle) {
    let db = app.state::<Db>();
    let ms = settings::ui_u64(&db, "refreshMs", 1000).clamp(500, 10_000);
    let st = app.state::<SystemState>();
    st.interval_ms.store(ms, Ordering::Relaxed);
    st.notify();
}

#[tauri::command]
pub fn system_snapshot(state: State<'_, SystemState>) -> Option<Snapshot> {
    state.latest.lock().clone()
}

pub fn start(app: AppHandle) {
    on_settings_changed(&app);
    std::thread::Builder::new()
        .name("pulse-system".into())
        .spawn(move || run(app))
        .ok();
}

fn run(app: AppHandle) {
    let mut sys = System::new_with_specifics(
        RefreshKind::nothing()
            .with_cpu(CpuRefreshKind::everything())
            .with_memory(MemoryRefreshKind::everything()),
    );
    let mut disks = Disks::new_with_refreshed_list();
    let mut networks = Networks::new_with_refreshed_list();
    let cpu_name = sys
        .cpus()
        .first()
        .map(|c| c.brand().trim().to_string())
        .unwrap_or_else(|| "Processeur".into());
    let base_mhz = sys.cpus().first().map(|c| c.frequency()).filter(|f| *f > 0);
    let physical = sys.physical_core_count();
    let hostname = System::host_name().unwrap_or_default();
    let os = System::long_os_version().unwrap_or_default();

    #[cfg(windows)]
    let mut platform = win::Collector::new();
    #[cfg(windows)]
    let mut lhm_reader = lhm::Reader::new();

    let mut last = Instant::now();
    let mut tick: u64 = 0;
    std::thread::sleep(Duration::from_millis(250));

    loop {
        let st = app.state::<SystemState>();
        let started = Instant::now();
        sys.refresh_cpu_usage();
        sys.refresh_memory();
        let elapsed = last.elapsed().as_secs_f64().max(0.001);
        last = Instant::now();
        networks.refresh(true);
        if tick % 10 == 0 {
            disks.refresh(true);
        }

        let mut cpu = CpuInfo {
            name: cpu_name.clone(),
            usage: sys.global_cpu_usage(),
            per_core: sys.cpus().iter().map(|c| c.cpu_usage()).collect(),
            frequency_mhz: None,
            base_mhz,
            temperature_c: None,
            physical_cores: physical,
            logical_cores: sys.cpus().len(),
        };

        let total = sys.total_memory();
        let available = sys.available_memory();
        let used = total.saturating_sub(available);
        let memory = MemoryInfo {
            total,
            used,
            available,
            usage: if total > 0 { used as f32 / total as f32 * 100.0 } else { 0.0 },
        };

        let mut rx = 0u64;
        let mut tx = 0u64;
        let mut trx = 0u64;
        let mut ttx = 0u64;
        for (name, data) in networks.iter() {
            let lname = name.to_lowercase();
            if lname.contains("loopback") || lname.starts_with("lo") && lname.len() <= 3 {
                continue;
            }
            rx += data.received();
            tx += data.transmitted();
            trx += data.total_received();
            ttx += data.total_transmitted();
        }
        let network = NetworkInfo {
            rx_per_sec: (rx as f64 / elapsed) as u64,
            tx_per_sec: (tx as f64 / elapsed) as u64,
            total_rx: trx,
            total_tx: ttx,
        };

        let disk_list = disks
            .iter()
            .filter(|d| d.total_space() > 0)
            .map(|d| DiskInfo {
                name: d.name().to_string_lossy().to_string(),
                mount: d.mount_point().to_string_lossy().to_string(),
                kind: format!("{:?}", d.kind()),
                file_system: d.file_system().to_string_lossy().to_string(),
                total: d.total_space(),
                available: d.available_space(),
                used: d.total_space().saturating_sub(d.available_space()),
                removable: d.is_removable(),
            })
            .collect::<Vec<_>>();

        #[allow(unused_mut)]
        let mut gpus: Vec<GpuInfo> = vec![];
        #[allow(unused_mut)]
        let mut disk_temps: Vec<PhysicalDiskTemp> = vec![];
        #[allow(unused_mut, unused_assignments)]
        let mut sensors = SensorStatus {
            source: "unsupported".into(),
            message: "Capteurs de température disponibles uniquement sous Windows.".into(),
        };

        #[cfg(windows)]
        {
            let sample = platform.sample();
            if let (Some(base), Some(perf)) = (base_mhz, sample.cpu_performance_pct) {
                cpu.frequency_mhz = Some((base as f64 * perf / 100.0).round() as u64);
            }
            gpus = sample.gpus;
            *st.gpu_by_pid.lock() = sample.gpu_by_pid;
            // WMI est plus lent : lecture une fois sur deux.
            if tick % 2 == 0 || lhm_reader.last.is_none() {
                lhm_reader.refresh();
            }
            match &lhm_reader.last {
                Some(data) => {
                    cpu.temperature_c = data.cpu_temp;
                    for g in gpus.iter_mut() {
                        if g.temperature_c.is_none() {
                            g.temperature_c = data.gpu_temp_for(&g.name);
                        }
                    }
                    disk_temps = data.disk_temps.clone();
                    sensors = SensorStatus {
                        source: "librehardwaremonitor".into(),
                        message: if data.cpu_temp.is_some() {
                            "Températures fournies par LibreHardwareMonitor.".into()
                        } else {
                            "LibreHardwareMonitor détecté, mais aucune température CPU (pilote PawnIO absent ou droits administrateur manquants).".into()
                        },
                    };
                }
                None => {
                    sensors = SensorStatus {
                        source: "none".into(),
                        message: lhm_reader.status.clone(),
                    };
                }
            }
        }
        #[cfg(not(windows))]
        let _ = &mut cpu;

        let snap = Snapshot {
            ts: chrono::Utc::now().timestamp_millis(),
            hostname: hostname.clone(),
            os: os.clone(),
            cpu,
            memory,
            gpus,
            disks: disk_list,
            disk_temps,
            network,
            uptime_secs: System::uptime(),
            sensors,
        };
        *st.latest.lock() = Some(snap.clone());
        if st.window_visible.load(Ordering::Relaxed) {
            let _ = app.emit("system://snapshot", &snap);
        }
        tick = tick.wrapping_add(1);

        // Fenêtre cachée (zone de notification) : on ralentit fortement.
        let interval = if st.window_visible.load(Ordering::Relaxed) {
            st.interval_ms.load(Ordering::Relaxed)
        } else if st.fast.load(Ordering::Relaxed) {
            3_000
        } else {
            15_000
        };
        let wait = Duration::from_millis(interval).saturating_sub(started.elapsed());
        let (m, c) = &*st.wake;
        let guard = m.lock().unwrap();
        let (mut g, _) = c.wait_timeout_while(guard, wait, |woken| !*woken).unwrap();
        *g = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RTX: HardwareId = (0x10de, 0x2803, 0x1, 0xa1);
    const IGPU: HardwareId = (0x1002, 0x164e, 0x2, 0xc1);

    #[test]
    fn drops_virtual_display_duplicates() {
        // Une vraie carte et deux doublons sans compteurs.
        assert_eq!(physical_adapters(&[(RTX, true), (RTX, false), (RTX, false)]), [0]);
        // Le doublon peut être listé avant la vraie carte.
        assert_eq!(physical_adapters(&[(RTX, false), (RTX, true)]), [1]);
        // La puce graphique du processeur reste affichée, mesurée ou non.
        assert_eq!(physical_adapters(&[(RTX, true), (IGPU, true), (RTX, false)]), [0, 1]);
        assert_eq!(physical_adapters(&[(RTX, true), (IGPU, false)]), [0, 1]);
        // Deux vraies cartes identiques.
        assert_eq!(physical_adapters(&[(RTX, true), (RTX, true)]), [0, 1]);
        // Compteurs indisponibles.
        assert_eq!(physical_adapters(&[(RTX, false), (RTX, false)]), [0]);
        assert!(physical_adapters(&[]).is_empty());
    }
}
