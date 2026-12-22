//! Google Agenda (lecture) via l'« adresse secrète au format iCal » du calendrier.
//!
//! Aucun compte développeur Google n'est nécessaire : l'utilisateur colle l'adresse
//! secrète de son agenda (Paramètres de l'agenda → « Intégrer l'agenda »).
//! L'adresse est rangée dans le Gestionnaire d'identification Windows.
//! Les événements (récurrences comprises) sont synchronisés toutes les 15 minutes
//! dans la table `events` avec `source = 'google'` ; ils sont en lecture seule dans Pulse.
use crate::{
    db::Db,
    error::{AppError, AppResult},
    secrets, settings,
};
use chrono::{DateTime, Duration, Local, NaiveDate, NaiveDateTime, TimeZone, Utc};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use tauri::{AppHandle, Emitter, Manager, State};

const SECRET_URL: &str = "google.ics_url";
const CONFIG_KEY: &str = "google.config";
const SYNC_EVERY: std::time::Duration = std::time::Duration::from_secs(15 * 60);
const FMT: &str = "%Y-%m-%dT%H:%M";

#[derive(Serialize, Deserialize, Clone, Default, Debug)]
#[serde(rename_all = "camelCase")]
pub struct GoogleConfig {
    pub connected: bool,
    pub calendar_name: Option<String>,
    pub last_sync: Option<String>,
    pub event_count: usize,
    pub error: Option<String>,
}

fn config(db: &Db) -> GoogleConfig {
    settings::get_raw(db, CONFIG_KEY)
        .ok()
        .flatten()
        .and_then(|v| serde_json::from_value(v).ok())
        .unwrap_or_default()
}

pub fn connected(db: &Db) -> bool {
    config(db).connected
}

/// Dernière erreur de synchronisation, si l'agenda est connecté.
pub fn last_error(db: &Db) -> Option<String> {
    let c = config(db);
    c.error.filter(|_| c.connected)
}

fn save_config(db: &Db, c: &GoogleConfig) {
    if let Ok(v) = serde_json::to_value(c) {
        let _ = settings::set_raw(db, CONFIG_KEY, &v);
    }
}

// ---------------- Lecture du format iCalendar ----------------

#[derive(Clone, Debug)]
struct Prop {
    name: String,
    params: HashMap<String, String>,
    value: String,
    raw: String,
}

#[derive(Default, Debug, Clone)]
struct VEvent {
    props: Vec<Prop>,
}

impl VEvent {
    fn get(&self, name: &str) -> Option<&Prop> {
        self.props.iter().find(|p| p.name == name)
    }
    fn all<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Prop> + 'a {
        self.props.iter().filter(move |p| p.name == name)
    }
}

/// Déséchappement iCal en une seule passe (RFC 5545 §3.3.11) : « \\n » reste « \n » littéral
/// au lieu de devenir un saut de ligne (ex. un chemin « C:\\new » dans une description).
fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') | Some('N') => out.push('\n'),
            Some(other) => out.push(other),
            None => out.push('\\'),
        }
    }
    out
}

fn parse_line(line: &str) -> Option<Prop> {
    // NOM;PARAM=VAL;PARAM2="V":VALEUR — les « : » entre guillemets ne séparent pas.
    let mut in_quotes = false;
    let mut split_at = None;
    for (i, c) in line.char_indices() {
        match c {
            '"' => in_quotes = !in_quotes,
            ':' if !in_quotes => {
                split_at = Some(i);
                break;
            }
            _ => {}
        }
    }
    let i = split_at?;
    let (head, value) = (&line[..i], &line[i + 1..]);
    let mut parts = head.split(';');
    let name = parts.next()?.trim().to_uppercase();
    let params = parts
        .filter_map(|p| p.split_once('='))
        .map(|(k, v)| (k.trim().to_uppercase(), v.trim_matches('"').to_string()))
        .collect();
    Some(Prop { name, params, value: value.to_string(), raw: line.to_string() })
}

fn parse_ics(text: &str) -> (Option<String>, Vec<VEvent>) {
    // Dépliage des lignes (RFC 5545 §3.1).
    let mut lines: Vec<String> = vec![];
    for l in text.split('\n') {
        let l = l.trim_end_matches('\r');
        if (l.starts_with(' ') || l.starts_with('\t')) && !lines.is_empty() {
            lines.last_mut().unwrap().push_str(&l[1..]);
        } else {
            lines.push(l.to_string());
        }
    }
    let mut cal_name = None;
    let mut events = vec![];
    let mut cur: Option<VEvent> = None;
    let mut depth_other = 0; // VALARM etc. à l'intérieur d'un VEVENT
    for l in lines {
        let upper = l.to_uppercase();
        if upper == "BEGIN:VEVENT" {
            cur = Some(VEvent::default());
            depth_other = 0;
            continue;
        }
        if upper == "END:VEVENT" {
            if let Some(e) = cur.take() {
                events.push(e);
            }
            continue;
        }
        if let Some(e) = cur.as_mut() {
            if upper.starts_with("BEGIN:") {
                depth_other += 1;
                continue;
            }
            if upper.starts_with("END:") {
                depth_other -= 1;
                continue;
            }
            if depth_other == 0 {
                if let Some(p) = parse_line(&l) {
                    e.props.push(p);
                }
            }
        } else if upper.starts_with("X-WR-CALNAME:") {
            cal_name = Some(unescape(&l[13..]));
        }
    }
    (cal_name, events)
}

