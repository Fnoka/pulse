//! Compréhension simple d'une question, sans IA : sert pendant une partie, quand Ollama est
//! absent, et de filet de sécurité quand l'IA oublie de consulter les données.
use crate::finance::norm;
use chrono::{Datelike, Duration, NaiveDate};
use serde_json::{json, Value};

/// Appel d'une consultation : nom et paramètres.
#[derive(Clone, Debug, PartialEq)]
pub struct Call {
    pub name: String,
    pub args: Value,
}

impl Call {
    pub fn new(name: &str, args: Value) -> Self {
        Call { name: name.into(), args }
    }
}

const MONTHS: [&str; 12] =
    ["janvier", "fevrier", "mars", "avril", "mai", "juin", "juillet", "aout", "septembre", "octobre", "novembre", "decembre"];
pub const MONTH_LABELS: [&str; 12] =
    ["janvier", "février", "mars", "avril", "mai", "juin", "juillet", "août", "septembre", "octobre", "novembre", "décembre"];

/// Catégories de dépenses de Pulse (src/lib/catalog.ts) : identifiant, libellé, mots qui y mènent.
pub const CATEGORIES: &[(&str, &str, &[&str])] = &[
    ("restaurants", "Restaurants", &["restaurant", "restaurants", "resto", "restos", "fast-food", "mcdo", "livraison de repas"]),
    ("alimentation", "Alimentation", &["alimentation", "courses", "supermarche", "nourriture", "bouffe"]),
    ("transport", "Transport", &["transport", "transports", "essence", "carburant", "train", "taxi", "uber", "voiture"]),
    ("loisirs", "Loisirs", &["loisir", "loisirs", "sorties", "cinema", "jeux video"]),
    ("abonnements", "Abonnements", &["abonnement", "abonnements"]),
    ("achats", "Achats", &["shopping", "vetements"]),
    ("logement", "Logement", &["logement", "loyer", "electricite"]),
    ("sante", "Santé", &["sante", "pharmacie", "medecin"]),
    ("banque", "Banque & frais", &["frais bancaires", "assurance"]),
    ("especes", "Retraits d'espèces", &["especes", "retraits"]),
    ("autres", "Autres", &[]),
];

/// Mots d'une phrase, sans accents ni ponctuation.
fn tokens(q: &str) -> Vec<String> {
    norm(q).split(|c: char| !(c.is_alphanumeric() || c == '-' || c == '+')).filter(|w| !w.is_empty()).map(String::from).collect()
}

/// Présence d'un mot ou d'une expression entière (jamais un morceau de mot).
pub fn has(padded: &str, keys: &[&str]) -> bool {
    keys.iter().any(|k| padded.contains(&format!(" {k} ")))
}

/// Question réduite à ses mots, entourée d'espaces pour chercher des expressions entières.
pub fn padded(q: &str) -> String {
    format!(" {} ", tokens(q).join(" "))
}

pub fn category(text: &str) -> Option<(&'static str, &'static str)> {
    let p = format!(" {} ", tokens(text).join(" "));
    CATEGORIES
        .iter()
        .find(|(id, label, keys)| has(&p, keys) || p.trim() == *id || p.trim() == tokens(label).join(" "))
        .map(|(id, label, _)| (*id, *label))
}

// ---------------- Périodes ----------------

#[derive(Clone, Debug, PartialEq)]
pub struct Period {
    pub from: NaiveDate,
    pub to: NaiveDate,
    /// « ce mois-ci », « en novembre 2026 »…
    pub label: String,
    /// Période de comparaison, de même longueur.
    pub prev: Option<(NaiveDate, NaiveDate, String)>,
}

fn first(y: i32, m: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(y, m, 1).unwrap_or_default()
}
fn next_month(d: NaiveDate) -> NaiveDate {
    if d.month() == 12 { first(d.year() + 1, 1) } else { first(d.year(), d.month() + 1) }
}
fn prev_month(d: NaiveDate) -> NaiveDate {
    if d.month() == 1 { first(d.year() - 1, 12) } else { first(d.year(), d.month() - 1) }
}

