//! Notes de mise à jour officielles des jeux, via l'interface publique et gratuite de Steam.
//! Seul le nom du jeu quitte le PC ; la recherche du personnage se fait ici.
use super::facts::{date, Block};
use crate::{db::Db, error::AppResult, finance::norm, games};
use chrono::{DateTime, Local};
use serde::Deserialize;
use std::path::Path;
use tauri::{AppHandle, Manager};

/// Début du titre de toutes ces consultations.
pub const TITLE: &str = "Notes de mise à jour";
const NEWS: &str = "https://api.steampowered.com/ISteamNews/GetNewsForApp/v2/";
const SEARCH: &str = "https://store.steampowered.com/api/storesearch/";
const MAX_EXCERPT: usize = 1400;

#[derive(Deserialize, Clone, Debug)]
struct News {
    title: String,
    #[serde(default)]
    url: String,
    #[serde(default)]
    contents: String,
    date: i64,
    #[serde(default)]
    tags: Vec<String>,
}

// ---------------- Trouver le jeu ----------------

/// Valeur d'une clé dans un fichier .acf de Steam : `"installdir"  "Hades II"`.
fn acf<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    text.lines().find_map(|l| {
        let mut p = l.trim().split('"');
        (p.nth(1)? == key).then(|| p.nth(1))?
    })
}

/// Identifiant Steam d'un jeu installé, d'après le chemin de son programme.
fn installed(path: &str) -> Option<(u64, String)> {
    let at = path.to_ascii_lowercase().find("\\steamapps\\common\\")?;
    let folder = path[at + "\\steamapps\\common\\".len()..].split('\\').next()?;
    manifest(Path::new(&path[..at + "\\steamapps".len()]), folder)
}

fn manifest(steamapps: &Path, folder: &str) -> Option<(u64, String)> {
    std::fs::read_dir(steamapps).ok()?.flatten().find_map(|f| {
        let name = f.file_name().to_string_lossy().to_string();
        if !(name.starts_with("appmanifest_") && name.ends_with(".acf")) {
            return None;
        }
        let text = std::fs::read_to_string(f.path()).ok()?;
        if !acf(&text, "installdir")?.eq_ignore_ascii_case(folder) {
            return None;
        }
        Some((acf(&text, "appid")?.parse().ok()?, acf(&text, "name")?.to_string()))
    })
}

fn client() -> AppResult<reqwest::Client> {
    Ok(reqwest::Client::builder().user_agent("Pulse-Dashboard").timeout(std::time::Duration::from_secs(12)).build()?)
}

async fn search(name: &str) -> AppResult<Option<(u64, String)>> {
    #[derive(Deserialize)]
    struct Item {
        id: u64,
        name: String,
    }
    #[derive(Deserialize)]
    struct Found {
        #[serde(default)]
        items: Vec<Item>,
    }
    let found: Found = client()?.get(SEARCH).query(&[("term", name), ("l", "french"), ("cc", "FR")]).send().await?.error_for_status()?.json().await?;
    Ok(best(name, found.items.into_iter().map(|i| (i.id, i.name)).collect()))
}

/// Meilleure correspondance ; rien plutôt qu'un autre jeu.
fn best(name: &str, items: Vec<(u64, String)>) -> Option<(u64, String)> {
    let key = |s: &str| norm(s).chars().filter(|c| c.is_alphanumeric()).collect::<String>();
    let wanted = key(name);
    let exact = items.iter().position(|(_, n)| key(n) == wanted);
    let i = exact.or_else(|| items.iter().position(|(_, n)| !wanted.is_empty() && key(n).contains(&wanted)))?;
    items.into_iter().nth(i)
}

// ---------------- Lire les notes ----------------

/// Balises de Steam (BBCode) vers des lignes simples : « ## titre », « - point ».
fn plain(text: &str) -> Vec<String> {
    let mut out = String::new();
    let mut rest = text;
    let mut skip_until: Option<&str> = None;
    while let Some(i) = rest.find('[') {
        let escaped = rest[..i].ends_with('\\');
        if skip_until.is_none() {
            out.push_str(rest[..i].trim_end_matches('\\'));
        }
        rest = &rest[i + 1..];
        let end = rest.find(']');
        let tag = end.map(|e| rest[..e].to_ascii_lowercase()).unwrap_or_default();
        let name = tag.split(['=', ' ']).next().unwrap_or("").to_string();
        let known = !escaped
            && matches!(
                name.trim_start_matches('/'),
                "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "b" | "i" | "u" | "s" | "strike" | "p" | "br" | "hr" | "list" | "olist" | "*" | "url" | "img"
                    | "table" | "tr" | "td" | "th" | "quote" | "code" | "expand" | "previewyoutube" | "video" | "carousel" | "noparse" | "spoiler" | "dynamiclink"
            );
        if !known {
            if skip_until.is_none() {
                out.push('[');
            }
            continue;
        }
        rest = &rest[end.unwrap() + 1..];
        if let Some(s) = skip_until {
            if name == s {
                skip_until = None;
            }
            continue;
        }
        match name.as_str() {
            "img" => skip_until = Some("/img"),
            "previewyoutube" => skip_until = Some("/previewyoutube"),
            "video" => skip_until = Some("/video"),
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => out.push_str("\n## "),
            "*" => out.push_str("\n- "),
            n if n.starts_with("/h") || matches!(n, "p" | "/p" | "br" | "hr" | "/list" | "/olist" | "/tr" | "/quote" | "/expand") => out.push('\n'),
            "/td" | "/th" => out.push_str("  "),
            _ => {}
        }
    }
    if skip_until.is_none() {
        out.push_str(rest);
    }
    let mut lines: Vec<String> = vec![];
    for l in out.lines() {
        let l = l.split_whitespace().filter(|w| !w.starts_with("{STEAM_CLAN")).collect::<Vec<_>>().join(" ");
        let l = l.strip_prefix("• ").map(|r| format!("- {r}")).unwrap_or(l);
        // Une puce suivie d'un paragraphe : on les recolle.
        if lines.last().map(|p| p == "-").unwrap_or(false) && !l.is_empty() {
            *lines.last_mut().unwrap() = format!("- {}", l.trim_start_matches("- "));
        } else if !l.is_empty() && l != "##" {
            lines.push(l);
        }
    }
    lines.retain(|l| l != "-");
    lines
}

