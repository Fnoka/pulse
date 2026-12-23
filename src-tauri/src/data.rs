//! Sauvegarde / restauration des données locales (JSON) et informations sur l'app.
use crate::{db::Db, error::{AppError, AppResult}};
use rusqlite::params;
use serde_json::{json, Value};
use tauri::{AppHandle, Manager, State};

fn dump_table(conn: &rusqlite::Connection, sql: &str) -> AppResult<Vec<Value>> {
    let mut stmt = conn.prepare(sql)?;
    let cols: Vec<String> = stmt.column_names().iter().map(|s| s.to_string()).collect();
    let rows = stmt.query_map([], |r| {
        let mut o = serde_json::Map::new();
        for (i, c) in cols.iter().enumerate() {
            let v: rusqlite::types::Value = r.get(i)?;
            let j = match v {
                rusqlite::types::Value::Null => Value::Null,
                rusqlite::types::Value::Integer(n) => json!(n),
                rusqlite::types::Value::Real(f) => json!(f),
                rusqlite::types::Value::Text(t) => json!(t),
                rusqlite::types::Value::Blob(_) => Value::Null,
            };
            o.insert(c.clone(), j);
        }
        Ok(Value::Object(o))
    })?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

/// Réglages transférables d'un PC à l'autre. Exclus : connexions (Shopify, Google : leurs secrets
/// restent dans le Gestionnaire d'identification de ce PC) et état interne (mises à jour, dernière
/// version lancée), qui ferait croire après restauration à une connexion active ou à une mise à jour.
fn is_portable_setting(key: &str) -> bool {
    !["shopify.", "google.", "updater.", "app.", "jarvis.brief", "jarvis.claude", "jarvis.spend", "friends."].iter().any(|p| key.starts_with(p))
}

#[tauri::command]
pub fn data_export(db: State<'_, Db>, path: String) -> AppResult<()> {
    let conn = db.0.lock();
    let backup = json!({
        "app": "pulse",
        "format": 1,
        "exportedAt": chrono::Local::now().to_rfc3339(),
        // Les secrets (jetons Shopify) ne sont jamais exportés, ni l'état interne propre à ce PC.
        "settings": dump_table(&conn, "SELECT key, value FROM settings")?
            .into_iter()
            .filter(|o| o["key"].as_str().map(is_portable_setting).unwrap_or(false))
            .collect::<Vec<_>>(),
        "transactions": dump_table(&conn, "SELECT * FROM transactions")?,
        "budgets": dump_table(&conn, "SELECT * FROM budgets")?,
        "events": dump_table(&conn, "SELECT * FROM events")?,
        "gameSessions": dump_table(&conn, "SELECT * FROM game_sessions")?,
    });
    std::fs::write(path, serde_json::to_vec_pretty(&backup)?)?;
    Ok(())
}

#[tauri::command]
pub fn data_import(db: State<'_, Db>, path: String) -> AppResult<Value> {
    let v: Value = serde_json::from_slice(&std::fs::read(path)?)?;
    if v["app"] != "pulse" {
        return Err(AppError::msg("Ce fichier n'est pas une sauvegarde Pulse"));
    }
    let mut conn = db.0.lock();
    let tx = conn.transaction()?;
    let s = |o: &Value, k: &str| o[k].as_str().unwrap_or("").to_string();
    let mut counts = (0, 0, 0);
    for o in v["settings"].as_array().cloned().unwrap_or_default() {
        if !is_portable_setting(&s(&o, "key")) {
            continue;
        }
        tx.execute("INSERT OR REPLACE INTO settings(key, value) VALUES(?1, ?2)", params![s(&o, "key"), s(&o, "value")])?;
    }
    for o in v["transactions"].as_array().cloned().unwrap_or_default() {
        counts.0 += tx.execute(
            "INSERT OR IGNORE INTO transactions(id, kind, amount_cents, category, description, date, source, import_hash, created_at)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![s(&o, "id"), s(&o, "kind"), o["amount_cents"].as_i64().unwrap_or(0), s(&o, "category"), s(&o, "description"),
                    s(&o, "date"), s(&o, "source"), o["import_hash"].as_str(), s(&o, "created_at")],
        )?;
    }
    for o in v["budgets"].as_array().cloned().unwrap_or_default() {
        tx.execute("INSERT OR REPLACE INTO budgets(category, limit_cents) VALUES(?1, ?2)", params![s(&o, "category"), o["limit_cents"].as_i64().unwrap_or(0)])?;
        counts.1 += 1;
    }
    for o in v["events"].as_array().cloned().unwrap_or_default() {
        counts.2 += tx.execute(
            "INSERT OR IGNORE INTO events(id, title, description, category, start, end, all_day, reminder_minutes, source, external_id, created_at)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            params![s(&o, "id"), s(&o, "title"), s(&o, "description"), s(&o, "category"), s(&o, "start"), s(&o, "end"),
                    o["all_day"].as_i64().unwrap_or(0), o["reminder_minutes"].as_i64(), s(&o, "source"), o["external_id"].as_str(), s(&o, "created_at")],
        )?;
    }
    // Absent des sauvegardes antérieures à la 0.5.0.
    for o in v["gameSessions"].as_array().cloned().unwrap_or_default() {
        tx.execute(
            "INSERT OR IGNORE INTO game_sessions(id, path, name, started_at, duration_secs, cpu_avg, cpu_temp_max, gpu_avg, gpu_temp_max, ram_max, vram_max)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            params![s(&o, "id"), s(&o, "path"), s(&o, "name"), o["started_at"].as_i64().unwrap_or(0), o["duration_secs"].as_i64().unwrap_or(0),
                    o["cpu_avg"].as_f64(), o["cpu_temp_max"].as_f64(), o["gpu_avg"].as_f64(), o["gpu_temp_max"].as_f64(),
                    o["ram_max"].as_i64(), o["vram_max"].as_i64()],
        )?;
    }
    tx.commit()?;
    Ok(json!({ "transactions": counts.0, "budgets": counts.1, "events": counts.2 }))
}

#[tauri::command]
pub fn data_reset(db: State<'_, Db>, scope: String) -> AppResult<()> {
    let conn = db.0.lock();
    match scope.as_str() {
        "finances" => conn.execute_batch("DELETE FROM transactions; DELETE FROM budgets; DELETE FROM settings WHERE key = 'finance.opening';")?,
        "games" => conn.execute_batch("DELETE FROM game_sessions;")?,
        "agenda" => conn.execute_batch("DELETE FROM events;")?,
        _ => return Err(AppError::msg("Portée inconnue")),
    }
    Ok(())
}

#[tauri::command]
pub fn app_info(app: AppHandle) -> Value {
    let dir = app.path().app_data_dir().map(|p| p.to_string_lossy().to_string()).unwrap_or_default();
    json!({
        "version": app.package_info().version.to_string(),
        "name": app.package_info().name,
        "dataDir": dir,
        "tauri": tauri::VERSION,
        "platform": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "shopifyApiVersion": crate::shopify::API_VERSION,
    })
}
