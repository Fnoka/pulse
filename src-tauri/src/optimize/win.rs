//! Réglages de Windows : démarrage, alimentation, jeu, réseau.
use super::{network::Link, Startup};
use crate::error::{AppError, AppResult};
use base64::Engine;
use serde_json::Value;
use std::net::IpAddr;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Command, Output};
use windows::core::{GUID, PCWSTR};
use windows::Win32::System::Power::{PowerGetActiveScheme, PowerReadFriendlyName, PowerSetActiveScheme};
use winreg::{enums::*, RegKey, RegValue};

const HIDDEN: u32 = 0x0800_0000;
const APPROVED: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved";

// ---------------- PowerShell ----------------

/// Script encodé : aucun guillemet à protéger.
fn encoded(script: &str) -> String {
    let utf16: Vec<u8> = script.encode_utf16().flat_map(u16::to_le_bytes).collect();
    base64::engine::general_purpose::STANDARD.encode(utf16)
}

fn powershell(script: &str) -> std::io::Result<Output> {
    let full = format!("$ProgressPreference='SilentlyContinue'; $ErrorActionPreference='SilentlyContinue'; [Console]::OutputEncoding=[Text.Encoding]::UTF8; {script}");
    Command::new("powershell.exe").args(["-NoProfile", "-NonInteractive", "-EncodedCommand", &encoded(&full)]).creation_flags(HIDDEN).output()
}

pub fn read(script: &str) -> Value {
    powershell(script).ok().and_then(|o| serde_json::from_slice(&o.stdout).ok()).unwrap_or(Value::Null)
}

/// Exécute un script avec l'autorisation de Windows (fenêtre « Voulez-vous autoriser… »).
fn as_admin(script: &str) -> AppResult<()> {
    let inner = encoded(&format!("$ErrorActionPreference='Stop'; try {{ {script}; exit 0 }} catch {{ exit 3 }}"));
    let outer = format!("$ErrorActionPreference='Stop'; try {{ $p=Start-Process powershell.exe -Verb RunAs -Wait -PassThru -WindowStyle Hidden -ArgumentList '-NoProfile','-NonInteractive','-EncodedCommand','{inner}'; exit $p.ExitCode }} catch {{ exit 7 }}");
    match powershell(&outer)?.status.code() {
        Some(0) => Ok(()),
        Some(7) => Err(AppError::msg("Autorisation refusée : rien n'a été changé.")),
        _ => Err(AppError::msg("Windows a refusé ce changement.")),
    }
}

// ---------------- Réseau ----------------

pub fn link() -> Option<Link> {
    let v = read(
        r#"$r=Get-NetRoute -DestinationPrefix '0.0.0.0/0' | Sort-Object {[int]$_.RouteMetric + [int]$_.InterfaceMetric} | Select-Object -First 1
$a=Get-NetAdapter -InterfaceIndex $r.ifIndex
$fixed=@('Tcpip','Tcpip6') | ForEach-Object { (Get-ItemProperty "HKLM:\SYSTEM\CurrentControlSet\Services\$_\Parameters\Interfaces\$($a.InterfaceGuid)").NameServer }
@{index=[int]$r.ifIndex;name="$($a.InterfaceDescription)";gateway="$($r.NextHop)";kind=[int]$a.InterfaceType;speed=[uint64]$a.ReceiveLinkSpeed;dns=@((Get-DnsClientServerAddress -InterfaceIndex $r.ifIndex -AddressFamily IPv4).ServerAddresses | Where-Object {$_});fixed=@(($fixed -join ',') -split '[, ]' | Where-Object {$_})} | ConvertTo-Json -Compress"#,
    );
    serde_json::from_value::<Link>(v).ok().filter(|l| l.index > 0)
}

