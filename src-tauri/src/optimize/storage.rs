//! Espace disque : ce qui peut être libéré sans risque, et les gros fichiers.
//!
//! Garde-fous :
//! - seuls les dossiers listés ici sont touchés, jamais un chemin venu de l'interface ;
//! - aucun lien ni jonction n'est suivi ;
//! - fichiers temporaires : seulement ce qui n'a pas bougé depuis 24 h ;
//! - un dossier dont un fichier est encore ouvert est laissé en entier (Windows refuse de le renommer) ;
//! - les gros fichiers sont montrés, jamais supprimés.
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

const DAY: Duration = Duration::from_secs(24 * 3600);
/// Dossier mis de côté juste avant sa suppression.
const ASIDE: &str = ".pulse-suppr";
const BIG: u64 = 500 * 1024 * 1024;

pub struct Spot {
    pub id: &'static str,
    pub label: &'static str,
    pub detail: &'static str,
    /// Dossiers dont le contenu est supprimé (le dossier lui-même reste).
    pub roots: Vec<PathBuf>,
    pub min_age: Duration,
    /// Coché d'avance : sans conséquence visible.
    pub selected: bool,
    /// Programmes qui doivent être fermés.
    pub apps: &'static [&'static str],
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Item {
    pub id: String,
    pub label: String,
    pub detail: String,
    pub bytes: u64,
    pub files: u64,
    pub selected: bool,
    /// Programme à fermer d'abord.
    pub busy: Option<String>,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Big {
    pub path: String,
    pub name: String,
    pub folder: String,
    pub bytes: u64,
}

#[derive(Default, Clone, Copy, Debug)]
pub struct Size {
    pub bytes: u64,
    pub files: u64,
    newest: Option<SystemTime>,
}

fn dirs(p: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(p).into_iter().flatten().flatten().filter(|e| e.file_type().map(|t| t.is_dir()).unwrap_or(false)).map(|e| e.path()).collect()
}

/// Caches d'un navigateur basé sur Chromium, pour chacun de ses profils. Ni cookies, ni mots de passe, ni historique.
fn chromium(data: &Path) -> Vec<PathBuf> {
    let mut out = vec![];
    for profile in dirs(data).into_iter().chain([data.to_path_buf()]).filter(|p| p.join("Preferences").is_file()) {
        out.extend(["Cache", "Code Cache", "GPUCache"].map(|k| profile.join(k)));
    }
    out
}

/// `local` : AppData\Local · `roaming` : AppData\Roaming.
pub fn spots(local: &Path, roaming: &Path) -> Vec<Spot> {
    let web = |id, label, roots, apps| Spot { id, label, detail: "Copies de pages web. Vos mots de passe, favoris et sessions restent en place.", roots, min_age: Duration::ZERO, selected: true, apps };
    let mut v = vec![
        Spot {
            id: "temp",
            label: "Fichiers temporaires",
            detail: "Restes d'installations et de programmes, inutilisés depuis plus de 24 h.",
            roots: vec![local.join("Temp")],
            min_age: DAY,
            selected: true,
            apps: &[],
        },
        Spot {
            id: "crash",
            label: "Rapports de plantage",
            detail: "Fichiers créés quand un programme s'arrête brutalement. Utiles seulement à ses développeurs.",
            roots: vec![local.join("CrashDumps"), local.join("Microsoft/Windows/WER/ReportArchive"), local.join("Microsoft/Windows/WER/ReportQueue")],
            min_age: DAY,
            selected: true,
            apps: &[],
        },
        web("chrome", "Cache de Google Chrome", chromium(&local.join("Google/Chrome/User Data")), &["chrome.exe"]),
        web("edge", "Cache de Microsoft Edge", chromium(&local.join("Microsoft/Edge/User Data")), &["msedge.exe"]),
        web("brave", "Cache de Brave", chromium(&local.join("BraveSoftware/Brave-Browser/User Data")), &["brave.exe"]),
        web("opera", "Cache d'Opera", ["Opera Software/Opera Stable", "Opera Software/Opera GX Stable"].iter().flat_map(|p| [chromium(&local.join(p)), chromium(&roaming.join(p)), vec![local.join(p).join("Cache"), local.join(p).join("Default/Cache")]].concat()).collect(), &["opera.exe"]),
        web("firefox", "Cache de Firefox", dirs(&local.join("Mozilla/Firefox/Profiles")).into_iter().map(|p| p.join("cache2")).collect(), &["firefox.exe"]),
        Spot {
            id: "discord",
            label: "Cache de Discord",
            detail: "Images et vidéos déjà vues. Vos messages et votre connexion restent en place.",
            roots: ["Cache", "Code Cache", "GPUCache"].iter().map(|k| roaming.join("discord").join(k)).collect(),
            min_age: Duration::ZERO,
            selected: true,
            apps: &["discord.exe"],
        },
        Spot {
            id: "shaders",
            label: "Cache graphique des jeux",
            detail: "Se recrée tout seul, mais vos jeux peuvent saccader à leur prochain lancement. Utile surtout si un jeu a des bugs d'affichage.",
            roots: vec![local.join("D3DSCache"), local.join("NVIDIA/DXCache"), local.join("NVIDIA/GLCache"), local.join("AMD/DxCache"), local.join("AMD/DxcCache")],
            min_age: DAY,
            selected: false,
            apps: &[],
        },
    ];
    // Un même dossier peut être trouvé deux fois.
    for s in &mut v {
        s.roots.sort();
        s.roots.dedup();
    }
    v
}

fn is_link(p: &Path) -> bool {
    std::fs::symlink_metadata(p).map(|m| m.file_type().is_symlink()).unwrap_or(true)
}

/// Taille et date la plus récente, sans jamais suivre un lien.
fn measure(p: &Path) -> Size {
    let Ok(m) = std::fs::symlink_metadata(p) else { return Size::default() };
    let newest = m.modified().ok().max(m.created().ok());
    if m.file_type().is_symlink() {
        return Size { newest, ..Default::default() };
    }
    if m.is_file() {
        return Size { bytes: m.len(), files: 1, newest };
    }
    let mut s = Size { newest, ..Default::default() };
    for e in std::fs::read_dir(p).into_iter().flatten().flatten() {
        let c = measure(&e.path());
        s = Size { bytes: s.bytes + c.bytes, files: s.files + c.files, newest: s.newest.max(c.newest) };
    }
    s
}

/// Éléments d'un dossier que l'on peut supprimer, avec leur taille.
fn removable(root: &Path, min_age: Duration) -> Vec<(PathBuf, Size)> {
    if !root.is_dir() || is_link(root) {
        return vec![];
    }
    let now = SystemTime::now();
    std::fs::read_dir(root)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| !is_link(p))
        .map(|p| {
            let s = measure(&p);
            (p, s)
        })
        // Date illisible ou dans le futur : on ne touche pas.
        .filter(|(_, s)| min_age.is_zero() || s.newest.and_then(|t| now.duration_since(t).ok()).map(|a| a >= min_age).unwrap_or(false))
        .collect()
}