/// Clés comprises par toutes les consultations. `None` si la clé est inconnue.
pub fn period(key: &str, today: NaiveDate) -> Option<Period> {
    let day = Duration::days(1);
    let monday = today - Duration::days(today.weekday().num_days_from_monday() as i64);
    let month = first(today.year(), today.month());
    let make = |from, to, label: &str, prev: Option<(NaiveDate, NaiveDate, &str)>| {
        Some(Period { from, to, label: label.into(), prev: prev.map(|(a, b, l)| (a, b, l.into())) })
    };
    let span = |n: i64, label: &str, prev: &str| {
        let from = today - Duration::days(n - 1);
        make(from, today, label, Some((from - Duration::days(n), from - day, prev)))
    };
    match norm(key).trim().replace(['-', ' '], "_").as_str() {
        "aujourdhui" | "aujourd'hui" => make(today, today, "aujourd'hui", Some((today - day, today - day, "hier"))),
        "hier" => make(today - day, today - day, "hier", Some((today - day * 2, today - day * 2, "avant-hier"))),
        "demain" => make(today + day, today + day, "demain", None),
        "cette_semaine" => make(monday, monday + day * 6, "cette semaine", Some((monday - day * 7, today - day * 7, "la semaine dernière au même jour"))),
        "semaine_derniere" => make(monday - day * 7, monday - day, "la semaine dernière", Some((monday - day * 14, monday - day * 8, "la semaine d'avant"))),
        "semaine_prochaine" => make(monday + day * 7, monday + day * 13, "la semaine prochaine", None),
        "7_jours" => span(7, "sur les 7 derniers jours", "les 7 jours d'avant"),
        "30_jours" => span(30, "sur les 30 derniers jours", "les 30 jours d'avant"),
        "7_prochains_jours" => make(today, today + day * 7, "dans les 7 prochains jours", None),
        "30_prochains_jours" => make(today, today + day * 30, "dans les 30 prochains jours", None),
        "" | "ce_mois" => {
            let p = prev_month(month);
            let same_day = (p + Duration::days(today.day0() as i64)).min(month - day);
            make(month, today, "ce mois-ci", Some((p, same_day, "le mois dernier à la même date")))
        }
        "mois_dernier" => {
            let p = prev_month(month);
            make(p, month - day, "le mois dernier", Some((prev_month(p), p - day, "le mois d'avant")))
        }
        "cette_annee" => make(first(today.year(), 1), today, "cette année", None),
        k => {
            let (y, m) = k.split_once('_')?;
            let from = NaiveDate::from_ymd_opt(y.parse().ok()?, m.parse().ok()?, 1)?;
            let label = format!("en {} {}", MONTH_LABELS[from.month0() as usize], from.year());
            make(from, next_month(from) - day, &label, Some((prev_month(from), from - day, "le mois précédent")))
        }
    }
}

/// Période citée dans la question, sous forme de clé.
fn period_key(p: &str, today: NaiveDate) -> Option<String> {
    const KEYS: &[(&[&str], &str)] = &[
        (&["avant-hier"], ""),
        (&["semaine prochaine"], "semaine_prochaine"),
        (&["semaine derniere", "semaine passee"], "semaine_derniere"),
        (&["cette semaine", "de la semaine"], "cette_semaine"),
        (&["mois dernier", "mois passe", "mois precedent"], "mois_dernier"),
        (&["ce mois", "ce mois-ci", "mois en cours", "du mois"], "ce_mois"),
        (&["cette annee", "de l annee", "annee en cours"], "cette_annee"),
        (&["7 derniers jours", "sept derniers jours"], "7_jours"),
        (&["30 derniers jours", "trente derniers jours"], "30_jours"),
        (&["7 prochains jours", "prochains jours"], "7_prochains_jours"),
        (&["aujourd hui", "ce soir", "ce matin", "du jour"], "aujourdhui"),
        (&["demain"], "demain"),
        (&["hier"], "hier"),
    ];
    if let Some((_, k)) = KEYS.iter().find(|(w, _)| has(p, w)) {
        return (!k.is_empty()).then(|| k.to_string());
    }
    let i = MONTHS.iter().position(|m| has(p, &[m]))?;
    let year = p.split(' ').filter_map(|w| w.parse::<i32>().ok()).find(|y| (2000..2100).contains(y));
    // Sans année : le dernier mois de ce nom, passé ou en cours.
    let y = year.unwrap_or(if i as u32 > today.month0() { today.year() - 1 } else { today.year() });
    Some(format!("{y}-{:02}", i + 1))
}

