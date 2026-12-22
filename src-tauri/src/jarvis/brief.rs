//! « L'actu de mes stats » : l'essentiel, ce qui a changé depuis le dernier résumé et ce qui
//! mérite l'attention. Tout est calculé ici ; l'IA ne fait que le raconter.
use super::facts::{change, date, duration, money, money_diff, number, plural, Block};
use super::intent;
use super::tools::{budgets, capital, computer, event_soon, event_time, events, last_transaction, sessions, shopify_connected, shopify_report, total};
use crate::{db::Db, error::AppResult, finance, google, settings, system};
use chrono::{DateTime, Datelike, Duration, Local, NaiveDate};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tauri::{AppHandle, Manager};

const KEY: &str = "jarvis.brief";
/// Deux résumés rapprochés gardent le même point de comparaison.
const SAME_BRIEF: i64 = 3600;

/// Relevé pris à chaque résumé, pour savoir ce qui a changé au suivant.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Reading {
    pub at: DateTime<Local>,
    pub revenue_cents: Option<i64>,
    pub orders: Option<i64>,
    pub expense_cents: i64,
    pub transactions: i64,
}

#[derive(Serialize, Deserialize, Default)]
struct Memory {
    baseline: Option<Reading>,
    latest: Option<Reading>,
}

/// Point de comparaison à utiliser, et mémoire à garder.
fn advance(m: Memory, now: Reading) -> (Option<Reading>, Memory) {
    let baseline = match &m.latest {
        Some(l) if (now.at - l.at).num_seconds() < SAME_BRIEF => m.baseline,
        _ => m.latest,
    };
    (baseline.clone(), Memory { baseline, latest: Some(now) })
}

fn ago(at: DateTime<Local>, now: DateTime<Local>) -> String {
    let days = (now.date_naive() - at.date_naive()).num_days();
    let t = at.format("%H:%M");
    match days {
        0 => format!("aujourd'hui à {t}"),
        1 => format!("hier à {t}"),
        _ => format!("le {} à {t}", date(at.date_naive())),
    }
}

/// Changements depuis le relevé précédent. Les totaux du mois ne se comparent que dans le même mois.
fn changes(before: &Reading, now: &Reading, played: (usize, i64), currency: &str) -> Vec<String> {
    let mut out = vec![];
    let same_month = (before.at.year(), before.at.month()) == (now.at.year(), now.at.month());
    if let (true, Some(a), Some(b)) = (same_month, before.orders, now.orders) {
        let (n, cents) = (b - a, now.revenue_cents.unwrap_or(0) - before.revenue_cents.unwrap_or(0));
        if n > 0 {
            out.push(format!("{}, {} de chiffre d'affaires", plural(n as usize, "nouvelle commande", "nouvelles commandes"), money_diff(cents, currency)));
        } else if n == 0 {
            out.push("aucune nouvelle commande".into());
        }
    }
    let n = now.transactions - before.transactions;
    if n > 0 {
        let spent = if same_month && now.expense_cents > before.expense_cents { format!(", {} de dépenses", money_diff(now.expense_cents - before.expense_cents, currency)) } else { String::new() };
        out.push(format!("{}{spent}", plural(n as usize, "nouvelle opération bancaire", "nouvelles opérations bancaires")));
    }
    if played.0 > 0 {
        out.push(format!("{} ({})", plural(played.0, "partie jouée", "parties jouées"), duration(played.1)));
    }
    out
}

/// Dépenses, budgets et fraîcheur des données.
fn finances(db: &Db, today: NaiveDate, b: &mut Block, cur: &str) -> AppResult<Option<String>> {
    let Some(last) = last_transaction(db)? else {
        b.line("Finances", "aucune opération enregistrée dans Pulse");
        return Ok(None);
    };
    let p = intent::period("ce_mois", today).unwrap();
    let (spent, _) = total(db, "expense", p.from, p.to, None, None)?;
    let (income, _) = total(db, "income", p.from, p.to, None, None)?;
    let (from, to, _) = p.prev.unwrap();
    let (before, _) = total(db, "expense", from, to, None, None)?;
    let diff = change(spent as f64, before as f64);
    b.line("Dépenses du mois", format!("{}{}", money(spent, cur), diff.as_ref().map(|c| format!(" ({c} par rapport au mois dernier à la même date, {})", money(before, cur))).unwrap_or_default()));
    b.line("Revenus du mois", money(income, cur));
    b.line("Solde du compte", money(finance::balance(db)?, cur));
    if let Some(s) = finance::savings(db)? {
        b.line("Épargne totale", money(s, cur));
    }
    if before > 0 && spent as f64 > before as f64 * 1.2 {
        b.alerts.push(format!("Vous dépensez {} de plus que le mois dernier.", diff.unwrap_or_default().trim_start_matches('+')));
    }
    for (cat, limit) in budgets(db)? {
        let (s, _) = total(db, "expense", p.from, p.to, Some(&cat), None)?;
        let name = intent::category(&cat).map(|c| c.1.to_string()).unwrap_or_else(|| capital(&cat));
        if s > limit {
            b.alerts.push(format!("Le budget {} est dépassé de {}.", name.to_lowercase(), money(s - limit, cur)));
        } else if s as f64 >= limit as f64 * 0.9 {
            b.alerts.push(format!("Il ne reste que {} en {}.", money(limit - s, cur), name.to_lowercase()));
        }
    }
    let old = (today - last).num_days();
    if old >= 10 {
        b.alerts.push(format!("Rien n'est noté dans vos finances depuis le {}.", date(last)));
    }
    Ok(Some(format!("{} de dépenses", money(spent, cur))))
}

