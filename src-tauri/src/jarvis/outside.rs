//! Ce que Jarvis va chercher hors du PC, sans Claude : l'actualité, la météo, et de quoi expliquer le monde.
//!
//! Sources ouvertes, sans compte ni clé : flux de la presse, Open-Meteo, Wikipédia.
//! Seul le sujet de la question part (un nom, une ville). Jamais la phrase, jamais les données de Pulse : un mot lu
//! dans le tableau de bord et absent de la question est retiré avant l'envoi (`safe`).
use super::claude::Source;
use super::facts::{number, Block};
use super::intent::{self, has, Call, MONTH_LABELS};
use super::JarvisState;
use crate::{
    db::Db,
    error::{AppError, AppResult},
    finance::norm,
    settings,
};
use chrono::{DateTime, Datelike, Duration as Days, Local, NaiveDate, NaiveDateTime, Timelike, Utc};
use parking_lot::Mutex;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager};

pub const NEWS: &str = "actualites";
pub const WEATHER: &str = "meteo";
pub const WIKI: &str = "encyclopedie";
const CONFIG: &str = "jarvis.outside";
/// Titres donnés à la fois : au-delà, on n'écoute plus.
const PAGE: usize = 4;
const ASK_CITY: &str = "Vous êtes dans quelle ville ?";

pub fn is(name: &str) -> bool {
    matches!(name, NEWS | WEATHER | WIKI)
}

/// Réponse que Pulse donne lui-même, tout de suite : l'IA n'y ajouterait que de l'attente.
pub fn direct(c: &Call) -> bool {
    c.name == WEATHER || (c.name == NEWS && c.args.get("sujet").is_none() && matches!(c.args["numero"].as_str(), None | Some("suite")))
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Place {
    pub name: String,
    pub region: String,
    pub lat: f64,
    pub lon: f64,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Config {
    pub enabled: bool,
    /// Ville de la météo, quand la question n'en donne pas.
    pub place: Option<Place>,
}
impl Default for Config {
    fn default() -> Self {
        Config { enabled: true, place: None }
    }
}

pub fn config(db: &Db) -> Config {
    settings::get_raw(db, CONFIG).ok().flatten().and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default()
}
fn save(db: &Db, c: &Config) -> AppResult<()> {
    settings::set_raw(db, CONFIG, &serde_json::to_value(c).unwrap_or_default())
}

/// En mémoire seulement, le temps de la conversation.
#[derive(Default)]
pub struct Memory {
    cache: Mutex<HashMap<String, (Instant, String)>>,
    /// Derniers titres donnés, pour « le deuxième ».
    list: Mutex<(Vec<News>, usize, String)>,
    /// Question en cours, et ce que Jarvis a lu dans Pulse depuis le début de la conversation.
    question: Mutex<String>,
    private: Mutex<String>,
    /// Météo demandée sans ville : la prochaine phrase la donne.
    asked: Mutex<Option<Call>>,
}

impl Memory {
    pub fn forget(&self) {
        *self.list.lock() = Default::default();
        self.private.lock().clear();
        *self.asked.lock() = None;
    }
    pub fn listen(&self, question: &str) {
        *self.question.lock() = question.into();
    }
    /// Données personnelles consultées : leurs mots ne sortiront pas.
    pub fn keep_in(&self, text: &str) {
        let mut p = self.private.lock();
        p.push_str(text);
        // Une conversation très longue ne doit pas grossir sans fin.
        if p.len() > 200_000 {
            let from = (p.len() - 100_000..p.len()).find(|i| p.is_char_boundary(*i)).unwrap_or(0);
            *p = p[from..].to_string();
        }
    }
    fn safe(&self, subject: &str) -> Option<String> {
        safe(subject, &self.question.lock(), &self.private.lock())
    }
}

/// Le sujet, sans les mots qui viennent des données de Pulse et que la question ne contient pas.
fn safe(subject: &str, question: &str, private: &str) -> Option<String> {
    let words = |s: &str| norm(s).split(|c: char| !c.is_alphanumeric()).filter(|w| w.len() > 3 || w.chars().any(|c| c.is_ascii_digit())).map(String::from).collect::<HashSet<_>>();
    let (asked, known) = (words(question), words(private));
    let kept: Vec<&str> = subject.split_whitespace().filter(|w| words(w).iter().all(|x| asked.contains(x) || !known.contains(x))).take(10).collect();
    let s = kept.join(" ").chars().filter(|c| !c.is_control()).take(100).collect::<String>();
    (s.chars().filter(|c| c.is_alphanumeric()).count() > 1).then_some(s)
}

// ---------------- Réseau ----------------

fn client() -> AppResult<reqwest::Client> {
    Ok(reqwest::Client::builder().user_agent("Pulse-Dashboard/1 (application de bureau)").connect_timeout(Duration::from_secs(5)).timeout(Duration::from_secs(10)).build()?)
}

async fn fetch(m: &Memory, url: &str, query: &[(&str, &str)], keep: Duration) -> AppResult<String> {
    let url = if query.is_empty() { reqwest::Url::parse(url) } else { reqwest::Url::parse_with_params(url, query) }.map_err(|_| AppError::msg("adresse invalide"))?;
    if let Some((at, body)) = m.cache.lock().get(url.as_str()) {
        if at.elapsed() < keep {
            return Ok(body.clone());
        }
    }
    let mut r = client()?.get(url.clone()).send().await?.error_for_status()?;
    let mut body: Vec<u8> = vec![];
    while let Some(c) = r.chunk().await? {
        body.extend_from_slice(&c);
        if body.len() > 4_000_000 {
            break;
        }
    }
    let text = String::from_utf8_lossy(&body).into_owned();
    let mut cache = m.cache.lock();
    if cache.len() > 40 {
        cache.clear();
    }
    cache.insert(url.to_string(), (Instant::now(), text.clone()));
    Ok(text)
}

macro_rules! re {
    ($name:ident, $pattern:expr) => {
        static $name: LazyLock<Regex> = LazyLock::new(|| Regex::new($pattern).expect("motif valide"));
    };
}

fn entities(s: &str) -> String {
    re!(E, r"&(#[xX]?[0-9a-fA-F]+|[a-zA-Z]+);");
    E.replace_all(s, |c: &regex::Captures| {
        let k = &c[1];
        if let Some(n) = k.strip_prefix('#') {
            let v = n.strip_prefix(['x', 'X']).map(|h| u32::from_str_radix(h, 16)).unwrap_or_else(|| n.parse());
            return v.ok().and_then(char::from_u32).map(String::from).unwrap_or_default();
        }
        const NAMED: &[(&str, &str)] = &[
            ("amp", "&"), ("lt", "<"), ("gt", ">"), ("quot", "\""), ("apos", "'"), ("nbsp", " "), ("rsquo", "'"), ("lsquo", "'"), ("laquo", "«"), ("raquo", "»"), ("ldquo", "«"),
            ("rdquo", "»"), ("hellip", "…"), ("ndash", "–"), ("mdash", "—"), ("eacute", "é"), ("egrave", "è"), ("ecirc", "ê"), ("agrave", "à"), ("acirc", "â"), ("ccedil", "ç"),
            ("ocirc", "ô"), ("ucirc", "û"), ("ugrave", "ù"), ("icirc", "î"), ("iuml", "ï"), ("euml", "ë"), ("Eacute", "É"), ("Agrave", "À"), ("euro", "€"), ("deg", "°"), ("oelig", "œ"),
        ];
        NAMED.iter().find(|(n, _)| *n == k).map(|(_, v)| v.to_string()).unwrap_or_else(|| c[0].to_string())
    })
    .into_owned()
}

/// Texte simple d'un morceau de page ou de flux.
fn plain(s: &str) -> String {
    re!(TAGS, r"(?s)<!--.*?-->|<[^>]*>");
    let s = entities(&s.replace("<![CDATA[", "").replace("]]>", ""));
    // Les drapeaux et dessins des journaux ne se lisent pas à voix haute.
    entities(&TAGS.replace_all(&s, " ")).replace(super::is_emoji, " ").split_whitespace().collect::<Vec<_>>().join(" ").replace(" ,", ",").replace(" .", ".")
}

/// Coupe à la fin d'une phrase.
fn cut(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.into();
    }
    let head: String = s.chars().take(max).collect();
    match head.rfind(['.', '!', '?']).filter(|i| *i > head.len() / 3) {
        Some(i) => head[..=i].into(),
        None => format!("{}…", head.rsplit_once(' ').map(|x| x.0).unwrap_or(&head)),
    }
}

// ---------------- Actualité ----------------

#[derive(Clone, Debug, Default, PartialEq)]
pub struct News {
    title: String,
    summary: String,
    url: String,
    source: String,
    at: Option<DateTime<Utc>>,
}

struct Section {
    key: &'static str,
    label: &'static str,
    words: &'static [&'static str],
    feeds: &'static [&'static str],
}

