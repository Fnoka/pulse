//! Lecture des capteurs exposés par LibreHardwareMonitor (espace WMI root\LibreHardwareMonitor).
//! LibreHardwareMonitor doit être lancé (idéalement en administrateur, avec le pilote PawnIO)
//! pour fournir les températures CPU, carte mère et disques.
use super::PhysicalDiskTemp;
use serde::Deserialize;
use std::collections::HashMap;
use std::time::{Duration, Instant};
use wmi::{COMLibrary, WMIConnection};

#[derive(Deserialize, Debug)]
#[serde(rename = "Sensor")]
#[serde(rename_all = "PascalCase")]
struct Sensor {
    name: String,
    value: f32,
    parent: String,
}

#[derive(Deserialize, Debug)]
#[serde(rename = "Hardware")]
#[serde(rename_all = "PascalCase")]
struct Hardware {
    name: String,
    identifier: String,
}

#[derive(Clone, Default)]
pub struct LhmData {
    pub cpu_temp: Option<f32>,
    pub gpu_temps: Vec<(String, f32)>,
    pub disk_temps: Vec<PhysicalDiskTemp>,
}

impl LhmData {
    pub fn gpu_temp_for(&self, adapter_name: &str) -> Option<f32> {
        let a = adapter_name.to_lowercase();
        self.gpu_temps
            .iter()
            .find(|(n, _)| {
                let n = n.to_lowercase();
                a.contains(&n) || n.contains(&a) || n.split_whitespace().filter(|w| w.len() > 2 && a.contains(*w)).count() >= 2
            })
            .map(|(_, t)| *t)
    }
}

pub struct Reader {
    com: Option<COMLibrary>,
    conn: Option<WMIConnection>,
    next_retry: Instant,
    pub last: Option<LhmData>,
    pub status: String,
}

const NOT_FOUND: &str = "LibreHardwareMonitor n'est pas lancé : températures CPU et disques indisponibles. Lancez-le (en administrateur, avec le pilote PawnIO) pour les afficher.";

impl Reader {
    pub fn new() -> Self {
        Reader {
            com: COMLibrary::new().ok(),
            conn: None,
            next_retry: Instant::now(),
            last: None,
            status: NOT_FOUND.into(),
        }
    }

    pub fn refresh(&mut self) {
        if self.conn.is_none() {
            if Instant::now() < self.next_retry {
                return;
            }
            let Some(com) = self.com else {
                self.status = "Initialisation COM impossible.".into();
                return;
            };
            match WMIConnection::with_namespace_path("root\\LibreHardwareMonitor", com) {
                Ok(c) => self.conn = Some(c),
                Err(_) => {
                    self.last = None;
                    self.status = NOT_FOUND.into();
                    self.next_retry = Instant::now() + Duration::from_secs(10);
                    return;
                }
            }
        }
        let conn = self.conn.as_ref().unwrap();
        let sensors: Result<Vec<Sensor>, _> =
            conn.raw_query("SELECT Name, Value, Parent FROM Sensor WHERE SensorType = 'Temperature'");
        let hardware: Result<Vec<Hardware>, _> = conn.raw_query("SELECT Name, Identifier FROM Hardware");
        match (sensors, hardware) {
            (Ok(sensors), Ok(hardware)) => {
                let hw: HashMap<String, String> =
                    hardware.into_iter().map(|h| (h.identifier, h.name)).collect();
                self.last = Some(parse(sensors, &hw));
            }
            _ => {
                // LHM a été fermé : on retentera plus tard.
                self.conn = None;
                self.last = None;
                self.status = NOT_FOUND.into();
                self.next_retry = Instant::now() + Duration::from_secs(10);
            }
        }
    }
}

fn parse(sensors: Vec<Sensor>, hw: &HashMap<String, String>) -> LhmData {
    let mut data = LhmData::default();
    let valid = |v: f32| v > 1.0 && v < 150.0;

    // CPU : capteur « package » prioritaire, sinon le plus chaud.
    let cpu: Vec<&Sensor> = sensors.iter().filter(|s| s.parent.contains("cpu") && valid(s.value)).collect();
    let preferred = ["CPU Package", "Core (Tctl/Tdie)", "CPU (Tctl/Tdie)", "Core Average", "Package"];
    data.cpu_temp = preferred
        .iter()
        .find_map(|p| cpu.iter().find(|s| s.name.eq_ignore_ascii_case(p)).map(|s| s.value))
        .or_else(|| cpu.iter().map(|s| s.value).fold(None, |a: Option<f32>, v| Some(a.map_or(v, |a| a.max(v)))));

    // GPU : « GPU Core » par carte.
    let mut gpu: HashMap<String, f32> = HashMap::new();
    for s in sensors.iter().filter(|s| s.parent.contains("gpu") && valid(s.value)) {
        let name = hw.get(&s.parent).cloned().unwrap_or_else(|| s.parent.clone());
        let e = gpu.entry(name).or_insert(s.value);
        if s.name.eq_ignore_ascii_case("GPU Core") {
            *e = s.value;
        }
    }
    data.gpu_temps = gpu.into_iter().collect();

    // Disques physiques (HDD / SSD / NVMe).
    let mut disks: HashMap<String, f32> = HashMap::new();
    for s in sensors
        .iter()
        .filter(|s| (s.parent.contains("/hdd") || s.parent.contains("/nvme") || s.parent.contains("/ssd") || s.parent.contains("/ata")) && valid(s.value))
    {
        let name = hw.get(&s.parent).cloned().unwrap_or_else(|| s.parent.clone());
        let e = disks.entry(name).or_insert(s.value);
        if s.value > *e && s.name.to_lowercase().contains("composite") {
            *e = s.value;
        }
    }
    let mut d: Vec<PhysicalDiskTemp> = disks
        .into_iter()
        .map(|(name, temperature_c)| PhysicalDiskTemp { name, temperature_c })
        .collect();
    d.sort_by(|a, b| a.name.cmp(&b.name));
    data.disk_temps = d;
    data
}