/// `servers` vide : retour aux serveurs donnés par la box.
pub fn set_dns(index: u32, servers: &[String]) -> AppResult<()> {
    let mut list = vec![];
    for s in servers {
        // Seules de vraies adresses entrent dans la commande.
        list.push(format!("'{}'", s.parse::<IpAddr>().map_err(|_| AppError::msg("Adresse de serveur incorrecte"))?));
    }
    let set = if list.is_empty() { String::new() } else { format!("Set-DnsClientServerAddress -InterfaceIndex {index} -ServerAddresses @({}); ", list.join(",")) };
    as_admin(&format!("Set-DnsClientServerAddress -InterfaceIndex {index} -ResetServerAddresses; {set}Clear-DnsClientCache"))
}

pub fn flush_dns() -> AppResult<()> {
    let o = Command::new("ipconfig.exe").arg("/flushdns").creation_flags(HIDDEN).output()?;
    o.status.success().then_some(()).ok_or_else(|| AppError::msg("Windows a refusé de vider cette mémoire."))
}

// ---------------- Applications au démarrage ----------------

/// État dans le Gestionnaire des tâches : absent ou pair, activé.
fn approved(root: winreg::HKEY, sub: &str, name: &str) -> bool {
    RegKey::predef(root).open_subkey(format!("{APPROVED}\\{sub}")).and_then(|k| k.get_raw_value(name)).map(|v| v.bytes.first().map(|b| b % 2 == 0).unwrap_or(true)).unwrap_or(true)
}

/// Remplace « %windir% » et les autres variables par leur valeur.
fn expand(s: &str) -> String {
    let parts: Vec<&str> = s.split('%').collect();
    let mut out = parts[0].to_string();
    let mut i = 1;
    while i < parts.len() {
        match std::env::var(parts[i]) {
            Ok(v) if i + 1 < parts.len() && !parts[i].is_empty() => {
                out.push_str(&v);
                out.push_str(parts[i + 1]);
                i += 2;
            }
            _ => {
                out.push('%');
                out.push_str(parts[i]);
                i += 1;
            }
        }
    }
    out
}

fn title(name: &str, command: &str) -> String {
    let command = expand(command);
    let c = command.trim();
    let exe = match c.strip_prefix('"') {
        Some(r) => r.split('"').next().unwrap_or("").to_string(),
        None => c.to_lowercase().find(".exe").map(|i| c[..i + 4].to_string()).unwrap_or_default(),
    };
    // « Update.exe » et consorts ne disent rien : on garde alors le nom de l'entrée.
    crate::desktop::file_description(&exe).map(|d| d.trim().to_string()).filter(|d| !d.is_empty() && !d.to_lowercase().contains("update") && !d.to_lowercase().contains("launcher helper")).unwrap_or_else(|| name.trim_end_matches(".lnk").to_string())
}

pub fn startup() -> Vec<Startup> {
    const RUN: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
    let mut out: Vec<Startup> = vec![];
    for (root, key, sub, mine) in [
        (HKEY_CURRENT_USER, RUN, "Run", true),
        (HKEY_LOCAL_MACHINE, RUN, "Run", false),
        (HKEY_LOCAL_MACHINE, "Software\\WOW6432Node\\Microsoft\\Windows\\CurrentVersion\\Run", "Run32", false),
    ] {
        let Ok(k) = RegKey::predef(root).open_subkey(key) else { continue };
        for (name, value) in k.enum_values().flatten() {
            if name.is_empty() || name.eq_ignore_ascii_case("pulse") {
                continue;
            }
            out.push(Startup { id: format!("Run:{name}"), title: title(&name, &value.to_string()), on: approved(root, sub, &name), editable: mine });
        }
    }
    if let Some(folder) = std::env::var_os("APPDATA") {
        for f in std::fs::read_dir(Path::new(&folder).join("Microsoft\\Windows\\Start Menu\\Programs\\Startup")).into_iter().flatten().flatten() {
            let name = f.file_name().to_string_lossy().to_string();
            if !name.eq_ignore_ascii_case("desktop.ini") {
                out.push(Startup { id: format!("StartupFolder:{name}"), title: title(&name, ""), on: approved(HKEY_CURRENT_USER, "StartupFolder", &name), editable: true });
            }
        }
    }
    out.sort_by_key(|s| (!s.on, s.title.to_lowercase()));
    out
}

