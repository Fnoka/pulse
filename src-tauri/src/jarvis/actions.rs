//! Actions de Jarvis. Une phrase comprise devient une fiche (`Plan`) qui décrit exactement ce qui
//! va changer. Les données ne sont écrites qu'après validation ; chaque action garde de quoi
//! revenir en arrière. L'IA ne passe jamais par ici : elle ne peut ni valider ni exécuter.
use super::command::{MediaAsk, Request, Target};
use super::facts::{date as short_date, hour, money, near, Line};
use super::intent;
use super::tools::{capital, shorten};
use super::voice;
use crate::{
    agenda::{self, Event, EventInput},
    db::Db,
    error::{AppError, AppResult},
    finance::{self, norm, Transaction, TxInput},
    friends, launcher, media, settings,
};
use chrono::{Datelike, Duration, NaiveDate, NaiveDateTime, NaiveTime};
use rusqlite::{params, params_from_iter, types::Value as Sql};
use serde::Serialize;
use serde_json::Value;
use tauri::{AppHandle, Emitter, Manager};

const MINUTE: &str = "%Y-%m-%dT%H:%M";
/// Au-delà, on demande de préciser plutôt que d'afficher une longue liste.
const CHOICES: usize = 5;

#[derive(Clone, Debug, PartialEq)]
pub enum Op {
    AddTx(TxInput),
    EditTx(String, TxInput),
    DeleteTx(String),
    AddEvent(EventInput),
    EditEvent(String, EventInput),
    DeleteEvent(String),
    Budget(String, i64),
    Setting { area: &'static str, key: &'static str, value: Value },
    Media(MediaAsk),
    Page(&'static str),
    Open(launcher::Entry),
    Browse(launcher::Page),
    /// Message à un ami : (identifiant, nom, texte).
    Tell(String, String, String),
}

/// Fiche montrée à l'écran.
#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Card {
    pub id: String,
    pub title: String,
    pub lines: Vec<Line>,
    /// Suppression : un clic est exigé, la voix ne suffit pas.
    pub danger: bool,
    pub button: &'static str,
}

#[derive(Clone, Debug)]
pub struct Plan {
    pub card: Card,
    pub op: Op,
    /// Sans conséquence sur les données : fait tout de suite, avec « Annuler ».
    pub now: bool,
    /// La fiche en une phrase, et la question qui la suit.
    pub said: String,
    pub ask: &'static str,
}

#[derive(Debug, Default)]
pub struct Prepared {
    pub plans: Vec<Plan>,
    /// Plusieurs correspondances : une seule est à choisir.
    pub exclusive: bool,
    pub say: String,
}

/// « 25 € pour Restaurant, hier. » : la fiche en une phrase, lue telle quelle à voix haute.
fn told(p: Plan, said: impl Into<String>, ask: &'static str) -> Plan {
    Plan { said: said.into(), ask, ..p }
}

fn line(label: &str, value: impl Into<String>) -> Line {
    Line { label: label.into(), value: value.into() }
}

fn plan(title: impl Into<String>, lines: Vec<Line>, button: &'static str, op: Op) -> Plan {
    let danger = matches!(op, Op::DeleteTx(_) | Op::DeleteEvent(_)) || matches!(op, Op::Budget(_, 0));
    let now = matches!(op, Op::Media(_) | Op::Page(_) | Op::Open(_) | Op::Browse(_)) || matches!(&op, Op::Setting { key, .. } if matches!(*key, "theme" | "accent" | "motion" | "scale" | "volume"));
    Plan { card: Card { id: uuid::Uuid::new_v4().to_string(), title: title.into(), lines, danger, button }, op, now, said: String::new(), ask: "" }
}

impl Prepared {
    fn say(t: impl Into<String>) -> Self {
        Prepared { say: t.into(), ..Default::default() }
    }
    fn one(say: impl Into<String>, p: Plan) -> Self {
        Prepared { plans: vec![p], exclusive: false, say: say.into() }
    }
    /// Une seule action : sa phrase, puis la question.
    fn ask(p: Plan) -> Self {
        Self::one(format!("{} {}", p.said, p.ask), p)
    }
}

// ---------------- Mise en forme ----------------

fn day(d: NaiveDate, today: NaiveDate) -> String {
    const DAYS: [&str; 7] = ["lundi", "mardi", "mercredi", "jeudi", "vendredi", "samedi", "dimanche"];
    let year = if d.year() == today.year() { String::new() } else { format!(" {}", d.year()) };
    format!("{} {}{year}", DAYS[d.weekday().num_days_from_monday() as usize], short_date(d))
}

fn when(start: &str, end: &str, all_day: bool, today: NaiveDate) -> String {
    let day = |d| day(d, today);
    let p = |s: &str| NaiveDateTime::parse_from_str(s, MINUTE);
    match (p(start), p(end)) {
        (Ok(a), _) if all_day => format!("{}, toute la journée", day(a.date())),
        (Ok(a), Ok(b)) if a.date() == b.date() => format!("{}, {} à {}", day(a.date()), a.format("%H:%M"), b.format("%H:%M")),
        (Ok(a), Ok(b)) => format!("{} à {}, jusqu'au {} à {}", day(a.date()), a.format("%H:%M"), day(b.date()), b.format("%H:%M")),
        _ => start.into(),
    }
}

