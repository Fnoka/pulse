//! Agenda local avec rappels (notifications Windows natives).
//! Les champs `source` / `external_id` préparent une synchronisation Google Agenda.
use crate::{
    db::Db,
    error::{AppError, AppResult},
    settings,
};
use chrono::{Duration, Local, NaiveDateTime};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager, State};

const FMT: &str = "%Y-%m-%dT%H:%M";

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Event {
    pub id: String,
    pub title: String,
    pub description: String,
    pub category: String,
    pub start: String,
    pub end: String,
    pub all_day: bool,
    pub reminder_minutes: Option<i64>,
    pub source: String,
}

#[derive(Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct EventInput {
    pub title: String,
    pub description: String,
    pub category: String,
    pub start: String,
    pub end: String,
    pub all_day: bool,
    pub reminder_minutes: Option<i64>,
}

fn parse(s: &str) -> AppResult<NaiveDateTime> {
    NaiveDateTime::parse_from_str(s, FMT).map_err(|_| AppError::msg(format!("Date/heure invalide : {s}")))
}

fn validate(i: &EventInput) -> AppResult<()> {
    if i.title.trim().is_empty() {
        return Err(AppError::msg("Le titre est requis"));
    }
    let (s, e) = (parse(&i.start)?, parse(&i.end)?);
    if e < s {
        return Err(AppError::msg("La fin doit être après le début"));
    }
    if let Some(r) = i.reminder_minutes {
        if !(0..=10080).contains(&r) {
            return Err(AppError::msg("Rappel invalide"));
        }
    }
    Ok(())
}

fn row(r: &rusqlite::Row) -> rusqlite::Result<Event> {
    Ok(Event {
        id: r.get(0)?,
        title: r.get(1)?,
        description: r.get(2)?,
        category: r.get(3)?,
        start: r.get(4)?,
        end: r.get(5)?,
        all_day: r.get::<_, i64>(6)? != 0,
        reminder_minutes: r.get(7)?,
        source: r.get(8)?,
    })
}

const COLS: &str = "id, title, description, category, start, end, all_day, reminder_minutes, source";

/// Événements qui chevauchent l'intervalle [from, to).
#[tauri::command]
pub fn agenda_list(db: State<'_, Db>, from: String, to: String) -> AppResult<Vec<Event>> {
    between(&db, &from, &to)
}

pub fn between(db: &Db, from: &str, to: &str) -> AppResult<Vec<Event>> {
    let conn = db.0.lock();
    let mut stmt = conn.prepare(&format!(
        "SELECT {COLS} FROM events WHERE start < ?2 AND end >= ?1 ORDER BY start"
    ))?;
    let rows = stmt.query_map(params![from, to], row)?.collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

#[tauri::command]
pub fn agenda_upcoming(db: State<'_, Db>, limit: Option<i64>) -> AppResult<Vec<Event>> {
    let now = Local::now().naive_local().format(FMT).to_string();
    let conn = db.0.lock();
    let mut stmt = conn.prepare(&format!(
        "SELECT {COLS} FROM events WHERE end >= ?1 ORDER BY start LIMIT ?2"
    ))?;
    let rows = stmt
        .query_map(params![now, limit.unwrap_or(5).clamp(1, 50)], row)?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

#[tauri::command]
pub fn agenda_create(db: State<'_, Db>, input: EventInput) -> AppResult<String> {
    create(&db, &input)
}

pub fn create(db: &Db, input: &EventInput) -> AppResult<String> {
    validate(input)?;
    let id = uuid::Uuid::new_v4().to_string();
    db.0.lock().execute(
        "INSERT INTO events(id, title, description, category, start, end, all_day, reminder_minutes, created_at)
         VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        params![
            id,
            input.title.trim(),
            input.description.trim(),
            input.category,
            input.start,
            input.end,
            input.all_day as i64,
            input.reminder_minutes,
            Local::now().to_rfc3339()
        ],
    )?;
    Ok(id)
}

#[tauri::command]
pub fn agenda_update(db: State<'_, Db>, id: String, input: EventInput) -> AppResult<()> {
    update(&db, &id, &input)
}

pub fn update(db: &Db, id: &str, input: &EventInput) -> AppResult<()> {
    validate(input)?;
    let n = db.0.lock().execute(
        "UPDATE events SET title=?2, description=?3, category=?4, start=?5, end=?6, all_day=?7,
         reminder_minutes=?8, notified_for=NULL WHERE id=?1 AND source = 'local'",
        params![
            id,
            input.title.trim(),
            input.description.trim(),
            input.category,
            input.start,
            input.end,
            input.all_day as i64,
            input.reminder_minutes
        ],
    )?;
    if n == 0 {
        return Err(AppError::msg("Événement introuvable ou synchronisé depuis Google (modifiable dans Google Agenda)"));
    }
    Ok(())
}

#[tauri::command]
pub fn agenda_delete(db: State<'_, Db>, id: String) -> AppResult<()> {
    delete(&db, &id)
}

pub fn delete(db: &Db, id: &str) -> AppResult<()> {
    let n = db.0.lock().execute("DELETE FROM events WHERE id = ?1 AND source = 'local'", params![id])?;
    if n == 0 {
        return Err(AppError::msg("Cet événement vient de Google Agenda : supprimez-le dans Google Agenda."));
    }
    Ok(())
}

/// Boucle de rappels : vérifie toutes les 30 s les événements à notifier.
pub fn start_reminder_loop(app: AppHandle) {
    std::thread::Builder::new()
        .name("pulse-reminders".into())
        .spawn(move || loop {
            if let Err(e) = check_reminders(&app) {
                log::warn!("rappels : {e}");
            }
            std::thread::sleep(std::time::Duration::from_secs(30));
        })
        .ok();
}

fn check_reminders(app: &AppHandle) -> AppResult<()> {
    use tauri_plugin_notification::NotificationExt;
    let db = app.state::<Db>();
    if !settings::ui_bool(&db, "notifications", true) {
        return Ok(());
    }
    let now = Local::now().naive_local();
    let due: Vec<(String, String, String, i64)> = {
        let conn = db.0.lock();
        let horizon = (now + Duration::days(8)).format(FMT).to_string();
        let floor = (now - Duration::minutes(5)).format(FMT).to_string();
        let mut stmt = conn.prepare(
            "SELECT id, title, start, reminder_minutes FROM events
             WHERE reminder_minutes IS NOT NULL AND start <= ?1 AND start >= ?2
             AND (notified_for IS NULL OR notified_for != start)",
        )?;
        let rows = stmt.query_map(params![horizon, floor], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
        })?;
        rows.collect::<Result<Vec<_>, _>>()?
    };
    for (id, title, start, minutes) in due {
        let Ok(start_dt) = NaiveDateTime::parse_from_str(&start, FMT) else { continue };
        if now >= start_dt - Duration::minutes(minutes) {
            let body = if minutes == 0 {
                format!("Maintenant — {}", start_dt.format("%H:%M"))
            } else {
                format!("Dans {} min — {}", minutes, start_dt.format("%H:%M"))
            };
            let _ = app.notification().builder().title(&title).body(body).show();
            db.0.lock().execute(
                "UPDATE events SET notified_for = start WHERE id = ?1",
                params![id],
            )?;
        }
    }
    Ok(())
}