fn sales(r: &Value, b: &mut Block) -> Option<(i64, i64, String)> {
    let kpi = |k: &str| (r["kpis"][k]["value"].as_f64(), r["kpis"][k]["prev"].as_f64());
    let currency = r["currency"].as_str().unwrap_or("EUR");
    let cents = |v: f64| (v * 100.0).round() as i64;
    let (Some(revenue), Some(orders)) = (kpi("revenue").0, kpi("orders").0) else {
        b.line("Ventes", "Shopify n'a pas donné les chiffres");
        return None;
    };
    let before = kpi("revenue").1.unwrap_or(0.0);
    let diff = change(revenue, before);
    b.line("Chiffre d'affaires du mois", format!("{}{}", money(cents(revenue), currency), diff.as_ref().map(|c| format!(" ({c} par rapport au mois dernier à la même date)")).unwrap_or_default()));
    b.line("Commandes du mois", number(orders, 0));
    if before > 0.0 && revenue < before * 0.8 {
        b.alerts.push(format!("Les ventes baissent de {} par rapport au mois dernier.", diff.unwrap_or_default().trim_start_matches('-')));
    }
    let head = format!("{} de ventes", money(cents(revenue), currency));
    Some((cents(revenue), orders as i64, head))
}

pub async fn block(app: &AppHandle) -> AppResult<Block> {
    let now = Local::now();
    let today = now.date_naive();
    let mut b = Block::new("Résumé");
    let mut head = vec![];
    let mut coming: Option<String> = None;

    // Shopify d'abord : c'est la seule partie qui passe par internet.
    let month = intent::period("ce_mois", today).unwrap();
    let report = if shopify_connected(app) { Some(shopify_report(app, "ce_mois", &month).await) } else { None };
    let mut sold = None;
    match report {
        None => b.line("Ventes", "boutique Shopify non connectée"),
        Some(Err(e)) => {
            b.line("Ventes", "lecture impossible");
            b.alerts.push(format!("Je n'arrive pas à lire vos ventes : {e}."));
        }
        Some(Ok(r)) => {
            sold = sales(&r, &mut b);
            head.extend(sold.as_ref().map(|s| s.2.clone()));
        }
    }

    let db = app.state::<Db>();
    let currency = finance::currency(&db);
    head.extend(finances(&db, today, &mut b, &currency)?);

    if let Some(s) = system::latest(app) {
        let pc = computer(&s);
        b.line("PC", pc.lines.iter().filter(|l| ["Processeur", "Carte graphique", "Mémoire vive"].iter().any(|k| l.label.starts_with(k))).map(|l| format!("{} à {}", l.label.split(" (").next().unwrap_or("").to_lowercase(), l.value.split(',').next().unwrap_or(""))).collect::<Vec<_>>().join(", "));
        b.alerts.extend(pc.alerts);
    }

    let week = sessions(&db, today - Duration::days(6), today)?;
    let secs: i64 = week.iter().map(|s| s.duration_secs).sum();
    b.line("Parties, 7 derniers jours", match week.first() {
        Some(s) => format!("{} en {}, la dernière sur {}", duration(secs), plural(week.len(), "partie", "parties"), s.name),
        None => "aucune".into(),
    });

    let next = events(&db, &now.format("%Y-%m-%dT%H:%M").to_string(), &(now + Duration::days(7)).format("%Y-%m-%dT%H:%M").to_string())?;
    match next.first() {
        None => b.line("Agenda, 7 prochains jours", "rien de prévu"),
        Some(e) => {
            coming = Some(format!("À venir : {}, {}.", e.title, event_soon(e)));
            for e in next.iter().take(3) {
                b.line(format!("Agenda, {}", event_time(e)), e.title.clone());
            }
            let soon = (now + Duration::hours(2)).format("%Y-%m-%dT%H:%M").to_string();
            if !e.all_day && e.start <= soon && e.start >= now.format("%Y-%m-%dT%H:%M").to_string() {
                b.alerts.push(format!("« {} » commence bientôt.", e.title));
            }
        }
    }
    if let Some(e) = google::last_error(&db) {
        b.alerts.push(format!("Google Agenda ne répond pas : {e}"));
    }

    // Ce qui a changé.
    let (expense, _) = total(&db, "expense", month.from, month.to, None, None)?;
    let transactions = db.0.lock().query_row("SELECT COUNT(*) FROM transactions", [], |r| r.get(0))?;
    let reading = Reading { at: now, revenue_cents: sold.as_ref().map(|s| s.0), orders: sold.as_ref().map(|s| s.1), expense_cents: expense, transactions };
    let memory: Memory = settings::get_raw(&db, KEY)?.and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default();
    let (before, memory) = advance(memory, reading.clone());
    settings::set_raw(&db, KEY, &serde_json::to_value(&memory)?)?;
    if let Some(before) = &before {
        let since: Vec<_> = sessions(&db, before.at.date_naive(), today)?.into_iter().filter(|s| s.started_at >= before.at.timestamp_millis()).collect();
        let list = changes(before, &reading, (since.len(), since.iter().map(|s| s.duration_secs).sum()), &currency);
        let text = if list.is_empty() { "rien de nouveau".to_string() } else { list.join(" ; ") };
        b.line(format!("Depuis votre dernier résumé ({})", ago(before.at, now)), text);
    }

    b.headline = if head.is_empty() { "Rien à signaler.".into() } else { format!("{} ce mois-ci.", capital(&head.join(" et "))) };
    if let Some(c) = coming {
        b.headline += &format!(" {c}");
    }
    Ok(b)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn at(m: u32, d: u32, h: u32) -> Reading {
        Reading { at: Local.with_ymd_and_hms(2026, m, d, h, 0, 0).unwrap(), revenue_cents: Some(10_000), orders: Some(4), expense_cents: 5_000, transactions: 10 }
    }

    #[test]
    fn compares_with_the_previous_brief() {
        let (none, m) = advance(Memory::default(), at(12, 20, 9));
        assert_eq!(none, None);
        // Redemandé dans l'heure : toujours pas de point de comparaison plus ancien.
        let mut soon = at(12, 20, 9);
        soon.at += Duration::minutes(5);
        let (b, m) = advance(m, soon.clone());
        assert_eq!(b, None);
        let (b, m) = advance(m, at(12, 21, 18));
        assert_eq!(b, Some(soon.clone()));
        let mut again = at(12, 21, 18);
        again.at += Duration::minutes(10);
        assert_eq!(advance(m, again).0, Some(soon), "même comparaison pour un résumé redemandé");
    }

    #[test]
    fn lists_changes() {
        let (a, mut b) = (at(12, 20, 9), at(12, 21, 9));
        assert_eq!(changes(&a, &b, (0, 0), "EUR"), ["aucune nouvelle commande"]);
        b.orders = Some(6);
        b.revenue_cents = Some(14_050);
        b.transactions = 11;
        b.expense_cents = 7_000;
        assert_eq!(
            changes(&a, &b, (2, 6000), "EUR"),
            ["2 nouvelles commandes, +40,50\u{a0}€ de chiffre d'affaires", "1 nouvelle opération bancaire, +20\u{a0}€ de dépenses", "2 parties jouées (1 h 40)"]
        );
        // Changement de mois : les totaux repartent de zéro, on ne les compare pas.
        let mut jan = at(1, 2, 9);
        jan.orders = Some(1);
        assert!(changes(&a, &jan, (0, 0), "EUR").is_empty());
    }

    #[test]
    fn warns_about_budgets_and_old_data() {
        let (db, dir) = super::super::tools::tests::temp_db();
        let spend = super::super::tools::tests::spend;
        spend(&db, "2026-12-02", "restaurants", "a", 9_500);
        spend(&db, "2026-12-02", "loisirs", "b", 6_000);
        spend(&db, "2026-11-02", "loisirs", "b", 5_000);
        db.0.lock().execute_batch("INSERT INTO budgets VALUES('restaurants', 10000); INSERT INTO budgets VALUES('loisirs', 5000);").unwrap();
        let mut b = Block::new("x");
        finances(&db, "2026-12-22".parse().unwrap(), &mut b, "EUR").unwrap();
        assert_eq!(b.alerts.len(), 4, "{:?}", b.alerts);
        assert!(b.alerts[0].contains("210,0\u{a0}% de plus"));
        assert!(b.alerts.contains(&"Le budget loisirs est dépassé de 10\u{a0}€.".to_string()) && b.alerts.contains(&"Il ne reste que 5\u{a0}€ en restaurants.".to_string()));
        assert!(b.alerts[3].contains("2 décembre"));
        drop(db);
        let _ = std::fs::remove_dir_all(dir);
    }
}
