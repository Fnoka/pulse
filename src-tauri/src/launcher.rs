//! Ouvrir une application, un jeu ou un site par son nom.
//! - Applications : tout ce que contient le menu Démarrer (y compris Microsoft Store).
//! - Jeux : bibliothèques Steam, en plus du menu Démarrer.
//! - Sites : adresses connues, sites ajoutés par l'utilisateur, sinon une recherche.
//!
//! Seuls des éléments trouvés sur ce PC sont lancés, jamais un chemin ou une commande dictés.
use crate::{
    db::Db,
    error::{AppError, AppResult},
    finance::norm,
    jarvis::voice::distance,
    settings,
};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use tauri::{AppHandle, Manager, State};

const CONFIG: &str = "jarvis.web";

#[cfg_attr(not(windows), allow(dead_code))]
#[derive(Clone, Debug, PartialEq)]
pub enum Start {
    /// Identifiant du menu Démarrer (« shell:AppsFolder »).
    Menu(String),
    Steam(u64),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub name: String,
    pub start: Start,
}

#[derive(Default)]
pub struct LauncherState {
    apps: Mutex<Vec<Entry>>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Config {
    /// Navigateur choisi ; vide : celui de Windows.
    pub browser: String,
    pub sites: Vec<Site>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Site {
    pub name: String,
    pub url: String,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Browser {
    pub id: String,
    pub name: String,
    #[serde(skip)]
    pub exe: PathBuf,
}

// ---------------- Recherche par nom ----------------

/// Noms courts et surnoms courants.
const NICKNAMES: &[(&str, &str)] = &[
    ("lol", "league of legends"), ("valo", "valorant"), ("cs", "counter strike"), ("cs2", "counter strike 2"), ("csgo", "counter strike"), ("gta", "grand theft auto"), ("rdr2", "red dead redemption 2"),
    ("rl", "rocket league"), ("cod", "call of duty"), ("vs code", "visual studio code"), ("vscode", "visual studio code"), ("ppt", "powerpoint"), ("explorateur", "explorateur de fichiers"),
    ("calculette", "calculatrice"), ("bloc note", "bloc notes"), ("tft", "teamfight tactics"), ("wow", "world of warcraft"), ("ow", "overwatch"), ("parametres windows", "parametres"), ("parametres de windows", "parametres"), ("bg3", "baldur's gate 3"),
];

fn words(s: &str) -> Vec<String> {
    norm(&s.replace('’', "'"))
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        // « Hades II » s'écrit et se dit aussi « Hades 2 ».
        .map(|w| match w { "ii" => "2", "iii" => "3", "iv" => "4", "vi" => "6", "vii" => "7", "viii" => "8", w => w }.to_string())
        .collect()
}

/// Ressemblance entre 0 et 1. Tous les mots demandés doivent se retrouver, à une lettre près.
fn score(name: &str, wanted: &str) -> f32 {
    let (n, w) = (words(name), words(wanted));
    let (jn, jw) = (n.concat(), w.concat());
    if jw.is_empty() || jn.is_empty() {
        return 0.0;
    }
    if jn == jw {
        return 1.0;
    }
    // Un numéro demandé doit s'y trouver : « Hades 2 » n'est pas « Hades ».
    let digits = |s: &str| s.chars().filter(char::is_ascii_digit).collect::<String>();
    if !digits(&jw).is_empty() && digits(&jn) != digits(&jw) {
        return 0.0;
    }
    let same = |a: &str, b: &str| a == b || (b.len() >= 4 && a.starts_with(b)) || (a.len().min(b.len()) >= 5 && distance(a, b) == 1);
    if w.iter().all(|x| n.iter().any(|y| same(y, x))) {
        // « Chrome » : plutôt « Google Chrome » que « Chrome Remote Desktop ».
        return 0.55 + 0.4 * (jw.len() as f32 / jn.len() as f32).min(1.0);
    }
    // Mots collés ou coupés autrement : « over watch », « rocketleague ».
    let long = jn.len().max(jw.len());
    let d = distance(&jn, &jw);
    if long >= 6 && d * 5 <= long {
        return 0.9 - d as f32 / long as f32;
    }
    if jw.len() >= 5 && jn.starts_with(&jw) {
        return 0.6;
    }
    0.0
}

/// Meilleures correspondances : une seule si elle se détache, sinon celles entre lesquelles choisir.
pub fn search(list: &[Entry], wanted: &str) -> Vec<Entry> {
    let key = words(wanted).join(" ");
    let wanted = NICKNAMES.iter().find(|(k, _)| *k == key).map(|(_, v)| v.to_string()).unwrap_or(key);
    let mut found: Vec<(f32, &Entry)> = list.iter().map(|e| (score(&e.name, &wanted), e)).filter(|(s, _)| *s > 0.5).collect();
    found.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.name.len().cmp(&b.1.name.len())));
    let Some(best) = found.first().map(|f| f.0) else { return vec![] };
    let mut out: Vec<Entry> = vec![];
    for (s, e) in found {
        if s >= best - 0.06 && !out.iter().any(|o| norm(&o.name) == norm(&e.name)) {
            out.push(e.clone());
        }
    }
    out.truncate(5);
    out
}

/// Entrées du menu Démarrer qui ne sont pas des applications.
#[cfg_attr(not(windows), allow(dead_code))]
fn is_noise(name: &str) -> bool {
    let n = norm(name);
    ["uninstall", "desinstall", "readme", "lisez-moi", "documentation", "release notes", "license", "website", "site web", "support", "manual", "help", "faq"].iter().any(|k| n.contains(k))
}

// ---------------- Ce qui est installé ----------------

/// Valeur d'une clé dans un fichier de Steam : `"path"  "D:\\SteamLibrary"`.
fn vdf(text: &str, key: &str) -> Vec<String> {
    text.lines()
        .filter_map(|l| {
            let mut p = l.trim().split('"');
            (p.nth(1)? == key).then(|| p.nth(1).map(|v| v.replace("\\\\", "\\")))?
        })
        .collect()
}

fn steam_games(steam: &Path) -> Vec<Entry> {
    let libraries = std::fs::read_to_string(steam.join("steamapps").join("libraryfolders.vdf")).map(|t| vdf(&t, "path")).unwrap_or_default();
    let mut folders: Vec<PathBuf> = libraries.into_iter().map(PathBuf::from).collect();
    if !folders.iter().any(|f| f == steam) {
        folders.push(steam.to_path_buf());
    }
    let mut out = vec![];
    for f in folders {
        for m in std::fs::read_dir(f.join("steamapps")).into_iter().flatten().flatten() {
            let file = m.file_name().to_string_lossy().to_string();
            if !(file.starts_with("appmanifest_") && file.ends_with(".acf")) {
                continue;
            }
            let Ok(t) = std::fs::read_to_string(m.path()) else { continue };
            let (Some(id), Some(name)) = (vdf(&t, "appid").first().and_then(|i| i.parse().ok()), vdf(&t, "name").first().cloned()) else { continue };
            // Composants de Steam, pas des jeux.
            if !["Steamworks", "Proton", "Steam Linux Runtime"].iter().any(|k| name.starts_with(k)) {
                out.push(Entry { name, start: Start::Steam(id) });
            }
        }
    }
    out
}

#[cfg(windows)]
mod os {
    use super::*;
    use std::os::windows::process::CommandExt;
    use std::process::Command;
    use winreg::{enums::*, RegKey};