fn is_patch(n: &News) -> bool {
    let t = norm(&n.title);
    n.tags.iter().any(|t| t == "patchnotes")
        || ["patch", "update", "notes", "hotfix", "balance", "mise a jour", "version", "changelog"].iter().any(|k| t.contains(k))
}

fn mentions(line: &str, subject: &str) -> bool {
    let words = |s: &str| format!(" {} ", norm(s).split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" "));
    let s = words(subject);
    s.trim().len() > 1 && words(line).contains(&s)
}

fn is_title(l: &str) -> bool {
    l.starts_with("## ") || (!l.starts_with("- ") && l.chars().count() <= 60 && !l.ends_with(['.', '!', '?']))
}

/// Passages sur un personnage : sa section entière s'il en a une, sinon les lignes qui le citent.
fn about(lines: &[String], subject: &str) -> Option<String> {
    let mut out: Vec<&str> = vec![];
    let mut i = 0;
    while i < lines.len() {
        if !mentions(&lines[i], subject) {
            i += 1;
            continue;
        }
        out.push(&lines[i]);
        let section = is_title(&lines[i]);
        i += 1;
        if section {
            let mut points = false;
            while i < lines.len() && !lines[i].starts_with("## ") && !(points && !lines[i].starts_with("- ")) {
                points |= lines[i].starts_with("- ");
                out.push(&lines[i]);
                i += 1;
            }
        }
    }
    (!out.is_empty()).then(|| cut(&out))
}

/// Sans personnage précis : la partie équilibrage si on la trouve, sinon le début.
fn overview(lines: &[String]) -> String {
    let keys = ["balance", "buff", "nerf", "hero", "champion", "character", "agent", "weapon", "equilibrage", "heros", "arme"];
    let start = lines.iter().position(|l| is_title(l) && keys.iter().any(|k| norm(l).contains(k))).unwrap_or(0);
    cut(&lines[start..].iter().map(String::as_str).collect::<Vec<_>>())
}

fn cut(lines: &[&str]) -> String {
    let mut out = String::new();
    for l in lines {
        let l = l.trim_start_matches("## ");
        if out.chars().count() + l.chars().count() > MAX_EXCERPT {
            if out.is_empty() {
                out = l.chars().take(MAX_EXCERPT).collect();
            }
            out.push_str("\n…");
            break;
        }
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(l);
    }
    out
}

fn answer(game: &str, news: &[News], subject: Option<&str>) -> Block {
    let title = format!("{TITLE}, {game}");
    let patches: Vec<&News> = news.iter().filter(|n| is_patch(n)).collect();
    let when = |n: &News| DateTime::from_timestamp(n.date, 0).map(|d| date(d.with_timezone(&Local).date_naive())).unwrap_or_default();
    let Some(latest) = patches.first() else {
        return Block::missing(title, format!("Steam ne publie pas de notes de mise à jour récentes pour {game}."));
    };
    let mut b = Block::new(title);
    let source = match subject {
        None => {
            b.excerpt = Some(overview(&plain(&latest.contents)));
            b.headline = format!("Dernières notes de {game} : « {} », du {}.", latest.title, when(latest));
            latest
        }
        Some(s) => match patches.iter().find_map(|n| about(&plain(&n.contents), s).map(|e| (n, e))) {
            Some((n, e)) => {
                b.excerpt = Some(e);
                b.headline = format!("Dernière mention de « {s} » dans {game} : « {} », du {}.", n.title, when(n));
                n
            }
            None => {
                b.headline = format!("Rien sur « {s} » dans les dernières notes de {game} publiées sur Steam (je suis remonté jusqu'au {}).", when(patches.last().unwrap()));
                latest
            }
        },
    };
    b.link = Some(source.url.clone()).filter(|u| u.starts_with("https://"));
    b
}

