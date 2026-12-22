//! Consultations mises à la disposition de Jarvis.
//!
//! Chaque fonction déclare son accès. Cette version n'exécute que les lectures : une future
//! fonction « action » sera refusée ici tant qu'une confirmation n'aura pas été prévue.
use super::facts::{change, date, duration, gigabytes, money, money_diff, number, plural, Block};
use super::intent::{self, Call, Period};
use super::{brief, steam};
use crate::{
    agenda, apps,
    db::Db,
    error::{AppError, AppResult},
    finance, games, shopify, system,
};
use chrono::{Local, NaiveDate, NaiveDateTime, TimeZone};
use rusqlite::params;
use serde_json::{json, Value};
use tauri::{AppHandle, Manager};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Access {
    Read,
    /// Réservé aux prochaines versions (créer un événement, lancer une application…).
    #[allow(dead_code)]
    Action,
}

pub struct Tool {
    pub name: &'static str,
    pub access: Access,
    /// Ce que Jarvis affiche pendant la consultation.
    pub step: &'static str,
    pub description: &'static str,
    /// Paramètres : (nom, description).
    pub params: &'static [(&'static str, &'static str)],
}

const PAST: (&str, &str) = (
    "periode",
    "aujourdhui, hier, cette_semaine, semaine_derniere, 7_jours, 30_jours, ce_mois, mois_dernier, cette_annee, ou un mois précis au format AAAA-MM",
);

pub const TOOLS: &[Tool] = &[
    Tool {
        name: "resume",
        access: Access::Read,
        step: "Je fais le tour de vos données",
        description: "Résumé général : ventes, finances, PC, parties, agenda, changements et points d'attention. À utiliser pour « l'actu de mes stats » ou « quoi de neuf ».",
        params: &[],
    },
    Tool {
        name: "finances",
        access: Access::Read,
        step: "Je consulte vos finances",
        description: "Finances personnelles : dépenses, revenus, épargne totale, solde du compte, budgets. Avec une catégorie ou une recherche, le détail des dépenses correspondantes.",
        params: &[
            PAST,
            ("sujet", "ce que la question demande : epargne (total mis de côté), solde (argent sur le compte), revenus, budgets ou depenses"),
            ("categorie", "restaurants, alimentation, transport, loisirs, abonnements, achats, logement, sante, banque, especes ou autres"),
            ("recherche", "nom d'un marchand ou mot du libellé, par exemple Amazon"),
        ],
    },
    Tool {
        name: "ventes",
        access: Access::Read,
        step: "J'interroge votre boutique Shopify",
        description: "Boutique Shopify : chiffre d'affaires, commandes, panier moyen, visiteurs, remboursements, meilleurs produits.",
        params: &[PAST],
    },
    Tool {
        name: "etat_pc",
        access: Access::Read,
        step: "Je prends le pouls de votre PC",
        description: "État actuel du PC : processeur, carte graphique, mémoire, températures, espace disque.",
        params: &[],
    },
    Tool {
        name: "applications",
        access: Access::Read,
        step: "Je regarde ce qui tourne",
        description: "Applications ouvertes qui utilisent le plus le processeur et la mémoire en ce moment.",
        params: &[],
    },
    Tool {
        name: "parties",
        access: Access::Read,
        step: "Je relis vos parties",
        description: "Parties de jeu enregistrées : temps de jeu, jeux, températures.",
        params: &[PAST, ("jeu", "nom du jeu")],
    },
    Tool {
        name: "agenda",
        access: Access::Read,
        step: "Je consulte votre agenda",
        description: "Événements et rendez-vous.",
        params: &[("periode", "aujourdhui, demain, cette_semaine, semaine_prochaine, 7_prochains_jours, 30_prochains_jours ou AAAA-MM")],
    },
    Tool {
        name: "notes_de_jeu",
        access: Access::Read,
        step: "Je cherche les notes de mise à jour",
        description: "Sur internet, les dernières notes de mise à jour officielles d'un jeu présent sur Steam : buffs, nerfs, équilibrage d'un personnage.",
        params: &[("jeu", "nom du jeu ; vide pour le jeu en cours ou le dernier joué"), ("sujet", "personnage, arme ou carte à chercher")],
    },
];

pub fn find(name: &str) -> Option<&'static Tool> {
    TOOLS.iter().find(|t| t.name == name)
}

