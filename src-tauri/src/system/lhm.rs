//! Lecture des capteurs exposés par LibreHardwareMonitor (espace WMI root\LibreHardwareMonitor).
//! LibreHardwareMonitor doit être lancé (idéalement en administrateur, avec le pilote PawnIO)
//! pour fournir les températures CPU, carte mère et disques.
use super::sensors::{parse, read_http, LhmData, Sensor};
use serde::Deserialize;
use std::collections::HashMap;
use std::time::{Duration, Instant};
use wmi::{COMLibrary, WMIConnection};

#[derive(Deserialize, Debug)]
#[serde(rename = "Hardware")]
#[serde(rename_all = "PascalCase")]
struct Hardware {
    name: String,
    identifier: String,
}

pub struct Reader {
    com: Option<COMLibrary>,
    conn: Option<WMIConnection>,
    next_retry: Instant,
    pub last: Option<LhmData>,
    pub status: String,
}

const NOT_FOUND: &str = "LibreHardwareMonitor ne répond pas. Dans LibreHardwareMonitor, activez Options → Remote Web Server → Run (port 8085), puis laissez-le ouvert.";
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
        // 1. Serveur web local (recommandé)
        match read_http() {
            Ok(data) => {
                self.last = Some(data);
                return;
            }
            Err(e) if e.contains("mot de passe") => {
                self.last = None;
                self.status = e;
                return;
            }
            Err(_) => {}
        }
        // 2. WMI (anciennes versions de LHM, ou LHM et Pulse lancés avec les mêmes droits)
        if self.conn.is_none() {
            if Instant::now() < self.next_retry {
                self.last = None;
                return;
            }
            let Some(com) = self.com else {
                self.last = None;
                self.status = NOT_FOUND.into();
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
            (Ok(sensors), Ok(hardware)) if !sensors.is_empty() => {
                let hw: HashMap<String, String> = hardware.into_iter().map(|h| (h.identifier, h.name)).collect();
                self.last = Some(parse(sensors, &hw));
            }
            _ => {
                self.conn = None;
                self.last = None;
                self.status = NOT_FOUND.into();
                self.next_retry = Instant::now() + Duration::from_secs(10);
            }
        }
    }
}