/// « demain à 15 h », « vendredi », « le 12 janvier à 9 h 30 ».
fn soon(start: &str, all_day: bool, today: NaiveDate) -> String {
    match NaiveDateTime::parse_from_str(start, MINUTE) {
        Ok(t) if all_day => near(t.date(), today),
        Ok(t) => format!("{} à {}", near(t.date(), today), hour(t.time())),
        _ => start.into(),
    }
}

/// « 25 € pour Restaurant », « 25 € en transport », « 100 € d'épargne ».
fn tx_said(t: &TxInput, cur: &str, today: NaiveDate) -> String {
    let what = match (t.kind.as_str(), if is_plain(t) { "" } else { t.description.trim() }) {
        ("saving", _) => "d'épargne".to_string(),
        ("income", "") => "de revenus".into(),
        ("income", d) => format!("reçus, {}", shorten(d, 40)),
        (_, "") if t.category == "autres" => "de dépense".into(),
        (_, "") => format!("en {}", category_name(&t.category).to_lowercase()),
        (_, d) => format!("pour {}", shorten(d, 40)),
    };
    let when = t.date.parse().map(|d| near(d, today)).unwrap_or_else(|_| t.date.clone());
    format!("{} {what}, {when}.", money(t.amount_cents, cur))
}

fn category_name(id: &str) -> String {
    const INCOME: &[(&str, &str)] = &[("salaire", "Salaire"), ("business", "Business"), ("cadeau", "Cadeau"), ("remboursement", "Remboursement"), ("autres-revenus", "Autres"), ("epargne", "Épargne")];
    INCOME
        .iter()
        .find(|(k, _)| *k == id)
        .map(|(_, l)| l.to_string())
        .or_else(|| intent::CATEGORIES.iter().find(|(k, ..)| *k == id).map(|(_, l, _)| l.to_string()))
        .unwrap_or_else(|| capital(id))
}

fn kind_name(k: &str) -> &'static str {
    match k {
        "income" => "Revenu",
        "saving" => "Épargne",
        _ => "Dépense",
    }
}

fn tx_lines(t: &TxInput, cur: &str, today: NaiveDate) -> Vec<Line> {
    let mut l = vec![line("Montant", money(t.amount_cents, cur))];
    if !t.description.is_empty() {
        l.push(line("Libellé", shorten(&t.description, 60)));
    }
    l.push(line("Catégorie", category_name(&t.category)));
    l.push(line("Date", t.date.parse().map(|d| day(d, today)).unwrap_or_else(|_| t.date.clone())));
    l
}

/// « Restaurant » dans « Restaurants » : le libellé n'apprend rien de plus.
fn is_plain(t: &TxInput) -> bool {
    let root = |s: &str| norm(s).trim().trim_end_matches('s').to_string();
    let said = root(&t.description);
    said.is_empty() || said == root(&category_name(&t.category)) || (said == "resto" && t.category == "restaurants")
}

/// Fiche sans répétition.
fn tx_card(t: &TxInput, cur: &str, today: NaiveDate) -> Vec<Line> {
    let mut l = tx_lines(t, cur, today);
    l.retain(|x| x.label != "Libellé" || !is_plain(t));
    l
}

fn tx_input(t: &Transaction) -> TxInput {
    TxInput { kind: t.kind.clone(), amount_cents: t.amount_cents, category: t.category.clone(), description: t.description.clone(), date: t.date.clone() }
}

fn event_input(e: &Event) -> EventInput {
    EventInput {
        title: e.title.clone(),
        description: e.description.clone(),
        category: e.category.clone(),
        start: e.start.clone(),
        end: e.end.clone(),
        all_day: e.all_day,
        reminder_minutes: e.reminder_minutes,
    }
}

// ---------------- Retrouver ce dont on parle ----------------

/// Tous les mots demandés, sans tenir compte des accents ni d'un pluriel.
fn matches(text: &str, wanted: &str) -> bool {
    let (t, w) = (norm(text), norm(wanted));
    let words: Vec<&str> = w.split(|c: char| !c.is_alphanumeric()).filter(|w| w.chars().count() > 2 && !matches!(*w, "les" | "des" | "chez" | "pour" | "avec" | "mon" | "mes")).collect();
    if words.is_empty() {
        return !w.trim().is_empty() && t.contains(w.trim());
    }
    words.iter().all(|w| t.contains(w.strip_suffix('s').filter(|x| x.len() > 3).unwrap_or(w)))
}

fn find_tx(db: &Db, t: &Target, today: NaiveDate) -> AppResult<Vec<Transaction>> {
    let mut list = finance::list(db, finance::TxFilter { limit: Some(5000), ..Default::default() })?;
    if t.last {
        // « La dernière » : la dernière passée, pas une opération datée dans le futur.
        list.retain(|x| x.date.as_str() <= today.format("%Y-%m-%d").to_string().as_str());
    }
    list.retain(|x| {
        t.cents.map(|c| x.amount_cents == c).unwrap_or(true)
            && t.date.map(|d| x.date == d.format("%Y-%m-%d").to_string()).unwrap_or(true)
            && (t.text.is_empty() || matches(&format!("{} {}", x.description, category_name(&x.category)), &t.text))
    });
    if t.last {
        list.truncate(1);
    }
    Ok(list)
}

fn find_events(db: &Db, t: &Target, now: NaiveDateTime) -> AppResult<Vec<Event>> {
    // Événements en cours ou à venir ; une date précise permet de viser le passé.
    let (from, to) = match t.date {
        Some(d) => (format!("{d}T00:00"), format!("{}T00:00", d + Duration::days(1))),
        None => (now.format(MINUTE).to_string(), format!("{}T00:00", now.date() + Duration::days(800))),
    };
    let mut list = agenda::between(db, &from, &to)?;
    list.retain(|e| t.text.is_empty() || matches(&e.title, &t.text));
    Ok(list)
}