/// Même interrupteur que le Gestionnaire des tâches : rien n'est désinstallé ni effacé.
pub fn set_startup(id: &str, on: bool) -> AppResult<()> {
    if !startup().iter().any(|s| s.id == id && s.editable) {
        return Err(AppError::msg("Cette application n'est plus dans la liste."));
    }
    let (sub, name) = id.split_once(':').ok_or_else(|| AppError::msg("Application inconnue"))?;
    let mut bytes = vec![if on { 2u8 } else { 3 }, 0, 0, 0];
    // Date de désactivation, au format de Windows (centaines de nanosecondes depuis 1601).
    let when = if on { 0 } else { (chrono::Utc::now().timestamp() + 11_644_473_600) as u64 * 10_000_000 };
    bytes.extend(when.to_le_bytes());
    let (k, _) = RegKey::predef(HKEY_CURRENT_USER).create_subkey(format!("{APPROVED}\\{sub}"))?;
    k.set_raw_value(name, &RegValue { bytes: bytes.into(), vtype: REG_BINARY })?;
    Ok(())
}

// ---------------- Réglages simples ----------------

pub fn dword(key: &str, name: &str) -> Option<u32> {
    RegKey::predef(HKEY_CURRENT_USER).open_subkey(key).ok()?.get_value(name).ok()
}

/// `None` : retire la valeur, Windows reprend son réglage d'origine.
pub fn set_dword(key: &str, name: &str, v: Option<u32>) -> AppResult<()> {
    let (k, _) = RegKey::predef(HKEY_CURRENT_USER).create_subkey(key)?;
    match v {
        Some(v) => k.set_value(name, &v)?,
        None => {
            let _ = k.delete_value(name);
        }
    }
    Ok(())
}

/// Mode d'alimentation actif : (identifiant, nom).
pub fn power() -> Option<(String, String)> {
    unsafe {
        let mut p: *mut GUID = std::ptr::null_mut();
        PowerGetActiveScheme(None, &mut p).ok().ok()?;
        let id = *p;
        let _ = windows::Win32::Foundation::LocalFree(windows::Win32::Foundation::HLOCAL(p.cast()));
        let mut len = 0u32;
        let _ = PowerReadFriendlyName(None, Some(&id), None, None, None, &mut len);
        let mut buf = vec![0u8; len as usize + 2];
        let _ = PowerReadFriendlyName(None, Some(&id), None, None, Some(buf.as_mut_ptr()), &mut len);
        let wide: Vec<u16> = buf.chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]])).take_while(|c| *c != 0).collect();
        Some((format!("{id:?}").to_lowercase(), String::from_utf16_lossy(&wide)))
    }
}

pub fn set_power(id: &str) -> AppResult<()> {
    let hex: String = id.chars().filter(char::is_ascii_hexdigit).collect();
    let n = u128::from_str_radix(&hex, 16).ok().filter(|_| hex.len() == 32).ok_or_else(|| AppError::msg("Mode d'alimentation inconnu"))?;
    unsafe { PowerSetActiveScheme(None, Some(&GUID::from_u128(n))) }.ok().map_err(|e| AppError::msg(format!("Windows a refusé ce changement : {}", e.message())))
}

// ---------------- Corbeille ----------------

pub fn bin_size() -> Option<(u64, u64)> {
    use windows::Win32::UI::Shell::{SHQueryRecycleBinW, SHQUERYRBINFO};
    let mut i = SHQUERYRBINFO { cbSize: std::mem::size_of::<SHQUERYRBINFO>() as u32, ..Default::default() };
    unsafe { SHQueryRecycleBinW(PCWSTR::null(), &mut i) }.ok()?;
    Some((i.i64Size as u64, i.i64NumItems as u64))
}