macro_rules! google {
    ($t:literal) => {
        concat!("https://news.google.com/rss/headlines/section/topic/", $t, "?hl=fr&gl=FR&ceid=FR:fr")
    };
}
const SECTIONS: &[Section] = &[
    Section { key: "une", label: "à la une", words: &[], feeds: &["https://www.franceinfo.fr/titres.rss", "https://www.france24.com/fr/rss", "https://news.google.com/rss?hl=fr&gl=FR&ceid=FR:fr"] },
    Section { key: "france", label: "en France", words: &["france", "francaise", "francaises", "nationale", "nationales"], feeds: &["https://www.franceinfo.fr/france.rss", "https://www.france24.com/fr/france/rss", google!("NATION")] },
    Section { key: "monde", label: "dans le monde", words: &["monde", "mondiale", "mondiales", "international", "internationale", "internationales", "etranger", "planete"], feeds: &["https://www.franceinfo.fr/monde.rss", "https://www.rfi.fr/fr/monde/rss", google!("WORLD")] },
    Section { key: "sport", label: "en sport", words: &["sport", "sports", "sportive", "sportives", "foot", "football", "rugby", "tennis"], feeds: &["https://www.franceinfo.fr/sports.rss", "https://www.france24.com/fr/sports/rss", google!("SPORTS")] },
    Section { key: "economie", label: "en économie", words: &["economie", "economique", "economiques", "bourse", "entreprises"], feeds: &["https://www.franceinfo.fr/economie.rss", "https://www.france24.com/fr/éco-tech/rss", google!("BUSINESS")] },
    Section { key: "politique", label: "en politique", words: &["politique", "politiques", "gouvernement"], feeds: &["https://www.franceinfo.fr/politique.rss", "https://www.lemonde.fr/politique/rss_full.xml"] },
    Section { key: "tech", label: "côté tech", words: &["tech", "technologie", "technologies", "high-tech", "numerique", "informatique"], feeds: &["https://www.lemonde.fr/pixels/rss_full.xml", "https://www.franceinfo.fr/internet.rss", google!("TECHNOLOGY")] },
    Section { key: "sciences", label: "en sciences", words: &["science", "sciences", "scientifique", "scientifiques", "espace"], feeds: &["https://www.franceinfo.fr/sciences.rss", "https://www.lemonde.fr/sciences/rss_full.xml", google!("SCIENCE")] },
    Section { key: "sante", label: "côté santé", words: &["sante", "medicale", "medicales"], feeds: &["https://www.franceinfo.fr/sante.rss", google!("HEALTH")] },
    Section { key: "culture", label: "côté culture", words: &["culture", "culturelle", "cinema", "musique", "series", "films"], feeds: &["https://www.franceinfo.fr/culture.rss", google!("ENTERTAINMENT")] },
];

fn tag<'a>(item: &'a str, name: &str) -> Option<&'a str> {
    let mut from = 0;
    loop {
        let a = from + item[from..].find(&format!("<{name}"))?;
        let rest = &item[a + 1 + name.len()..];
        if rest.starts_with(['>', ' ', '\n', '\r', '\t']) {
            let body = &rest[rest.find('>')? + 1..];
            return body.find(&format!("</{name}>")).map(|e| &body[..e]);
        }
        from = a + 1;
    }
}

fn feed(xml: &str) -> Vec<News> {
    // « DIRECT. », « VRAI OU FAUX. » : l'étiquette du journal, pas l'information.
    re!(LABEL, r"^(?:\p{Lu}[\p{Lu}\d '’-]{2,34})\s?[.:|]\s+");
    let site = entities(&plain(tag(xml, "title").unwrap_or("")));
    xml.split("<item").skip(1).filter_map(|i| {
        let i = i.split("</item>").next()?;
        let mut title = plain(tag(i, "title")?);
        let named = tag(i, "source").map(plain).filter(|s| !s.is_empty());
        if let Some(s) = &named {
            title = title.strip_suffix(&format!(" - {s}")).unwrap_or(&title).to_string();
        }
        let title = LABEL.replace(&title, "").trim().to_string();
        let title = title.chars().next().map(|c| c.to_uppercase().collect::<String>() + &title[c.len_utf8()..])?;
        let summary = plain(tag(i, "description").unwrap_or(""));
        Some(News {
            // Chez Google, le résumé ne fait que répéter des titres.
            summary: if named.is_some() || norm(&summary) == norm(&title) { String::new() } else { cut(&summary, 420) },
            url: plain(tag(i, "link").unwrap_or("")),
            source: named.unwrap_or_else(|| site.split([' ', '-', '|', ':']).next().unwrap_or("").to_string()),
            at: tag(i, "pubDate").and_then(|d| DateTime::parse_from_rfc2822(plain(d).trim()).ok()).map(|d| d.with_timezone(&Utc)),
            title,
        })
    })
    .take(40)
    .collect()
}

/// Les titres frais d'abord ; un flux qui s'est arrêté ne sert plus.
fn fresh(mut list: Vec<News>, now: DateTime<Utc>, days: i64) -> Vec<News> {
    list.retain(|n| n.title.chars().count() > 12 && n.at.map(|t| now - t < Days::days(days)).unwrap_or(true));
    let mut seen = HashSet::new();
    list.retain(|n| seen.insert(norm(&n.title)));
    list
}

async fn section(m: &Memory, s: &Section) -> AppResult<Vec<News>> {
    let mut last = AppError::msg("aucun titre récent");
    for f in s.feeds {
        match fetch(m, f, &[], Duration::from_secs(600)).await {
            Ok(x) => {
                let l = fresh(feed(&x), Utc::now(), 3);
                if l.len() >= 3 {
                    return Ok(l);
                }
            }
            Err(e) => last = e,
        }
    }
    Err(last)
}

fn sentence(t: &str) -> String {
    let t = t.trim();
    if t.ends_with(['.', '!', '?', '…']) { t.into() } else { format!("{t}.") }
}

fn page(list: &[News], from: usize, label: &str) -> Block {
    let mut b = Block::new(format!("Actualité {label}"));
    let some = &list[from.min(list.len())..(from + PAGE).min(list.len())];
    if some.is_empty() {
        b.headline = "Je n'ai pas d'autre titre pour l'instant.".into();
        return b;
    }
    let said = some.iter().map(|n| sentence(&n.title)).collect::<Vec<_>>().join(" ");
    b.headline = if from == 0 { format!("{} : {said}", super::tools::capital(label)) } else { format!("Ensuite : {said}") };
    b.excerpt = Some(some.iter().enumerate().map(|(i, n)| format!("{}. {}{}", i + 1, n.title, if n.summary.is_empty() { String::new() } else { format!("\n{}", n.summary) })).collect::<Vec<_>>().join("\n\n"));
    b.sources = some.iter().filter_map(source).collect();
    b
}

fn source(n: &News) -> Option<Source> {
    n.url.starts_with("https://").then(|| Source { title: if n.source.is_empty() { n.title.clone() } else { format!("{} : {}", n.source, n.title) }, url: n.url.clone() })
}

/// Le texte d'un article, tel que son site le publie.
fn article(html: &str) -> Option<String> {
    re!(P, r"(?s)<p\b[^>]*>(.*?)</p>");
    if let Some(i) = html.find("\"articleBody\"") {
        let rest = html[i + 13..].trim_start().trim_start_matches(':').trim_start();
        if let Some(Ok(t)) = serde_json::Deserializer::from_str(rest).into_iter::<String>().next() {
            let t = plain(&t);
            if t.chars().count() > 200 {
                return Some(cut(&t, 1800));
            }
        }
    }
    let body = html.find("<article").map(|a| &html[a..html[a..].find("</article>").map(|e| a + e).unwrap_or(html.len())]).unwrap_or(html);
    let t = P.captures_iter(body).map(|c| plain(&c[1])).filter(|p| p.chars().count() > 70 && !norm(p).contains("cookie")).take(12).collect::<Vec<_>>().join(" ");
    (t.chars().count() > 200).then(|| cut(&t, 1800))
}