fn described(t: &Target) -> String {
    let mut s = String::new();
    if !t.text.is_empty() {
        s += &format!(" « {} »", t.text);
    }
    if let Some(d) = t.date {
        s += &format!(" le {}", short_date(d));
    }
    s
}

/// Une fiche par correspondance, ou une phrase s'il n'y en a aucune ou trop.
fn choose(mut plans: Vec<Plan>, t: &Target, many: &str) -> Prepared {
    match plans.len() {
        0 => Prepared::say(match described(t) {
            d if d.is_empty() => "Je ne trouve rien qui corresponde.".into(),
            d => format!("Je ne trouve rien pour{d}."),
        }),
        1 => Prepared::ask(plans.remove(0)),
        n => {
            plans.truncate(CHOICES);
            let more = if n > CHOICES { format!(" J'en montre {CHOICES} sur {n}.") } else { String::new() };
            Prepared { plans, exclusive: true, say: format!("{many}{more}") }
        }
    }
}

fn google_only(list: &[Event]) -> bool {
    !list.is_empty() && list.iter().all(|e| e.source != "local")
}
const GOOGLE: &str = "Celui-là vient de Google Agenda, il se change là-bas.";

// ---------------- Préparer ----------------

pub fn prepare(db: &Db, r: Request, now: NaiveDateTime) -> AppResult<Prepared> {
    let currency = finance::currency(db);
    let cur = currency.as_str();
    let today = now.date();
    Ok(match r {
        Request::AddTx { cents: None, .. } => Prepared::say("Il me manque le montant."),
        Request::AddTx { kind, cents: Some(amount_cents), category, label, date } => {
            let category = category.unwrap_or(match kind {
                "income" => "autres-revenus",
                "saving" => "epargne",
                _ => "autres",
            });
            let t = TxInput { kind: kind.into(), amount_cents, category: category.into(), description: label, date: date.format("%Y-%m-%d").to_string() };
            let mut lines = tx_card(&t, cur, today);
            // Même montant, même jour : sans doute déjà saisie ou importée.
            let twin = find_tx(db, &Target { cents: Some(amount_cents), date: Some(date), ..Default::default() }, today)?.into_iter().find(|x| x.kind == kind);
            let double = twin.is_some();
            if let Some(x) = twin {
                lines.push(line("Attention", format!("une opération identique existe déjà ce jour-là{}", if x.description.is_empty() { String::new() } else { format!(" ({})", shorten(&x.description, 30)) })));
            }
            let mut said = tx_said(&t, cur, today);
            if double {
                said += " Il y en a déjà une identique ce jour-là.";
            }
            Prepared::ask(told(plan(format!("Nouvelle {}", kind_name(kind).to_lowercase()).replace("Nouvelle revenu", "Nouveau revenu"), lines, "Ajouter", Op::AddTx(t)), said, if double { "Je note quand même ?" } else { "Je note ?" }))
        }
        Request::RemoveTx(t) if t.text.is_empty() && t.cents.is_none() && t.date.is_none() && !t.last => Prepared::say("Laquelle ? Il me faut un nom, un montant ou une date."),
        Request::RemoveTx(t) => {
            let plans = find_tx(db, &t, today)?.iter().map(|x| delete_tx(x, cur, today)).collect();
            choose(plans, &t, "J'en vois plusieurs. Laquelle je supprime ?")
        }
        Request::EditTx { cents: None, category: None, date: None, .. } => Prepared::say("Je change quoi ? Par exemple : « passe Sushi à 30 € »."),
        Request::EditTx { target: t, .. } if t.text.is_empty() && t.cents.is_none() && t.date.is_none() && !t.last => Prepared::say("Laquelle ? Il me faut un nom ou un montant."),
        Request::EditTx { target, cents, category, date } => {
            let mut plans = vec![];
            for x in find_tx(db, &target, today)? {
                let old = tx_input(&x);
                let mut new = old.clone();
                if let Some(c) = cents {
                    new.amount_cents = c;
                }
                if let Some(c) = category.filter(|_| new.kind == "expense") {
                    new.category = c.into();
                }
                if let Some(d) = date {
                    new.date = d.format("%Y-%m-%d").to_string();
                }
                if new == old {
                    continue;
                }
                // Avant → après, uniquement sur ce qui change.
                let pairs: Vec<_> = tx_lines(&old, cur, today).into_iter().zip(tx_lines(&new, cur, today)).collect();
                let name = if old.description.is_empty() { category_name(&old.category) } else { shorten(&old.description, 40) };
                let said = format!("{name} passe {}.", pairs.iter().filter(|(a, b)| a != b).map(|(a, b)| if a.label == "Montant" { format!("de {} à {}", a.value, b.value) } else if a.label == "Date" { format!("au {}", b.value) } else { format!("en {}", b.value.to_lowercase()) }).collect::<Vec<_>>().join(", "));
                let lines = pairs.into_iter().map(|(a, b)| if a == b { a } else { line(&a.label, format!("{} → {}", a.value, b.value)) }).collect();
                plans.push(told(plan("Modifier", lines, "Modifier", Op::EditTx(x.id, new)), said, "Je change ?"));
            }
            choose(plans, &target, "J'en vois plusieurs. Laquelle je change ?")
        }
        Request::AddEvent { title, .. } if title.is_empty() => Prepared::say("Je note quoi ? Par exemple : « dentiste demain à 15 h »."),
        Request::AddEvent { date: None, time: None, title, .. } => Prepared::say(format!("« {title} », c'est quel jour ?")),
        Request::AddEvent { title, date, time, end, minutes } => {
            // Une heure sans jour : aujourd'hui, ou demain si elle est passée.
            let date = date.unwrap_or(if time.map(|t| t <= now.time()).unwrap_or(false) { today + Duration::days(1) } else { today });
            let e = event(title, date, time, end, minutes);
            let mut lines = vec![line("Titre", e.title.clone()), line("Quand", when(&e.start, &e.end, e.all_day, today))];
            if let Some(m) = e.reminder_minutes {
                lines.push(line("Rappel", format!("rappel {m} min avant")));
            }
            let mut said = format!("{}, {}.", capital(&e.title), soon(&e.start, e.all_day, today));
            let mut ask = "Je note ?";
            if let Some(x) = agenda::between(db, &e.start, &e.end)?.iter().find(|x| !x.all_day && !e.all_day && x.end > e.start) {
                lines.push(line("Attention", format!("en même temps que « {} »", shorten(&x.title, 40))));
                said += &format!(" C'est en même temps que « {} ».", shorten(&x.title, 40));
                ask = "Je note quand même ?";
            }
            if crate::google::connected(db) {
                lines.push(line("Où", "dans Pulse, pas dans Google Agenda"));
            }
            Prepared::ask(told(plan("Agenda", lines, "Ajouter", Op::AddEvent(e)), said, ask))
        }
        Request::RemoveEvent(t) if t.text.is_empty() && t.date.is_none() => Prepared::say("Lequel ? Il me faut un nom ou un jour."),
        Request::RemoveEvent(t) => {
            let list = find_events(db, &t, now)?;
            if google_only(&list) {
                return Ok(Prepared::say(GOOGLE));
            }
            let plans = list.iter().filter(|e| e.source == "local").map(|e| delete_event(e, today)).collect();
            choose(plans, &t, "J'en vois plusieurs. Lequel je supprime ?")
        }
        Request::MoveEvent { target: t, .. } if t.text.is_empty() && t.date.is_none() => Prepared::say("Lequel ? Il me faut son nom."),
        Request::MoveEvent { target, date, time, shift } => {
            let list = find_events(db, &target, now)?;
            if google_only(&list) {
                return Ok(Prepared::say(GOOGLE));
            }
            let mut plans = vec![];
            for e in list.iter().filter(|e| e.source == "local") {
                let new = moved(e, date, time, shift)?;
                if new.start == e.start && new.end == e.end {
                    continue;
                }
                let lines = vec![line("Titre", e.title.clone()), line("Quand", format!("{} → {}", when(&e.start, &e.end, e.all_day, today), when(&new.start, &new.end, new.all_day, today)))];
                let said = format!("{} passe à {}.", capital(&e.title), soon(&new.start, new.all_day, today)).replace("passe à le ", "passe au ");
                plans.push(told(plan("Déplacer", lines, "Déplacer", Op::EditEvent(e.id.clone(), new)), said, "Je déplace ?"));
            }
            choose(plans, &target, "J'en vois plusieurs. Lequel je déplace ?")
        }
        Request::Remove(t) => {
            let mut plans: Vec<Plan> = find_events(db, &t, now)?.iter().filter(|e| e.source == "local").map(|e| delete_event(e, today)).collect();
            plans.extend(find_tx(db, &t, today)?.iter().map(|x| delete_tx(x, cur, today)));
            choose(plans, &t, "J'en vois plusieurs. Lequel je supprime ?")
        }
        Request::Budget { category: None, .. } => Prepared::say("Le budget de quelle catégorie ?"),
        Request::Budget { cents: None, .. } => Prepared::say("À combien, ce budget ?"),
        Request::Budget { category: Some(c), cents: Some(new) } => {
            let old = budget(db, c)?;
            if old.unwrap_or(0) == new {
                return Ok(Prepared::say(if new == 0 { format!("Il n'y a pas de budget {}.", category_name(c).to_lowercase()) } else { "C'est déjà son montant.".into() }));
            }
            let name = category_name(c);
            let after = if new == 0 { "aucun".into() } else { money(new, cur) };
            let lines = vec![line("Catégorie", name.clone()), line("Montant", format!("{} → {after}", old.map(|o| money(o, cur)).unwrap_or_else(|| "aucun".into())))];
            let (said, ask) = if new == 0 { (format!("Plus de budget {}.", name.to_lowercase()), "Je supprime ?") } else { (format!("Budget {} à {after} par mois.", name.to_lowercase()), "Je change ?") };
            Prepared::ask(told(plan("Budget", lines, if new == 0 { "Supprimer" } else { "Modifier" }, Op::Budget(c.into(), new)), said, ask))
        }
        Request::Setting { area, key, value, label, shown } => {
            let said = format!("{label} : {}.", shown.to_lowercase());
            Prepared::ask(told(plan("Réglage", vec![line(label, format!("{} : {}", label, shown.to_lowercase()))], "Modifier", Op::Setting { area, key, value }), said, "Je change ?"))
        }
        Request::Media(m) => Prepared::one("", plan("", vec![], "", Op::Media(m))),
        Request::Page(p) => Prepared::one("", plan("", vec![], "", Op::Page(p))),
        // Traités par `resolve`, qui a besoin de la liste des applications.
        Request::Open { .. } | Request::Search { .. } | Request::Tell { .. } | Request::Undo => Prepared::default(),
    })
}

