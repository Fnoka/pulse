use crate::{db::Db, error::AppResult};
use rusqlite::{params, OptionalExtension};
use serde_json::Value;
use tauri::State;

pub fn get_raw(db: &Db, key: &str) -> AppResult<Option<Value>> {
    let conn = db.0.lock();
    let v: Option<String> = conn
        .query_row("SELECT value FROM settings WHERE key = ?1", params![key], |r| r.get(0))
        .optional()?;
    Ok(v.and_then(|s| serde_json::from_str(&s).ok()))
}

pub fn set_raw(db: &Db, key: &str, value: &Value) -> AppResult<()> {
    let conn = db.0.lock();
    conn.execute(
        "INSERT INTO settings(key, value) VALUES(?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![key, serde_json::to_string(value)?],
    )?;
    Ok(())
}

/// Lecture d'un booléen de préférences UI (stockées sous la clé "ui").
pub fn ui_bool(db: &Db, field: &str, default: bool) -> bool {
    get_raw(db, "ui")
        .ok()
        .flatten()
        .and_then(|v| v.get(field).and_then(|b| b.as_bool()))
        .unwrap_or(default)
}

pub fn ui_u64(db: &Db, field: &str, default: u64) -> u64 {
    get_raw(db, "ui")
        .ok()
        .flatten()
        .and_then(|v| v.get(field).and_then(|b| b.as_u64()))
        .unwrap_or(default)
}

#[tauri::command]
pub fn settings_get(db: State<'_, Db>, key: String) -> AppResult<Option<Value>> {
    get_raw(&db, &key)
}

#[tauri::command]
pub fn settings_set(
    app: tauri::AppHandle,
    db: State<'_, Db>,
    key: String,
    value: Value,
) -> AppResult<()> {
    set_raw(&db, &key, &value)?;
    if key == "ui" {
        crate::system::on_settings_changed(&app);
    }
    Ok(())
}