async fn tell(m: &Memory, n: &News) -> Block {
    let mut b = Block::new(format!("Actualité : {}", n.title));
    // Les liens de Google mènent à une page vide pour un programme.
    let text = if n.url.starts_with("https://") && !n.url.contains("news.google.com") { fetch(m, &n.url, &[], Duration::from_secs(3600)).await.ok().and_then(|h| article(&h)) } else { None };
    b.headline = if n.summary.is_empty() { sentence(&n.title) } else { format!("{} {}", sentence(&n.title), super::facts::brief(&n.summary, 2)) };
    b.excerpt = text.or_else(|| Some(n.summary.clone())).filter(|t| !t.is_empty());
    b.link = Some(n.url.clone()).filter(|u| u.starts_with("https://"));
    b.sources = source(n).into_iter().collect();
    b
}

/// Titre qui parle le mieux de ce sujet.
fn matching<'a>(list: &'a [News], subject: &str) -> Option<&'a News> {
    let words: Vec<String> = norm(subject).split(|c: char| !c.is_alphanumeric()).filter(|w| w.len() > 2).map(String::from).collect();
    let score = |n: &News| {
        let t = format!(" {} ", norm(&format!("{} {}", n.title, n.summary)).split(|c: char| !c.is_alphanumeric()).collect::<Vec<_>>().join(" "));
        words.iter().filter(|w| t.contains(&format!(" {w} "))).count()
    };
    (!words.is_empty()).then(|| list.iter().find(|n| score(n) == words.len())).flatten()
}

async fn news(m: &Memory, wanted: Option<String>, subject: Option<String>, nth: Option<String>) -> Block {
    let offline = |e: AppError| {
        log::warn!("actualité : {e}");
        Block::missing("Actualité", "Je n'arrive pas à joindre les sites d'information, là.")
    };
    if let Some(n) = nth {
        let (list, from, label) = m.list.lock().clone();
        if n == "suite" {
            m.list.lock().1 = from + PAGE;
            return page(&list, from + PAGE, &label);
        }
        let i = n.parse::<usize>().unwrap_or(1).max(1) - 1;
        return match list.get(from + i) {
            Some(n) => tell(m, &n.clone()).await,
            None => Block::missing("Actualité", "Je n'ai pas ce titre-là. Demandez-moi d'abord les actualités."),
        };
    }
    let by_word = |s: &str| {
        let p = intent::padded(s);
        SECTIONS.iter().find(|x| x.key == p.trim() || has(&p, x.words))
    };
    let chosen = wanted.as_deref().and_then(by_word).or_else(|| subject.as_deref().filter(|s| s.split_whitespace().count() == 1).and_then(by_word));
    if let (None, Some(s)) = (chosen, &subject) {
        let known = m.list.lock().0.clone();
        if let Some(n) = matching(&known, s) {
            return tell(m, n).await;
        }
        let Some(s) = m.safe(s) else { return Block::missing("Actualité", "Sur quel sujet ?") };
        let q = format!("{s} when:7d");
        let r = fetch(m, "https://news.google.com/rss/search", &[("q", &q), ("hl", "fr"), ("gl", "FR"), ("ceid", "FR:fr")], Duration::from_secs(600)).await;
        let list = match r {
            Ok(x) => fresh(feed(&x), Utc::now(), 8),
            Err(e) => return offline(e),
        };
        if list.is_empty() {
            return Block::missing(format!("Actualité : {s}"), format!("Je ne trouve rien de récent sur « {s} »."));
        }
        let label = format!("sur « {s} »");
        *m.list.lock() = (list.clone(), 0, label.clone());
        return page(&list, 0, &label);
    }
    let s = chosen.unwrap_or(&SECTIONS[0]);
    match section(m, s).await {
        Ok(list) => {
            *m.list.lock() = (list.clone(), 0, s.label.into());
            page(&list, 0, s.label)
        }
        Err(e) => offline(e),
    }
}

// ---------------- Météo ----------------

async fn locate(m: &Memory, city: &str) -> AppResult<Option<Place>> {
    let x = fetch(m, "https://geocoding-api.open-meteo.com/v1/search", &[("name", city), ("count", "10"), ("language", "fr"), ("format", "json")], Duration::from_secs(86_400)).await?;
    Ok(best_place(city, &serde_json::from_str(&x).unwrap_or_default()))
}

fn best_place(city: &str, v: &Value) -> Option<Place> {
    let all: Vec<&Value> = v["results"].as_array()?.iter().collect();
    let same: Vec<&&Value> = all.iter().filter(|r| r["name"].as_str().map(|n| norm(n) == norm(city)).unwrap_or(false)).collect();
    let r = same.into_iter().max_by_key(|r| r["population"].as_u64().unwrap_or(0)).or(all.first())?;
    let s = |k: &str| r[k].as_str().unwrap_or("").to_string();
    let region = [s("admin1"), s("country")].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join(", ");
    Some(Place { name: s("name"), region, lat: r["latitude"].as_f64()?, lon: r["longitude"].as_f64()? })
}

fn sky(code: i64) -> &'static str {
    match code {
        0 => "ciel dégagé",
        1 => "ciel plutôt dégagé",
        2 => "quelques nuages",
        3 => "ciel couvert",
        45 | 48 => "brouillard",
        51..=55 => "bruine",
        56 | 57 | 66 | 67 => "pluie verglaçante",
        61 => "petite pluie",
        63 => "pluie",
        65 => "forte pluie",
        71 => "un peu de neige",
        73 | 77 => "neige",
        75 => "fortes chutes de neige",
        80 | 81 => "averses",
        82 => "fortes averses",
        85 | 86 => "averses de neige",
        95 => "orages",
        96 | 99 => "orages et grêle",
        _ => "temps variable",
    }
}

const DAYS: [&str; 7] = ["lundi", "mardi", "mercredi", "jeudi", "vendredi", "samedi", "dimanche"];

/// Jours demandés, du premier au dernier. `None` : maintenant.
fn days(key: &str, today: NaiveDate) -> Option<(NaiveDate, NaiveDate)> {
    let k = norm(key).replace(['-', '_', '\''], " ");
    let k = k.trim();
    let next = |n: usize| today + Days::days((n as i64 - today.weekday().num_days_from_monday() as i64).rem_euclid(7));
    let one = |d: NaiveDate| Some((d, d));
    if k.contains("apres demain") {
        return one(today + Days::days(2));
    }
    if k.contains("demain") {
        return one(today + Days::days(1));
    }
    if k.contains("week") {
        let s = if today.weekday().num_days_from_monday() == 6 { today } else { next(5) };
        return Some((s, if s == today && today.weekday().num_days_from_monday() == 6 { s } else { s + Days::days(1) }));
    }
    if k.contains("semaine") || k.contains("7 jours") || k.contains("prochains jours") {
        return Some((today, today + Days::days(6)));
    }
    if let Some(i) = DAYS.iter().position(|d| k.split(' ').any(|w| w == *d)) {
        return one(next(i));
    }
    None
}