/// Description des consultations au format attendu par Ollama (et réutilisable pour Claude).
pub fn schema() -> Value {
    TOOLS
        .iter()
        .filter(|t| t.access == Access::Read)
        .map(|t| {
            let props: serde_json::Map<String, Value> =
                t.params.iter().map(|(n, d)| (n.to_string(), json!({ "type": "string", "description": d }))).collect();
            json!({ "type": "function", "function": {
                "name": t.name, "description": t.description,
                "parameters": { "type": "object", "properties": props, "required": [] }
            }})
        })
        .collect()
}

pub async fn run(app: &AppHandle, call: &Call) -> AppResult<Block> {
    let tool = find(&call.name).ok_or_else(|| AppError::msg(format!("Consultation inconnue : {}", call.name)))?;
    if tool.access != Access::Read {
        return Err(AppError::msg("Jarvis ne peut rien modifier dans cette version."));
    }
    let arg = |k: &str| call.args[k].as_str().map(str::trim).filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("null")).map(String::from);
    let today = Local::now().date_naive();
    let period = |default: &str| {
        let key = arg("periode").unwrap_or_else(|| default.into());
        intent::period(&key, today).ok_or_else(|| AppError::msg(format!("Période non comprise : {key}. Valeurs possibles : {}", PAST.1)))
    };
    match tool.name {
        "resume" => brief::block(app).await,
        "finances" => finances(&app.state::<Db>(), &period("ce_mois")?, arg("sujet"), arg("categorie"), arg("recherche")),
        "ventes" => sales(app, arg("periode").as_deref().unwrap_or("ce_mois"), &period("ce_mois")?).await,
        "etat_pc" => Ok(system::latest(app).map(|s| computer(&s)).unwrap_or_else(|| Block::missing("PC", "Les capteurs du PC n'ont pas encore répondu."))),
        "applications" => {
            let app = app.clone();
            tauri::async_runtime::spawn_blocking(move || applications(&apps::report(&app))).await.map_err(|e| AppError::msg(e.to_string()))
        }
        "parties" => played(&app.state::<Db>(), &period("30_jours")?, arg("jeu")),
        "agenda" => calendar(&app.state::<Db>(), &period("7_prochains_jours")?),
        "notes_de_jeu" => steam::patch_notes(app, arg("jeu"), arg("sujet")).await,
        _ => Err(AppError::msg("Consultation indisponible")),
    }
}

// ---------------- Finances ----------------

fn iso(d: NaiveDate) -> String {
    d.format("%Y-%m-%d").to_string()
}

/// Total et nombre d'opérations. `filter` : catégorie exacte ou mot du libellé.
pub fn total(db: &Db, kind: &str, from: NaiveDate, to: NaiveDate, category: Option<&str>, search: Option<&str>) -> AppResult<(i64, usize)> {
    let like = search.map(|s| format!("%{}%", s.replace(['%', '_'], " ")));
    Ok(db.0.lock().query_row(
        "SELECT COALESCE(SUM(amount_cents), 0), COUNT(*) FROM transactions
         WHERE kind = ?1 AND date BETWEEN ?2 AND ?3 AND (?4 IS NULL OR category = ?4) AND (?5 IS NULL OR description LIKE ?5)",
        params![kind, iso(from), iso(to), category, like],
        |r| Ok((r.get(0)?, r.get::<_, i64>(1)? as usize)),
    )?)
}

pub fn last_transaction(db: &Db) -> AppResult<Option<NaiveDate>> {
    let d: Option<String> = db.0.lock().query_row("SELECT MAX(date) FROM transactions WHERE date <= ?1", params![iso(Local::now().date_naive())], |r| r.get(0))?;
    Ok(d.and_then(|d| d.parse().ok()))
}

const NO_SAVINGS: &str = "Votre épargne n'est pas renseignée dans Pulse : indiquez son montant dans Finances, « Soldes de départ », et je la suivrai.";

/// Soldes : ils ne dépendent pas de la période, et existent même sans opération.
fn accounts(db: &Db, p: &Period, savings: bool) -> AppResult<Block> {
    let currency = finance::currency(db);
    let cur = currency.as_str();
    let (balance, total_savings, last) = (finance::balance(db)?, finance::savings(db)?, last_transaction(db)?);
    let mut b = Block::new("Comptes, aujourd'hui");
    let as_of = last.map(|d| format!(" La dernière opération enregistrée date du {}.", date(d))).unwrap_or_default();
    b.headline = match (savings, total_savings) {
        (true, Some(s)) => {
            let (put, _) = total(db, "saving", p.from, p.to, None, None)?;
            b.line(format!("Mis de côté {}", p.label), money(put, cur));
            let more = if put > 0 { format!(", dont {} mis de côté {}", money(put, cur), p.label) } else { format!(". Rien n'a été mis de côté {}", p.label) };
            format!("Votre épargne s'élève à {}{more}.", money(s, cur))
        }
        (true, None) => NO_SAVINGS.into(),
        (false, _) => format!("Vous avez {} sur votre compte, d'après Pulse.{as_of}", money(balance, cur)),
    };
    b.line("Épargne totale", total_savings.map(|s| money(s, cur)).unwrap_or_else(|| "non renseignée".into()));
    b.line("Solde du compte", money(balance, cur));
    if let Some(s) = total_savings {
        b.line("Compte et épargne", money(balance + s, cur));
    }
    if let Some(d) = last {
        b.line("Dernière opération enregistrée", date(d));
    }
    Ok(b)
}