/// Instant d'une propriété date : (instant UTC, journée entière ?)
fn prop_instant(p: &Prop) -> Option<(DateTime<Utc>, bool)> {
    let v = p.value.trim();
    if p.params.get("VALUE").map(|s| s == "DATE").unwrap_or(false) || (v.len() == 8 && !v.contains('T')) {
        let d = NaiveDate::parse_from_str(v, "%Y%m%d").ok()?;
        return Some((Utc.from_utc_datetime(&d.and_hms_opt(0, 0, 0)?), true));
    }
    if let Some(z) = v.strip_suffix('Z') {
        let n = NaiveDateTime::parse_from_str(z, "%Y%m%dT%H%M%S").ok()?;
        return Some((Utc.from_utc_datetime(&n), false));
    }
    let n = NaiveDateTime::parse_from_str(v, "%Y%m%dT%H%M%S").ok()?;
    if let Some(tz) = p.params.get("TZID").and_then(|t| t.parse::<chrono_tz::Tz>().ok()) {
        let dt = tz.from_local_datetime(&n).earliest()?;
        return Some((dt.with_timezone(&Utc), false));
    }
    let dt = Local.from_local_datetime(&n).earliest()?;
    Some((dt.with_timezone(&Utc), false))
}

fn local_str(t: DateTime<Utc>, all_day: bool) -> String {
    if all_day {
        // Une journée entière reste sur sa date, quel que soit le fuseau.
        t.naive_utc().format(FMT).to_string()
    } else {
        t.with_timezone(&Local).naive_local().format(FMT).to_string()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Occurrence {
    pub uid: String,
    pub title: String,
    pub description: String,
    pub start: String,
    pub end: String,
    pub all_day: bool,
}

/// Développe les événements (récurrences, exceptions, modifications) sur [from, to].
fn expand(events: &[VEvent], from: DateTime<Utc>, to: DateTime<Utc>) -> Vec<Occurrence> {
    // Occurrences modifiées individuellement (RECURRENCE-ID) : elles remplacent l'occurrence d'origine.
    let mut overridden: HashSet<(String, i64)> = HashSet::new();
    for e in events {
        if let (Some(uid), Some(rid)) = (e.get("UID"), e.get("RECURRENCE-ID")) {
            if let Some((t, _)) = prop_instant(rid) {
                overridden.insert((uid.value.clone(), t.timestamp()));
            }
        }
    }
    let mut out = vec![];
    for e in events {
        if e.get("STATUS").map(|s| s.value.eq_ignore_ascii_case("CANCELLED")).unwrap_or(false) {
            continue;
        }
        let Some(dtstart) = e.get("DTSTART") else { continue };
        let Some((start, all_day)) = prop_instant(dtstart) else { continue };
        let end = e
            .get("DTEND")
            .and_then(prop_instant)
            .map(|(t, _)| t)
            .unwrap_or(if all_day { start + Duration::days(1) } else { start + Duration::hours(1) });
        let dur = (end - start).max(Duration::zero());
        let uid = e.get("UID").map(|p| p.value.clone()).unwrap_or_default();
        let title = e.get("SUMMARY").map(|p| unescape(&p.value)).unwrap_or_else(|| "(Sans titre)".into());
        let description = e.get("DESCRIPTION").map(|p| unescape(&p.value)).unwrap_or_default();

        let mut starts: Vec<DateTime<Utc>> = vec![];
        let is_override = e.get("RECURRENCE-ID").is_some();
        if let (Some(rrule), false) = (e.get("RRULE"), is_override) {
            let mut spec = format!("{}\n{}", dtstart.raw, rrule.raw);
            for ex in e.all("EXDATE") {
                spec.push('\n');
                spec.push_str(&ex.raw);
            }
            for rd in e.all("RDATE") {
                spec.push('\n');
                spec.push_str(&rd.raw);
            }
            match spec.parse::<rrule::RRuleSet>() {
                Ok(set) => {
                    let lo = (from - dur).with_timezone(&rrule::Tz::UTC);
                    let hi = to.with_timezone(&rrule::Tz::UTC);
                    let res = set.after(lo).before(hi).all(1000);
                    starts.extend(res.dates.into_iter().map(|d| d.with_timezone(&Utc)));
                }
                Err(err) => {
                    log::warn!("récurrence illisible ({uid}) : {err}");
                    starts.push(start);
                }
            }
        } else {
            starts.push(start);
        }
        for s in starts {
            if !is_override && overridden.contains(&(uid.clone(), s.timestamp())) {
                continue;
            }
            let en = s + dur;
            if en < from || s > to {
                continue;
            }
            let end_str = if all_day {
                // DTEND d'une journée entière est exclusif : on termine la veille à 23:59.
                local_str(en - Duration::minutes(1), true)
            } else {
                local_str(en, false)
            };
            out.push(Occurrence {
                uid: uid.clone(),
                title: title.clone(),
                description: description.clone(),
                start: local_str(s, all_day),
                end: end_str,
                all_day,
            });
        }
    }
    out.sort_by(|a, b| a.start.cmp(&b.start));
    out
}

// ---------------- Synchronisation ----------------

fn validate_url(url: &str) -> AppResult<String> {
    let u = url.trim().replacen("webcal://", "https://", 1);
    if !u.starts_with("https://") {
        return Err(AppError::msg("L'adresse doit commencer par https:// (ou webcal://)"));
    }
    if !u.contains(".ics") && !u.contains("/ical/") {
        return Err(AppError::msg("Ce n'est pas une adresse iCal : copiez « Adresse secrète au format iCal » dans les paramètres de votre agenda Google"));
    }
    Ok(u)
}

async fn fetch(url: &str) -> AppResult<String> {
    let res = reqwest::Client::builder()
        .user_agent("Pulse-Dashboard/0.3")
        .timeout(std::time::Duration::from_secs(30))
        .build()?
        .get(url)
        .send()
        .await?;
    if res.status().as_u16() == 404 || res.status().as_u16() == 401 || res.status().as_u16() == 403 {
        return Err(AppError::msg("Google refuse l'adresse : elle a peut-être été réinitialisée. Copiez à nouveau l'adresse secrète."));
    }
    if !res.status().is_success() {
        return Err(AppError::msg(format!("Google a répondu {}", res.status())));
    }
    let text = res.text().await?;
    if !text.contains("BEGIN:VCALENDAR") {
        return Err(AppError::msg("La réponse n'est pas un agenda iCal"));
    }
    Ok(text)
}

fn store(db: &Db, occ: &[Occurrence]) -> AppResult<()> {
    let mut conn = db.0.lock();
    let tx = conn.transaction()?;
    tx.execute("DELETE FROM events WHERE source = 'google'", [])?;
    let now = Local::now().to_rfc3339();
    for o in occ {
        tx.execute(
            "INSERT INTO events(id, title, description, category, start, end, all_day, reminder_minutes, source, external_id, created_at)
             VALUES(?1, ?2, ?3, 'google', ?4, ?5, ?6, NULL, 'google', ?7, ?8)",
            params![uuid::Uuid::new_v4().to_string(), o.title, o.description, o.start, o.end, o.all_day as i64, format!("{}|{}", o.uid, o.start), now],
        )?;
    }
    tx.commit()?;
    Ok(())
}

pub async fn sync(app: &AppHandle) -> AppResult<GoogleConfig> {
    let db = app.state::<Db>();
    let Some(url) = secrets::get(SECRET_URL)? else {
        return Err(AppError::msg("Google Agenda n'est pas connecté"));
    };
    let mut cfg = config(&db);
    let result: AppResult<(Option<String>, Vec<Occurrence>)> = async {
        let text = fetch(&url).await?;
        let (name, events) = parse_ics(&text);
        let now = Utc::now();
        Ok((name, expand(&events, now - Duration::days(90), now + Duration::days(400))))
    }
    .await;
    match result {
        Ok((name, occ)) => {
            store(&db, &occ)?;
            cfg.connected = true;
            cfg.calendar_name = name.or(cfg.calendar_name);
            cfg.event_count = occ.len();
            cfg.error = None;
            cfg.last_sync = Some(Local::now().to_rfc3339());
        }
        Err(e) => {
            cfg.error = Some(e.to_string());
            cfg.last_sync = Some(Local::now().to_rfc3339());
        }
    }
    save_config(&db, &cfg);
    let _ = app.emit("google://status", &cfg);
    if let Some(err) = &cfg.error {
        return Err(AppError::msg(err.clone()));
    }
    Ok(cfg)
}

pub fn start(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_secs(5)).await;
        loop {
            if config(&app.state::<Db>()).connected {
                let _ = sync(&app).await;
            }
            tokio::time::sleep(SYNC_EVERY).await;
        }
    });
}