fn forecast(place: &str, v: &Value, when: Option<(NaiveDate, NaiveDate)>, question: &str, now: NaiveDateTime) -> Option<Block> {
    let f = |v: &Value| v.as_f64();
    let deg = |x: f64| format!("{}\u{a0}°C", number(x.round(), 0));
    let list = |k: &str, sub: &str| v[k][sub].as_array().cloned().unwrap_or_default();
    let (dates, codes, lows, highs, rains) = (list("daily", "time"), list("daily", "weather_code"), list("daily", "temperature_2m_min"), list("daily", "temperature_2m_max"), list("daily", "precipitation_probability_max"));
    let (hours, hrain, hcode) = (list("hourly", "time"), list("hourly", "precipitation_probability"), list("hourly", "weather_code"));
    let day = |d: NaiveDate| -> Option<(i64, f64, f64, i64)> {
        let i = dates.iter().position(|x| x.as_str() == Some(&d.to_string()))?;
        Some((codes.get(i)?.as_i64()?, f(lows.get(i)?)?, f(highs.get(i)?)?, rains.get(i).and_then(f).unwrap_or(0.0) as i64))
    };
    let today = now.date();
    // Risque le plus fort, à partir de maintenant, avec le moment de la journée où il tombe.
    let wet = |d: NaiveDate| -> (i64, &'static str) {
        let mut top = (0, "");
        for (i, h) in hours.iter().enumerate() {
            let Some(t) = h.as_str().and_then(|h| NaiveDateTime::parse_from_str(h, "%Y-%m-%dT%H:%M").ok()) else { continue };
            let p = hrain.get(i).and_then(f).unwrap_or(0.0) as i64;
            if t.date() == d && t + Days::hours(1) > now && p > top.0 {
                top = (p, match t.hour() { 0..=5 => "la nuit", 6..=11 => "le matin", 12..=17 => "l'après-midi", _ => "le soir" });
            }
        }
        top
    };
    let snow = |c: i64| matches!(c, 71..=77 | 85 | 86);
    let name = |d: NaiveDate| match (d - today).num_days() {
        0 => "aujourd'hui".to_string(),
        1 => "demain".into(),
        _ => DAYS[d.weekday().num_days_from_monday() as usize].into(),
    };
    let (from, to) = when.unwrap_or((today, today));
    let mut b = Block::new(format!("Météo à {place}"));
    let mut d = from;
    let mut all = vec![];
    while d <= to {
        if let Some((c, lo, hi, p)) = day(d) {
            b.line(super::tools::capital(&name(d)), format!("{}, de {} à {}, {p}\u{a0}% de risque de pluie", sky(c), number(lo.round(), 0), deg(hi)));
            all.push((d, c, lo, hi, p));
        }
        d += Days::days(1);
    }
    let first = *all.first()?;
    let span = |lo: f64, hi: f64| if lo.round() == hi.round() { format!("autour de {}", deg(hi)) } else { format!("entre {} et {}", number(lo.round(), 0), deg(hi)) };
    let q = format!(" {} ", norm(question).replace(['\'', '’', '-', '?', '.', ','], " "));
    let rain_asked = has(&q, &["pleuvoir", "pleut", "pluie", "pleuvra", "parapluie", "averse", "averses"]);
    let snow_asked = has(&q, &["neige", "neiger", "neigera"]);
    let mut said = vec![];
    if all.len() == 1 {
        let (d, c, lo, hi, p) = first;
        let (top, part) = wet(d);
        let p = if d == today { top } else { p.max(top) };
        if rain_asked {
            let part = if p >= 30 && !part.is_empty() { format!(", surtout {part}") } else { String::new() };
            said.push(match p {
                60.. => format!("Oui, sans doute : {p}\u{a0}% de risque de pluie {} à {place}{part}.", name(d)),
                30..=59 => format!("C'est possible : {p}\u{a0}% de risque de pluie {} à {place}{part}.", name(d)),
                _ => format!("A priori non, {} à {place} : {p}\u{a0}% de risque de pluie seulement.", name(d)),
            });
        } else if snow_asked {
            let falls = snow(c) || (d == today && hours.iter().zip(&hcode).any(|(h, c)| h.as_str().map(|h| h.starts_with(&d.to_string())).unwrap_or(false) && c.as_i64().map(snow).unwrap_or(false)));
            said.push(if falls { format!("Oui, de la neige est prévue {} à {place}.", name(d)) } else { format!("Non, pas de neige prévue {} à {place}.", name(d)) });
        }
        if when.is_none() || d == today {
            let cur = &v["current"];
            if let Some(t) = f(&cur["temperature_2m"]) {
                b.line("En ce moment", format!("{}, {}, ressenti {}, vent {}\u{a0}km/h", deg(t), sky(cur["weather_code"].as_i64().unwrap_or(-1)), deg(f(&cur["apparent_temperature"]).unwrap_or(t)), number(f(&cur["wind_speed_10m"]).unwrap_or(0.0), 0)));
                said.push(format!("Il fait {} à {place}, {}.", deg(t), sky(cur["weather_code"].as_i64().unwrap_or(-1))));
            }
            // Le soir, le maximum du jour est derrière nous : demain est plus utile.
            if now.hour() >= 18 && when.is_none() {
                if let Some((c, lo, hi, p)) = day(today + Days::days(1)) {
                    said.push(format!("Demain, {} et {}{}.", span(lo, hi), sky(c), if p >= 50 && !snow(c) { format!(", avec {p}\u{a0}% de risque de pluie") } else { String::new() }));
                }
            } else if !rain_asked && p >= 40 {
                said.push(format!("Aujourd'hui, {}, et {p}\u{a0}% de risque de pluie {part}.", span(lo, hi)));
            } else {
                said.push(format!("Aujourd'hui, {}.", span(lo, hi)));
            }
        } else if rain_asked || snow_asked {
            said.push(format!("Il fera {}.", span(lo, hi)));
        } else {
            said.push(format!("{} à {place}, {} et {}{}.", super::tools::capital(&name(d)), span(lo, hi), sky(c), if p >= 40 && !snow(c) { format!(", avec {p}\u{a0}% de risque de pluie") } else { String::new() }));
        }
    } else if all.len() == 2 {
        let part = |x: &(NaiveDate, i64, f64, f64, i64)| format!("{} et {}{}", span(x.2, x.3), sky(x.1), if x.4 >= 40 && !snow(x.1) { format!(" ({}\u{a0}% de risque de pluie)", x.4) } else { String::new() });
        said.push(format!("{} à {place}, {}. {}, {}.", super::tools::capital(&name(all[0].0)), part(&all[0]), super::tools::capital(&name(all[1].0)), part(&all[1])));
    } else {
        let (lo, hi) = (all.iter().map(|x| x.2).fold(f64::MAX, f64::min), all.iter().map(|x| x.3).fold(f64::MIN, f64::max));
        let rainy: Vec<String> = all.iter().filter(|x| x.4 >= 50).map(|x| name(x.0)).collect();
        let tail = match rainy.len() {
            0 => "sans pluie marquée".to_string(),
            n if n == all.len() => "avec de la pluie tous les jours".into(),
            1 => format!("avec de la pluie {}", rainy[0]),
            n => format!("avec de la pluie {} et {}", rainy[..n - 1].join(", "), rainy[n - 1]),
        };
        said.push(format!("Sur les prochains jours à {place}, {}, {tail}.", span(lo, hi)));
    }
    b.headline = said.join(" ");
    b.link = Some("https://open-meteo.com/".into());
    Some(b)
}

async fn weather(app: &AppHandle, m: &Memory, call: &Call, city: Option<String>, day: Option<String>) -> Block {
    let title = "Météo";
    let offline = |e: AppError| {
        log::warn!("météo : {e}");
        Block::missing(title, "Je n'arrive pas à joindre le service météo, là.")
    };
    let place = match city {
        Some(c) => {
            let Some(c) = m.safe(&c) else { return Block::missing(title, ASK_CITY) };
            match locate(m, &c).await {
                Ok(Some(p)) => p,
                Ok(None) => return Block::missing(title, format!("Je ne trouve pas de ville appelée « {c} ».")),
                Err(e) => return offline(e),
            }
        }
        None => match config(&app.state::<Db>()).place {
            Some(p) => p,
            None => {
                *m.asked.lock() = Some(call.clone());
                return Block::missing(title, ASK_CITY);
            }
        },
    };
    let at = |x: f64| format!("{x:.2}");
    let r = fetch(
        m,
        "https://api.open-meteo.com/v1/forecast",
        &[
            ("latitude", &at(place.lat)), ("longitude", &at(place.lon)), ("timezone", "auto"), ("forecast_days", "8"),
            ("current", "temperature_2m,apparent_temperature,weather_code,wind_speed_10m"),
            ("hourly", "precipitation_probability,weather_code"),
            ("daily", "weather_code,temperature_2m_max,temperature_2m_min,precipitation_probability_max"),
        ],
        Duration::from_secs(900),
    )
    .await;
    let v: Value = match r {
        Ok(x) => serde_json::from_str(&x).unwrap_or_default(),
        Err(e) => return offline(e),
    };
    // L'heure de là-bas : à New York, « ce soir » n'est pas le nôtre.
    let now = v["utc_offset_seconds"].as_i64().map(|s| (Utc::now() + Days::seconds(s)).naive_utc()).unwrap_or_else(|| Local::now().naive_local());
    let q = m.question.lock().clone();
    forecast(&place.name, &v, days(day.as_deref().unwrap_or(""), now.date()), &q, now).unwrap_or_else(|| Block::missing(title, "Le service météo n'a pas de prévision pour ce jour-là."))
}