fn finances(db: &Db, p: &Period, topic: Option<String>, category: Option<String>, search: Option<String>) -> AppResult<Block> {
    let topic = topic.map(|t| finance::norm(&t)).filter(|_| category.is_none() && search.is_none()).unwrap_or_default();
    match topic.as_str() {
        "epargne" => return accounts(db, p, true),
        "solde" => return accounts(db, p, false),
        _ => {}
    }
    let title = format!("Finances, {}", p.label);
    let Some(last) = last_transaction(db)? else {
        return Ok(Block::missing(title, "Aucune opération n'est enregistrée dans Pulse : je ne peux donc rien vous dire sur vos dépenses."));
    };
    let currency = finance::currency(db);
    let cur = currency.as_str();
    let mut b = Block::new(title);

    // Une « catégorie » inconnue de Pulse est cherchée dans les libellés.
    let known = category.as_deref().and_then(intent::category);
    let search = search.or(category.filter(|_| known.is_none()));
    if known.is_some() || search.is_some() {
        let (id, name) = known.map(|(i, l)| (Some(i), l.to_string())).unwrap_or((None, String::new()));
        let (sum, n) = total(db, "expense", p.from, p.to, id, search.as_deref())?;
        let what = match &search {
            Some(s) => format!("« {s} »"),
            None => format!("« {name} »"),
        };
        let (all, _) = total(db, "expense", p.from, p.to, None, None)?;
        b.headline = if n == 0 {
            // Un filtre vide ne veut pas dire « rien dépensé » : on donne le total avec.
            format!("Aucune dépense {what} {} dans les données de Pulse ; toutes catégories confondues, vous avez dépensé {}.", p.label, money(all, cur))
        } else {
            format!("Vous avez dépensé {} pour {what} {}, en {}.", money(sum, cur), p.label, plural(n, "opération", "opérations"))
        };
        b.line("Dépensé", money(sum, cur));
        b.line("Opérations", n.to_string());
        b.line("Toutes catégories confondues", money(all, cur));
        if let Some((from, to, label)) = &p.prev {
            let (before, _) = total(db, "expense", *from, *to, id, search.as_deref())?;
            b.line(capital(label), money(before, cur));
            if before != sum {
                b.line("Écart", format!("{}{}", money_diff(sum - before, cur), change(sum as f64, before as f64).map(|c| format!(" ({c})")).unwrap_or_default()));
            }
        }
        if let (Some(id), None, true) = (id, &search, p.label == "ce mois-ci") {
            if let Some(limit) = budget(db, id)? {
                b.line("Budget du mois", money(limit, cur));
                b.line("Reste à dépenser", money(limit - sum, cur));
                if sum > limit {
                    b.alerts.push(format!("Le budget {name} est dépassé de {}.", money(sum - limit, cur)));
                }
            }
        }
        let like = search.as_deref().map(|s| format!("%{}%", s.replace(['%', '_'], " ")));
        let conn = db.0.lock();
        let mut st = conn.prepare(
            "SELECT date, description, amount_cents FROM transactions
             WHERE kind = 'expense' AND date BETWEEN ?1 AND ?2 AND (?3 IS NULL OR category = ?3) AND (?4 IS NULL OR description LIKE ?4)
             ORDER BY amount_cents DESC LIMIT 5",
        )?;
        let rows = st
            .query_map(params![iso(p.from), iso(p.to), id, like], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?)))?
            .collect::<Result<Vec<_>, _>>()?;
        for (d, desc, cents) in rows {
            let day = d.parse().map(date).unwrap_or(d);
            b.line(if desc.trim().is_empty() { day } else { format!("{day}, {}", shorten(&desc, 40)) }, money(cents, cur));
        }
    } else {
        let mut count = 0;
        for kind in ["expense", "income", "saving"] {
            count += total(db, kind, p.from, p.to, None, None)?.1;
        }
        if count == 0 {
            // Zéro euro et « rien d'importé » ne veulent pas dire la même chose.
            b.headline = format!("Aucune opération n'est enregistrée {} dans Pulse ; la dernière date du {}.", p.label, date(last));
            return Ok(b);
        }
        let mut parts = vec![];
        for (kind, label) in [("expense", "Dépenses"), ("income", "Revenus"), ("saving", "Mis de côté")] {
            let (sum, _) = total(db, kind, p.from, p.to, None, None)?;
            b.line(label, money(sum, cur));
            if kind != "saving" {
                parts.push(format!("{} de {}", money(sum, cur), label.to_lowercase()));
            }
            if let Some((from, to, prev)) = &p.prev {
                let (before, _) = total(db, kind, *from, *to, None, None)?;
                if before > 0 || sum > 0 {
                    b.line(format!("{label}, {prev}"), format!("{}{}", money(before, cur), change(sum as f64, before as f64).map(|c| format!(" (évolution : {c})")).unwrap_or_default()));
                }
            }
        }
        b.headline = format!("{} : {}.", capital(&p.label), parts.join(" et "));
        if topic == "revenus" {
            let (now, n) = total(db, "income", p.from, p.to, None, None)?;
            b.headline = if n == 0 { format!("Aucun revenu enregistré {} dans Pulse.", p.label) } else { format!("Vous avez reçu {} {}, en {}.", money(now, cur), p.label, plural(n, "opération", "opérations")) };
        } else if topic == "budgets" {
            // Les budgets sont mensuels : toujours sur le mois en cours.
            let month = intent::period("ce_mois", Local::now().date_naive()).unwrap_or_else(|| p.clone());
            let mut said = vec![];
            for (cat, limit) in budgets(db)? {
                let (spent, _) = total(db, "expense", month.from, month.to, Some(&cat), None)?;
                let name = intent::category(&cat).map(|c| c.1.to_string()).unwrap_or_else(|| capital(&cat));
                let left = limit - spent;
                said.push(if left >= 0 { format!("{name}, il reste {}", money(left, cur)) } else { format!("{name}, dépassé de {}", money(-left, cur)) });
                b.line(format!("Budget « {name} »"), format!("{} dépensés sur {}", money(spent, cur), money(limit, cur)));
            }
            b.headline = if said.is_empty() { "Aucun budget n'est défini dans Pulse.".into() } else { format!("Budgets du mois : {}.", said.join(" ; ")) };
        }
        for (cat, cents) in top_categories(db, p.from, p.to, 5)? {
            let name = intent::CATEGORIES.iter().find(|(id, ..)| *id == cat).map(|(_, l, _)| l.to_string()).unwrap_or(cat);
            b.line(format!("Dépenses « {name} »"), money(cents, cur));
        }
        b.line("Solde du compte", money(finance::balance(db)?, cur));
        b.line("Épargne totale", finance::savings(db)?.map(|s| money(s, cur)).unwrap_or_else(|| "non renseignée".into()));
    }
    b.line("Dernière opération enregistrée", date(last));
    Ok(b)
}