/// Trouve l'application, le jeu ou le site demandé.
pub fn resolve(app: &AppHandle, r: &Request) -> Option<Prepared> {
    let browse = |p: launcher::Page| plan(p.label.clone(), vec![], "Ouvrir", Op::Browse(p));
    match r {
        Request::Search { what, youtube } => Some(Prepared::one("", browse(launcher::lookup(what, *youtube)))),
        Request::Tell { to, text } => {
            if !friends::is_on(app) {
                return Some(Prepared::say("Vous n'avez pas encore d'amis ici. Ça se passe dans la page Amis."));
            }
            let found = friends::named(app, to).unwrap_or_default();
            let mut plans: Vec<Plan> = found
                .into_iter()
                .take(CHOICES)
                .map(|(id, name)| {
                    // La phrase dite ne contient pas le message : il ne part pas chez ElevenLabs.
                    let said = format!("Un message pour {name}.");
                    told(plan(name.clone(), vec![line("À", name.clone()), line("Message", format!("« {} »", shorten(text, 300)))], "Envoyer", Op::Tell(id, name, text.clone())), said, "J'envoie ?")
                })
                .collect();
            Some(match plans.len() {
                0 => Prepared::say(format!("Je n'ai pas d'ami qui s'appelle {to}.")),
                1 => Prepared::ask(plans.remove(0)),
                _ => Prepared { plans, exclusive: true, say: "J'en vois plusieurs. Lequel ?".into() },
            })
        }
        Request::Open { name, web } => {
            let mine = launcher::config(&app.state::<Db>()).sites;
            // Un site ajouté par l'utilisateur passe avant tout le reste.
            let own = mine.iter().any(|s| norm(&s.name) == norm(name));
            if *web || own {
                return Some(Prepared::one("", browse(launcher::page(name, &mine))));
            }
            let mut found = launcher::find(app, name);
            if found.is_empty() {
                // « Discord et Spotify » : deux applications.
                let parts: Vec<_> = name.split(" et ").collect();
                if parts.len() > 1 {
                    let all: Vec<_> = parts.iter().map(|p| launcher::find(app, p)).collect();
                    if all.iter().all(|a| a.len() == 1) {
                        return Some(Prepared { plans: all.into_iter().flatten().map(|e| plan(e.name.clone(), vec![], "Ouvrir", Op::Open(e))).collect(), ..Default::default() });
                    }
                }
            }
            Some(match found.len() {
                1 => Prepared::one("", plan(found[0].name.clone(), vec![], "Ouvrir", Op::Open(found.remove(0)))),
                0 if launcher::is_known_site(name, &mine) => Prepared::one("", browse(launcher::page(name, &mine))),
                0 => {
                    let mut p = plan(format!("Chercher « {} » sur internet", shorten(name, 40)), vec![], "Chercher", Op::Browse(launcher::lookup(name, false)));
                    p.now = false;
                    Prepared::one(format!("Je ne trouve pas « {name} » sur ce PC. Je cherche sur internet ?"), p)
                }
                _ => Prepared {
                    plans: found.into_iter().map(|e| plan(e.name.clone(), vec![], "Ouvrir", Op::Open(e))).collect(),
                    exclusive: true,
                    say: "J'en vois plusieurs. Laquelle ?".into(),
                },
            })
        }
        _ => None,
    }
}

