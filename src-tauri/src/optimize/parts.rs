//! Composants : mémoire, disques, carte graphique et écran.
use super::{Finding, State};
use chrono::NaiveDate;
use serde_json::Value;

#[derive(Clone, Debug, PartialEq)]
pub struct Screen {
    pub name: String,
    pub hz: u32,
    /// Fréquence la plus haute à la même définition.
    pub max: u32,
}

pub const NVIDIA: &str = "https://www.nvidia.com/fr-fr/software/nvidia-app/";
pub const AMD: &str = "https://www.amd.com/fr/support/download/drivers.html";
pub const INTEL: &str = "https://www.intel.fr/content/www/fr/fr/support/detect.html";

/// Lu par PowerShell : aucune de ces lectures ne demande de droits administrateur.
#[cfg_attr(not(windows), allow(dead_code))]
pub const SCRIPT: &str = r#"
$raw={param($o,$n) $o.CimInstanceProperties[$n].Value}
$letter=$env:SystemDrive.Substring(0,1)
$sys=Get-Partition -DriveLetter $letter | Get-Disk | Get-PhysicalDisk
@{
 ram=@(Get-CimInstance Win32_PhysicalMemory | Select-Object Capacity,Speed,ConfiguredClockSpeed,PartNumber,FormFactor)
 disks=@(Get-PhysicalDisk | ForEach-Object {@{name=$_.FriendlyName;health=(& $raw $_ 'HealthStatus');media=(& $raw $_ 'MediaType');system=($sys -and $_.UniqueId -eq $sys.UniqueId)}})
 gpus=@(Get-CimInstance Win32_VideoController | Where-Object {$_.PNPDeviceID -like 'PCI\*'} | ForEach-Object {@{name=$_.Name;version=$_.DriverVersion;date=$(if($_.DriverDate){$_.DriverDate.ToString('yyyy-MM-dd')})}})
 trim=(Get-ItemProperty 'HKLM:\SYSTEM\CurrentControlSet\Control\FileSystem').DisableDeleteNotification
} | ConvertTo-Json -Depth 4 -Compress
"#;

/// Version du pilote telle que NVIDIA l'écrit : « 32.0.15.6636 » donne « 566.36 ».
fn nvidia_version(v: &str) -> Option<String> {
    let d: String = v.chars().filter(char::is_ascii_digit).collect();
    let last = d.get(d.len().checked_sub(5)?..)?;
    Some(format!("{}.{}", &last[..3], &last[3..]))
}

fn list(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or(&[])
}