    const HIDDEN: u32 = 0x0800_0000;

    /// Contenu du menu Démarrer, tel que Windows le connaît.
    pub fn menu() -> Vec<Entry> {
        let script = "[Console]::OutputEncoding=[Text.Encoding]::UTF8; Get-StartApps | Select-Object Name,AppID | ConvertTo-Json -Compress";
        let Ok(out) = Command::new("powershell.exe").args(["-NoProfile", "-NonInteractive", "-Command", script]).creation_flags(HIDDEN).output() else { return vec![] };
        let v: Value = serde_json::from_slice(&out.stdout).unwrap_or_default();
        let one = [v.clone()];
        let list = v.as_array().map(Vec::as_slice).unwrap_or(&one);
        list.iter()
            .filter_map(|x| Some(Entry { name: x["Name"].as_str()?.to_string(), start: Start::Menu(x["AppID"].as_str()?.to_string()) }))
            // Les liens vers des sites et les désinstalleurs n'en font pas partie.
            .filter(|e| !is_noise(&e.name) && !matches!(&e.start, Start::Menu(id) if id.starts_with("http")))
            .collect()
    }

    pub fn steam() -> Option<PathBuf> {
        let k = RegKey::predef(HKEY_CURRENT_USER).open_subkey("Software\\Valve\\Steam").ok()?;
        k.get_value::<String, _>("SteamPath").ok().map(|p| PathBuf::from(p.replace('/', "\\")))
    }