// ---------------- Questions ----------------

const PATCH: &[&str] = &[
    "buff", "buffs", "buffe", "nerf", "nerfs", "nerfe", "patch", "patchs", "patchnote", "patchnotes", "equilibrage", "equilibrages",
    "patch-note", "patch-notes", "notes de mise a jour", "notes de version", "note de mise a jour",
];

/// Ce que demande une question d'argent, quand ce n'est pas la vue d'ensemble.
fn money_topic(p: &str) -> Option<&'static str> {
    // L'ordre compte : « mon solde d'épargne » parle d'épargne.
    const TOPICS: &[(&str, &[&str])] = &[
        ("epargne", &["epargne", "epargner", "economies", "livret", "mis de cote", "mettre de cote"]),
        ("budgets", &["budget", "budgets"]),
        ("depenses", &["depense", "depenses", "depenser", "toutes les categories", "coute", "paye", "payes"]),
        ("revenus", &["revenu", "revenus", "salaire", "gagne", "touche", "recu combien"]),
        ("solde", &["solde", "compte", "bancaire", "banque", "argent"]),
    ];
    TOPICS.iter().find(|(_, k)| has(p, k)).map(|(t, _)| *t)
}

/// Détail demandé dans une consultation plus large : mots de la question → débuts des lignes utiles.
/// Sans IA, la réponse cite ces lignes plutôt que le résumé général.
const DETAILS: &[(&str, &[&str], &[&str])] = &[
    ("Ventes", &["panier moyen"], &["Panier moyen"]),
    ("Ventes", &["visiteur", "visiteurs", "visites", "trafic"], &["Visiteurs", "Taux de conversion"]),
    ("Ventes", &["conversion"], &["Taux de conversion"]),
    ("Ventes", &["remboursement", "remboursements", "rembourse"], &["Remboursements"]),
    ("Ventes", &["abandonne", "abandonnes"], &["Paniers abandonnés"]),
    ("Ventes", &["produit", "produits", "meilleure vente", "meilleures ventes"], &["Produit"]),
    ("PC", &["carte graphique", "gpu", "memoire video"], &["Carte graphique"]),
    ("PC", &["processeur", "cpu"], &["Processeur"]),
    ("PC", &["temperature", "temperatures", "chauffe", "chaud"], &["Carte graphique"]),
    ("PC", &["disque", "disques", "stockage", "place", "espace"], &["Disque"]),
    ("PC", &["ram", "memoire", "memoire vive"], &["Mémoire vive"]),
    ("PC", &["allume"], &["Allumé depuis"]),
    ("Parties", &["derniere partie", "derniere session"], &["Dernière partie"]),
];

pub fn detail(question: &str, block: &super::facts::Block) -> Option<String> {
    let p = format!(" {} ", tokens(question).join(" "));
    let (_, _, labels) = DETAILS.iter().find(|(t, k, _)| block.title.starts_with(t) && has(&p, k))?;
    let said: Vec<String> = block.lines.iter().filter(|l| labels.iter().any(|x| l.label.starts_with(x))).map(|l| format!("{} : {}.", l.label, l.value)).collect();
    (!said.is_empty()).then(|| said.join(" "))
}