#[tauri::command]
pub fn google_status(db: State<'_, Db>) -> GoogleConfig {
    config(&db)
}

#[tauri::command]
pub async fn google_connect(app: AppHandle, url: String) -> AppResult<GoogleConfig> {
    let url = validate_url(&url)?;
    // Vérifie l'adresse avant de l'enregistrer.
    let text = fetch(&url).await?;
    let (name, _) = parse_ics(&text);
    secrets::set(SECRET_URL, &url)?;
    {
        let db = app.state::<Db>();
        save_config(&db, &GoogleConfig { connected: true, calendar_name: name, ..Default::default() });
    }
    sync(&app).await
}

#[tauri::command]
pub async fn google_sync(app: AppHandle) -> AppResult<GoogleConfig> {
    sync(&app).await
}

#[tauri::command]
pub fn google_disconnect(app: AppHandle, db: State<'_, Db>) -> AppResult<()> {
    secrets::delete(SECRET_URL)?;
    db.0.lock().execute("DELETE FROM events WHERE source = 'google'", [])?;
    save_config(&db, &GoogleConfig::default());
    let _ = app.emit("google://status", &GoogleConfig::default());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const ICS: &str = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nX-WR-CALNAME:Perso\r\nX-WR-TIMEZONE:Europe/Paris\r\n\
BEGIN:VEVENT\r\nDTSTART;TZID=Europe/Paris:20261005T180000\r\nDTEND;TZID=Europe/Paris:20261005T193000\r\n\
RRULE:FREQ=WEEKLY;UNTIL=20261207T170000Z;BYDAY=MO\r\nEXDATE;TZID=Europe/Paris:20261019T180000\r\n\
UID:sport@google.com\r\nSUMMARY:Salle de sport\r\nDESCRIPTION:Jambes\\, dos\r\nBEGIN:VALARM\r\nACTION:DISPLAY\r\nDESCRIPTION:Rappel\r\nEND:VALARM\r\nEND:VEVENT\r\n\
BEGIN:VEVENT\r\nDTSTART;TZID=Europe/Paris:20261026T200000\r\nDTEND;TZID=Europe/Paris:20261026T213000\r\n\
RECURRENCE-ID;TZID=Europe/Paris:20261026T180000\r\nUID:sport@google.com\r\nSUMMARY:Salle de sport (décalé)\r\nEND:VEVENT\r\n\
BEGIN:VEVENT\r\nDTSTART;VALUE=DATE:20261224\r\nDTEND;VALUE=DATE:20261226\r\nUID:noel@google.com\r\nSUMMARY:Noël en famille\r\nEND:VEVENT\r\n\
BEGIN:VEVENT\r\nDTSTART:20261221T130000Z\r\nDTEND:20261221T140000Z\r\nUID:rdv@google.com\r\nSUMMARY:Rendez-vous très long titre qui\r\n  continue\r\nEND:VEVENT\r\n\
BEGIN:VEVENT\r\nDTSTART:20261222T130000Z\r\nUID:annule@google.com\r\nSTATUS:CANCELLED\r\nSUMMARY:Annulé\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";

    #[test]
    fn expands_google_calendar() {
        let (name, ev) = parse_ics(ICS);
        assert_eq!(name.as_deref(), Some("Perso"));
        let from = Utc.with_ymd_and_hms(2026, 9, 1, 0, 0, 0).unwrap();
        let to = Utc.with_ymd_and_hms(2027, 1, 31, 0, 0, 0).unwrap();
        let occ = expand(&ev, from, to);
        for o in &occ {
            println!("{} → {} | {} | {}", o.start, o.end, o.all_day, o.title);
        }
        let sport: Vec<_> = occ.iter().filter(|o| o.title == "Salle de sport").collect();
        // Lundis du 5/10 au 7/12 = 10, moins l'exception du 19/10 et l'occurrence déplacée du 26/10.
        assert_eq!(sport.len(), 8);
        assert!(sport.iter().all(|o| o.start.ends_with("T18:00")), "l'heure locale reste 18:00 malgré le changement d'heure");
        assert!(occ.iter().any(|o| o.title == "Salle de sport (décalé)" && o.start == "2026-10-26T20:00"));
        let noel = occ.iter().find(|o| o.title == "Noël en famille").unwrap();
        assert_eq!((noel.start.as_str(), noel.end.as_str(), noel.all_day), ("2026-12-24T00:00", "2026-12-25T23:59", true));
        assert!(occ.iter().any(|o| o.title == "Rendez-vous très long titre qui continue"));
        assert!(!occ.iter().any(|o| o.title == "Annulé"));
        assert_eq!(sport[0].description, "Jambes, dos");
    }

    #[test]
    fn unescapes_in_one_pass() {
        assert_eq!(unescape("a\\nb\\,c\\;d"), "a\nb,c;d");
        assert_eq!(unescape("C:\\\\new"), "C:\\new");
        assert_eq!(unescape("fin\\"), "fin\\");
    }
}