    pub fn start(e: &Entry) -> AppResult<()> {
        let target = match &e.start {
            Start::Menu(id) => format!("shell:AppsFolder\\{id}"),
            Start::Steam(id) => format!("steam://rungameid/{id}"),
        };
        Command::new("explorer.exe").arg(target).spawn().map(|_| ()).map_err(|e| AppError::msg(format!("Impossible de lancer l'application : {e}")))
    }

    /// Programme au début d'une ligne de commande du registre.
    fn program(cmd: &str) -> PathBuf {
        let c = cmd.trim();
        PathBuf::from(match c.strip_prefix('"') {
            Some(r) => r.split('"').next().unwrap_or(""),
            None => c.split(" -").next().unwrap_or(c),
        })
    }

    pub fn browsers() -> Vec<Browser> {
        let mut out: Vec<Browser> = vec![];
        for root in [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE] {
            let Ok(k) = RegKey::predef(root).open_subkey("SOFTWARE\\Clients\\StartMenuInternet") else { continue };
            for id in k.enum_keys().flatten() {
                let Ok(b) = k.open_subkey(&id) else { continue };
                let name = b.get_value::<String, _>("").ok().filter(|n| !n.is_empty()).unwrap_or_else(|| id.clone());
                let Ok(cmd) = b.open_subkey("shell\\open\\command").and_then(|c| c.get_value::<String, _>("")) else { continue };
                let exe = program(&cmd);
                if exe.is_file() && !out.iter().any(|x| x.exe == exe) && !norm(&name).contains("internet explorer") && !id.eq_ignore_ascii_case("IEXPLORE.EXE") {
                    out.push(Browser { id, name, exe });
                }
            }
        }
        out.sort_by(|a, b| a.name.cmp(&b.name));
        out
    }
}

#[cfg(not(windows))]
mod os {
    use super::*;
    pub fn menu() -> Vec<Entry> {
        vec![]
    }
    pub fn steam() -> Option<PathBuf> {
        None
    }
    pub fn start(_: &Entry) -> AppResult<()> {
        Err(AppError::msg("Disponible uniquement sous Windows."))
    }
    pub fn browsers() -> Vec<Browser> {
        vec![]
    }
}

/// Relit la liste des applications (environ une seconde).
pub fn refresh(app: &AppHandle) -> usize {
    let mut list = os::steam().map(|s| steam_games(&s)).unwrap_or_default();
    // Un jeu Steam a souvent aussi un raccourci : on garde la version Steam.
    for e in os::menu() {
        if !list.iter().any(|x| norm(&x.name) == norm(&e.name)) {
            list.push(e);
        }
    }
    let n = list.len();
    let st = app.state::<LauncherState>();
    if n > 0 || st.apps.lock().is_empty() {
        *st.apps.lock() = list;
    }
    n
}

pub fn start(app: &AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || {
        // Après le démarrage de Pulse, pour ne pas l'alourdir.
        std::thread::sleep(std::time::Duration::from_secs(12));
        refresh(&app);
    });
}

/// Applications qui portent ce nom ; la liste est relue si rien ne correspond (installation récente).
pub fn find(app: &AppHandle, name: &str) -> Vec<Entry> {
    let look = || search(&app.state::<LauncherState>().apps.lock(), name);
    let found = look();
    if !found.is_empty() {
        return found;
    }
    refresh(app);
    look()
}

pub fn open(e: &Entry) -> AppResult<()> {
    os::start(e)
}

// ---------------- Sites ----------------