pub fn size(s: &Spot) -> Size {
    s.roots.iter().flat_map(|r| removable(r, s.min_age)).fold(Size::default(), |a, (_, b)| Size { bytes: a.bytes + b.bytes, files: a.files + b.files, newest: None })
}

fn remove(p: &Path) -> std::io::Result<()> {
    if !std::fs::symlink_metadata(p)?.is_dir() {
        return std::fs::remove_file(p);
    }
    let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    if name.ends_with(ASIDE) {
        return std::fs::remove_dir_all(p);
    }
    // Refusé par Windows si un fichier du dossier est ouvert : dans ce cas, rien n'est supprimé.
    let aside = p.with_file_name(format!("{name}{ASIDE}"));
    std::fs::rename(p, &aside)?;
    std::fs::remove_dir_all(&aside)
}

/// Supprime et renvoie (octets libérés, éléments laissés car utilisés).
pub fn clean(s: &Spot) -> (u64, u64) {
    let (mut freed, mut kept) = (0, 0);
    for root in &s.roots {
        for (p, size) in removable(root, s.min_age) {
            match remove(&p) {
                Ok(()) => freed += size.bytes,
                Err(_) => {
                    // Suppression partielle : on compte ce qui reste vraiment.
                    let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                    let left = measure(&p).bytes + measure(&p.with_file_name(format!("{name}{ASIDE}"))).bytes;
                    freed += size.bytes.saturating_sub(left);
                    kept += 1;
                }
            }
        }
    }
    (freed, kept)
}

