//! Décodage des capteurs LibreHardwareMonitor (WMI ou serveur web data.json).
//! Module indépendant de Windows pour pouvoir être testé partout.
#![cfg_attr(not(windows), allow(dead_code))]
use super::PhysicalDiskTemp;
use serde::Deserialize;
use std::collections::HashMap;
use std::time::Duration;

#[derive(Deserialize, Debug)]
#[serde(rename = "Sensor")]
#[serde(rename_all = "PascalCase")]
pub struct Sensor {
    pub name: String,
    pub value: f32,
    pub parent: String,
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

const HTTP_PORT: u16 = 8085;

/// Lecture via le serveur web local de LibreHardwareMonitor (http://127.0.0.1:8085/data.json).
/// Fonctionne même quand LHM tourne en administrateur et Pulse non (contrairement à WMI).
pub fn read_http() -> Result<LhmData, String> {
    use std::io::{Read, Write};
    use std::net::{SocketAddr, TcpStream};
    let addr: SocketAddr = ([127, 0, 0, 1], HTTP_PORT).into();
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_millis(600)).map_err(|e| e.to_string())?;
    stream.set_read_timeout(Some(Duration::from_secs(3))).ok();
    stream
        .write_all(format!("GET /data.json HTTP/1.0\r\nHost: localhost:{HTTP_PORT}\r\nAccept: application/json\r\n\r\n").as_bytes())
        .map_err(|e| e.to_string())?;
    let mut buf = Vec::with_capacity(256 * 1024);
    stream.read_to_end(&mut buf).map_err(|e| e.to_string())?;
    let split = buf.windows(4).position(|w| w == b"\r\n\r\n").ok_or("réponse HTTP invalide")?;
    let head = String::from_utf8_lossy(&buf[..split]).to_string();
    let status = head.lines().next().unwrap_or("");
    if status.contains(" 401") {
        return Err("Le serveur web de LibreHardwareMonitor demande un mot de passe : désactivez l'authentification (Options → Remote Web Server).".into());
    }
    if !status.contains(" 200") {
        return Err(format!("réponse inattendue : {status}"));
    }
    let body = &buf[split + 4..];
    let json: serde_json::Value = serde_json::from_slice(body).map_err(|e| e.to_string())?;
    Ok(parse_json(&json))
}

fn num(text: &str) -> Option<f32> {
    let t: String = text
        .trim()
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == ',' || *c == '.' || *c == '-')
        .collect();
    t.replace(',', ".").parse().ok()
}