const SITES: &[(&str, &str)] = &[
    ("youtube", "https://www.youtube.com"), ("youtube music", "https://music.youtube.com"), ("google", "https://www.google.com"), ("gmail", "https://mail.google.com"), ("google drive", "https://drive.google.com"),
    ("drive", "https://drive.google.com"), ("google agenda", "https://calendar.google.com"), ("google maps", "https://www.google.com/maps"), ("maps", "https://www.google.com/maps"), ("google traduction", "https://translate.google.com"),
    ("traduction", "https://translate.google.com"), ("deepl", "https://www.deepl.com"), ("google photos", "https://photos.google.com"), ("outlook", "https://outlook.live.com"), ("twitch", "https://www.twitch.tv"),
    ("netflix", "https://www.netflix.com"), ("disney plus", "https://www.disneyplus.com"), ("prime video", "https://www.primevideo.com"), ("crunchyroll", "https://www.crunchyroll.com"), ("adn", "https://animationdigitalnetwork.com"),
    ("canal plus", "https://www.canalplus.com"), ("spotify", "https://open.spotify.com"), ("deezer", "https://www.deezer.com"), ("soundcloud", "https://soundcloud.com"), ("discord", "https://discord.com/app"),
    ("whatsapp", "https://web.whatsapp.com"), ("messenger", "https://www.messenger.com"), ("facebook", "https://www.facebook.com"), ("instagram", "https://www.instagram.com"), ("tiktok", "https://www.tiktok.com"),
    ("twitter", "https://x.com"), ("x", "https://x.com"), ("snapchat", "https://web.snapchat.com"), ("reddit", "https://www.reddit.com"), ("pinterest", "https://www.pinterest.fr"), ("linkedin", "https://www.linkedin.com"),
    ("telegram", "https://web.telegram.org"), ("amazon", "https://www.amazon.fr"), ("leboncoin", "https://www.leboncoin.fr"), ("vinted", "https://www.vinted.fr"), ("ebay", "https://www.ebay.fr"), ("fnac", "https://www.fnac.com"),
    ("cdiscount", "https://www.cdiscount.com"), ("aliexpress", "https://fr.aliexpress.com"), ("ldlc", "https://www.ldlc.com"), ("shopify", "https://admin.shopify.com"), ("etsy", "https://www.etsy.com"), ("paypal", "https://www.paypal.com"),
    ("stripe", "https://dashboard.stripe.com"), ("canva", "https://www.canva.com"), ("figma", "https://www.figma.com"), ("notion", "https://www.notion.so"), ("trello", "https://trello.com"), ("github", "https://github.com"),
    ("chatgpt", "https://chatgpt.com"), ("claude", "https://claude.ai"), ("gemini", "https://gemini.google.com"), ("wikipedia", "https://fr.wikipedia.org"), ("steam", "https://store.steampowered.com"),
    ("epic games", "https://store.epicgames.com/fr"), ("instant gaming", "https://www.instant-gaming.com/fr/"), ("doctolib", "https://www.doctolib.fr"), ("ameli", "https://www.ameli.fr"), ("impots", "https://www.impots.gouv.fr"),
    ("caf", "https://www.caf.fr"), ("la poste", "https://www.laposte.fr"), ("sncf", "https://www.sncf-connect.com"), ("blablacar", "https://www.blablacar.fr"), ("airbnb", "https://www.airbnb.fr"), ("booking", "https://www.booking.com"),
    ("uber eats", "https://www.ubereats.com/fr"), ("deliveroo", "https://deliveroo.fr"), ("allocine", "https://www.allocine.fr"), ("meteo france", "https://meteofrance.com"), ("l equipe", "https://www.lequipe.fr"), ("lequipe", "https://www.lequipe.fr"),
    ("le monde", "https://www.lemonde.fr"), ("bfm", "https://www.bfmtv.com"), ("op gg", "https://www.op.gg"), ("speedtest", "https://www.speedtest.net"),
];

#[derive(Clone, Debug, PartialEq)]
pub struct Page {
    pub label: String,
    pub url: String,
    /// Adresse inconnue : page de résultats d'une recherche.
    pub search: bool,
}

fn encode(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.') { (b as char).to_string() } else if b == b' ' { "+".into() } else { format!("%{b:02X}") }).collect()
}

/// Adresse dite ou écrite en toutes lettres : « leboncoin point fr », « exemple.com/page ».
fn address(name: &str) -> Option<String> {
    let t = norm(name).replace(" point ", ".").replace(" slash ", "/").replace(' ', "");
    let t = t.strip_prefix("https://").or(t.strip_prefix("http://")).unwrap_or(&t).to_string();
    let host = t.split('/').next()?;
    let parts: Vec<&str> = host.split('.').collect();
    let ok = parts.len() >= 2
        && parts.iter().all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'))
        && parts.last().map(|l| (2..=10).contains(&l.len()) && l.chars().all(|c| c.is_ascii_alphabetic())).unwrap_or(false)
        && !t.contains(['\\', '"', '<', '>', '@', ':']);
    ok.then(|| format!("https://{t}"))
}