pub fn top_categories(db: &Db, from: NaiveDate, to: NaiveDate, n: usize) -> AppResult<Vec<(String, i64)>> {
    let conn = db.0.lock();
    let mut st = conn.prepare("SELECT category, SUM(amount_cents) s FROM transactions WHERE kind = 'expense' AND date BETWEEN ?1 AND ?2 GROUP BY category ORDER BY s DESC LIMIT ?3")?;
    let rows = st.query_map(params![iso(from), iso(to), n as i64], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

fn budget(db: &Db, category: &str) -> AppResult<Option<i64>> {
    use rusqlite::OptionalExtension;
    Ok(db.0.lock().query_row("SELECT limit_cents FROM budgets WHERE category = ?1 AND limit_cents > 0", params![category], |r| r.get(0)).optional()?)
}

pub fn budgets(db: &Db) -> AppResult<Vec<(String, i64)>> {
    let conn = db.0.lock();
    let mut st = conn.prepare("SELECT category, limit_cents FROM budgets WHERE limit_cents > 0")?;
    let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

pub fn capital(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

pub fn shorten(s: &str, n: usize) -> String {
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if s.chars().count() <= n { s } else { s.chars().take(n).collect::<String>().trim_end().to_string() + "…" }
}

// ---------------- Ventes ----------------

pub async fn shopify_report(app: &AppHandle, key: &str, p: &Period) -> AppResult<Value> {
    let period = match key {
        "aujourdhui" => "today",
        "7_jours" => "7d",
        "30_jours" => "30d",
        "ce_mois" => "month",
        "cette_annee" => "year",
        _ => "custom",
    };
    let to = p.to.min(Local::now().date_naive());
    let input = shopify::ReportInput { period: period.into(), from: Some(iso(p.from)), to: Some(iso(to)) };
    tokio::time::timeout(std::time::Duration::from_secs(20), shopify::shopify_report(app.state(), app.state(), input))
        .await
        .map_err(|_| AppError::msg("Shopify met trop de temps à répondre"))?
}

pub fn shopify_connected(app: &AppHandle) -> bool {
    shopify::shopify_status(app.state())["connected"] == true
}

async fn sales(app: &AppHandle, key: &str, p: &Period) -> AppResult<Block> {
    let title = format!("Ventes, {}", p.label);
    if !shopify_connected(app) {
        return Ok(Block::missing(title, "Votre boutique Shopify n'est pas connectée à Pulse : je n'ai donc aucun chiffre de vente."));
    }
    Ok(match shopify_report(app, key, p).await {
        Ok(r) => sales_block(&r, title, &p.label),
        Err(e) => Block::missing(title, format!("Impossible de lire vos ventes : {e}.")),
    })
}

fn sales_block(r: &Value, title: String, label: &str) -> Block {
    let mut b = Block::new(title);
    let currency = r["currency"].as_str().unwrap_or("EUR").to_string();
    let cents = |v: f64| money((v * 100.0).round() as i64, &currency);
    let kpi = |k: &str| (r["kpis"][k]["value"].as_f64(), r["kpis"][k]["prev"].as_f64());
    let (Some(revenue), Some(orders)) = (kpi("revenue").0, kpi("orders").0) else {
        let why = r["errors"].as_object().and_then(|e| e.values().find_map(|v| v.as_str())).unwrap_or("aucune donnée renvoyée");
        b.headline = format!("Shopify n'a pas donné les chiffres de vente ({why}).");
        return b;
    };
    b.headline = format!("{} de chiffre d'affaires {label}, en {}.", cents(revenue), plural(orders as usize, "commande", "commandes"));
    let rows: [(&str, &str, u8); 7] = [
        ("revenue", "Chiffre d'affaires", 0),
        ("orders", "Commandes", 1),
        ("aov", "Panier moyen", 0),
        ("refunds", "Remboursements", 0),
        ("visitors", "Visiteurs", 1),
        ("conversionRate", "Taux de conversion", 2),
        ("abandoned", "Paniers abandonnés", 1),
    ];
    for (key, name, unit) in rows {
        let (Some(v), prev) = kpi(key) else { continue };
        let show = |v: f64| match unit {
            0 => cents(v.abs()),
            1 => number(v, 0),
            _ => format!("{}\u{a0}%", number(if v <= 1.0 { v * 100.0 } else { v }, 1)),
        };
        let compare = prev.map(|p| format!(" (période précédente : {}{})", show(p), change(v.abs(), p.abs()).map(|c| format!(", {c}")).unwrap_or_default())).unwrap_or_default();
        b.line(name, format!("{}{compare}", show(v)));
    }
    for p in r["topProducts"].as_array().into_iter().flatten().take(3) {
        if let Some(t) = p["title"].as_str() {
            b.line(format!("Produit « {} »", shorten(t, 40)), format!("{}, {} vendus", cents(p["revenue"].as_f64().unwrap_or(0.0)), number(p["quantity"].as_f64().unwrap_or(0.0), 0)));
        }
    }
    b
}

// ---------------- PC ----------------

pub fn computer(s: &system::Snapshot) -> Block {
    let mut b = Block::new("PC, en ce moment");
    let pct = |v: f32| format!("{}\u{a0}%", number(v as f64, 0));
    let deg = |v: f32| format!("{}\u{a0}°C", number(v as f64, 0));
    let mut parts = vec![format!("processeur à {}", pct(s.cpu.usage))];
    b.line("Processeur", format!("{}{}", pct(s.cpu.usage), s.cpu.temperature_c.map(|t| format!(", {}", deg(t))).unwrap_or_else(|| ", température indisponible".into())));
    for g in &s.gpus {
        let usage = g.usage.map(pct);
        if let Some(u) = &usage {
            parts.push(format!("carte graphique à {u}"));
        }
        let mut v: Vec<String> = usage.into_iter().chain(g.temperature_c.map(deg)).collect();
        if let (Some(u), Some(t)) = (g.vram_used, g.vram_total) {
            v.push(format!("{} de mémoire vidéo sur {}", gigabytes(u), gigabytes(t)));
        }
        b.line(format!("Carte graphique ({})", g.name), if v.is_empty() { "aucune mesure".into() } else { v.join(", ") });
        if g.temperature_c.map(|t| t >= 85.0).unwrap_or(false) {
            b.alerts.push(format!("La carte graphique est à {}.", deg(g.temperature_c.unwrap())));
        }
    }
    parts.push(format!("mémoire à {}", pct(s.memory.usage)));
    b.line("Mémoire vive", format!("{}, {} utilisés sur {}", pct(s.memory.usage), gigabytes(s.memory.used), gigabytes(s.memory.total)));
    if s.memory.usage >= 90.0 {
        b.alerts.push(format!("La mémoire vive est presque pleine ({}).", pct(s.memory.usage)));
    }
    if s.cpu.temperature_c.map(|t| t >= 90.0).unwrap_or(false) {
        b.alerts.push(format!("Le processeur est à {}.", deg(s.cpu.temperature_c.unwrap())));
    }
    for d in s.disks.iter().filter(|d| !d.removable && d.total > 0) {
        let name = d.mount.trim_end_matches(['\\', ':']);
        b.line(format!("Disque {name}"), format!("{} libres sur {}", gigabytes(d.available), gigabytes(d.total)));
        if (d.available as f64) < d.total as f64 * 0.1 {
            b.alerts.push(format!("Il ne reste que {} sur le disque {name}.", gigabytes(d.available)));
        }
    }
    b.line("Allumé depuis", duration(s.uptime_secs as i64));
    b.headline = format!("Votre PC va bien : {}.", parts.join(", "));
    if !b.alerts.is_empty() {
        b.headline = format!("Votre PC demande un peu d'attention : {}.", parts.join(", "));
    }
    b
}

fn applications(r: &apps::AppsReport) -> Block {
    let mut b = Block::new("Applications, en ce moment");
    let first = |l: &[apps::AppUsage]| l.first().map(|a| a.name.clone());
    for a in r.cpu.iter().take(5) {
        b.line(format!("Processeur, {}", a.name), format!("{}\u{a0}%", number(a.cpu as f64, 1)));
    }
    for a in r.memory.iter().take(5) {
        b.line(format!("Mémoire, {}", a.name), gigabytes(a.memory));
    }
    b.headline = match (first(&r.cpu), first(&r.memory)) {
        (Some(c), Some(m)) => format!("{c} utilise le plus le processeur, {m} le plus de mémoire."),
        (None, Some(m)) => format!("Le processeur est au calme ; {m} utilise le plus de mémoire."),
        _ => "Je n'ai pas pu lire les applications ouvertes.".into(),
    };
    b
}

// ---------------- Parties ----------------

pub fn sessions(db: &Db, from: NaiveDate, to: NaiveDate) -> AppResult<Vec<games::GameSession>> {
    let ms = |d: NaiveDate| Local.from_local_datetime(&d.and_hms_opt(0, 0, 0).unwrap_or_default()).earliest().map(|t| t.timestamp_millis()).unwrap_or(0);
    games::between(db, ms(from), ms(to + chrono::Duration::days(1)))
}

fn played(db: &Db, p: &Period, game: Option<String>) -> AppResult<Block> {
    let mut b = Block::new(format!("Parties, {}", p.label));
    let mut list = sessions(db, p.from, p.to)?;
    if let Some(g) = &game {
        let g = finance::norm(g);
        list.retain(|s| finance::norm(&s.name).contains(&g));
    }
    let Some(last) = list.first().cloned() else {
        b.headline = format!("Aucune partie{} enregistrée {}.", game.map(|g| format!(" de « {g} »")).unwrap_or_default(), p.label);
        return Ok(b);
    };
    let sum: i64 = list.iter().map(|s| s.duration_secs).sum();
    b.headline = format!("Vous avez joué {} {}, en {}.", duration(sum), p.label, plural(list.len(), "partie", "parties"));
    b.line("Temps de jeu", duration(sum));
    b.line("Parties", list.len().to_string());
    let mut by: Vec<(String, i64)> = vec![];
    for s in &list {
        match by.iter_mut().find(|(n, _)| *n == s.name) {
            Some((_, t)) => *t += s.duration_secs,
            None => by.push((s.name.clone(), s.duration_secs)),
        }
    }
    by.sort_by_key(|(_, t)| -t);
    for (name, t) in by.into_iter().take(5) {
        b.line(name, duration(t));
    }
    let day = Local.timestamp_millis_opt(last.started_at).earliest().map(|t| date(t.date_naive())).unwrap_or_default();
    let mut v = vec![day, duration(last.duration_secs)];
    v.extend(last.gpu_avg.map(|g| format!("carte graphique à {}\u{a0}% en moyenne", number(g, 0))));
    v.extend(last.gpu_temp_max.map(|t| format!("{}\u{a0}°C au maximum", number(t, 0))));
    b.line(format!("Dernière partie, {}", last.name), v.join(", "));
    Ok(b)
}

// ---------------- Agenda ----------------

pub fn event_time(e: &agenda::Event) -> String {
    let Ok(t) = NaiveDateTime::parse_from_str(&e.start, "%Y-%m-%dT%H:%M") else { return e.start.clone() };
    if e.all_day { format!("{}, toute la journée", date(t.date())) } else { format!("{} à {}", date(t.date()), t.format("%H:%M")) }
}

pub fn events(db: &Db, from: &str, to: &str) -> AppResult<Vec<agenda::Event>> {
    agenda::between(db, from, to)
}

fn calendar(db: &Db, p: &Period) -> AppResult<Block> {
    let mut b = Block::new(format!("Agenda, {}", p.label));
    let now = Local::now().format("%Y-%m-%dT%H:%M").to_string();
    // Pour une période qui commence aujourd'hui, ce qui est terminé n'intéresse plus.
    let from = if p.from == Local::now().date_naive() { now } else { format!("{}T00:00", iso(p.from)) };
    let list = events(db, &from, &format!("{}T00:00", iso(p.to + chrono::Duration::days(1))))?;
    b.headline = match list.first() {
        None => format!("Rien de prévu {} dans votre agenda.", p.label),
        Some(e) => format!("{} {}. En premier : {}, le {}.", capital(&plural(list.len(), "événement", "événements")), p.label, e.title, event_time(e)),
    };
    for e in list.iter().take(8) {
        b.line(event_time(e), e.title.clone());
    }
    if list.len() > 8 {
        b.line("Et aussi", plural(list.len() - 8, "autre événement", "autres événements"));
    }
    Ok(b)
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn temp_db() -> (Db, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("pulse-jarvis-{}", uuid::Uuid::new_v4()));
        (Db::open(&dir.join("t.db")).unwrap(), dir)
    }
    pub fn spend(db: &Db, date: &str, cat: &str, desc: &str, cents: i64) {
        db.0.lock()
            .execute(
                "INSERT INTO transactions(id, kind, amount_cents, category, description, date, created_at) VALUES(?1, 'expense', ?2, ?3, ?4, ?5, '')",
                params![uuid::Uuid::new_v4().to_string(), cents, cat, desc, date],
            )
            .unwrap();
    }
    fn get<'a>(b: &'a Block, label: &str) -> &'a str {
        &b.lines.iter().find(|l| l.label == label).unwrap_or_else(|| panic!("{label} absent de {b:?}")).value
    }

    #[test]
    fn answers_restaurants_question() {
        let (db, dir) = temp_db();
        let today: NaiveDate = "2026-12-22".parse().unwrap();
        let month = intent::period("ce_mois", today).unwrap();
        assert!(finances(&db, &month, None, Some("restaurants".into()), None).unwrap().headline.contains("Aucune opération n'est enregistrée"));
        spend(&db, "2026-12-03", "restaurants", "Chez Léon", 4250);
        spend(&db, "2026-12-20", "restaurants", "Sushi", 3200);
        spend(&db, "2026-12-20", "transport", "Amazon taxi", 9900);
        spend(&db, "2026-11-10", "restaurants", "Pizza", 5000);
        spend(&db, "2026-11-29", "restaurants", "Après la même date", 7000);
        db.0.lock().execute("INSERT INTO budgets(category, limit_cents) VALUES('restaurants', 6000)", []).unwrap();
        let b = finances(&db, &month, None, Some("restos".into()), None).unwrap();
        assert_eq!(b.headline, "Vous avez dépensé 74,50\u{a0}€ pour « Restaurants » ce mois-ci, en 2 opérations.");
        assert_eq!(get(&b, "Le mois dernier à la même date"), "50,00\u{a0}€");
        assert_eq!(get(&b, "Écart"), "+24,50\u{a0}€ (+49,0\u{a0}%)");
        assert_eq!(get(&b, "20 décembre, Sushi"), "32,00\u{a0}€");
        assert_eq!(b.alerts, ["Le budget Restaurants est dépassé de 14,50\u{a0}€."]);
        // Catégorie inconnue de Pulse : cherchée dans les libellés.
        let b = finances(&db, &month, None, Some("Amazon".into()), None).unwrap();
        assert!(b.headline.contains("99,00\u{a0}€ pour « Amazon »"), "{}", b.headline);
        assert!(finances(&db, &month, None, Some("sante".into()), None).unwrap().headline.starts_with("Aucune dépense « Santé »"));
        let all = finances(&db, &month, None, None, None).unwrap();
        assert_eq!(get(&all, "Dépenses"), "173,50\u{a0}€");
        let empty = finances(&db, &intent::period("2026-06", today).unwrap(), None, None, None).unwrap();
        assert_eq!(empty.headline, "Aucune opération n'est enregistrée en juin 2026 dans Pulse ; la dernière date du 20 décembre.");
        drop(db);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn answers_about_accounts() {
        let (db, dir) = temp_db();
        let today = Local::now().date_naive();
        let month = intent::period("ce_mois", today).unwrap();
        let ask = |t: &str| finances(&db, &month, Some(t.into()), None, None).unwrap();
        // Rien de renseigné : on le dit, sans inventer « 0,00 € ».
        assert_eq!(ask("epargne").headline, NO_SAVINGS);
        crate::settings::set_raw(&db, "finance.opening", &json!({ "balanceCents": 10_000, "savingsCents": 150_000, "currency": "EUR" })).unwrap();
        assert_eq!(ask("épargne").headline, "Votre épargne s'élève à 1\u{a0}500,00\u{a0}€. Rien n'a été mis de côté ce mois-ci.");
        assert_eq!(ask("solde").headline, "Vous avez 100,00\u{a0}€ sur votre compte, d'après Pulse.");
        let add = |kind: &str, cents: i64| {
            db.0.lock().execute("INSERT INTO transactions(id, kind, amount_cents, category, date, created_at) VALUES(?1, ?2, ?3, 'x', ?4, '')", params![uuid::Uuid::new_v4().to_string(), kind, cents, iso(today)]).unwrap();
        };
        add("saving", 2_500);
        add("income", 5_000);
        let b = ask("epargne");
        assert!(b.headline.starts_with("Votre épargne s'élève à 1\u{a0}525,00\u{a0}€, dont 25,00\u{a0}€ mis de côté ce mois-ci"), "{}", b.headline);
        assert_eq!((get(&b, "Solde du compte"), get(&b, "Compte et épargne")), ("125,00\u{a0}€", "1\u{a0}650,00\u{a0}€"));
        assert_eq!(ask("revenus").headline, "Vous avez reçu 50,00\u{a0}€ ce mois-ci, en 1 opération.");
        assert_eq!(ask("budgets").headline, "Aucun budget n'est défini dans Pulse.");
        db.0.lock().execute_batch("INSERT INTO budgets VALUES('restaurants', 6000);").unwrap();
        spend(&db, &iso(today), "restaurants", "a", 7_000);
        assert_eq!(ask("budgets").headline, "Budgets du mois : Restaurants, dépassé de 10,00\u{a0}€.");
        drop(db);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn describes_sales() {
        let r = json!({ "currency": "EUR", "errors": {}, "topProducts": [{"title": "T-shirt", "revenue": 80.0, "quantity": 4}],
            "kpis": { "revenue": {"value": 240.5, "prev": 200.0}, "orders": {"value": 6.0, "prev": 5.0}, "refunds": {"value": -12.0, "prev": 0.0}, "conversionRate": {"value": 0.021, "prev": null} } });
        let b = sales_block(&r, "Ventes".into(), "ce mois-ci");
        assert_eq!(b.headline, "240,50\u{a0}€ de chiffre d'affaires ce mois-ci, en 6 commandes.");
        assert!(get(&b, "Chiffre d'affaires").contains("+20,3\u{a0}%"));
        assert_eq!(get(&b, "Remboursements"), "12,00\u{a0}€ (période précédente : 0,00\u{a0}€)");
        assert_eq!(get(&b, "Taux de conversion"), "2,1\u{a0}%");
        let none = sales_block(&json!({"errors": {"sales": "accès refusé"}, "kpis": {}}), "Ventes".into(), "hier");
        assert!(none.headline.contains("accès refusé"));
    }

    #[test]
    fn only_exposes_reads() {
        assert!(TOOLS.iter().all(|t| t.access == Access::Read));
        assert_eq!(schema().as_array().unwrap().len(), TOOLS.len());
    }
}