/// Réponse à « Vous êtes dans quelle ville ? » : la ville est retenue, et la question d'origine reprend.
pub async fn city_given(app: &AppHandle, m: &Memory, text: &str) -> Option<Call> {
    let mut call = m.asked.lock().take()?;
    re!(LEAD, r"(?i)^\s*(?:euh|alors|bah|ben|jarvis|je suis|j['’]habite|on est|c['’]est|je vis|mettez|mets|à|a|au|aux|en|dans|sur|la ville de|,|\s)*\s+|^(?:à|au|aux)\s+");
    let name = LEAD.replace(text.trim().trim_end_matches(['.', '!', '?']), "").trim().to_string();
    if name.is_empty() || name.split_whitespace().count() > 5 || !intent::specific(&intent::padded(text)).is_empty() {
        return None;
    }
    m.listen(text);
    let place = locate(m, &name).await.ok().flatten().filter(|p| norm(&name).contains(&norm(&p.name)) || norm(&p.name).contains(&norm(&name)))?;
    let db = app.state::<Db>();
    let _ = save(&db, &Config { place: Some(place), ..config(&db) });
    if let Some(a) = call.args.as_object_mut() {
        a.remove("ville");
    }
    Some(call)
}

// ---------------- Encyclopédie ----------------

/// Âge calculé par Pulse d'après les dates de l'article : une petite IA se trompe en soustrayant.
fn age(intro: &str, today: NaiveDate) -> Option<(&'static str, String)> {
    const D: &str = r"le (\d{1,2})(?:er)? (janvier|février|mars|avril|mai|juin|juillet|août|septembre|octobre|novembre|décembre) (\d{4})";
    static BORN: LazyLock<Regex> = LazyLock::new(|| Regex::new(&format!(r"(?i)\bnée?\b[^.;]{{0,90}}?\b{D}")).expect("motif valide"));
    static DEAD: LazyLock<Regex> = LazyLock::new(|| Regex::new(&format!(r"(?i)\bmorte?\b[^.;]{{0,60}}?\b{D}")).expect("motif valide"));
    let head: String = intro.chars().take(500).collect();
    let date = |c: regex::Captures| NaiveDate::from_ymd_opt(c[3].parse().ok()?, MONTH_LABELS.iter().position(|m| *m == &c[2])? as u32 + 1, c[1].parse().ok()?);
    let born = BORN.captures(&head).and_then(date)?;
    let dead = DEAD.captures(&head).and_then(date);
    let end = dead.unwrap_or(today);
    let years = end.year() - born.year() - ((end.month(), end.day()) < (born.month(), born.day())) as i32;
    (0..130).contains(&years).then(|| (if dead.is_some() { "Âge à sa mort" } else { "Âge aujourd'hui" }, format!("{years} ans")))
}

fn explain(subject: &str, v: &Value, today: NaiveDate) -> Block {
    re!(SOUND, r"\s*\[[^\]]{1,80}\]|\s*\([^()]*(?:prononc|écouter|API)[^()]*\)|\s*Écouter\b");
    re!(EMPTY, r"\s*\(\s*[;,]*\s*\)");
    let mut pages: Vec<&Value> = v["query"]["pages"].as_array().map(|p| p.iter().collect()).unwrap_or_default();
    pages.sort_by_key(|p| p["index"].as_i64().unwrap_or(99));
    pages.retain(|p| p["pageprops"].get("disambiguation").is_none() && p["extract"].as_str().map(|e| e.chars().count() > 40).unwrap_or(false));
    let text = |p: &Value| EMPTY.replace_all(&SOUND.replace_all(p["extract"].as_str().unwrap_or(""), ""), "").split_whitespace().collect::<Vec<_>>().join(" ");
    // Un titre qui est exactement le sujet passe devant.
    let i = pages.iter().position(|p| norm(p["title"].as_str().unwrap_or("")) == norm(subject)).unwrap_or(0);
    let Some(p) = pages.get(i) else {
        return Block::missing(format!("Wikipédia : {subject}"), format!("Je ne trouve rien sur « {subject} »."));
    };
    let title = p["title"].as_str().unwrap_or(subject);
    let intro = text(p);
    let mut b = Block::new(format!("Wikipédia : {title}"));
    b.headline = cut(&super::facts::brief(&intro, 2), 360);
    if let Some((k, a)) = age(&intro, today) {
        b.line(k, a);
    }
    let mut more = cut(&intro, 1300);
    if let Some(o) = pages.iter().enumerate().find(|(j, _)| *j != i).map(|(_, o)| o) {
        more += &format!("\n\nVoir aussi, {} : {}", o["title"].as_str().unwrap_or(""), cut(&text(o), 380));
    }
    b.excerpt = Some(more);
    b.link = p["fullurl"].as_str().filter(|u| u.starts_with("https://")).map(String::from);
    b.sources = b.link.iter().map(|u| Source { title: format!("Wikipédia : {title}"), url: u.clone() }).collect();
    b
}

async fn wiki(m: &Memory, subject: Option<String>) -> Block {
    let title = "Wikipédia";
    let Some(s) = subject.and_then(|s| m.safe(&s)) else { return Block::missing(title, "Sur quoi exactement ?") };
    let q = [
        ("action", "query"), ("format", "json"), ("formatversion", "2"), ("generator", "search"), ("gsrsearch", s.as_str()), ("gsrlimit", "4"), ("prop", "extracts|info|pageprops"), ("exintro", "1"),
        ("explaintext", "1"), ("exlimit", "max"), ("inprop", "url"), ("ppprop", "disambiguation"), ("redirects", "1"),
    ];
    match fetch(m, "https://fr.wikipedia.org/w/api.php", &q, Duration::from_secs(86_400)).await {
        Ok(x) => explain(&s, &serde_json::from_str(&x).unwrap_or_default(), Local::now().date_naive()),
        Err(e) => {
            log::warn!("encyclopédie : {e}");
            Block::missing(title, "Je n'arrive pas à joindre Wikipédia, là.")
        }
    }
}

pub async fn run(app: &AppHandle, call: &Call) -> AppResult<Block> {
    let st = app.state::<JarvisState>();
    let m = &st.outside;
    if !config(&app.state::<Db>()).enabled {
        return Ok(Block::missing("Infos de l'extérieur", "Je ne vais rien chercher dehors : c'est coupé dans les Paramètres, Jarvis."));
    }
    let arg = |k: &str| call.args[k].as_str().map(str::trim).filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("null")).map(String::from);
    Ok(match call.name.as_str() {
        NEWS => news(m, arg("rubrique"), arg("sujet"), arg("numero")).await,
        WEATHER => weather(app, m, call, arg("ville"), arg("jour")).await,
        _ => wiki(m, arg("sujet")).await,
    })
}

/// Réglages. `city` : une nouvelle ville, vide pour l'oublier, `None` pour garder l'actuelle.
#[tauri::command]
pub async fn jarvis_outside_configure(app: AppHandle, enabled: bool, city: Option<String>) -> AppResult<Config> {
    let db = app.state::<Db>();
    let mut c = Config { enabled, ..config(&db) };
    match city.as_deref().map(str::trim) {
        None => {}
        Some("") => c.place = None,
        Some(name) => {
            let found = locate(&app.state::<JarvisState>().outside, name).await.map_err(|_| AppError::msg("Le service météo ne répond pas. Réessayez dans un instant."))?;
            c.place = Some(found.ok_or_else(|| AppError::msg(format!("Aucune ville appelée « {name} ».")))?);
        }
    }
    save(&db, &c)?;
    Ok(c)
}

// ---------------- Questions reconnues sans IA ----------------

/// Mots de la question, avec leur forme sans accents.
fn words(q: &str) -> Vec<(String, String)> {
    q.split(|c: char| c.is_whitespace() || matches!(c, '\'' | '’' | ',' | '?' | '!' | '.' | ':' | ';' | '"' | '«' | '»')).filter(|w| !w.is_empty()).map(|w| (w.to_string(), norm(w))).collect()
}

/// Mots sans intérêt au début ou à la fin d'un sujet.
const EDGE: &[&str] = &[
    "de", "du", "des", "d", "la", "le", "les", "l", "un", "une", "sur", "a", "au", "aux", "en", "dans", "propos", "sujet", "concernant", "ce", "cette", "ces", "c", "est", "que", "qu", "jour", "moment", "s", "il", "te", "vous",
    "plait", "stp", "svp", "jarvis", "merci", "aujourd", "hui", "hier", "demain", "matin", "soir", "semaine", "dernier", "derniers", "derniere", "dernieres", "recent", "recentes", "exactement", "deja", "alors", "moi", "donc", "et", "tout",
    "peu", "plus", "bien", "quoi", "qui", "ca", "cela", "nouveau", "nouvelles", "nouvelle", "actuelle", "actuellement", "maintenant", "ici", "la-bas", "pour",
];

fn trimmed(mut w: &[(String, String)]) -> Option<String> {
    let edge = |x: &(String, String)| EDGE.contains(&x.1.as_str());
    while w.first().map(edge).unwrap_or(false) {
        w = &w[1..];
    }
    while w.last().map(edge).unwrap_or(false) {
        w = &w[..w.len() - 1];
    }
    (!w.is_empty() && w.len() <= 9).then(|| w.iter().map(|x| x.0.as_str()).collect::<Vec<_>>().join(" "))
}