pub fn findings(v: &Value, screens: &[Screen], today: NaiveDate) -> Vec<Finding> {
    let mut out = vec![];
    // --- Écrans
    for (i, s) in screens.iter().enumerate() {
        let id = format!("part:screen{i}");
        let name = if screens.len() > 1 { format!("Écran {}", i + 1) } else { "Écran".to_string() };
        // 59 et 60 Hz sont la même fréquence.
        out.push(if s.max > s.hz + 2 {
            Finding::new(&id, State::Advice, &format!("{name} à {} Hz au lieu de {} Hz", s.hz, s.max), "Votre écran peut afficher plus d'images par seconde : tout paraîtra plus fluide, jeux compris. Choisissez la fréquence la plus haute dans « Affichage avancé ».").value(format!("{} Hz", s.hz)).link("Régler", "ms-settings:display-advanced")
        } else {
            Finding::new(&id, State::Ok, &format!("{name} à sa fréquence maximale"), &s.name).value(format!("{} Hz", s.hz))
        });
    }
    // --- Mémoire
    let ram = list(&v["ram"]);
    let total: u64 = ram.iter().filter_map(|r| r["Capacity"].as_u64()).sum::<u64>() >> 30;
    let speed = |k: &str| ram.iter().filter_map(|r| r[k].as_u64()).filter(|s| *s > 0).min();
    if let Some(now) = speed("ConfiguredClockSpeed") {
        let part = ram.iter().filter_map(|r| r["PartNumber"].as_str()).map(str::trim).find(|p| !p.is_empty() && *p != "Unknown").map(|p| format!(" Référence : {p}.")).unwrap_or_default();
        let shown = format!("{total} Go à {now} MT/s");
        let rated = speed("Speed").unwrap_or(now);
        // FormFactor 8 : barrette de PC fixe ; 12 : de PC portable. Le reste est soudé.
        let sticks = ram.iter().filter(|r| matches!(r["FormFactor"].as_u64(), Some(8 | 12))).count();
        if rated > now + 50 {
            out.push(Finding::new("part:ram", State::Advice, "Mémoire vive bridée", &format!("Elle est prévue pour {rated} MT/s et tourne à {now}. Cela se règle dans le BIOS, option « XMP » ou « EXPO », et peut faire gagner des images par seconde.{part}")).value(shown));
        } else if ram.len() == 1 && sticks == 1 {
            out.push(Finding::new("part:ram", State::Advice, "Une seule barrette de mémoire", &format!("Avec deux barrettes identiques, la mémoire est lue deux fois plus vite. L'effet se voit surtout en jeu.{part}")).value(shown));
        } else {
            out.push(Finding::new("part:ram", State::Info, "Vitesse de la mémoire vive", &format!("Comparez avec la vitesse écrite sur la boîte : si elle est plus haute, activez « XMP » ou « EXPO » dans le BIOS. Windows ne permet pas de le vérifier à coup sûr.{part}")).value(shown));
        }
    }
    // --- Disques
    for (i, d) in list(&v["disks"]).iter().enumerate() {
        let name = d["name"].as_str().unwrap_or("Disque").trim();
        let id = format!("part:disk{i}");
        match d["health"].as_u64() {
            Some(1 | 2) => out.push(Finding::new(&id, State::Alert, &format!("{name} signale un problème"), "Copiez vos fichiers importants ailleurs dès maintenant : ce disque peut tomber en panne.").link("Voir les disques", "ms-settings:disksandvolumes")),
            Some(0) if d["system"] == true && d["media"] == 3 => out.push(Finding::new(&id, State::Advice, "Windows est sur un disque dur", &format!("{name} est un disque à plateaux. Passer Windows sur un SSD est, de loin, ce qui accélérerait le plus ce PC."))),
            Some(0) => out.push(Finding::new(&id, State::Ok, &format!("{name} en bonne santé"), "D'après ce que le disque indique à Windows.")),
            _ => {}
        }
    }
    if v["trim"].as_u64() == Some(1) {
        out.push(Finding::new("part:trim", State::Advice, "Entretien du SSD désactivé", "Windows ne prévient plus le SSD des fichiers effacés (TRIM), ce qui le ralentit avec le temps. Ouvrez « Optimiser les lecteurs » dans le menu Démarrer."));
    }
    // --- Carte graphique
    for (i, g) in list(&v["gpus"]).iter().enumerate() {
        let name = g["name"].as_str().unwrap_or("Carte graphique");
        let Some(date) = g["date"].as_str().and_then(|d| NaiveDate::parse_from_str(d, "%Y-%m-%d").ok()) else { continue };
        let n = name.to_lowercase();
        let (site, version) = if n.contains("nvidia") {
            (Some(NVIDIA), g["version"].as_str().and_then(nvidia_version))
        } else if n.contains("amd") || n.contains("radeon") {
            (Some(AMD), None)
        } else if n.contains("intel") {
            (Some(INTEL), None)
        } else {
            (None, None)
        };
        let months = (today - date).num_days() / 30;
        let shown = version.map(|v| format!("Version {v}")).unwrap_or_else(|| date.format("%d/%m/%Y").to_string());
        let id = format!("part:gpu{i}");
        match site {
            Some(url) if months >= 6 => out.push(Finding::new(&id, State::Advice, &format!("Pilote de {name} : {months} mois"), "Un pilote récent corrige des bugs et améliore souvent les jeux sortis depuis.").value(shown).link("Mettre à jour", url)),
            _ => out.push(Finding::new(&id, State::Ok, &format!("Pilote de {name} récent"), &format!("Publié le {}.", date.format("%d/%m/%Y"))).value(shown)),
        }
    }
    out
}