/// Ce qui reste d'une question sur l'équilibrage une fois les mots courants retirés : le personnage.
fn subject(q: &str, game: Option<&str>) -> Option<String> {
    const STOP: &[&str] = &[
        "jarvis", "donne", "donnes", "donner", "moi", "dis", "dit", "montre", "cherche", "quels", "quelles", "quel", "quelle", "est", "sont", "les", "le",
        "la", "l", "de", "du", "des", "d", "un", "une", "et", "ou", "a", "au", "aux", "en", "sur", "pour", "par", "dans", "ce", "cette", "ces", "c",
        "dernier", "derniers", "derniere", "dernieres", "recent", "recents", "recente", "recentes", "nouveau", "nouveaux", "nouvelle", "nouvelles",
        "note", "notes", "mise", "mises", "jour", "version", "jeu", "jeux", "personnage", "personnages", "perso", "persos", "heros", "champion",
        "champions", "agent", "agents", "arme", "armes", "changement", "changements", "modification", "modifications", "y", "il", "elle", "t", "ete", "s",
        "que", "qu", "qui", "quoi", "est-ce", "a-t-il", "a-t-elle", "ont", "eu", "recu", "recus", "stp", "svp", "plait", "te", "vous", "je", "veux",
        "voudrais", "savoir", "me", "mon", "ma", "mes", "actu", "actus", "suivant", "il-y-a", "avec", "comment", "combien", "peux-tu", "peux", "tu", "pouvez-vous",
    ];
    let game: Vec<String> = game.map(tokens).unwrap_or_default();
    let words: Vec<String> = q
        .split(|c: char| !(c.is_alphanumeric() || matches!(c, '-' | '.' | '+')))
        .map(|w| w.trim_matches(['.', '-']))
        .filter(|w| {
            let n = norm(w);
            !n.is_empty() && !STOP.contains(&n.as_str()) && !PATCH.contains(&n.as_str()) && !game.contains(&n)
        })
        .map(String::from)
        .collect();
    (!words.is_empty() && words.len() <= 3).then(|| words.join(" "))
}

/// Nom cité après « chez », « à » ou « sur » : un marchand à chercher dans les opérations.
fn merchant(q: &str) -> Option<String> {
    let words: Vec<&str> = q.split_whitespace().collect();
    let i = words.iter().position(|w| norm(w) == "chez")?;
    let name = words.get(i + 1)?.trim_matches(|c: char| !c.is_alphanumeric());
    (!name.is_empty()).then(|| name.to_string())
}

/// Demande générale : « l'actu de mes stats », « quoi de neuf », « résumé ».
pub fn is_brief(question: &str) -> bool {
    let p = format!(" {} ", tokens(question).join(" "));
    let general = has(&p, &["actu", "actus", "actualite", "quoi de neuf", "mes stats", "mes statistiques", "resume", "point du jour", "bilan", "briefing", "brief", "resume-moi"]);
    general && specific(&p).is_empty() && !has(&p, PATCH)
}

pub fn specific(p: &str) -> Vec<&'static str> {
    const DOMAINS: &[(&str, &[&str])] = &[
        ("ventes", &["vente", "ventes", "vendu", "vendus", "shopify", "commande", "commandes", "chiffre d affaires", "boutique", "panier", "paniers", "visiteurs", "produit", "produits", "clients"]),
        ("finances", &["depense", "depenses", "depenser", "toutes les categories", "argent", "solde", "budget", "budgets", "epargne", "epargner", "economies", "livret", "mis de cote", "mettre de cote", "revenu", "revenus", "salaire", "gagne", "touche", "recu combien", "finance", "finances", "coute", "paye", "payes", "banque", "bancaire", "compte", "euros"]),
        ("etat_pc", &["pc", "ordinateur", "processeur", "cpu", "gpu", "carte graphique", "temperature", "temperatures", "chauffe", "memoire", "ram", "disque", "disques", "stockage", "espace", "place"]),
        ("applications", &["application", "applications", "appli", "applis", "programme", "programmes", "gourmand", "gourmande", "gourmandes", "ralentit", "rame"]),
        ("parties", &["partie", "parties", "joue", "jouer", "jeu", "jeux", "session", "sessions", "temps de jeu"]),
        ("agenda", &["agenda", "rendez-vous", "rdv", "evenement", "evenements", "prevu", "prevus", "reunion", "reunions", "planning", "programme de la journee", "calendrier"]),
    ];
    DOMAINS.iter().filter(|(_, k)| has(p, k)).map(|(d, _)| *d).collect()
}