/// Fichier présent en ligne seulement (OneDrive…) : il n'occupe pas le disque.
#[cfg(windows)]
fn online_only(m: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    m.file_attributes() & (0x0040_0000 | 0x0000_1000) != 0
}
#[cfg(not(windows))]
fn online_only(_: &std::fs::Metadata) -> bool {
    false
}

/// Plus gros fichiers des dossiers personnels.
pub fn big_files(folders: &[PathBuf], min: u64, limit: Duration) -> Vec<Big> {
    let end = Instant::now() + limit;
    let mut out: Vec<Big> = vec![];
    let mut todo: Vec<PathBuf> = folders.to_vec();
    while let Some(d) = todo.pop() {
        if Instant::now() > end {
            break;
        }
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let Ok(m) = std::fs::symlink_metadata(e.path()) else { continue };
            if m.file_type().is_symlink() {
                continue;
            }
            if m.is_dir() {
                todo.push(e.path());
            } else if m.len() >= min && !online_only(&m) {
                out.push(Big {
                    path: e.path().to_string_lossy().to_string(),
                    name: e.file_name().to_string_lossy().to_string(),
                    folder: d.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(),
                    bytes: m.len(),
                });
            }
        }
    }
    out.sort_by(|a, b| b.bytes.cmp(&a.bytes).then(a.path.cmp(&b.path)));
    out.dedup_by(|a, b| a.path == b.path);
    out.truncate(12);
    out
}