pub fn page(name: &str, mine: &[Site]) -> Page {
    let key = words(name).join(" ");
    let made = |label: &str, url: &str| Page { label: label.into(), url: url.into(), search: false };
    if let Some(s) = mine.iter().find(|s| words(&s.name).join(" ") == key) {
        return made(&s.name, &s.url);
    }
    if let Some(u) = address(name) {
        return made(u.trim_start_matches("https://"), &u);
    }
    let known = SITES.iter().find(|(k, _)| *k == key).or_else(|| SITES.iter().find(|(k, _)| k.len() >= 5 && key.replace(' ', "") == k.replace(' ', ""))).or_else(|| SITES.iter().find(|(k, _)| k.len() >= 6 && distance(k, &key) == 1));
    match known {
        Some((_, url)) => made(name.trim(), url),
        None => lookup(name, false),
    }
}

pub fn lookup(what: &str, youtube: bool) -> Page {
    let q = encode(what.trim());
    Page { label: what.trim().into(), url: if youtube { format!("https://www.youtube.com/results?search_query={q}") } else { format!("https://www.google.com/search?q={q}") }, search: true }
}

/// L'adresse est-elle connue d'avance (liste ou sites de l'utilisateur) ?
pub fn is_known_site(name: &str, mine: &[Site]) -> bool {
    !page(name, mine).search
}

pub fn config(db: &Db) -> Config {
    settings::get_raw(db, CONFIG).ok().flatten().and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default()
}

/// Ouvre une page dans le navigateur choisi, sinon dans celui de Windows. Renvoie son nom.
pub fn browse(app: &AppHandle, url: &str) -> AppResult<Option<String>> {
    if !url.starts_with("https://") {
        return Err(AppError::msg("Adresse non sécurisée : elle doit commencer par https://"));
    }
    let wanted = config(&app.state::<Db>()).browser;
    if let Some(b) = os::browsers().into_iter().find(|b| b.id == wanted) {
        std::process::Command::new(&b.exe).arg(url).spawn().map_err(|e| AppError::msg(format!("Impossible d'ouvrir {} : {e}", b.name)))?;
        return Ok(Some(b.name));
    }
    use tauri_plugin_opener::OpenerExt;
    app.opener().open_url(url, None::<&str>).map_err(|e| AppError::msg(e.to_string()))?;
    Ok(None)
}

// ---------------- Commandes ----------------

#[tauri::command]
pub async fn launcher_status(app: AppHandle) -> AppResult<Value> {
    let browsers = tauri::async_runtime::spawn_blocking(os::browsers).await.unwrap_or_default();
    let st = app.state::<LauncherState>();
    let apps = st.apps.lock();
    Ok(json!({ "config": config(&app.state::<Db>()), "browsers": browsers, "apps": apps.len(), "games": apps.iter().filter(|a| matches!(a.start, Start::Steam(_))).count() }))
}

#[tauri::command]
pub async fn launcher_refresh(app: AppHandle) -> AppResult<usize> {
    tauri::async_runtime::spawn_blocking(move || refresh(&app)).await.map_err(|e| AppError::msg(e.to_string()))
}