fn delete_tx(x: &Transaction, cur: &str, today: NaiveDate) -> Plan {
    let t = tx_input(x);
    told(plan(kind_name(&x.kind), tx_card(&t, cur, today), "Supprimer", Op::DeleteTx(x.id.clone())), tx_said(&t, cur, today), "Je supprime ?")
}

fn delete_event(e: &Event, today: NaiveDate) -> Plan {
    let lines = vec![line("Titre", e.title.clone()), line("Quand", when(&e.start, &e.end, e.all_day, today))];
    told(plan("Agenda", lines, "Supprimer", Op::DeleteEvent(e.id.clone())), format!("{}, {}.", capital(&e.title), soon(&e.start, e.all_day, today)), "Je supprime ?")
}

fn event(title: String, date: NaiveDate, time: Option<NaiveTime>, end: Option<NaiveTime>, minutes: Option<i64>) -> EventInput {
    let all_day = time.is_none();
    let start = date.and_time(time.unwrap_or(NaiveTime::MIN));
    let stop = match (time, end) {
        (None, _) => date.and_hms_opt(23, 59, 0).unwrap_or(start),
        // « de 22 h à 1 h » finit le lendemain.
        (Some(t), Some(e)) => (if e > t { date } else { date + Duration::days(1) }).and_time(e),
        _ => start + Duration::minutes(minutes.unwrap_or(60).clamp(5, 7 * 1440)),
    };
    EventInput {
        title,
        description: String::new(),
        category: "perso".into(),
        start: start.format(MINUTE).to_string(),
        end: stop.format(MINUTE).to_string(),
        all_day,
        reminder_minutes: (!all_day).then_some(15),
    }
}