/// Parcourt l'arbre de data.json : Sensor → Ordinateur → Matériel → (Sous-matériel) → Groupe → Capteur.
pub fn parse_json(root: &serde_json::Value) -> LhmData {
    let mut sensors: Vec<Sensor> = vec![];
    let mut hw: HashMap<String, String> = HashMap::new();
    let mut counter = 0usize;

    fn kind_of(node: &serde_json::Value) -> Option<&'static str> {
        let id = node.get("HardwareId").and_then(|v| v.as_str()).unwrap_or("").to_lowercase();
        let img = node.get("ImageURL").and_then(|v| v.as_str()).unwrap_or("").to_lowercase();
        let probe = format!("{id} {img}");
        if probe.contains("cpu") {
            Some("cpu")
        } else if probe.contains("gpu") || probe.contains("nvidia") || probe.contains("ati.png") || probe.contains("radeon") || probe.contains("intel.png") {
            Some("gpu")
        } else if probe.contains("hdd") || probe.contains("nvme") || probe.contains("ssd") || probe.contains("storage") {
            Some("hdd")
        } else if probe.contains("mainboard") || probe.contains("superio") || probe.contains("lpc") {
            Some("mainboard")
        } else {
            None
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn walk(node: &serde_json::Value, depth: usize, parent: &str, in_temps: bool, sensors: &mut Vec<Sensor>, hw: &mut HashMap<String, String>, counter: &mut usize) {
        let text = node.get("Text").and_then(|v| v.as_str()).unwrap_or("");
        let children = node.get("Children").and_then(|v| v.as_array());
        let mut parent = parent.to_string();
        let mut in_temps = in_temps;
        // Nouveau matériel ?
        if depth >= 2 && children.map(|c| !c.is_empty()).unwrap_or(false) {
            if let Some(kind) = kind_of(node) {
                *counter += 1;
                parent = format!("/{kind}/{counter}");
                hw.insert(parent.clone(), text.to_string());
                in_temps = false;
            }
        }
        if text.eq_ignore_ascii_case("Temperatures") || text.eq_ignore_ascii_case("Températures") {
            in_temps = true;
        }
        match children {
            Some(c) if !c.is_empty() => {
                for ch in c {
                    walk(ch, depth + 1, &parent, in_temps, sensors, hw, counter);
                }
            }
            _ => {
                let value = node.get("Value").and_then(|v| v.as_str()).unwrap_or("");
                let ty = node.get("Type").and_then(|v| v.as_str()).unwrap_or("");
                let sid = node.get("SensorId").and_then(|v| v.as_str()).unwrap_or("");
                let is_temp = in_temps || ty.eq_ignore_ascii_case("Temperature") || sid.contains("/temperature/") || value.contains("°C");
                if is_temp && !parent.is_empty() {
                    if let Some(v) = num(value) {
                        sensors.push(Sensor { name: text.to_string(), value: v, parent: parent.clone() });
                    }
                }
            }
        }
    }
    walk(root, 0, "", false, &mut sensors, &mut hw, &mut counter);
    parse(sensors, &hw)
}

pub fn parse(sensors: Vec<Sensor>, hw: &HashMap<String, String>) -> LhmData {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_lhm_data_json() {
        let json: serde_json::Value = serde_json::from_str(r#"
        {"id":0,"Text":"Sensor","Min":"Min","Value":"Value","Max":"Max","ImageURL":"","Children":[
          {"id":1,"Text":"DESKTOP-PC","ImageURL":"images_icon/computer.png","Children":[
            {"id":2,"Text":"ASUS ROG STRIX B550-F","ImageURL":"images_icon/mainboard.png","HardwareId":"/motherboard","Children":[
              {"id":3,"Text":"Nuvoton NCT6798D","ImageURL":"images_icon/chip.png","HardwareId":"/lpc/nct6798d/0","Children":[
                {"id":4,"Text":"Temperatures","ImageURL":"images_icon/temperature.png","Children":[
                  {"id":5,"Text":"CPU","Value":"45,0 °C","Type":"Temperature","SensorId":"/lpc/nct6798d/0/temperature/1","Children":[]}]}]}]},
            {"id":6,"Text":"AMD Ryzen 7 5800X","ImageURL":"images_icon/cpu.png","HardwareId":"/amdcpu/0","Children":[
              {"id":7,"Text":"Temperatures","Children":[
                {"id":8,"Text":"Core (Tctl/Tdie)","Value":"52,4 °C","SensorId":"/amdcpu/0/temperature/2","Type":"Temperature","Children":[]},
                {"id":9,"Text":"CCD1 (Tdie)","Value":"49,9 °C","Children":[]}]},
              {"id":10,"Text":"Load","Children":[{"id":11,"Text":"CPU Total","Value":"12,3 %","Children":[]}]}]},
            {"id":12,"Text":"NVIDIA GeForce RTX 3070","ImageURL":"images_icon/nvidia.png","HardwareId":"/gpu-nvidia/0","Children":[
              {"id":13,"Text":"Temperatures","Children":[
                {"id":14,"Text":"GPU Core","Value":"48.0 °C","Children":[]},
                {"id":15,"Text":"GPU Hot Spot","Value":"58.1 °C","Children":[]}]}]},
            {"id":16,"Text":"Samsung SSD 980 PRO 1TB","ImageURL":"images_icon/hdd.png","HardwareId":"/nvme/0","Children":[
              {"id":17,"Text":"Temperatures","Children":[{"id":18,"Text":"Composite Temperature","Value":"41 °C","Children":[]}]}]}
          ]}]}"#).unwrap();
        let d = parse_json(&json);
        assert_eq!(d.cpu_temp, Some(52.4));
        assert_eq!(d.gpu_temp_for("NVIDIA GeForce RTX 3070"), Some(48.0));
        assert_eq!(d.disk_temps.len(), 1);
        assert_eq!(d.disk_temps[0].name, "Samsung SSD 980 PRO 1TB");
        assert_eq!(d.disk_temps[0].temperature_c, 41.0);
    }

    /// Serveur de test : PULSE_TEST_LHM_HTTP=1 avec un data.json servi sur 127.0.0.1:8085
    #[test]
    fn reads_http_server() {
        if std::env::var("PULSE_TEST_LHM_HTTP").is_err() {
            return;
        }
        let d = read_http().expect("lecture HTTP");
        assert_eq!(d.cpu_temp, Some(52.4));
    }
}