/// Consultations à faire pour cette question. Vide si elle n'est pas comprise.
/// `last` : consultations de la question précédente, pour « et le mois dernier ? ».
pub fn guess(question: &str, game: Option<&str>, last: &[Call], today: NaiveDate) -> Vec<Call> {
    // Deux demandes en une (« mon planning de la semaine et mes dépenses du mois ») : chacune
    // garde sa propre période. Les questions d'équilibrage (« buffs et nerfs ») restent entières.
    let whole = format!(" {} ", tokens(question).join(" "));
    if !has(&whole, PATCH) {
        let mut calls: Vec<Call> = vec![];
        let parts: Vec<&str> = AND.split(question).filter(|p| !p.trim().is_empty()).collect();
        let all = parts.len() > 1
            && parts.iter().all(|p| {
                let found = guess_one(p, game, &[], today);
                calls.extend(found.iter().cloned());
                !found.is_empty()
            });
        if all {
            // « restaurants et transport le mois dernier » : la période vaut pour les deux.
            for i in 0..calls.len() {
                if calls[i].args.get("periode").is_none() {
                    let shared = calls.iter().find(|c| c.name == calls[i].name && c.args.get("periode").is_some()).map(|c| c.args["periode"].clone());
                    if let Some(p) = shared {
                        calls[i].args["periode"] = p;
                    }
                }
            }
            calls.dedup();
            calls.truncate(3);
            return calls;
        }
    }
    guess_one(question, game, last, today)
}

static AND: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"(?i)\s+et\s+(?:aussi\s+)?").expect("motif valide"));

/// Demande tous postes confondus : aucune catégorie ne doit s'appliquer.
fn everything(p: &str) -> bool {
    has(p, &["toutes les categories", "toute categorie", "toutes categories", "au total", "en tout", "tout confondu", "total des depenses"])
}

/// Corrige les paramètres choisis par l'IA locale : elle ajoute parfois un filtre que personne n'a
/// demandé (« Autres »), et la réponse devient fausse tout en citant de vrais chiffres.
/// `known` : ce que Pulse a compris de la même question.
pub fn sanitize(mut call: Call, question: &str, known: &[Call]) -> Call {
    let p = format!(" {} ", tokens(question).join(" "));
    if call.name != "finances" || !call.args.is_object() {
        return call;
    }
    let others = call.args["categorie"].as_str().map(|c| norm(c).starts_with("autre")).unwrap_or(false);
    let same: Vec<&Call> = known.iter().filter(|c| c.name == call.name).collect();
    // Pulse a compris une question d'argent sans filtre : l'IA n'a pas à en inventer un.
    let unfiltered = !same.is_empty() && same.iter().all(|c| c.args.get("categorie").is_none() && c.args.get("recherche").is_none());
    if let Some(args) = call.args.as_object_mut() {
        if everything(&p) || (others && !has(&p, &["autre", "autres"])) || (unfiltered && !names_something(&p)) {
            args.remove("categorie");
            args.remove("recherche");
        }
        if let [only] = same[..] {
            if let Some(w) = only.args.get("periode") {
                args.insert("periode".into(), w.clone());
            }
        }
    }
    call
}

