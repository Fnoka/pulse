//! Finances personnelles : saisie manuelle, budgets, import CSV de relevés.
//! Aucune donnée bancaire d'identification n'est stockée.
use crate::{
    db::Db,
    error::{AppError, AppResult},
    settings,
};
use chrono::{Datelike, Local, NaiveDate};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::BTreeMap;
use tauri::State;

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Transaction {
    pub id: String,
    pub kind: String,
    pub amount_cents: i64,
    pub category: String,
    pub description: String,
    pub date: String,
    pub source: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TxInput {
    pub kind: String,
    pub amount_cents: i64,
    pub category: String,
    pub description: String,
    pub date: String,
}

fn validate(input: &TxInput) -> AppResult<()> {
    if !["income", "expense", "saving"].contains(&input.kind.as_str()) {
        return Err(AppError::msg("Type de transaction inconnu"));
    }
    if input.kind != "saving" && input.amount_cents <= 0 {
        return Err(AppError::msg("Le montant doit être positif"));
    }
    if input.amount_cents == 0 {
        return Err(AppError::msg("Le montant ne peut pas être nul"));
    }
    NaiveDate::parse_from_str(&input.date, "%Y-%m-%d")
        .map_err(|_| AppError::msg("Date invalide (attendu AAAA-MM-JJ)"))?;
    if input.category.trim().is_empty() {
        return Err(AppError::msg("Catégorie requise"));
    }
    Ok(())
}

fn row_to_tx(r: &rusqlite::Row) -> rusqlite::Result<Transaction> {
    Ok(Transaction {
        id: r.get(0)?,
        kind: r.get(1)?,
        amount_cents: r.get(2)?,
        category: r.get(3)?,
        description: r.get(4)?,
        date: r.get(5)?,
        source: r.get(6)?,
    })
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct TxFilter {
    pub month: Option<String>,
    pub kind: Option<String>,
    pub category: Option<String>,
    pub search: Option<String>,
    pub limit: Option<i64>,
}

#[tauri::command]
pub fn finance_list(db: State<'_, Db>, filter: Option<TxFilter>) -> AppResult<Vec<Transaction>> {
    let f = filter.unwrap_or_default();
    let mut sql = String::from(
        "SELECT id, kind, amount_cents, category, description, date, source FROM transactions WHERE 1=1",
    );
    let mut args: Vec<String> = vec![];
    if let Some(m) = f.month.filter(|m| !m.is_empty()) {
        sql.push_str(" AND substr(date,1,7) = ?");
        args.push(m);
    }
    if let Some(k) = f.kind.filter(|k| !k.is_empty()) {
        sql.push_str(" AND kind = ?");
        args.push(k);
    }
    if let Some(c) = f.category.filter(|c| !c.is_empty()) {
        sql.push_str(" AND category = ?");
        args.push(c);
    }
    if let Some(s) = f.search.filter(|s| !s.is_empty()) {
        sql.push_str(" AND (description LIKE ? OR category LIKE ?)");
        let like = format!("%{}%", s);
        args.push(like.clone());
        args.push(like);
    }
    sql.push_str(" ORDER BY date DESC, created_at DESC");
    let limit = f.limit.unwrap_or(500).clamp(1, 5000);
    sql.push_str(&format!(" LIMIT {}", limit));
    let conn = db.0.lock();
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt
        .query_map(rusqlite::params_from_iter(args.iter()), row_to_tx)?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

#[tauri::command]
pub fn finance_add(db: State<'_, Db>, input: TxInput) -> AppResult<Transaction> {
    validate(&input)?;
    let id = uuid::Uuid::new_v4().to_string();
    let conn = db.0.lock();
    conn.execute(
        "INSERT INTO transactions(id, kind, amount_cents, category, description, date, source, created_at)
         VALUES(?1, ?2, ?3, ?4, ?5, ?6, 'manual', ?7)",
        params![
            id,
            input.kind,
            input.amount_cents,
            input.category.trim(),
            input.description.trim(),
            input.date,
            Local::now().to_rfc3339()
        ],
    )?;
    Ok(Transaction {
        id,
        kind: input.kind,
        amount_cents: input.amount_cents,
        category: input.category.trim().into(),
        description: input.description.trim().into(),
        date: input.date,
        source: "manual".into(),
    })
}

#[tauri::command]
pub fn finance_update(db: State<'_, Db>, id: String, input: TxInput) -> AppResult<()> {
    validate(&input)?;
    let conn = db.0.lock();
    let n = conn.execute(
        "UPDATE transactions SET kind=?2, amount_cents=?3, category=?4, description=?5, date=?6 WHERE id=?1",
        params![
            id,
            input.kind,
            input.amount_cents,
            input.category.trim(),
            input.description.trim(),
            input.date
        ],
    )?;
    if n == 0 {
        return Err(AppError::msg("Transaction introuvable"));
    }
    Ok(())
}

#[tauri::command]
pub fn finance_delete(db: State<'_, Db>, id: String) -> AppResult<()> {
    db.0.lock()
        .execute("DELETE FROM transactions WHERE id = ?1", params![id])?;
    Ok(())
}

#[derive(Serialize, Deserialize, Default, Clone)]
#[serde(rename_all = "camelCase")]
pub struct FinanceOpening {
    pub balance_cents: i64,
    pub savings_cents: i64,
    pub currency: String,
}

fn opening(db: &Db) -> FinanceOpening {
    settings::get_raw(db, "finance.opening")
        .ok()
        .flatten()
        .and_then(|v| serde_json::from_value(v).ok())
        .unwrap_or(FinanceOpening {
            balance_cents: 0,
            savings_cents: 0,
            currency: "EUR".into(),
        })
}

#[tauri::command]
pub fn finance_get_opening(db: State<'_, Db>) -> AppResult<FinanceOpening> {
    Ok(opening(&db))
}

#[tauri::command]
pub fn finance_set_opening(db: State<'_, Db>, value: FinanceOpening) -> AppResult<()> {
    settings::set_raw(&db, "finance.opening", &serde_json::to_value(value)?)
}

#[tauri::command]
pub fn finance_set_budget(db: State<'_, Db>, category: String, limit_cents: i64) -> AppResult<()> {
    let conn = db.0.lock();
    if limit_cents <= 0 {
        conn.execute("DELETE FROM budgets WHERE category = ?1", params![category])?;
    } else {
        conn.execute(
            "INSERT INTO budgets(category, limit_cents) VALUES(?1, ?2)
             ON CONFLICT(category) DO UPDATE SET limit_cents = excluded.limit_cents",
            params![category, limit_cents],
        )?;
    }
    Ok(())
}

fn month_shift(y: i32, m: u32, delta: i32) -> (i32, u32) {
    let total = y * 12 + (m as i32 - 1) + delta;
    (total.div_euclid(12), (total.rem_euclid(12) + 1) as u32)
}

#[tauri::command]
pub fn finance_summary(db: State<'_, Db>, month: Option<String>) -> AppResult<serde_json::Value> {
    let today = Local::now().date_naive();
    let month = month.unwrap_or_else(|| today.format("%Y-%m").to_string());
    let (y, m) = {
        let d = NaiveDate::parse_from_str(&format!("{}-01", month), "%Y-%m-%d")
            .map_err(|_| AppError::msg("Mois invalide"))?;
        (d.year(), d.month())
    };
    let (py, pm) = month_shift(y, m, -1);
    let prev_month = format!("{:04}-{:02}", py, pm);
    let op = opening(&db);
    let conn = db.0.lock();

    let tx_count: i64 = conn.query_row("SELECT COUNT(*) FROM transactions", [], |r| r.get(0))?;

    // Totaux par mois et par type (toute la période) pour reconstruire les soldes.
    let mut per_month: BTreeMap<String, (i64, i64, i64)> = BTreeMap::new();
    {
        let mut stmt = conn.prepare(
            "SELECT substr(date,1,7) AS ym, kind, SUM(amount_cents) FROM transactions
             WHERE date <= ?1 GROUP BY ym, kind",
        )?;
        let today_s = today.format("%Y-%m-%d").to_string();
        let rows = stmt.query_map(params![today_s], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?))
        })?;
        for row in rows {
            let (ym, kind, sum) = row?;
            let e = per_month.entry(ym).or_insert((0, 0, 0));
            match kind.as_str() {
                "income" => e.0 += sum,
                "expense" => e.1 += sum,
                _ => e.2 += sum,
            }
        }
    }

    // Série des 12 derniers mois (jusqu'au mois sélectionné).
    let mut series = vec![];
    let mut bal = op.balance_cents;
    let mut sav = op.savings_cents;
    let first_series = {
        let (sy, sm) = month_shift(y, m, -11);
        format!("{:04}-{:02}", sy, sm)
    };
    for (ym, (inc, exp, s)) in per_month.iter() {
        if ym.as_str() < first_series.as_str() {
            bal += inc - exp - s;
            sav += s;
        }
    }
    for i in (0..12).rev() {
        let (sy, sm) = month_shift(y, m, -i);
        let key = format!("{:04}-{:02}", sy, sm);
        let (inc, exp, s) = per_month.get(&key).cloned().unwrap_or((0, 0, 0));
        bal += inc - exp - s;
        sav += s;
        series.push(json!({
            "month": key, "incomeCents": inc, "expenseCents": exp, "savingCents": s,
            "balanceCents": bal, "savingsCents": sav, "netWorthCents": bal + sav
        }));
    }

    // Solde actuel (à aujourd'hui).
    let (mut cur_bal, mut cur_sav) = (op.balance_cents, op.savings_cents);
    for (_, (inc, exp, s)) in per_month.iter() {
        cur_bal += inc - exp - s;
        cur_sav += s;
    }

    let sum_kind = |kind: &str, ym: &str| -> rusqlite::Result<i64> {
        conn.query_row(
            "SELECT COALESCE(SUM(amount_cents),0) FROM transactions WHERE kind=?1 AND substr(date,1,7)=?2",
            params![kind, ym],
            |r| r.get(0),
        )
    };
    let month_income = sum_kind("income", &month)?;
    let month_expense = sum_kind("expense", &month)?;
    let month_saving = sum_kind("saving", &month)?;
    let prev_expense = sum_kind("expense", &prev_month)?;
    let prev_income = sum_kind("income", &prev_month)?;

    let by_cat = |ym: &str| -> rusqlite::Result<Vec<(String, i64)>> {
        let mut stmt = conn.prepare(
            "SELECT category, SUM(amount_cents) s FROM transactions
             WHERE kind='expense' AND substr(date,1,7)=?1 GROUP BY category ORDER BY s DESC",
        )?;
        let rows = stmt.query_map(params![ym], |r| Ok((r.get(0)?, r.get(1)?)))?;
        rows.collect()
    };
    let cats = by_cat(&month)?;
    let prev_cats: BTreeMap<String, i64> = by_cat(&prev_month)?.into_iter().collect();

    let mut budgets = vec![];
    let mut budget_total = 0i64;
    {
        let mut stmt = conn.prepare("SELECT category, limit_cents FROM budgets ORDER BY category")?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?;
        for row in rows {
            let (cat, limit) = row?;
            budget_total += limit;
            let spent = cats.iter().find(|(c, _)| *c == cat).map(|(_, s)| *s).unwrap_or(0);
            budgets.push(json!({"category": cat, "limitCents": limit, "spentCents": spent}));
        }
    }

    Ok(json!({
        "month": month,
        "currency": op.currency,
        "hasData": tx_count > 0 || op.balance_cents != 0 || op.savings_cents != 0,
        "transactionCount": tx_count,
        "balanceCents": cur_bal,
        "savingsCents": cur_sav,
        "netWorthCents": cur_bal + cur_sav,
        "monthIncomeCents": month_income,
        "monthExpenseCents": month_expense,
        "monthSavingCents": month_saving,
        "prevMonthIncomeCents": prev_income,
        "prevMonthExpenseCents": prev_expense,
        "budgetTotalCents": budget_total,
        "budgetRemainingCents": if budget_total > 0 { Some(budget_total - month_expense) } else { None },
        "byCategory": cats.iter().map(|(c, s)| json!({
            "category": c, "amountCents": s, "prevAmountCents": prev_cats.get(c).cloned().unwrap_or(0)
        })).collect::<Vec<_>>(),
        "budgets": budgets,
        "series": series,
    }))
}