pub fn empty_bin() -> AppResult<()> {
    use windows::Win32::UI::Shell::{SHEmptyRecycleBinW, SHERB_NOCONFIRMATION, SHERB_NOPROGRESSUI, SHERB_NOSOUND};
    unsafe { SHEmptyRecycleBinW(None, PCWSTR::null(), SHERB_NOCONFIRMATION | SHERB_NOPROGRESSUI | SHERB_NOSOUND) }.map_err(|e| AppError::msg(format!("La corbeille n'a pas pu être vidée : {}", e.message())))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Chaque réglage est lu, changé, relu, puis remis comme avant.
    #[test]
    fn changes_and_restores_real_settings() {
        assert_eq!(expand("a%b"), "a%b");
        assert!(expand("%windir%\\x.exe").to_lowercase().ends_with(":\\windows\\x.exe"));
        const KEY: &str = "Software\\Pulse-essai";
        assert_eq!(dword(KEY, "x"), None);
        set_dword(KEY, "x", Some(4)).unwrap();
        assert_eq!(dword(KEY, "x"), Some(4));
        set_dword(KEY, "x", None).unwrap();
        assert_eq!(dword(KEY, "x"), None);
        RegKey::predef(HKEY_CURRENT_USER).delete_subkey(KEY).unwrap();

        let (before, name) = power().unwrap();
        println!("alimentation : {before} {name}");
        assert!(before.len() == 36 && !name.is_empty());
        set_power(super::super::BALANCED).unwrap();
        assert_eq!(power().unwrap().0, super::super::BALANCED);
        set_power(&before).unwrap();
        assert!(set_power("n'importe quoi").is_err());

        let run = RegKey::predef(HKEY_CURRENT_USER).create_subkey("Software\\Microsoft\\Windows\\CurrentVersion\\Run").unwrap().0;
        run.set_value("Pulse-essai", &"C:\\Windows\\System32\\notepad.exe").unwrap();
        let state = || startup().into_iter().find(|s| s.id == "Run:Pulse-essai").unwrap();
        assert!(state().on && state().editable);
        set_startup("Run:Pulse-essai", false).unwrap();
        assert!(!state().on);
        set_startup("Run:Pulse-essai", true).unwrap();
        assert!(state().on);
        println!("démarrage : {:?}", startup());
        run.delete_value("Pulse-essai").unwrap();
        let _ = RegKey::predef(HKEY_CURRENT_USER).open_subkey_with_flags(format!("{APPROVED}\\Run"), KEY_WRITE).map(|k| k.delete_value("Pulse-essai"));
        assert!(set_startup("Run:Pulse-essai", false).is_err());
    }

    #[test]
    fn reads_the_real_computer() {
        let l = link();
        println!("réseau : {l:?}");
        assert!(l.map(|l| !l.gateway.is_empty() && !l.dns.is_empty()).unwrap_or(false));
        flush_dns().unwrap();
        println!("corbeille : {:?}", bin_size());
        let v = read(super::super::parts::SCRIPT);
        println!("composants : {v}\nécrans : {:?}", super::super::parts::screens());
        assert!(v["disks"].as_array().map(|d| !d.is_empty() && d[0]["health"].is_u64()).unwrap_or(false));
    }

    /// Le PC d'essai est administrateur : le changement de DNS peut y être vérifié en vrai.
    #[test]
    fn changes_dns_and_goes_back() {
        if std::env::var("GITHUB_ACTIONS").is_err() {
            return;
        }
        let before = link().unwrap();
        // Deux fois le serveur actuel : la connexion du PC d'essai n'est pas coupée.
        set_dns(before.index, &before.dns).unwrap();
        assert_eq!(link().unwrap().fixed, before.dns);
        set_dns(before.index, &before.fixed).unwrap();
        assert_eq!(link().unwrap(), before);
        assert!(set_dns(before.index, &["1.1.1.1'; calc".into()]).is_err());
    }
}