/// La question désigne-t-elle quelque chose de précis (« mes sushis », « Netflix ») au-delà des
/// mots courants d'une question d'argent ?
fn names_something(p: &str) -> bool {
    const COMMON: &[&str] = &[
        "jarvis", "ok", "est-ce", "est", "que", "qu", "tu", "vous", "peux", "pouvez", "me", "moi", "donner", "donne", "dire", "dis", "montre", "je", "j", "ai", "te", "demande", "combien",
        "quel", "quelle", "quels", "quelles", "sont", "ete", "etait", "le", "la", "les", "l", "de", "du", "des", "d", "un", "une", "et", "ou", "en", "a", "au", "aux", "sur", "pour", "dans",
        "mon", "ma", "mes", "ce", "cette", "ces", "ci", "ce-ci", "mois", "mois-ci", "semaine", "annee", "jour", "jours", "aujourd", "hui", "hier", "dernier", "derniere", "derniers",
        "dernieres", "passe", "passee", "precedent", "depuis", "debut", "total", "tout", "toute", "toutes", "tous", "categorie", "categories", "depense", "depenses", "depenser", "argent",
        "euros", "coute", "paye", "payes", "alors", "deja", "bien", "stp", "svp", "s", "il", "plait", "fait", "faites", "c", "ca", "cela", "planning", "agenda",
    ];
    p.split_whitespace().any(|w| !COMMON.contains(&w) && !MONTHS.contains(&w) && w.parse::<u32>().is_err())
}