// ---------- Import CSV ----------

fn detect_delimiter(sample: &str) -> u8 {
    let first = sample.lines().next().unwrap_or("");
    let counts = [b';', b',', b'\t', b'|']
        .iter()
        .map(|d| (*d, first.matches(*d as char).count()))
        .max_by_key(|(_, c)| *c);
    counts.map(|(d, _)| d).unwrap_or(b';')
}

fn read_text(path: &str) -> AppResult<String> {
    let bytes = std::fs::read(path)?;
    // Les relevés français sont souvent en Windows-1252 : repli octet → char si l'UTF-8 échoue.
    Ok(match String::from_utf8(bytes.clone()) {
        Ok(s) => s.trim_start_matches('\u{feff}').to_string(),
        Err(_) => bytes.iter().map(|b| *b as char).collect(),
    })
}

#[tauri::command]
pub fn finance_csv_preview(path: String) -> AppResult<serde_json::Value> {
    let text = read_text(&path)?;
    let delim = detect_delimiter(&text);
    let mut rdr = csv::ReaderBuilder::new()
        .delimiter(delim)
        .flexible(true)
        .has_headers(true)
        .from_reader(text.as_bytes());
    let headers: Vec<String> = rdr.headers()?.iter().map(|h| h.trim().to_string()).collect();
    let mut rows = vec![];
    for rec in rdr.records().take(8) {
        let rec = rec?;
        rows.push(rec.iter().map(|s| s.trim().to_string()).collect::<Vec<_>>());
    }
    Ok(json!({ "delimiter": (delim as char).to_string(), "headers": headers, "rows": rows }))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CsvMapping {
    pub date_col: usize,
    pub description_col: usize,
    pub amount_col: Option<usize>,
    pub debit_col: Option<usize>,
    pub credit_col: Option<usize>,
    pub default_expense_category: String,
    pub default_income_category: String,
}

fn parse_amount(raw: &str) -> Option<i64> {
    let mut s: String = raw
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '\u{a0}' && *c != '\u{202f}' && *c != '€' && *c != '$')
        .collect();
    if s.is_empty() {
        return None;
    }
    // "1.234,56" ou "1,234.56" ou "1234,56"
    if let (Some(pc), Some(pd)) = (s.rfind(','), s.rfind('.')) {
        if pc > pd {
            s = s.replace('.', "").replace(',', ".");
        } else {
            s = s.replace(',', "");
        }
    } else if s.contains(',') {
        s = s.replace(',', ".");
    }
    let v: f64 = s.parse().ok()?;
    Some((v * 100.0).round() as i64)
}

