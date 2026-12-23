//! Consultations mises à la disposition de Jarvis.
//!
//! Chaque fonction déclare son accès, et seules les lectures sont exécutées ici. Ce qui modifie
//! quelque chose passe par `command` et `actions`, après validation par l'utilisateur.
use super::facts::{change, date, duration, gigabytes, money, money_diff, near, hour, number, plural, Block};
use super::intent::{self, Call, Period};
use super::{brief, outside, steam};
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
    /// Jamais proposé à une IA : les actions passent par `command` et `actions`, avec validation.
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
        step: "Je regarde ça",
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
    Tool {
        name: outside::NEWS,
        access: Access::Read,
        step: "Je regarde l'actualité",
        description: "Sur internet, les titres de la presse du jour, ou les articles récents sur un sujet.",
        params: &[
            ("rubrique", "une, france, monde, sport, economie, politique, tech, sciences, sante ou culture"),
            ("sujet", "personne, lieu ou événement à chercher dans l'actualité, en quelques mots"),
            ("numero", "1 à 4 pour développer un titre déjà donné, ou suite pour les titres suivants"),
        ],
    },
    Tool {
        name: outside::WEATHER,
        access: Access::Read,
        step: "Je regarde le ciel",
        description: "Sur internet, la météo : temps actuel et prévisions sur une semaine.",
        params: &[("ville", "nom de la ville ; vide pour celle de l'utilisateur"), ("jour", "aujourdhui, demain, apres-demain, week-end, semaine, ou un jour comme jeudi")],
    },
    Tool {
        name: outside::WIKI,
        access: Access::Read,
        step: "Je me renseigne",
        description: "Sur internet, Wikipédia : une personne, un lieu, une œuvre, un jeu, un événement, un mot ou une notion. Pour toute question de culture générale.",
        params: &[("sujet", "ce qu'il faut chercher, en quelques mots, orthographe corrigée")],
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
        return Err(AppError::msg("Une IA ne peut rien modifier."));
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
        "etat_pc" => Ok(system::latest(app).map(|s| computer(&s)).unwrap_or_else(|| Block::missing("PC", "Je n'ai pas encore les mesures du PC."))),
        "applications" => {
            let app = app.clone();
            tauri::async_runtime::spawn_blocking(move || applications(&apps::report(&app))).await.map_err(|e| AppError::msg(e.to_string()))
        }
        "parties" => played(&app.state::<Db>(), &period("30_jours")?, arg("jeu")),
        "agenda" => calendar(&app.state::<Db>(), &period("7_prochains_jours")?),
        "notes_de_jeu" => steam::patch_notes(app, arg("jeu"), arg("sujet")).await,
        n if outside::is(n) => outside::run(app, call).await,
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

const NO_SAVINGS: &str = "Je ne connais pas votre épargne. Ajoutez-la dans Finances, « Soldes de départ ».";

/// Soldes : ils ne dépendent pas de la période, et existent même sans opération.
fn accounts(db: &Db, p: &Period, savings: bool) -> AppResult<Block> {
    let currency = finance::currency(db);
    let cur = currency.as_str();
    let (balance, total_savings, last) = (finance::balance(db)?, finance::savings(db)?, last_transaction(db)?);
    let mut b = Block::new("Comptes, aujourd'hui");
    // Des données fraîches vont de soi ; des données anciennes méritent d'être signalées.
    let today = Local::now().date_naive();
    let as_of = last.filter(|d| (today - *d).num_days() >= 7).map(|d| format!(" Enfin, d'après ce qui est noté jusqu'au {}.", date(d))).unwrap_or_default();
    b.headline = match (savings, total_savings) {
        (true, Some(s)) => {
            let (put, _) = total(db, "saving", p.from, p.to, None, None)?;
            b.line(format!("Mis de côté {}", p.label), money(put, cur));
            let more = if put > 0 { format!(", dont {} mis de côté {}", money(put, cur), p.label) } else { String::new() };
            format!("Vous avez {} d'épargne{more}.", money(s, cur))
        }
        (true, None) => NO_SAVINGS.into(),
        (false, _) => format!("Il y a {} sur le compte.{as_of}", money(balance, cur)),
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
        return Ok(Block::missing(title, "Rien n'est encore noté dans vos finances."));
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
            Some(s) => format!("pour « {s} »"),
            None => match id {
                Some("especes") => "en retraits d'espèces".into(),
                Some("banque") => "en frais bancaires".into(),
                Some("autres") => "dans « Autres »".into(),
                _ => format!("en {}", name.to_lowercase()),
            },
        };
        let (all, _) = total(db, "expense", p.from, p.to, None, None)?;
        b.headline = if n == 0 {
            // Un filtre vide ne veut pas dire « rien dépensé » : on donne le total avec.
            format!("Rien {what} {}, mais {} de dépenses en tout.", p.label, money(all, cur))
        } else {
            format!("Vous avez dépensé {} {what} {}.", money(sum, cur), p.label)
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
                    b.alerts.push(format!("Le budget est dépassé de {}.", money(sum - limit, cur)));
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
            b.headline = format!("Rien de noté {}. La dernière opération, c'était {}.", p.label, near(last, Local::now().date_naive()));
            return Ok(b);
        }
        let mut parts = vec![];
        for (kind, label) in [("expense", "Dépenses"), ("income", "Revenus"), ("saving", "Mis de côté")] {
            let (sum, _) = total(db, kind, p.from, p.to, None, None)?;
            b.line(label, money(sum, cur));
            if kind != "saving" {
                parts.push(sum);
            }
            if let Some((from, to, prev)) = &p.prev {
                let (before, _) = total(db, kind, *from, *to, None, None)?;
                if before > 0 || sum > 0 {
                    b.line(format!("{label}, {prev}"), format!("{}{}", money(before, cur), change(sum as f64, before as f64).map(|c| format!(" (évolution : {c})")).unwrap_or_default()));
                }
            }
        }
        b.headline = match parts.as_slice() {
            [spent, 0] => format!("Vous avez dépensé {} {}.", money(*spent, cur), p.label),
            [spent, income] => format!("Vous avez dépensé {} {}, et reçu {}.", money(*spent, cur), p.label, money(*income, cur)),
            _ => String::new(),
        };
        if topic == "revenus" {
            let (now, n) = total(db, "income", p.from, p.to, None, None)?;
            b.headline = if n == 0 { format!("Aucun revenu {}.", p.label) } else { format!("Vous avez reçu {} {}.", money(now, cur), p.label) };
        } else if topic == "budgets" {
            // Les budgets sont mensuels : toujours sur le mois en cours.
            let month = intent::period("ce_mois", Local::now().date_naive()).unwrap_or_else(|| p.clone());
            let mut said = vec![];
            for (cat, limit) in budgets(db)? {
                let (spent, _) = total(db, "expense", month.from, month.to, Some(&cat), None)?;
                let name = intent::category(&cat).map(|c| c.1.to_string()).unwrap_or_else(|| capital(&cat));
                let left = limit - spent;
                said.push((left, limit, if left >= 0 { format!("il reste {} en {}", money(left, cur), name.to_lowercase()) } else { format!("{} est dépassé de {}", name.to_lowercase(), money(-left, cur)) }));
                b.line(format!("Budget « {name} »"), format!("{} dépensés sur {}", money(spent, cur), money(limit, cur)));
            }
            // Les plus serrés d'abord ; au-delà de trois, le reste est dans les détails.
            said.sort_by(|a, b| (a.0 as f64 / a.1.max(1) as f64).total_cmp(&(b.0 as f64 / b.1.max(1) as f64)));
            let fine = said.len() > 3 && said[2].0 >= 0;
            let list: Vec<String> = said.iter().take(3).map(|x| x.2.clone()).collect();
            b.headline = if list.is_empty() { "Vous n'avez pas encore de budget.".into() } else { format!("{}{}.", capital(&list.join(", ")), if fine { ", et le reste va bien" } else { "" }) };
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
        return Ok(Block::missing(title, "Votre boutique n'est pas reliée à Pulse, je n'ai pas les ventes."));
    }
    Ok(match shopify_report(app, key, p).await {
        Ok(r) => sales_block(&r, title, &p.label),
        Err(e) => Block::missing(title, format!("Je n'arrive pas à lire vos ventes : {e}.")),
    })
}

fn sales_block(r: &Value, title: String, label: &str) -> Block {
    let mut b = Block::new(title);
    let currency = r["currency"].as_str().unwrap_or("EUR").to_string();
    let cents = |v: f64| money((v * 100.0).round() as i64, &currency);
    let kpi = |k: &str| (r["kpis"][k]["value"].as_f64(), r["kpis"][k]["prev"].as_f64());
    let (Some(revenue), Some(orders)) = (kpi("revenue").0, kpi("orders").0) else {
        let why = r["errors"].as_object().and_then(|e| e.values().find_map(|v| v.as_str())).unwrap_or("aucune donnée renvoyée");
        b.headline = format!("Shopify ne me donne pas les ventes ({why}).");
        return b;
    };
    b.headline = if orders < 1.0 { format!("Aucune vente {label}.") } else { format!("{} de ventes {label}, pour {}.", cents(revenue), plural(orders as usize, "commande", "commandes")) };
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
    b.line("Processeur", pct(s.cpu.usage));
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
    for d in s.disks.iter().filter(|d| !d.removable && d.total > 0) {
        let name = d.mount.trim_end_matches(['\\', ':']);
        b.line(format!("Disque {name}"), format!("{} libres sur {}", gigabytes(d.available), gigabytes(d.total)));
        if (d.available as f64) < d.total as f64 * 0.1 {
            b.alerts.push(format!("Il ne reste que {} sur le disque {name}.", gigabytes(d.available)));
        }
    }
    b.line("Allumé depuis", duration(s.uptime_secs as i64));
    b.headline = match b.alerts.first() {
        // Au repos, les chiffres n'apprennent rien : ils sont dans les détails.
        None if s.gpus.iter().filter_map(|g| g.usage).chain([s.cpu.usage]).all(|u| u < 40.0) => "Tout va bien, il est tranquille.".into(),
        None if s.gpus.iter().filter_map(|g| g.usage).chain([s.cpu.usage]).any(|u| u >= 85.0) => format!("Il travaille dur : {}.", parts.join(", ")),
        None => format!("Tout va bien : {}.", parts.join(", ")),
        Some(a) => a.clone(),
    };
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
        (Some(c), Some(m)) if c == m => format!("C'est {c} qui tire le plus sur le PC."),
        (Some(c), Some(m)) => format!("{c} prend le plus de processeur, et {m} le plus de mémoire."),
        (None, Some(m)) => format!("C'est calme. {m} prend le plus de mémoire."),
        _ => "Je n'arrive pas à voir les applications ouvertes.".into(),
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
        b.headline = format!("Pas de partie{} {}.", game.map(|g| format!(" de {g}")).unwrap_or_default(), p.label);
        return Ok(b);
    };
    let sum: i64 = list.iter().map(|s| s.duration_secs).sum();
    b.headline = format!("Vous avez joué {} {}.", duration(sum), p.label);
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

/// La même chose, comme on le dirait : « demain à 15 h ».
pub fn event_soon(e: &agenda::Event) -> String {
    let Ok(t) = NaiveDateTime::parse_from_str(&e.start, "%Y-%m-%dT%H:%M") else { return e.start.clone() };
    let day = near(t.date(), Local::now().date_naive());
    if e.all_day { format!("{day}, toute la journée") } else { format!("{day} à {}", hour(t.time())) }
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
        None => format!("Rien de prévu {}.", p.label),
        Some(e) if list.len() == 1 => format!("{}, {}.", capital(&e.title), event_soon(e)),
        Some(_) => {
            // « 3 choses demain : Dentiste à 15 h, puis Dîner à 20 h, et une autre. »
            let told: Vec<String> = list
                .iter()
                .take(2)
                .map(|e| {
                    let at = NaiveDateTime::parse_from_str(&e.start, "%Y-%m-%dT%H:%M").map(|t| hour(t.time()));
                    match at {
                        Ok(h) if p.from == p.to && !e.all_day => format!("{} à {h}", e.title),
                        _ if p.from == p.to => e.title.clone(),
                        _ => format!("{}, {}", e.title, event_soon(e)),
                    }
                })
                .collect();
            let more = match list.len() - told.len() {
                0 => String::new(),
                1 => ", et une autre".into(),
                n => format!(", et {n} autres"),
            };
            format!("{} choses {} : {}{more}.", list.len(), p.label, told.join(", puis "))
        }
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
    /// Données plausibles pour l'essai avec une vraie IA.
    pub fn sample(db: &Db) {
        let today = Local::now().date_naive();
        let first = chrono::Datelike::with_day(&today, 1).unwrap();
        crate::settings::set_raw(db, "finance.opening", &json!({ "balanceCents": 320_000, "savingsCents": 850_000, "currency": "EUR" })).unwrap();
        for (d, c, n, v) in [(first, "logement", "Loyer", 78_000), (first, "abonnements", "Netflix", 1_399), (today, "restaurants", "Sushi Shop", 3_200), (first, "restaurants", "Chez Léon", 4_250), (today, "transport", "Essence", 6_210), (first, "loisirs", "Steam", 5_999)] {
            spend(db, &iso(d), c, n, v);
        }
        db.0.lock().execute_batch("INSERT INTO budgets VALUES('restaurants', 6000); INSERT INTO budgets VALUES('loisirs', 8000); INSERT INTO budgets VALUES('transport', 12000);").unwrap();
        for (n, day, h) in [("Dentiste", 1, 15), ("Dîner avec Sam", 1, 20), ("Contrôle technique", 3, 9)] {
            let d = iso(today + chrono::Duration::days(day));
            let e = agenda::EventInput { title: n.into(), description: String::new(), category: "autre".into(), start: format!("{d}T{h:02}:00"), end: format!("{d}T{:02}:00", h + 1), all_day: false, reminder_minutes: None };
            agenda::create(db, &e).unwrap();
        }
    }
    /// Consultations qui ne demandent pas l'application complète.
    pub fn offline(db: &Db, c: &Call) -> AppResult<Block> {
        let text = |k: &str| c.args[k].as_str().filter(|s| !s.is_empty()).map(String::from);
        let p = intent::period(&text("periode").unwrap_or_else(|| "ce_mois".into()), Local::now().date_naive()).unwrap_or_else(|| intent::period("ce_mois", Local::now().date_naive()).unwrap());
        match c.name.as_str() {
            "finances" => finances(db, &p, text("sujet"), text("categorie"), text("recherche")),
            "agenda" => calendar(db, &p),
            "parties" => played(db, &p, None),
            "etat_pc" if std::env::var("PULSE_TEST_LOAD").is_ok() => Ok(computer(&system::Snapshot {
                cpu: system::CpuInfo { usage: 88.0, ..Default::default() },
                memory: system::MemoryInfo { usage: 93.0, used: 30 << 30, total: 32 << 30, ..Default::default() },
                gpus: vec![system::GpuInfo { name: "RTX 4060 Ti".into(), usage: Some(99.0), temperature_c: Some(78.0), ..Default::default() }],
                ..Default::default()
            })),
            "etat_pc" => Ok(computer(&system::Snapshot {
                cpu: system::CpuInfo { usage: 9.0, ..Default::default() },
                memory: system::MemoryInfo { usage: 44.0, used: 14 << 30, total: 32 << 30, ..Default::default() },
                gpus: vec![system::GpuInfo { name: "RTX 4060 Ti".into(), usage: Some(4.0), temperature_c: Some(41.0), ..Default::default() }],
                ..Default::default()
            })),
            "resume" => {
                let mut b = Block::new("Résumé");
                b.headline = "1\u{a0}240,50\u{a0}€ de ventes et 1\u{a0}078,59\u{a0}€ de dépenses ce mois-ci. À venir : Dentiste, demain à 15 h.".into();
                for (l, v) in [
                    ("Chiffre d'affaires du mois", "1\u{a0}240,50\u{a0}€ (+12,4\u{a0}% par rapport au mois dernier à la même date)"),
                    ("Commandes du mois", "18"),
                    ("Dépenses du mois", "1\u{a0}078,59\u{a0}€ (-3,1\u{a0}% par rapport au mois dernier à la même date, 1\u{a0}113\u{a0}€)"),
                    ("Solde du compte", "2\u{a0}209,42\u{a0}€"),
                    ("PC", "processeur à 9\u{a0}%, carte graphique à 4\u{a0}%, mémoire vive à 44\u{a0}%"),
                    ("Parties, 7 derniers jours", "3 h 45 en 4 parties, la dernière sur Hades II"),
                    ("Agenda, 23 décembre à 15:00", "Dentiste"),
                    ("Depuis votre dernier résumé (hier à 18:00)", "2 nouvelles commandes, +84\u{a0}€ de chiffre d'affaires"),
                ] {
                    b.line(l, v);
                }
                b.alerts.push("Le budget restaurants est dépassé de 14,50\u{a0}€.".into());
                Ok(b)
            }
            _ => Ok(Block::missing("Résultat", "Pas de données.")),
        }
    }
    fn get<'a>(b: &'a Block, label: &str) -> &'a str {
        &b.lines.iter().find(|l| l.label == label).unwrap_or_else(|| panic!("{label} absent de {b:?}")).value
    }

    #[test]
    fn answers_restaurants_question() {
        let (db, dir) = temp_db();
        let today: NaiveDate = "2026-12-22".parse().unwrap();
        let month = intent::period("ce_mois", today).unwrap();
        assert!(finances(&db, &month, None, Some("restaurants".into()), None).unwrap().headline.contains("Rien n'est encore noté"));
        spend(&db, "2026-12-03", "restaurants", "Chez Léon", 4250);
        spend(&db, "2026-12-20", "restaurants", "Sushi", 3200);
        spend(&db, "2026-12-20", "transport", "Amazon taxi", 9900);
        spend(&db, "2026-11-10", "restaurants", "Pizza", 5000);
        spend(&db, "2026-11-29", "restaurants", "Après la même date", 7000);
        db.0.lock().execute("INSERT INTO budgets(category, limit_cents) VALUES('restaurants', 6000)", []).unwrap();
        let b = finances(&db, &month, None, Some("restos".into()), None).unwrap();
        assert_eq!(b.headline, "Vous avez dépensé 74,50\u{a0}€ en restaurants ce mois-ci.");
        assert_eq!(get(&b, "Le mois dernier à la même date"), "50\u{a0}€");
        assert_eq!(get(&b, "Écart"), "+24,50\u{a0}€ (+49,0\u{a0}%)");
        assert_eq!(get(&b, "20 décembre, Sushi"), "32\u{a0}€");
        assert_eq!(b.alerts, ["Le budget est dépassé de 14,50\u{a0}€."]);
        // Catégorie inconnue de Pulse : cherchée dans les libellés.
        let b = finances(&db, &month, None, Some("Amazon".into()), None).unwrap();
        assert!(b.headline.contains("99\u{a0}€ pour « Amazon »"), "{}", b.headline);
        assert!(finances(&db, &month, None, Some("sante".into()), None).unwrap().headline.starts_with("Rien en santé ce mois-ci, mais 173,50"));
        let all = finances(&db, &month, None, None, None).unwrap();
        assert_eq!(get(&all, "Dépenses"), "173,50\u{a0}€");
        let empty = finances(&db, &intent::period("2026-06", today).unwrap(), None, None, None).unwrap();
        assert!(empty.headline.starts_with("Rien de noté en juin 2026. La dernière opération, c'était "), "{}", empty.headline);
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
        assert_eq!(ask("épargne").headline, "Vous avez 1\u{a0}500\u{a0}€ d'épargne.");
        assert_eq!(ask("solde").headline, "Il y a 100\u{a0}€ sur le compte.");
        let add = |kind: &str, cents: i64| {
            db.0.lock().execute("INSERT INTO transactions(id, kind, amount_cents, category, date, created_at) VALUES(?1, ?2, ?3, 'x', ?4, '')", params![uuid::Uuid::new_v4().to_string(), kind, cents, iso(today)]).unwrap();
        };
        add("saving", 2_500);
        add("income", 5_000);
        let b = ask("epargne");
        assert_eq!(b.headline, "Vous avez 1\u{a0}525\u{a0}€ d'épargne, dont 25\u{a0}€ mis de côté ce mois-ci.");
        assert_eq!((get(&b, "Solde du compte"), get(&b, "Compte et épargne")), ("125\u{a0}€", "1\u{a0}650\u{a0}€"));
        assert_eq!(ask("revenus").headline, "Vous avez reçu 50\u{a0}€ ce mois-ci.");
        assert_eq!(ask("budgets").headline, "Vous n'avez pas encore de budget.");
        db.0.lock().execute_batch("INSERT INTO budgets VALUES('restaurants', 6000);").unwrap();
        spend(&db, &iso(today), "restaurants", "a", 7_000);
        assert_eq!(ask("budgets").headline, "Restaurants est dépassé de 10\u{a0}€.");
        drop(db);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn tells_the_agenda() {
        let (db, dir) = temp_db();
        sample(&db);
        let p = |k: &str| intent::period(k, Local::now().date_naive()).unwrap();
        assert_eq!(calendar(&db, &p("demain")).unwrap().headline, "2 choses demain : Dentiste à 15 h, puis Dîner avec Sam à 20 h.");
        assert!(calendar(&db, &p("7_prochains_jours")).unwrap().headline.ends_with(", et une autre."));
        assert!(calendar(&db, &p("hier")).unwrap().headline.starts_with("Rien de prévu"));
        drop(db);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn describes_sales() {
        let r = json!({ "currency": "EUR", "errors": {}, "topProducts": [{"title": "T-shirt", "revenue": 80.0, "quantity": 4}],
            "kpis": { "revenue": {"value": 240.5, "prev": 200.0}, "orders": {"value": 6.0, "prev": 5.0}, "refunds": {"value": -12.0, "prev": 0.0}, "conversionRate": {"value": 0.021, "prev": null} } });
        let b = sales_block(&r, "Ventes".into(), "ce mois-ci");
        assert_eq!(b.headline, "240,50\u{a0}€ de ventes ce mois-ci, pour 6 commandes.");
        assert!(get(&b, "Chiffre d'affaires").contains("+20,3\u{a0}%"));
        assert_eq!(get(&b, "Remboursements"), "12\u{a0}€ (période précédente : 0\u{a0}€)");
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