#[tauri::command]
pub fn launcher_configure(db: State<'_, Db>, value: Config) -> AppResult<()> {
    let mut v = value;
    for s in &mut v.sites {
        s.name = s.name.trim().chars().take(40).collect();
        s.url = address(&s.url.to_lowercase()).map(|_| s.url.trim().to_string()).ok_or_else(|| AppError::msg(format!("Adresse non reconnue : {}", s.url)))?;
        if !s.url.starts_with("https://") {
            s.url = format!("https://{}", s.url.trim_start_matches("http://"));
        }
        if words(&s.name).is_empty() {
            return Err(AppError::msg("Donnez un nom à ce site."));
        }
    }
    v.sites.truncate(50);
    settings::set_raw(&db, CONFIG, &serde_json::to_value(v)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(names: &[&str]) -> Vec<Entry> {
        names.iter().map(|n| Entry { name: n.to_string(), start: Start::Menu(n.to_string()) }).collect()
    }

    #[test]
    fn finds_apps_by_name() {
        let l = list(&[
            "Google Chrome", "Chrome Remote Desktop", "Spotify", "Discord", "Visual Studio Code", "Visual Studio 2022", "Rocket League", "Marvel Rivals", "League of Legends", "VALORANT", "Steam", "Word", "WordPad", "Paramètres",
            "Epic Games Launcher", "Counter-Strike 2", "Hades II", "Hades", "Calculatrice", "OBS Studio",
        ]);
        for (q, want) in [
            ("chrome", "Google Chrome"), ("spotify", "Spotify"), ("Spotifi", "Spotify"), ("discorde", "Discord"), ("vs code", "Visual Studio Code"), ("rocket ligue", "Rocket League"), ("rocketleague", "Rocket League"),
            ("lol", "League of Legends"), ("valo", "VALORANT"), ("cs", "Counter-Strike 2"), ("hades 2", "Hades II"), ("hades 3", ""), ("hades", "Hades"), ("word", "Word"), ("marvel rival", "Marvel Rivals"), ("epic games", "Epic Games Launcher"),
            ("obs", "OBS Studio"), ("calculatrice", "Calculatrice"), ("photoshop", ""), ("le", ""),
        ] {
            let r = search(&l, q);
            if want.is_empty() {
                assert!(r.is_empty() || r.len() > 1, "{q} -> {r:?}");
            } else {
                assert_eq!(r.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(), [want], "{q}");
            }
        }
        // Vraie hésitation : on demande.
        assert_eq!(search(&l, "visual studio").len(), 2);
        assert!(is_noise("Désinstaller Truc") && !is_noise("Discord"));
    }

    #[test]
    fn reads_steam_libraries() {
        let dir = std::env::temp_dir().join(format!("pulse-steamlib-{}", uuid::Uuid::new_v4()));
        let (a, b) = (dir.join("Steam"), dir.join("Autre"));
        std::fs::create_dir_all(a.join("steamapps")).unwrap();
        std::fs::create_dir_all(b.join("steamapps")).unwrap();
        std::fs::write(a.join("steamapps/libraryfolders.vdf"), format!("\"libraryfolders\"\n{{\n \"0\"\n {{\n  \"path\"\t\t\"{}\"\n }}\n}}", b.display())).unwrap();
        std::fs::write(a.join("steamapps/appmanifest_228980.acf"), "\"appid\" \"228980\"\n\"name\" \"Steamworks Common Redistributables\"").unwrap();
        std::fs::write(b.join("steamapps/appmanifest_2767030.acf"), "\"appid\"\t\t\"2767030\"\n\"name\"\t\t\"Marvel Rivals\"").unwrap();
        assert_eq!(steam_games(&a), [Entry { name: "Marvel Rivals".into(), start: Start::Steam(2767030) }]);
        assert_eq!(vdf(r#""path"  "D:\\Jeux""#, "path"), ["D:\\Jeux"]);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn finds_sites() {
        let mine = [Site { name: "Ma boutique".into(), url: "https://admin.shopify.com/store/x".into() }];
        for (q, url) in [
            ("YouTube", "https://www.youtube.com"),
            ("you tube", "https://www.youtube.com"),
            ("ma boutique", "https://admin.shopify.com/store/x"),
            ("leboncoin", "https://www.leboncoin.fr"),
            ("le bon coin", "https://www.leboncoin.fr"),
            ("exemple point fr", "https://exemple.fr"),
            ("lemonde.fr", "https://lemonde.fr"),
            ("x", "https://x.com"),
        ] {
            assert_eq!((page(q, &mine).url.as_str(), page(q, &mine).search), (url, false), "{q}");
        }
        let p = page("boulangerie à Lyon", &mine);
        assert_eq!((p.search, p.url.as_str()), (true, "https://www.google.com/search?q=boulangerie+%C3%A0+Lyon"));
        assert!(lookup("lofi", true).url.starts_with("https://www.youtube.com/results"));
        // Rien d'autre qu'une adresse web simple.
        for bad in ["file.exe\\..", "javascript:alert(1)", "a@b.fr", "c:/windows", "bonjour"] {
            assert_eq!(address(bad), None, "{bad}");
        }
    }

    /// Sur un vrai Windows : le menu Démarrer et les navigateurs sont bien lus.
    #[cfg(windows)]
    #[test]
    fn reads_the_real_start_menu() {
        let (apps, browsers) = (os::menu(), os::browsers());
        println!("applications : {:?}\nnavigateurs : {browsers:?}", apps.iter().map(|a| &a.name).collect::<Vec<_>>());
        assert!(!apps.is_empty());
        assert!(browsers.iter().any(|b| b.name.contains("Edge")) && browsers.iter().all(|b| b.exe.is_file()));
        assert!(!search(&apps, "edge").is_empty());
    }
}