fn guess_one(question: &str, game: Option<&str>, last: &[Call], today: NaiveDate) -> Vec<Call> {
    let p = format!(" {} ", tokens(question).join(" "));
    if has(&p, PATCH) || (has(&p, &["mise a jour", "mises a jour"]) && (game.is_some() || has(&p, &["jeu"]))) {
        let mut args = json!({});
        if let Some(s) = subject(question, game) {
            args["sujet"] = json!(s);
        }
        return vec![Call::new("notes_de_jeu", args)];
    }
    if let Some(c) = super::outside::guess(question, &p, last) {
        return vec![c];
    }
    if is_brief(question) {
        return vec![Call::new("resume", json!({}))];
    }
    let when = period_key(&p, today);
    let cat = category(question).filter(|_| !everything(&p));
    let shop = merchant(question);
    let mut domains = specific(&p);
    if (cat.is_some() || shop.is_some()) && !domains.contains(&"finances") && !domains.contains(&"ventes") && !domains.contains(&"agenda") {
        domains.retain(|d| *d != "etat_pc");
        domains.push("finances");
    }
    // « Qu'est-ce que j'ai demain ? »
    if domains.is_empty() && matches!(when.as_deref(), Some("demain" | "semaine_prochaine" | "7_prochains_jours")) {
        domains.push("agenda");
    }
    if domains.is_empty() {
        // Suite de la question précédente : seule la période ou la catégorie change.
        if last.is_empty() || (when.is_none() && cat.is_none()) {
            return vec![];
        }
        return last
            .iter()
            .filter(|c| !matches!(c.name.as_str(), "resume" | "etat_pc" | "applications" | "notes_de_jeu") && !super::outside::is(&c.name))
            .map(|c| {
                let mut c = c.clone();
                if let Some(w) = &when {
                    c.args["periode"] = json!(w);
                }
                if let (Some((id, _)), "finances") = (cat, c.name.as_str()) {
                    c.args["categorie"] = json!(id);
                }
                c
            })
            .collect();
    }
    domains
        .into_iter()
        .take(3)
        .map(|d| {
            let mut args = json!({});
            // « Et en transport ? » : même période que la question précédente.
            if p.starts_with(" et ") {
                if let Some(w) = last.iter().find(|c| c.name == d).and_then(|c| c.args.get("periode")) {
                    args["periode"] = w.clone();
                }
            }
            if let Some(w) = when.as_ref().filter(|_| !matches!(d, "etat_pc" | "applications")) {
                args["periode"] = json!(w);
            }
            if d == "finances" {
                if let Some((id, _)) = cat {
                    args["categorie"] = json!(id);
                } else if let Some(s) = &shop {
                    args["recherche"] = json!(s);
                } else if let Some(t) = money_topic(&p) {
                    args["sujet"] = json!(t);
                }
            }
            Call::new(d, args)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(s: &str) -> NaiveDate {
        s.parse().unwrap()
    }
    fn g(q: &str) -> Vec<Call> {
        guess(q, None, &[], day("2026-12-22"))
    }
    fn one(name: &str, args: Value) -> Vec<Call> {
        vec![Call::new(name, args)]
    }

    #[test]
    fn understands_common_questions() {
        assert_eq!(g("Jarvis, donne-moi l'actu de mes stats"), one("resume", json!({})));
        assert_eq!(g("quoi de neuf ?"), one("resume", json!({})));
        assert_eq!(g("Mes dépenses du mois ?"), one("finances", json!({"periode": "ce_mois", "sujet": "depenses"})));
        assert_eq!(g("Combien j'ai dépensé en restaurants ce mois-ci ?"), one("finances", json!({"periode": "ce_mois", "categorie": "restaurants"})));
        assert_eq!(g("combien en resto le mois dernier"), one("finances", json!({"periode": "mois_dernier", "categorie": "restaurants"})));
        assert_eq!(g("Combien j'ai dépensé chez Amazon en novembre ?"), one("finances", json!({"periode": "2026-11", "recherche": "Amazon"})));
        assert_eq!(g("Combien de commandes aujourd'hui ?"), one("ventes", json!({"periode": "aujourdhui"})));
        assert_eq!(g("Mon PC chauffe ?"), one("etat_pc", json!({})));
        assert_eq!(g("Qu'est-ce que j'ai demain ?"), one("agenda", json!({"periode": "demain"})));
        assert_eq!(g("J'ai joué combien de temps cette semaine ?"), one("parties", json!({"periode": "cette_semaine"})));
        assert_eq!(g("Quelle est la capitale du Pérou ?"), one("encyclopedie", json!({"sujet": "capitale du Pérou"})));
        assert_eq!(g("Il pleut demain et quelles sont les actualités ?"), vec![Call::new("meteo", json!({"jour": "demain"})), Call::new("actualites", json!({}))]);
        // « bilan » d'un domaine précis : pas le résumé général.
        assert_eq!(g("bilan de mes ventes"), one("ventes", json!({})));
        // Deux demandes en une : chacune sa période.
        assert_eq!(
            g("Est-ce que tu peux me donner le planning de la semaine et combien j'ai dépensé ce mois-ci?"),
            vec![Call::new("agenda", json!({"periode": "cette_semaine"})), Call::new("finances", json!({"periode": "ce_mois", "sujet": "depenses"}))]
        );
        assert_eq!(
            g("Combien en restaurants et en transport le mois dernier ?"),
            vec![Call::new("finances", json!({"periode": "mois_dernier", "categorie": "restaurants"})), Call::new("finances", json!({"periode": "mois_dernier", "categorie": "transport"}))]
        );
        assert_eq!(g("Jarvis. Je te demande combien j'ai dépensé dans toutes les catégories."), one("finances", json!({"sujet": "depenses"})));
        // La question d'origine, posée pendant une partie.
        assert_eq!(g("Et sur mon solde d'épargne, combien j'ai?"), one("finances", json!({"sujet": "epargne"})));
        assert_eq!(g("Combien j'ai sur mon compte ?"), one("finances", json!({"sujet": "solde"})));
        assert_eq!(g("Combien j'ai gagné le mois dernier ?"), one("finances", json!({"periode": "mois_dernier", "sujet": "revenus"})));
        assert_eq!(g("Combien j'ai mis de côté cette année ?"), one("finances", json!({"periode": "cette_annee", "sujet": "epargne"})));
        assert_eq!(g("Où en sont mes budgets ?"), one("finances", json!({"sujet": "budgets"})));
        assert_eq!(g("Il me reste combien de place sur mes disques ?"), one("etat_pc", json!({})));
    }

    #[test]
    fn drops_filters_nobody_asked_for() {
        let clean = |q: &str, args: Value| {
            let c = sanitize(Call::new("finances", args), q, &g(q)).args;
            c
        };
        // Le cas réel : « Autres » ajouté par l'IA locale.
        let q = "Est-ce que tu peux me donner le planning de la semaine et combien j'ai dépensé ce mois-ci?";
        assert_eq!(clean(q, json!({"categorie": "autres", "periode": "ce_mois"})), json!({"periode": "ce_mois"}));
        assert_eq!(clean("combien j'ai dépensé ce mois-ci ?", json!({"categorie": "restaurants", "periode": "hier"})), json!({"periode": "ce_mois"}));
        assert_eq!(clean("mes dépenses dans toutes les catégories", json!({"categorie": "loisirs"})), json!({}));
        // Un filtre justifié par la question est gardé.
        assert_eq!(clean("combien j'ai dépensé en sushis ?", json!({"categorie": "restaurants"})), json!({"categorie": "restaurants"}));
        assert_eq!(clean("mes dépenses dans la catégorie autres", json!({"categorie": "autres"})), json!({"categorie": "autres"}));
    }

    #[test]
    fn answers_the_precise_point() {
        let mut b = super::super::facts::Block::new("PC, en ce moment");
        b.line("Processeur", "12 %, 52 °C");
        b.line("Carte graphique (RTX 4060 Ti)", "38 %, 48 °C");
        b.line("Mémoire vive", "44 %");
        b.line("Disque C", "210,0 Go libres sur 930,0 Go");
        let d = |q: &str| detail(q, &b);
        assert_eq!(d("il me reste combien de place ?").as_deref(), Some("Disque C : 210,0 Go libres sur 930,0 Go."));
        assert_eq!(d("ma carte graphique chauffe ?").as_deref(), Some("Carte graphique (RTX 4060 Ti) : 38 %, 48 °C."));
        assert_eq!(d("mon PC chauffe ?").as_deref(), Some("Carte graphique (RTX 4060 Ti) : 38 %, 48 °C."));
        assert_eq!(d("comment va mon PC ?"), None);
    }

    #[test]
    fn finds_the_character() {
        let q = |t: &str| guess(t, Some("Marvel Rivals"), &[], day("2026-12-22"));
        assert_eq!(q("les derniers buffs de Luna Snow"), one("notes_de_jeu", json!({"sujet": "Luna Snow"})));
        assert_eq!(q("Hela a été nerf ?"), one("notes_de_jeu", json!({"sujet": "Hela"})));
        assert_eq!(q("derniers buffs et nerfs sur Marvel Rivals"), one("notes_de_jeu", json!({})));
        assert_eq!(q("quels sont les derniers nerfs des personnages ?"), one("notes_de_jeu", json!({})));
    }

    #[test]
    fn follows_up() {
        let last = one("finances", json!({"periode": "ce_mois", "categorie": "restaurants"}));
        assert_eq!(guess("et le mois dernier ?", None, &last, day("2026-12-22")), one("finances", json!({"periode": "mois_dernier", "categorie": "restaurants"})));
        assert_eq!(guess("et en transport ?", None, &last, day("2026-12-22")), one("finances", json!({"periode": "ce_mois", "categorie": "transport"})));
        assert_eq!(guess("merci", None, &last, day("2026-12-22")), vec![]);
    }

    #[test]
    fn computes_periods() {
        let p = |k: &str, d: &str| period(k, day(d)).unwrap();
        let m = p("ce_mois", "2026-03-31");
        assert_eq!((m.from, m.to), (day("2026-03-01"), day("2026-03-31")));
        // Février est plus court : la comparaison s'arrête à sa fin.
        assert_eq!(m.prev.unwrap().1, day("2026-02-28"));
        let m = p("ce mois", "2026-12-22");
        assert_eq!(m.prev.map(|x| (x.0, x.1)), Some((day("2026-11-01"), day("2026-11-22"))));
        assert_eq!((p("mois_dernier", "2026-01-10").from, p("mois_dernier", "2026-01-10").to), (day("2025-12-01"), day("2025-12-31")));
        assert_eq!(p("2026-11", "2026-12-22").label, "en novembre 2026");
        assert_eq!((p("7_jours", "2026-12-22").from, p("7_jours", "2026-12-22").prev.unwrap().0), (day("2026-12-16"), day("2026-12-09")));
        assert!(period("bientot", day("2026-12-22")).is_none());
        assert_eq!(period_key(" depenses en decembre ", day("2026-11-05")).as_deref(), Some("2025-12"));
    }
}