fn parse_date(raw: &str) -> Option<NaiveDate> {
    let s = raw.trim();
    for fmt in ["%d/%m/%Y", "%Y-%m-%d", "%d-%m-%Y", "%d.%m.%Y", "%d/%m/%y", "%Y/%m/%d"] {
        if let Ok(d) = NaiveDate::parse_from_str(s, fmt) {
            return Some(d);
        }
    }
    None
}

#[tauri::command]
pub fn finance_csv_import(db: State<'_, Db>, path: String, mapping: CsvMapping) -> AppResult<serde_json::Value> {
    let text = read_text(&path)?;
    let delim = detect_delimiter(&text);
    let mut rdr = csv::ReaderBuilder::new()
        .delimiter(delim)
        .flexible(true)
        .has_headers(true)
        .from_reader(text.as_bytes());
    let mut conn = db.0.lock();
    let txn = conn.transaction()?;
    let (mut imported, mut skipped, mut invalid) = (0, 0, 0);
    let now = Local::now().to_rfc3339();
    for rec in rdr.records() {
        let rec = match rec {
            Ok(r) => r,
            Err(_) => {
                invalid += 1;
                continue;
            }
        };
        let get = |i: usize| rec.get(i).unwrap_or("").trim().to_string();
        let Some(date) = parse_date(&get(mapping.date_col)) else {
            invalid += 1;
            continue;
        };
        let amount = if let Some(c) = mapping.amount_col {
            parse_amount(&get(c))
        } else {
            let debit = mapping.debit_col.and_then(|c| parse_amount(&get(c))).unwrap_or(0).abs();
            let credit = mapping.credit_col.and_then(|c| parse_amount(&get(c))).unwrap_or(0).abs();
            if debit == 0 && credit == 0 { None } else { Some(credit - debit) }
        };
        let Some(amount) = amount.filter(|a| *a != 0) else {
            invalid += 1;
            continue;
        };
        let desc = get(mapping.description_col);
        let (kind, cat) = if amount < 0 {
            ("expense", mapping.default_expense_category.as_str())
        } else {
            ("income", mapping.default_income_category.as_str())
        };
        let date_s = date.format("%Y-%m-%d").to_string();
        let hash = format!("{}|{}|{}", date_s, amount, desc.to_lowercase());
        let n = txn.execute(
            "INSERT OR IGNORE INTO transactions(id, kind, amount_cents, category, description, date, source, import_hash, created_at)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, 'csv', ?7, ?8)",
            params![uuid::Uuid::new_v4().to_string(), kind, amount.abs(), cat, desc, date_s, hash, now],
        )?;
        if n == 0 { skipped += 1 } else { imported += 1 }
    }
    txn.commit()?;
    Ok(json!({ "imported": imported, "duplicates": skipped, "invalid": invalid }))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn amounts() {
        assert_eq!(parse_amount("-1 234,56 €"), Some(-123456));
        assert_eq!(parse_amount("1,234.56"), Some(123456));
        assert_eq!(parse_amount("12,5"), Some(1250));
        assert_eq!(parse_amount(""), None);
    }
    #[test]
    fn months() {
        assert_eq!(month_shift(2026, 1, -1), (2025, 12));
        assert_eq!(month_shift(2026, 12, 1), (2027, 1));
        assert_eq!(month_shift(2026, 3, -11), (2025, 4));
    }
}