pub async fn patch_notes(app: &AppHandle, game: Option<String>, subject: Option<String>) -> AppResult<Block> {
    // Jeu en cours, sinon le dernier joué ; un autre jeu si la question le nomme.
    let recent = games::active(app).or(games::between(&app.state::<Db>(), 0, i64::MAX)?.into_iter().next());
    let known = recent.filter(|s| game.as_ref().map(|g| norm(&s.name).contains(&norm(g)) || norm(g).contains(&norm(&s.name))).unwrap_or(true));
    let Some(name) = known.as_ref().map(|s| s.name.clone()).or(game) else {
        return Ok(Block::missing(TITLE, "De quel jeu parlez-vous ? Je n'ai encore enregistré aucune partie."));
    };
    let title = format!("{TITLE}, {name}");
    let found = match known.and_then(|s| installed(&s.path)) {
        Some(f) => Ok(Some(f)),
        None => search(&name).await,
    };
    let (id, name) = match found {
        Ok(Some(f)) => f,
        Ok(None) => return Ok(Block::missing(title, format!("{name} n'est pas sur Steam : je n'ai pas encore d'autre source pour ses notes de mise à jour."))),
        Err(e) => return Ok(Block::missing(title, format!("Je n'arrive pas à joindre Steam ({e})."))),
    };
    #[derive(Deserialize)]
    struct Reply {
        appnews: AppNews,
    }
    #[derive(Deserialize)]
    struct AppNews {
        #[serde(default)]
        newsitems: Vec<News>,
    }
    let reply = async {
        let r = client()?
            .get(NEWS)
            .query(&[("appid", id.to_string().as_str()), ("count", "30"), ("maxlength", "0"), ("feeds", "steam_community_announcements")])
            .send()
            .await?
            .error_for_status()?;
        Ok::<Reply, crate::error::AppError>(r.json().await?)
    };
    Ok(match reply.await {
        Ok(r) => answer(&name, &r.appnews.newsitems, subject.as_deref()),
        Err(e) => Block::missing(title, format!("Je n'arrive pas à joindre Steam ({e}).")),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const PATCH: &str = "[img]{STEAM_CLAN_IMAGE}/1/a.png[/img][h1]Version 5.5 Balance[/h1]\n[p]Hello Hela mains.[/p][h2]Vanguard[/h2][b]Thor[/b]\n[list][*]Health 525 -> 550[/list][h2]Duelist[/h2]\n[b]Hela[/b]\n[list][*][p]Damage reduced from 75 to 70.[/p][/*][*]Range increased to 40m.[/list]\n[b]Luna Snow[/b]\n[list][*]Healing 60 \\[was 55][/list]";

    fn news(title: &str, contents: &str, date: i64) -> News {
        News { title: title.into(), url: "https://store.steampowered.com/news/1".into(), contents: contents.into(), date, tags: vec![] }
    }

    #[test]
    fn extracts_a_character() {
        let lines = plain(PATCH);
        assert!(!lines.iter().any(|l| l.contains("STEAM_CLAN") || l.contains("[b]")), "{lines:?}");
        assert_eq!(about(&lines, "luna snow").as_deref(), Some("Luna Snow\n- Healing 60 [was 55]"));
        let hela = about(&lines, "Hela").unwrap();
        assert!(hela.contains("- Damage reduced from 75 to 70.\n- Range increased to 40m.") && !hela.contains("Healing"), "{hela}");
        assert_eq!(about(&lines, "Hel"), None);
    }

    #[test]
    fn walks_back_through_patches() {
        let list = [news("Holiday sale!", "Hela skin", 1_766_000_000), news("Patch Notes 5.6", "[b]Thor[/b][list][*]Fixed[/list]", 1_765_900_000), news("Patch Notes 5.5", PATCH, 1_765_000_000)];
        let b = answer("Marvel Rivals", &list, Some("Hela"));
        assert!(b.headline.contains("« Patch Notes 5.5 »"), "{}", b.headline);
        assert!(answer("Marvel Rivals", &list, None).headline.contains("Patch Notes 5.6"));
        let none = answer("Marvel Rivals", &list, Some("Storm"));
        assert!(none.excerpt.is_none() && none.headline.starts_with("Rien sur « Storm »"));
        assert!(answer("X", &list[..1], None).headline.contains("ne publie pas"));
    }

    #[test]
    fn identifies_games() {
        let dir = std::env::temp_dir().join(format!("pulse-steam-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("appmanifest_2767030.acf"), "\"AppState\"\n{\n\t\"appid\"\t\t\"2767030\"\n\t\"name\"\t\t\"Marvel Rivals\"\n\t\"installdir\"\t\t\"MarvelRivals\"\n}\n").unwrap();
        assert_eq!(manifest(&dir, "marvelrivals"), Some((2767030, "Marvel Rivals".into())));
        assert_eq!(manifest(&dir, "Autre"), None);
        let _ = std::fs::remove_dir_all(dir);
        let items = || vec![(1, "Hades".to_string()), (2, "Hades II".to_string())];
        assert_eq!(best("hades ii", items()).unwrap().0, 2);
        assert_eq!(best("Valorant", items()), None);
    }
}