pub fn biggest(folders: &[PathBuf]) -> Vec<Big> {
    big_files(folders, BIG, Duration::from_secs(12))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    struct Dir(PathBuf);
    impl Dir {
        fn new() -> Self {
            let d = std::env::temp_dir().join(format!("pulse-nettoyage-{}", uuid::Uuid::new_v4()));
            fs::create_dir_all(&d).unwrap();
            Dir(d)
        }
        fn put(&self, path: &str, bytes: usize) -> PathBuf {
            let p = self.0.join(path);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(&p, vec![1u8; bytes]).unwrap();
            p
        }
    }
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn spot(roots: Vec<PathBuf>, min_age: Duration) -> Spot {
        Spot { id: "x", label: "", detail: "", roots, min_age, selected: true, apps: &[] }
    }

    #[test]
    fn removes_only_what_is_inside() {
        let d = Dir::new();
        d.put("cache/a/b.bin", 1000);
        d.put("cache/c.bin", 500);
        let other = d.put("precieux/photo.jpg", 700);
        let s = spot(vec![d.0.join("cache"), d.0.join("absent")], Duration::ZERO);
        assert_eq!((size(&s).bytes, size(&s).files), (1500, 2));
        assert_eq!(clean(&s), (1500, 0));
        assert!(d.0.join("cache").is_dir() && other.is_file());
        assert_eq!(fs::read_dir(d.0.join("cache")).unwrap().count(), 0);
        assert_eq!(clean(&s), (0, 0));
    }

    #[test]
    fn keeps_recent_files() {
        let d = Dir::new();
        let recent = d.put("temp/en-cours/data.bin", 1000);
        let s = spot(vec![d.0.join("temp")], DAY);
        assert_eq!(size(&s).bytes, 0);
        assert_eq!(clean(&s), (0, 0));
        assert!(recent.is_file());
    }

    /// Un lien vers des fichiers personnels ne doit jamais être suivi.
    #[test]
    fn never_follows_links() {
        let d = Dir::new();
        let photo = d.put("precieux/photo.jpg", 700);
        d.put("cache/vrai.bin", 100);
        d.put("cache/dossier/x.bin", 50);
        let target = d.0.join("precieux");
        let link = |at: PathBuf| {
            #[cfg(unix)]
            std::os::unix::fs::symlink(&target, at).unwrap();
            // Une jonction ne demande aucun droit particulier.
            #[cfg(windows)]
            {
                // Barres obliques inverses partout : « mklink » prend les autres pour des options.
                let at: PathBuf = at.components().collect();
                let o = std::process::Command::new("cmd").args(["/C", "mklink", "/J"]).arg(at).arg(&target).output().unwrap();
                assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
            }
        };
        link(d.0.join("cache/lien"));
        link(d.0.join("cache/dossier/lien"));
        link(d.0.join("racine"));
        assert_eq!(size(&spot(vec![d.0.join("racine")], Duration::ZERO)).files, 0);
        assert_eq!(clean(&spot(vec![d.0.join("racine")], Duration::ZERO)), (0, 0));
        assert_eq!(clean(&spot(vec![d.0.join("cache")], Duration::ZERO)).0, 150);
        assert!(photo.is_file());
        assert!(big_files(&[d.0.join("cache")], 1, Duration::from_secs(5)).is_empty());
    }

    /// Un programme utilise encore un fichier du dossier : tout le dossier est laissé.
    #[cfg(windows)]
    #[test]
    fn leaves_folders_in_use() {
        let d = Dir::new();
        let used = d.put("cache/appli/ouvert.bin", 300);
        let beside = d.put("cache/appli/voisin.bin", 300);
        let _open = fs::File::open(&used).unwrap();
        assert_eq!(clean(&spot(vec![d.0.join("cache")], Duration::ZERO)), (0, 1));
        assert!(used.is_file() && beside.is_file());
    }

    #[test]
    fn knows_browser_profiles() {
        let d = Dir::new();
        let base = "Google/Chrome/User Data";
        d.put(&format!("{base}/Default/Preferences"), 1);
        d.put(&format!("{base}/Default/Login Data"), 10);
        d.put(&format!("{base}/Default/Network/Cookies"), 10);
        d.put(&format!("{base}/Default/Cache/Cache_Data/f_01"), 400);
        d.put(&format!("{base}/Profile 1/Preferences"), 1);
        d.put(&format!("{base}/Profile 1/Code Cache/js/x"), 100);
        d.put(&format!("{base}/ShaderCache/x"), 100);
        let all = spots(&d.0, &d.0.join("Roaming"));
        let chrome = all.iter().find(|s| s.id == "chrome").unwrap();
        assert_eq!(size(chrome).bytes, 500);
        assert_eq!(clean(chrome), (500, 0));
        assert!(d.0.join(base).join("Default/Login Data").is_file() && d.0.join(base).join("Default/Network/Cookies").is_file());
        // Tout ce qui peut être touché reste dans AppData.
        assert!(all.iter().flat_map(|s| &s.roots).all(|r| r.starts_with(&d.0) && r != &d.0));
    }

    #[test]
    fn lists_big_files() {
        let d = Dir::new();
        d.put("Videos/film.mkv", 5000);
        d.put("Downloads/setup.exe", 9000);
        d.put("Downloads/petit.txt", 10);
        let r = big_files(&[d.0.join("Videos"), d.0.join("Downloads"), d.0.join("Downloads")], 1000, Duration::from_secs(5));
        assert_eq!(r.iter().map(|b| (b.name.as_str(), b.folder.as_str(), b.bytes)).collect::<Vec<_>>(), [("setup.exe", "Downloads", 9000), ("film.mkv", "Videos", 5000)]);
    }
}