/// Écrans allumés, avec leur fréquence actuelle et maximale.
#[cfg(windows)]
pub fn screens() -> Vec<Screen> {
    use windows::core::PCWSTR;
    use windows::Win32::Graphics::Gdi::*;
    let text = |w: &[u16]| String::from_utf16_lossy(&w[..w.iter().position(|c| *c == 0).unwrap_or(w.len())]);
    let mut out = vec![];
    unsafe {
        for i in 0..16 {
            let mut d = DISPLAY_DEVICEW { cb: std::mem::size_of::<DISPLAY_DEVICEW>() as u32, ..Default::default() };
            if !EnumDisplayDevicesW(PCWSTR::null(), i, &mut d, 0).as_bool() {
                break;
            }
            if d.StateFlags & DISPLAY_DEVICE_ATTACHED_TO_DESKTOP == 0 {
                continue;
            }
            let device = PCWSTR(d.DeviceName.as_ptr());
            let mode = || DEVMODEW { dmSize: std::mem::size_of::<DEVMODEW>() as u16, ..Default::default() };
            let mut now = mode();
            if !EnumDisplaySettingsW(device, ENUM_CURRENT_SETTINGS, &mut now).as_bool() || now.dmDisplayFrequency <= 1 {
                continue;
            }
            let (mut max, mut n, mut m) = (now.dmDisplayFrequency, 0, mode());
            while EnumDisplaySettingsW(device, ENUM_DISPLAY_SETTINGS_MODE(n), &mut m).as_bool() {
                if m.dmPelsWidth == now.dmPelsWidth && m.dmPelsHeight == now.dmPelsHeight {
                    max = max.max(m.dmDisplayFrequency);
                }
                n += 1;
            }
            out.push(Screen { name: format!("{} × {}, {}", now.dmPelsWidth, now.dmPelsHeight, text(&d.DeviceString)), hz: now.dmDisplayFrequency, max });
        }
    }
    out
}
#[cfg(not(windows))]
pub fn screens() -> Vec<Screen> {
    vec![]
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn explains_components() {
        let v = json!({
            "ram": [{"Capacity": 17179869184u64, "Speed": 6000, "ConfiguredClockSpeed": 4800, "PartNumber": "F5-6000J3038F16G ", "FormFactor": 8}, {"Capacity": 17179869184u64, "Speed": 6000, "ConfiguredClockSpeed": 4800, "PartNumber": "x", "FormFactor": 8}],
            "disks": [{"name": "Samsung SSD 980", "health": 0, "media": 4, "system": true}, {"name": "Vieux", "health": 1, "media": 3, "system": false}, {"name": "HDD", "health": 0, "media": 3, "system": true}],
            "gpus": [{"name": "NVIDIA GeForce RTX 4060 Ti", "version": "32.0.15.6636", "date": "2026-01-10"}, {"name": "AMD Radeon(TM) Graphics", "version": "31.0.1", "date": "2026-11-30"}],
            "trim": 0
        });
        let screens = [Screen { name: "2560 × 1440".into(), hz: 60, max: 144 }, Screen { name: "b".into(), hz: 59, max: 60 }];
        let f = findings(&v, &screens, NaiveDate::from_ymd_opt(2026, 12, 22).unwrap());
        let got: Vec<_> = f.iter().map(|x| (x.title.as_str(), x.state, x.value.as_deref().unwrap_or(""))).collect();
        assert_eq!(got, [
            ("Écran 1 à 60 Hz au lieu de 144 Hz", State::Advice, "60 Hz"),
            ("Écran 2 à sa fréquence maximale", State::Ok, "59 Hz"),
            ("Mémoire vive bridée", State::Advice, "32 Go à 4800 MT/s"),
            ("Samsung SSD 980 en bonne santé", State::Ok, ""),
            ("Vieux signale un problème", State::Alert, ""),
            ("Windows est sur un disque dur", State::Advice, ""),
            ("Pilote de NVIDIA GeForce RTX 4060 Ti : 11 mois", State::Advice, "Version 566.36"),
            ("Pilote de AMD Radeon(TM) Graphics récent", State::Ok, "30/11/2026"),
        ]);
        // Lecture impossible : rien d'inventé.
        assert!(findings(&Value::Null, &[], NaiveDate::MIN).is_empty());
    }
}