fn moved(e: &Event, date: Option<NaiveDate>, time: Option<NaiveTime>, shift: Option<i64>) -> AppResult<EventInput> {
    let p = |s: &str| NaiveDateTime::parse_from_str(s, MINUTE).map_err(|_| AppError::msg("Date de l'événement illisible"));
    let (a, b) = (p(&e.start)?, p(&e.end)?);
    let mut new = event_input(e);
    let start = match shift {
        Some(m) => a + Duration::minutes(m),
        None => date.unwrap_or(a.date()).and_time(time.unwrap_or(a.time())),
    };
    // Un événement sur la journée à qui on donne une heure dure une heure.
    let length = if e.all_day && time.is_some() { Duration::hours(1) } else { b - a };
    if time.is_some() {
        new.all_day = false;
    }
    new.start = start.format(MINUTE).to_string();
    new.end = (start + length).format(MINUTE).to_string();
    Ok(new)
}

fn budget(db: &Db, category: &str) -> AppResult<Option<i64>> {
    use rusqlite::OptionalExtension;
    Ok(db.0.lock().query_row("SELECT limit_cents FROM budgets WHERE category = ?1", params![category], |r| r.get(0)).optional()?)
}

// ---------------- Faire et défaire ----------------

type Row = Vec<(String, Sql)>;