/// Ce qui suit l'une de ces tournures.
fn after(w: &[(String, String)], starts: &[&str]) -> Option<usize> {
    starts.iter().filter_map(|s| {
        let k: Vec<&str> = s.split(' ').collect();
        (0..(w.len() + 1).saturating_sub(k.len())).find(|i| k.iter().enumerate().all(|(j, x)| w[i + j].1 == *x)).map(|i| i + k.len())
    })
    .max()
}

fn day_word(p: &str) -> Option<&'static str> {
    const K: &[(&[&str], &str)] = &[
        (&["apres-demain", "apres demain"], "apres-demain"), (&["demain"], "demain"), (&["week-end", "weekend", "week end"], "week-end"), (&["cette semaine", "la semaine", "prochains jours", "7 jours", "sept jours"], "semaine"),
        (&["lundi"], "lundi"), (&["mardi"], "mardi"), (&["mercredi"], "mercredi"), (&["jeudi"], "jeudi"), (&["vendredi"], "vendredi"), (&["samedi"], "samedi"), (&["dimanche"], "dimanche"),
    ];
    K.iter().find(|(w, _)| has(p, w)).map(|(_, k)| *k)
}

/// « à Lyon », « au Mans », « sur Paris » : le lieu cité dans une question de météo.
fn place_word(w: &[(String, String)]) -> Option<String> {
    let stop = ["la", "maison", "midi", "minuit", "l", "exterieur", "partir", "peu", "quel", "quelle", "moment", "ce", "matin", "soir", "suite", "venir", "present", "tout", "un", "une", "deux"];
    let i = (0..w.len().saturating_sub(1)).rev().find(|i| matches!(w[*i].1.as_str(), "a" | "au" | "aux" | "sur" | "vers" | "pour" | "de") && !stop.contains(&w[i + 1].1.as_str()) && day_word(&format!(" {} ", w[i + 1].1)).is_none())?;
    // « au Mans » : Le Mans.
    let article = if w[i].1 == "au" && w[i + 1].0.starts_with(char::is_uppercase) { "Le " } else { "" };
    let name: Vec<&str> = w[i + 1..].iter().take_while(|x| day_word(&format!(" {} ", x.1)).is_none() && !matches!(x.1.as_str(), "ce" | "cette" | "aujourd" | "s" | "stp" | "svp" | "et" | "il" | "en" | "est-ce" | "le" | "week-end" | "maintenant" | "cet")).take(4).map(|x| x.0.as_str()).collect();
    (!name.is_empty()).then(|| format!("{article}{}", name.join(" ")))
}

fn ordinal(p: &str) -> Option<&'static str> {
    const K: &[(&[&str], &str)] = &[
        (&["premier", "premiere", "un", "numero 1", "le 1"], "1"), (&["deuxieme", "second", "seconde", "deux", "numero 2", "le 2"], "2"), (&["troisieme", "trois", "numero 3", "le 3"], "3"),
        (&["quatrieme", "quatre", "dernier", "derniere", "numero 4", "le 4"], "4"),
    ];
    K.iter().find(|(w, _)| has(p, w)).map(|(_, n)| *n)
}