/// De quoi revenir en arrière.
#[derive(Clone, Debug)]
pub enum Undo {
    Remove(&'static str, String),
    /// Remet la ligne telle qu'elle était, tous champs compris.
    Restore(&'static str, Row),
    Budget(String, i64),
    Setting { area: &'static str, key: &'static str, value: Value },
    Volume(f32),
}

fn snapshot(db: &Db, table: &'static str, id: &str) -> AppResult<Row> {
    let conn = db.0.lock();
    let mut st = conn.prepare(&format!("SELECT * FROM {table} WHERE id = ?1"))?;
    let names: Vec<String> = st.column_names().iter().map(|s| s.to_string()).collect();
    st.query_row(params![id], |r| names.iter().enumerate().map(|(i, n)| Ok((n.clone(), r.get::<_, Sql>(i)?))).collect()).map_err(|_| AppError::msg("Il n'existe plus, sans doute déjà supprimé."))
}

/// Écrit en base. `None` pour une action qui n'y touche pas.
fn write(db: &Db, op: &Op) -> AppResult<Option<(String, &'static str, Undo)>> {
    Ok(Some(match op {
        Op::AddTx(t) => ("C'est noté.".into(), "finance", Undo::Remove("transactions", finance::add(db, t)?)),
        Op::EditTx(id, t) => {
            let old = snapshot(db, "transactions", id)?;
            finance::update(db, id, t)?;
            ("C'est changé.".into(), "finance", Undo::Restore("transactions", old))
        }
        Op::DeleteTx(id) => {
            let old = snapshot(db, "transactions", id)?;
            db.0.lock().execute("DELETE FROM transactions WHERE id = ?1", params![id])?;
            ("C'est supprimé.".into(), "finance", Undo::Restore("transactions", old))
        }
        Op::AddEvent(e) => ("C'est dans l'agenda.".into(), "agenda", Undo::Remove("events", agenda::create(db, e)?)),
        Op::EditEvent(id, e) => {
            let old = snapshot(db, "events", id)?;
            agenda::update(db, id, e)?;
            ("C'est déplacé.".into(), "agenda", Undo::Restore("events", old))
        }
        Op::DeleteEvent(id) => {
            let old = snapshot(db, "events", id)?;
            agenda::delete(db, id)?;
            ("C'est supprimé.".into(), "agenda", Undo::Restore("events", old))
        }
        Op::Budget(c, cents) => {
            let old = budget(db, c)?.unwrap_or(0);
            finance::set_budget(db, c, *cents)?;
            ((if *cents > 0 { "C'est fait." } else { "C'est supprimé." }).into(), "finance", Undo::Budget(c.clone(), old))
        }
        _ => return Ok(None),
    }))
}

fn revert(db: &Db, u: &Undo) -> AppResult<Option<&'static str>> {
    let topic = |t: &str| if t == "events" { "agenda" } else { "finance" };
    Ok(Some(match u {
        Undo::Remove(table, id) => {
            db.0.lock().execute(&format!("DELETE FROM {table} WHERE id = ?1"), params![id])?;
            topic(table)
        }
        Undo::Restore(table, row) => {
            let cols = row.iter().map(|(c, _)| c.as_str()).collect::<Vec<_>>().join(", ");
            let marks = vec!["?"; row.len()].join(", ");
            db.0.lock().execute(&format!("INSERT OR REPLACE INTO {table}({cols}) VALUES({marks})"), params_from_iter(row.iter().map(|(_, v)| v)))?;
            topic(table)
        }
        Undo::Budget(c, cents) => {
            finance::set_budget(db, c, *cents)?;
            "finance"
        }
        _ => return Ok(None),
    }))
}

/// Prévient la fenêtre principale, pour que les pages ouvertes se mettent à jour.
fn changed(app: &AppHandle, topic: &str) {
    let _ = app.emit("jarvis://changed", topic);
}

fn set_setting(app: &AppHandle, area: &str, key: &str, value: Value) -> AppResult<Value> {
    if area == "voice" {
        return voice::set_option(app, key, value);
    }
    let db = app.state::<Db>();
    let mut ui = settings::get_raw(&db, "ui")?.filter(Value::is_object).unwrap_or_else(|| serde_json::json!({}));
    let old = ui[key].clone();
    ui[key] = value;
    if ui[key].is_null() {
        // Retour au réglage par défaut.
        ui.as_object_mut().map(|o| o.remove(key));
    }
    settings::set_raw(&db, "ui", &ui)?;
    crate::system::on_settings_changed(app);
    changed(app, "ui");
    Ok(old)
}

fn set_volume(app: &AppHandle, percent: i64) -> AppResult<()> {
    media::send(app, media::MediaCommand::SetVolume { value: percent.clamp(0, 100) as f32 / 100.0 })
}

pub fn execute(app: &AppHandle, op: &Op) -> AppResult<(String, Option<Undo>)> {
    if let Some((text, topic, undo)) = write(&app.state::<Db>(), op)? {
        changed(app, topic);
        return Ok((text, Some(undo)));
    }
    Ok(match op {
        Op::Setting { area, key, value } => {
            let old = set_setting(app, area, key, value.clone())?;
            ("C'est fait.".into(), Some(Undo::Setting { area, key, value: old }))
        }
        Op::Media(m) => {
            let state = media::current(app);
            if !matches!(m, MediaAsk::Volume(_) | MediaAsk::Louder(_)) && !state.active {
                return Ok(("Rien ne joue en ce moment.".into(), None));
            }
            let now = (state.volume.unwrap_or(0.5) * 100.0).round() as i64;
            let target = match m {
                MediaAsk::Volume(v) => Some(*v),
                MediaAsk::Louder(d) => Some((now + d).clamp(0, 100)),
                _ => None,
            };
            if let Some(v) = target {
                set_volume(app, v)?;
                return Ok((format!("Volume à {v} %."), state.volume.map(Undo::Volume)));
            }
            let (cmd, text) = match m {
                MediaAsk::Play => (media::MediaCommand::Play, "C'est reparti."),
                MediaAsk::Pause => (media::MediaCommand::Pause, "En pause."),
                MediaAsk::Next => (media::MediaCommand::Next, "Suivante."),
                _ => (media::MediaCommand::Previous, "On revient en arrière."),
            };
            media::send(app, cmd)?;
            (text.into(), None)
        }
        Op::Page(p) => {
            crate::show_main(app);
            let _ = app.emit("jarvis://page", p);
            ("Voilà.".into(), None)
        }
        Op::Open(e) => {
            launcher::open(e)?;
            (format!("J'ouvre {}.", e.name), None)
        }
        Op::Browse(p) => {
            launcher::browse(app, &p.url)?;
            (if p.search { "Voilà ce que je trouve.".into() } else { format!("J'ouvre {}.", p.label) }, None)
        }
        Op::Tell(id, _, text) => {
            friends::send(app, id, text)?;
            ("C'est envoyé.".into(), None)
        }
        _ => return Err(AppError::msg("Action inconnue")),
    })
}

pub fn undo(app: &AppHandle, u: &Undo) -> AppResult<()> {
    if let Some(topic) = revert(&app.state::<Db>(), u)? {
        changed(app, topic);
        return Ok(());
    }
    match u {
        Undo::Setting { area, key, value } => set_setting(app, area, key, value.clone()).map(|_| ()),
        Undo::Volume(v) => set_volume(app, (v * 100.0).round() as i64),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::super::command::parse;
    use super::super::tools::tests::{spend, temp_db};
    use super::*;

    fn now() -> NaiveDateTime {
        "2026-12-22T10:00:00".parse().unwrap()
    }
    fn ask(db: &Db, q: &str) -> Prepared {
        let r = parse(q, now().date()).pop().unwrap_or_else(|| panic!("{q} non compris"));
        prepare(db, r, now()).unwrap()
    }
    fn only(p: Prepared) -> Plan {
        assert_eq!(p.plans.len(), 1, "{p:?}");
        p.plans.into_iter().next().unwrap()
    }
    fn get(p: &Plan, l: &str) -> String {
        p.card.lines.iter().find(|x| x.label == l).map(|x| x.value.clone()).unwrap_or_default()
    }
    fn dump(db: &Db, t: &str) -> Vec<String> {
        let c = db.0.lock();
        let mut st = c.prepare(&format!("SELECT * FROM {t} ORDER BY id")).unwrap();
        let n = st.column_count();
        let r = st.query_map([], |r| (0..n).map(|i| r.get::<_, Sql>(i).map(|v| format!("{v:?}"))).collect::<Result<Vec<_>, _>>().map(|v| v.join("|"))).unwrap();
        r.map(|x| x.unwrap()).collect()
    }

    #[test]
    fn adds_then_undoes_a_transaction() {
        let (db, dir) = temp_db();
        let before = dump(&db, "transactions");
        let p = only(ask(&db, "Ajoute une dépense de 25 euros au restaurant hier"));
        assert_eq!((get(&p, "Montant").as_str(), get(&p, "Catégorie").as_str(), get(&p, "Date").as_str()), ("25\u{a0}€", "Restaurants", "lundi 21 décembre"));
        assert!(!p.now && !p.card.danger, "à valider avant d'écrire");
        // La phrase lue contient tout ce qu'il faut pour répondre « oui ».
        assert_eq!(ask(&db, "Ajoute une dépense de 25 euros au restaurant hier").say, "25\u{a0}€ en restaurants, hier. Je note ?");
        assert_eq!(ask(&db, "Ajoute 12 euros de parking").say, "12\u{a0}€ pour Parking, aujourd'hui. Je note ?");
        assert_eq!(dump(&db, "transactions"), before, "rien n'est écrit avant la validation");
        let (text, _, undo) = write(&db, &p.op).unwrap().unwrap();
        assert_eq!(text, "C'est noté.");
        assert_eq!(dump(&db, "transactions").len(), 1);
        // Saisie une seconde fois : signalé.
        assert!(get(&only(ask(&db, "Ajoute une dépense de 25 euros chez Lidl hier")), "Attention").contains("identique"));
        revert(&db, &undo).unwrap();
        assert_eq!(dump(&db, "transactions"), before);
        assert!(ask(&db, "ajoute une dépense au restaurant").say.contains("montant"));
        drop(db);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn deletes_the_right_transaction_only() {
        let (db, dir) = temp_db();
        spend(&db, "2026-12-20", "restaurants", "SUSHI SHOP PARIS", 3200);
        spend(&db, "2026-12-02", "restaurants", "Sushi Léon", 4250);
        spend(&db, "2026-12-01", "transport", "Train", 9900);
        db.0.lock().execute("UPDATE transactions SET source = 'csv', import_hash = 'h1' WHERE amount_cents = 3200", []).unwrap();
        let before = dump(&db, "transactions");
        // Deux correspondances : on choisit, rien d'automatique.
        let p = ask(&db, "supprime la dépense sushis");
        assert!(p.exclusive && p.plans.len() == 2 && p.plans.iter().all(|x| x.card.danger && !x.now));
        let p = only(ask(&db, "supprime la dépense sushi de 32 euros"));
        let (_, _, undo) = write(&db, &p.op).unwrap().unwrap();
        assert_eq!(dump(&db, "transactions").len(), 2);
        assert!(write(&db, &p.op).is_err(), "déjà supprimée");
        // Tous les champs reviennent, empreinte d'import comprise.
        revert(&db, &undo).unwrap();
        assert_eq!(dump(&db, "transactions"), before);
        assert_eq!(get(&only(ask(&db, "supprime ma dernière dépense")), "Libellé"), "SUSHI SHOP PARIS");
        assert!(ask(&db, "supprime la dépense cinéma").say.contains("rien pour « cinéma »"));
        assert!(ask(&db, "supprime une transaction").plans.is_empty());
        let e = only(ask(&db, "change la dépense Train à 80 euros"));
        assert_eq!(get(&e, "Montant"), "99\u{a0}€ → 80\u{a0}€");
        assert_eq!(e.said, "Train passe de 99\u{a0}€ à 80\u{a0}€.");
        let (_, _, undo) = write(&db, &e.op).unwrap().unwrap();
        revert(&db, &undo).unwrap();
        assert_eq!(dump(&db, "transactions"), before);
        drop(db);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn manages_the_agenda() {
        let (db, dir) = temp_db();
        let p = only(ask(&db, "Ajoute un rendez-vous chez le dentiste demain à 15h"));
        assert_eq!(get(&p, "Quand"), "mercredi 23 décembre, 15:00 à 16:00");
        assert!(p.said.ends_with("demain à 15 h."), "{}", p.said);
        write(&db, &p.op).unwrap();
        assert!(get(&only(ask(&db, "ajoute sport demain à 15h30")), "Attention").contains("dentiste"));
        let before = dump(&db, "events");
        let m = only(ask(&db, "décale le dentiste à vendredi 16h"));
        assert!(get(&m, "Quand").ends_with("→ vendredi 25 décembre, 16:00 à 17:00"));
        assert!(m.said.ends_with("passe à vendredi à 16 h."), "{}", m.said);
        let (_, _, undo) = write(&db, &m.op).unwrap().unwrap();
        assert_ne!(dump(&db, "events"), before);
        revert(&db, &undo).unwrap();
        assert_eq!(dump(&db, "events"), before);
        let d = only(ask(&db, "annule mon rendez-vous de demain"));
        assert!(d.card.danger);
        let (_, _, undo) = write(&db, &d.op).unwrap().unwrap();
        assert!(dump(&db, "events").is_empty());
        revert(&db, &undo).unwrap();
        assert_eq!(dump(&db, "events"), before);
        // Google Agenda : lecture seule, même si on insiste.
        db.0.lock().execute("UPDATE events SET source = 'google'", []).unwrap();
        assert_eq!(ask(&db, "supprime le rendez-vous dentiste").say, GOOGLE);
        assert_eq!(ask(&db, "décale le dentiste à 17h").say, GOOGLE);
        assert!(write(&db, &d.op).is_err());
        let noel = only(ask(&db, "ajoute repas de Noël le 25 décembre"));
        assert!(get(&noel, "Quand").ends_with("toute la journée"));
        drop(db);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn manages_budgets_and_settings() {
        let (db, dir) = temp_db();
        let p = only(ask(&db, "mets le budget restaurants à 150 euros"));
        assert_eq!(get(&p, "Montant"), "aucun → 150\u{a0}€");
        let (_, _, undo) = write(&db, &p.op).unwrap().unwrap();
        assert!(ask(&db, "mets le budget restaurants à 150 euros").say.contains("déjà"));
        assert!(only(ask(&db, "supprime le budget restaurants")).card.danger);
        revert(&db, &undo).unwrap();
        assert_eq!(budget(&db, "restaurants").unwrap(), None);
        // L'apparence change tout de suite ; le reste se valide.
        assert!(only(ask(&db, "mets le thème clair")).now);
        assert!(!only(ask(&db, "désactive les notifications")).now);
        assert!(!only(ask(&db, "active le mot d'activation")).now, "le micro ne s'ouvre pas sans accord");
        assert!(only(ask(&db, "musique suivante")).now);
        drop(db);
        let _ = std::fs::remove_dir_all(dir);
    }
}