/// `p` : la question sans accents ni ponctuation, entourée d'espaces.
pub fn guess(question: &str, p: &str, last: &[Call]) -> Option<Call> {
    let w = words(question);
    let call = |name: &str, args: Value| Some(Call::new(name, args));
    let mine = has(p, &["mon", "ma", "mes", "mien", "miens", "notre", "nos"]) || !intent::specific(p).is_empty();
    let short = w.len() <= 9;
    let was = |n: &str| last.iter().any(|c| c.name == n);

    if was(NEWS) && !mine && short {
        if has(p, &["la suite", "d autres", "autres titres", "encore", "quoi d autre", "autre chose", "ensuite"]) {
            return call(NEWS, json!({ "numero": "suite" }));
        }
        let more = has(p, &["dis-m en", "dis m en", "dites-m en", "en savoir", "parle-moi", "parle moi", "parlons", "raconte", "developpe", "detaille", "plus sur", "je veux bien", "vas-y"]);
        if let Some(n) = ordinal(p).filter(|_| more || w.len() <= 5) {
            return call(NEWS, json!({ "numero": n }));
        }
        // « Et l'Ukraine ? »
        if p.starts_with(" et ") {
            if let Some(s) = trimmed(&w) {
                return call(NEWS, json!({ "sujet": s }));
            }
        }
    }

    // Le PC et les jeux ont aussi leurs températures et leur temps passé.
    let inside = has(p, &["pc", "ordinateur", "processeur", "carte graphique", "gpu", "cpu", "jeu", "jeux", "joue", "jouer", "disque"]);
    let sky = has(p, &["meteo", "quel temps", "temps fait-il", "temps fera", "temps fera-t-il", "temps il fait", "temps il fera", "temps prevu", "pleuvoir", "pleut", "pleuvra", "parapluie", "neiger", "neigera", "neige", "verglas", "fait froid", "fait chaud", "fait-il froid", "fait-il chaud", "fait-il dehors", "degres dehors", "temperature dehors", "temperature exterieure", "fait combien dehors", "il fait combien", "combien il fait"]);
    let day = day_word(p);
    let mut args = json!({});
    if let Some(d) = day {
        args["jour"] = json!(d);
    }
    if sky && !inside {
        if let Some(c) = place_word(&w) {
            args["ville"] = json!(c);
        }
        return call(WEATHER, args);
    }
    // « Et demain ? », « et à Paris ? »
    if let Some(before) = last.last().filter(|c| c.name == WEATHER && p.starts_with(" et ") && w.len() <= 5) {
        let city = place_word(&w);
        if day.is_some() || city.is_some() {
            let mut a = before.args.clone();
            if let Some(c) = city {
                a["ville"] = json!(c);
            }
            if let Some(d) = day {
                a["jour"] = json!(d);
            }
            return call(WEATHER, a);
        }
    }
    if mine {
        return None;
    }

    let topic = |s: &str| SECTIONS.iter().filter(|x| has(&intent::padded(s), x.words)).collect::<Vec<_>>();
    let press = has(p, &["actualite", "actualites", "actu", "actus", "les titres", "grands titres", "gros titres", "les infos", "infos du jour", "les informations", "informations du jour", "les nouvelles", "des nouvelles", "dernieres nouvelles", "le journal", "revue de presse"])
        || (has(p, &["quoi de neuf", "se passe-t-il", "ce qui se passe", "qui se passe", "se passe quoi", "il se passe"]) && !topic(question).is_empty());
    if press {
        let from = after(&w, &["actualite", "actualites", "actu", "actus", "titres", "infos", "informations", "nouvelles", "neuf", "passe", "passe-t-il", "journal", "presse"]).unwrap_or(0);
        let found = topic(question);
        let subject = trimmed(&w[from..]).filter(|s| topic(s).is_empty());
        return match (found.as_slice(), subject) {
            (_, Some(s)) => call(NEWS, json!({ "sujet": s })),
            ([one], None) => call(NEWS, json!({ "rubrique": one.key })),
            _ => call(NEWS, json!({})),
        };
    }

    // Une personne, un lieu, une notion.
    let you = |s: &str| has(&intent::padded(s), &["je", "j", "tu", "t", "toi", "ton", "ta", "tes", "vous", "votre", "vos", "moi", "nous", "on", "il", "elle", "ils", "ca", "cela", "ceci", "lui"]);
    const WHO: &[&str] = &[
        "c est qui", "qui est", "qui est-ce", "qui etait", "c etait qui", "c est quoi", "c etait quoi", "qu est-ce que c est que", "qu est-ce que c est", "qu est-ce que", "qu est-ce qu", "parle-moi de", "parle-moi du", "parle-moi des", "parle moi de", "parle moi du", "parle-moi d",
        "parlez-moi de", "parlez-moi du", "parlons de", "parlons du", "sais-tu sur", "sais-tu de", "sais sur", "connais-tu", "tu connais", "vous connaissez", "definition de", "definition du", "definition d", "infos sur", "informations sur", "savoir plus sur", "explique-moi", "expliquez-moi", "raconte-moi l histoire de",
        "raconte-moi l histoire du", "que veut dire", "que signifie", "ca veut dire quoi",
    ];
    if let Some(s) = after(&w, WHO).and_then(|i| trimmed(&w[i..])).filter(|s| !you(s)) {
        return call(WIKI, json!({ "sujet": s }));
    }
    const FACT: &[&str] = &["capitale", "population", "habitants", "superficie", "president", "inventeur", "altitude", "date de naissance"];
    const ASKS: &[&str] = &["quel", "quelle", "quels", "quelles", "est", "sont", "combien", "y", "a-t-il", "a-t", "il", "a", "d", "jarvis", "qui", "de", "la", "le", "les", "l"];
    if has(p, FACT) || (has(p, &["quel age"]) && !you(question)) || has(p, &["ou se trouve", "ou se situe", "quand est ne", "quand est nee", "quand est mort", "quand est morte"]) {
        let skip = |x: &&(String, String)| ASKS.contains(&x.1.as_str()) || matches!(x.1.as_str(), "ou" | "se" | "trouve" | "situe" | "quand" | "ne" | "nee" | "mort" | "morte" | "age");
        let rest: Vec<(String, String)> = w.iter().skip_while(skip).cloned().collect();
        if let Some(s) = trimmed(&rest).filter(|s| !you(s)) {
            return call(WIKI, json!({ "sujet": s }));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn g(q: &str, last: &[Call]) -> Option<(String, Value)> {
        guess(q, &intent::padded(q), last).map(|c| (c.name, c.args))
    }
    fn some(n: &str, a: Value) -> Option<(String, Value)> {
        Some((n.into(), a))
    }

    #[test]
    fn understands_questions_about_the_world() {
        for (q, n, a) in [
            ("Donne-moi les actualités", NEWS, json!({})),
            ("Parle-moi un petit peu des actualités en France.", NEWS, json!({ "rubrique": "france" })),
            ("Parle-moi un petit peu de l'actualité mondiale.", NEWS, json!({ "rubrique": "monde" })),
            ("Quoi de neuf dans le monde ?", NEWS, json!({ "rubrique": "monde" })),
            ("C'est quoi l'actu ?", NEWS, json!({})),
            ("les infos du jour", NEWS, json!({})),
            ("l'actualité sportive", NEWS, json!({ "rubrique": "sport" })),
            ("L'actu sur Roblox ?", NEWS, json!({ "sujet": "Roblox" })),
            ("les dernières nouvelles de l'Ukraine", NEWS, json!({ "sujet": "Ukraine" })),
            ("Quel temps fait-il ?", WEATHER, json!({})),
            ("Quel temps fera-t-il demain à Lyon ?", WEATHER, json!({ "jour": "demain", "ville": "Lyon" })),
            ("Est-ce qu'il va pleuvoir ce week-end ?", WEATHER, json!({ "jour": "week-end" })),
            ("météo à Saint-Étienne samedi", WEATHER, json!({ "jour": "samedi", "ville": "Saint-Étienne" })),
            ("Quel temps au Mans ?", WEATHER, json!({ "ville": "Le Mans" })),
            ("Je prends un parapluie ?", WEATHER, json!({})),
            ("C'est qui Clint Eastwood ?", WIKI, json!({ "sujet": "Clint Eastwood" })),
            ("Jarvis, parle-moi de Clint Eastwood", WIKI, json!({ "sujet": "Clint Eastwood" })),
            ("Qu'est-ce que El Niño ?", WIKI, json!({ "sujet": "El Niño" })),
            ("Quelle est la capitale du Pérou ?", WIKI, json!({ "sujet": "capitale du Pérou" })),
            ("Combien d'habitants au Kenya ?", WIKI, json!({ "sujet": "habitants au Kenya" })),
            ("Quel âge a Clint Eastwood ?", WIKI, json!({ "sujet": "Clint Eastwood" })),
        ] {
            assert_eq!(g(q, &[]), some(n, a), "{q}");
        }
        // Ce qui est à soi, au PC ou de la conversation reste dans Pulse.
        for q in ["l'actu de mes stats", "Quoi de neuf ?", "c'est quoi mon solde ?", "Mon PC chauffe ?", "Qu'est-ce que j'ai demain ?", "qu'est-ce que tu fais ?", "C'est quoi ton nom ?", "mon temps de jeu cette semaine", "il fait chaud dans mon PC", "Où en sont mes budgets ?", "Combien de commandes aujourd'hui ?"] {
            assert_eq!(g(q, &[]), None, "{q}");
        }
    }

    #[test]
    fn follows_the_conversation() {
        let news = [Call::new(NEWS, json!({}))];
        for (q, a) in [
            ("Ouais, je veux bien le premier.", json!({ "numero": "1" })),
            ("Dis-m'en plus sur le deuxième", json!({ "numero": "2" })),
            ("la troisième", json!({ "numero": "3" })),
            ("quoi d'autre ?", json!({ "numero": "suite" })),
            ("Et l'Ukraine ?", json!({ "sujet": "Ukraine" })),
        ] {
            assert_eq!(g(q, &news), some(NEWS, a), "{q}");
        }
        let sky = [Call::new(WEATHER, json!({ "ville": "Lyon" }))];
        assert_eq!(g("Et demain ?", &sky), some(WEATHER, json!({ "ville": "Lyon", "jour": "demain" })));
        assert_eq!(g("et à Paris ?", &sky), some(WEATHER, json!({ "ville": "Paris" })));
        assert_eq!(g("merci", &news), None);
    }

    /// Rien de ce que Jarvis a lu dans Pulse ne part avec une recherche.
    #[test]
    fn keeps_personal_data_inside() {
        let private = "[Finances]\n- 12 décembre, Clinique Pasteur : 340,00 €\n- Rendez-vous avec Camille Duval : 15 h";
        let s = |x: &str, q: &str| safe(x, q, private);
        assert_eq!(s("Clint Eastwood", "c'est qui lui ?").as_deref(), Some("Clint Eastwood"));
        assert_eq!(s("Camille Duval", "tu sais qui c'est ?"), None);
        assert_eq!(s("prix 340 Clinique Pasteur Lyon", "c'est cher à Lyon ?").as_deref(), Some("prix Lyon"));
        // L'utilisateur le demande lui-même.
        assert_eq!(s("Clinique Pasteur", "c'est quoi la clinique Pasteur ?").as_deref(), Some("Clinique Pasteur"));
        assert_eq!(s("?", "?"), None);
    }

    const RSS: &str = r#"<?xml version="1.0"?><rss><channel><title><![CDATA[franceinfo - Les Titres]]></title>
<item><title><![CDATA[DIRECT. Guerre en Ukraine : une trêve de No&euml;l en discussion]]></title><description><![CDATA[<p>🇺🇦Les n&eacute;gociations avancent. Elles reprendront lundi.</p>]]></description><link>https://www.franceinfo.fr/a.html</link><pubDate>Wed, 23 Dec 2026 19:00:00 +0100</pubDate></item>
<item><title>Verglas : quatre d&#233;partements en vigilance &amp; prudence</title><description>&lt;p&gt;Prudence sur les routes.&lt;/p&gt;</description><link>https://www.franceinfo.fr/b.html</link><pubDate>Wed, 23 Dec 2026 18:00:00 +0100</pubDate></item>
<item><title>Une vieille histoire qui traîne encore</title><link>https://www.franceinfo.fr/c.html</link><pubDate>Wed, 02 Dec 2026 18:00:00 +0100</pubDate></item></channel></rss>"#;

    #[test]
    fn reads_the_press() {
        let l = feed(RSS);
        assert_eq!((l[0].title.as_str(), l[0].summary.as_str(), l[0].source.as_str()), ("Guerre en Ukraine : une trêve de Noël en discussion", "Les négociations avancent. Elles reprendront lundi.", "franceinfo"));
        assert_eq!((l[1].title.as_str(), l[1].summary.as_str()), ("Verglas : quatre départements en vigilance & prudence", "Prudence sur les routes."));
        let now = DateTime::parse_from_rfc3339("2026-12-23T21:00:00Z").unwrap().with_timezone(&Utc);
        let l = fresh(l, now, 3);
        assert_eq!(l.len(), 2);
        let b = page(&l, 0, "à la une");
        assert_eq!(b.headline, "À la une : Guerre en Ukraine : une trêve de Noël en discussion. Verglas : quatre départements en vigilance & prudence.");
        assert!(b.sources.len() == 2 && b.excerpt.unwrap().contains("1. Guerre en Ukraine : une trêve de Noël en discussion\nLes négociations avancent."));
        assert_eq!(matching(&l, "l'Ukraine").map(|n| n.url.as_str()), Some("https://www.franceinfo.fr/a.html"));
        assert_eq!(matching(&l, "Roblox"), None);
        assert!(page(&l, 4, "à la une").headline.starts_with("Je n'ai pas d'autre"));
        // Google : la source est au bout du titre.
        let l = feed(r#"<channel><title>Google</title><item><title>Le PSG gagne encore - Le Monde</title><link>https://news.google.com/rss/articles/x</link><description>&lt;a&gt;Le PSG&lt;/a&gt;</description><source url="https://lemonde.fr">Le Monde</source></item></channel>"#);
        assert_eq!((l[0].title.as_str(), l[0].source.as_str(), l[0].summary.as_str()), ("Le PSG gagne encore", "Le Monde", ""));
        let body = "Une phrase assez longue pour compter comme un vrai paragraphe d'article de presse. ".repeat(4);
        assert!(article(&format!(r#"<script>{{"articleBody" : "{body}\u00e9t\u00e9"}}</script>"#)).unwrap().starts_with("Une phrase"));
        assert!(article(&format!("<article><p class=x>{body}</p><p>Court</p></article>")).unwrap().starts_with("Une phrase") && article("<p>rien</p>").is_none());
    }

    #[test]
    fn tells_the_weather() {
        let hours: Vec<String> = (0..48).map(|h| format!("2026-12-{}T{:02}:00", 23 + h / 24, h % 24)).collect();
        let rain: Vec<i64> = (0..48).map(|h| if h == 39 { 70 } else if h == 8 { 90 } else { 5 }).collect();
        let v = json!({
            "current": { "temperature_2m": 6.6, "apparent_temperature": 4.1, "weather_code": 3, "wind_speed_10m": 12.4 },
            "hourly": { "time": hours, "precipitation_probability": rain, "weather_code": vec![3; 48] },
            "daily": { "time": ["2026-12-23", "2026-12-24", "2026-12-25", "2026-12-26", "2026-12-27", "2026-12-28", "2026-12-29", "2026-12-30"], "weather_code": [3, 61, 73, 0, 2, 3, 3, 3], "temperature_2m_min": [3.6, -1.6, -3.0, 1.0, 1.0, 2.0, 2.0, 2.0], "temperature_2m_max": [8.6, 7.2, 1.0, 5.0, 6.0, 7.0, 7.0, 7.0], "precipitation_probability_max": [90, 70, 80, 0, 10, 0, 0, 0] }
        });
        let at = |h: u32| NaiveDate::from_ymd_opt(2026, 12, 23).unwrap().and_hms_opt(h, 15, 0).unwrap();
        let say = |day: &str, q: &str, h: u32| forecast("Lyon", &v, days(day, at(h).date()), q, at(h)).unwrap().headline.replace('\u{a0}', " ");
        assert_eq!(say("", "quel temps fait-il ?", 14), "Il fait 7 °C à Lyon, ciel couvert. Aujourd'hui, entre 4 et 9 °C.");
        assert_eq!(say("", "quel temps fait-il ?", 21), "Il fait 7 °C à Lyon, ciel couvert. Demain, entre -2 et 7 °C et petite pluie, avec 70 % de risque de pluie.");
        assert_eq!(say("demain", "il va pleuvoir demain ?", 21), "Oui, sans doute : 70 % de risque de pluie demain à Lyon, surtout l'après-midi. Il fera entre -2 et 7 °C.");
        // L'averse du matin est passée.
        assert!(say("", "je prends un parapluie ?", 14).starts_with("A priori non, aujourd'hui à Lyon : 5 %"));
        assert_eq!(say("vendredi", "il va neiger vendredi ?", 14), "Oui, de la neige est prévue vendredi à Lyon. Il fera entre -3 et 1 °C.");
        assert_eq!(say("week-end", "", 14), "Samedi à Lyon, entre 1 et 5 °C et ciel dégagé. Dimanche, entre 1 et 6 °C et quelques nuages.");
        assert_eq!(say("semaine", "", 14), "Sur les prochains jours à Lyon, entre -3 et 9 °C, avec de la pluie aujourd'hui, demain et vendredi.");
        let v = json!({ "results": [{ "name": "Paris", "latitude": 33.6, "longitude": -95.5, "population": 24000, "country": "États-Unis" }, { "name": "Paris", "latitude": 48.85, "longitude": 2.35, "population": 2138551, "admin1": "Île-de-France", "country": "France" }] });
        assert_eq!(best_place("paris", &v).unwrap().region, "Île-de-France, France");
        assert_eq!(best_place("x", &json!({})), None);
    }

    #[test]
    fn explains_a_person() {
        let v = json!({ "query": { "pages": [
            { "index": 2, "title": "Eastwood", "extract": "Eastwood peut désigner plusieurs personnes, lieux ou entreprises.", "pageprops": { "disambiguation": "" } },
            { "index": 1, "title": "Clint Eastwood", "fullurl": "https://fr.wikipedia.org/wiki/Clint_Eastwood", "extract": "Clint Eastwood [klɪnt ˈiːstwʊd] (prononciation en anglais), né le 31 mai 1930 à San Francisco et mort le 22 décembre 2026 à Carmel, est un acteur et réalisateur américain. Il devient célèbre avec les westerns de Sergio Leone. Puis il réalise." }
        ] } });
        let today = NaiveDate::from_ymd_opt(2026, 12, 23).unwrap();
        let b = explain("Clint Eastwood", &v, today);
        assert_eq!(b.headline, "Clint Eastwood, né le 31 mai 1930 à San Francisco et mort le 22 décembre 2026 à Carmel, est un acteur et réalisateur américain. Il devient célèbre avec les westerns de Sergio Leone.");
        assert_eq!((b.lines[0].label.as_str(), b.lines[0].value.as_str()), ("Âge à sa mort", "96 ans"));
        assert_eq!(b.sources[0].url, "https://fr.wikipedia.org/wiki/Clint_Eastwood");
        assert_eq!(age("Née à Paris le 24 décembre 2000, elle chante.", today), Some(("Âge aujourd'hui", "25 ans".into())));
        assert!(explain("zzz", &json!({}), today).headline.contains("rien sur « zzz »"));
    }

    /// Les vraies sources, à la demande : `cargo test -- --ignored live_`.
    #[tokio::test]
    #[ignore]
    async fn live_sources() {
        let m = Memory::default();
        for s in SECTIONS {
            for f in s.feeds {
                match fetch(&m, f, &[], Duration::from_secs(600)).await {
                    Ok(x) => {
                        let l = fresh(feed(&x), Utc::now(), 3);
                        println!("FLUX | {} | {f} | {} titres | {:?}", s.key, l.len(), l.first().map(|n| (&n.title, cut(&n.summary, 120), &n.source, n.at)));
                    }
                    Err(e) => println!("FLUX | {} | {f} | ERREUR {e}", s.key),
                }
            }
        }
        for (q, sub, n) in [(None, None, None), (None, None, Some("1")), (None, None, Some("2")), (None, Some("Roblox"), None)] {
            let b = news(&m, q, sub.map(String::from), n.map(String::from)).await;
            println!("INFO | {} | {} | {:?}", b.title, b.headline, b.excerpt.map(|e| cut(&e, 700)));
        }
        for c in ["Lyon", "Le Mans", "saint etienne", "New York"] {
            println!("LIEU | {c} | {:?}", locate(&m, c).await);
        }
        let v = fetch(&m, "https://api.open-meteo.com/v1/forecast", &[("latitude", "45.75"), ("longitude", "4.85"), ("timezone", "auto"), ("forecast_days", "8"), ("current", "temperature_2m,apparent_temperature,weather_code,wind_speed_10m"), ("hourly", "precipitation_probability,weather_code"), ("daily", "weather_code,temperature_2m_max,temperature_2m_min,precipitation_probability_max")], Duration::from_secs(9)).await;
        match v {
            Ok(x) => {
                let v: Value = serde_json::from_str(&x).unwrap_or_default();
                for d in ["", "demain", "week-end", "semaine"] {
                    println!("CIEL | {d} | {:?}", forecast("Lyon", &v, days(d, Local::now().date_naive()), "", Local::now().naive_local()).map(|b| b.headline));
                }
            }
            Err(e) => println!("CIEL | ERREUR {e}"),
        }
        for s in ["Clint Eastwood", "capitale du Pérou", "El Niño", "habitants au Kenya", "agar.io", "Roblox"] {
            let b = wiki(&m, Some(s.into())).await;
            println!("WIKI | {s} | {} | {} | {:?} | {:?}", b.title, b.headline, b.lines, b.link);
        }
    }
}
