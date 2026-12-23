//! Compréhension des ordres (« ajoute une dépense de 25 € au restaurant hier »), sans IA.
//!
//! Ce module ne fait que lire une phrase : il ne modifie rien. `actions` prépare ensuite une fiche,
//! et rien n'est écrit sans validation. Quand la phrase n'est pas comprise ici, l'IA locale peut
//! en extraire des morceaux (`from_fields`), relus par les mêmes fonctions.
use super::check::Allowed;
use super::intent;
use crate::finance::norm;
use chrono::{Datelike, Duration, NaiveDate, NaiveTime};
use regex::Regex;
use serde_json::{json, Value};
use std::sync::LazyLock;

/// Ce que l'ordre désigne : « la dépense Sushi d'hier », « mon rendez-vous dentiste ».
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Target {
    pub text: String,
    pub cents: Option<i64>,
    pub date: Option<NaiveDate>,
    pub last: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum MediaAsk {
    Play,
    Pause,
    Next,
    Previous,
    /// Volume visé, en pour cent.
    Volume(i64),
    /// Variation, en points.
    Louder(i64),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Request {
    AddTx { kind: &'static str, cents: Option<i64>, category: Option<&'static str>, label: String, date: NaiveDate },
    RemoveTx(Target),
    EditTx { target: Target, cents: Option<i64>, category: Option<&'static str>, date: Option<NaiveDate> },
    AddEvent { title: String, date: Option<NaiveDate>, time: Option<NaiveTime>, end: Option<NaiveTime>, minutes: Option<i64> },
    RemoveEvent(Target),
    MoveEvent { target: Target, date: Option<NaiveDate>, time: Option<NaiveTime>, shift: Option<i64> },
    /// « Supprime Sushi » : transaction ou événement, à chercher dans les deux.
    Remove(Target),
    Budget { category: Option<&'static str>, cents: Option<i64> },
    Setting { area: &'static str, key: &'static str, value: Value, label: &'static str, shown: String },
    Media(MediaAsk),
    Page(&'static str),
    /// Application, jeu ou site à ouvrir. `web` : un site a été demandé explicitement.
    Open { name: String, web: bool },
    /// Recherche sur internet, ou sur YouTube.
    Search { what: String, youtube: bool },
    /// Message à l'autre Pulse.
    Tell { to: String, text: String },
    /// Commencer un appel avec Jarvis, ou raccrocher.
    Call(bool),
    Undo,
}

macro_rules! re {
    ($name:ident, $($p:expr),+) => {
        static $name: LazyLock<Regex> = LazyLock::new(|| Regex::new(&[$($p),+].concat()).expect("motif valide"));
    };
}
const MONTHS: &str = "janvier|fevrier|mars|avril|mai|juin|juillet|aout|septembre|octobre|novembre|decembre";
const DAYS: &str = "lundi|mardi|mercredi|jeudi|vendredi|samedi|dimanche";

re!(NUMERIC, r"\b(de |du |au |pour le |le )?(\d{1,2})/(\d{1,2})(?:/(\d{4}|\d{2}))?\b");
re!(WRITTEN, r"\b(de |du |au |pour le |le |ce )?(?:(?:", DAYS, r") )?(\d{1,2}|1er|premier) (", MONTHS, r")(?: (\d{4}))?\b");
re!(NEAR, r"\b(de |d'|pour |des )?(apres-demain|avant-hier|aujourd'?hui|demain|hier|ce soir|ce matin|cet apres-midi|ce midi)\b");
re!(IN_DAYS, r"\b(dans|il y a) (\d{1,3}) (jours?|semaines?|mois)\b");
re!(WEEKDAY, r"\b(de |du |au |pour |le |ce |pour le )?(", DAYS, r")( prochaine?| derniere?| passee?)?\b");
re!(DAY_ONLY, r"\b(du|au|le|pour le) (\d{1,2}|1er|premier)\b(\s*(?:euros?|€|h|%|:|pour cent))?");
re!(MOMENT, r"\b(?:(?:le|au|en|dans la|dans l'|de l'|l') ?)?(matinee|matin|apres-midi|soiree|soir)\b");
re!(RANGE, r"\b(?:de |entre )(\d{1,2}) ?(?:heures?|h|:) ?(\d{2})? ?(?:a|et|-) ?(\d{1,2}) ?(?:heures?|h|:) ?(\d{2})?\b");
re!(TIME, r"\b(?:a |vers |pour |des )?(\d{1,2}) ?(?:heures?|h|:) ?(\d{2})?\b");
re!(NOON, r"\b(?:a |vers )?(midi|minuit)\b");
re!(LASTS, r"\b(?:pendant|durant|qui dure|duree de) (\d{1,3}) ?(heures?|h|minutes?|min) ?(\d{2})?\b");
re!(SHIFT, r"\bde (\d{1,3}) ?(heures?|h|minutes?|min|jours?|semaines?)\b");
re!(AMOUNT, r"(?:\bde |\ba )?(\d{1,3}(?: \d{3})+|\d+)(?:[.,](\d{1,2}))? ?(?:euros?\b|balles\b|€)(?: (\d{2})\b)?");
re!(PERCENT, r"\b(\d{1,3}) ?(?:%|pour cent)?");
re!(DIARY, r"\b(?:dans|a|au|sur|de) ?(?:mon |le |l'|ton |votre )?(?:agenda|planning|calendrier)\b");
re!(PLEASE, r"\bs'il (?:te|vous) plait\b|\bstp\b|\bsvp\b|\bmerci\b");
re!(IN_CATEGORY, r"\b(?:(?:dans|en|de|a) )?(?:la )?categorie (?:de |des |d')?([a-z]+)\b");
re!(UNDO, r"^(?:non )?(?:annule[rz]?|defais|reviens en arriere)(?: ca| cela| tout ca| (?:la|ta|cette) (?:derniere )?action| ce que tu (?:viens de faire|as fait))?$");

fn is(p: &str, keys: &[&str]) -> bool {
    keys.iter().any(|k| p.contains(&format!(" {k} ")))
}

/// Mots clés reconnus même avec une faute de frappe ou d'écoute (« musiqe », « volumme »).
const SPELL: &[&str] = &["musique", "chanson", "morceau", "volume", "depense", "transaction", "rendez-vous", "evenement", "agenda", "planning", "budget", "notifications", "animations", "restaurant"];

fn spell(w: String) -> String {
    if w.chars().count() < 5 || SPELL.contains(&w.as_str()) {
        return w;
    }
    SPELL.iter().find(|k| k.chars().next() == w.chars().next() && k.len().abs_diff(w.len()) <= 1 && super::voice::distance(&w, k) == 1).map(|k| k.to_string()).unwrap_or(w)
}

/// Mots de la phrase, sans accents, entourés d'espaces : « l'agenda » donne « l agenda ».
fn flat(q: &str) -> String {
    let w: Vec<String> = norm(&q.replace('’', "'")).split(|c: char| !(c.is_alphanumeric() || c == '-' || c == '%')).filter(|w| !w.is_empty()).map(|w| spell(w.to_string())).collect();
    format!(" {} ", w.join(" "))
}

// Familles de verbes : le début du mot suffit (« éteins », « éteint », « éteindre », « éteignez »).
const ADD: &[&str] = &["ajout", "rajout", "cree", "enregistr", "planifi", "programm", "note", "inscri", "prevoi", "prevoir", "cale", "bloque", "saisi"];
const REMOVE: &[&str] = &["supprim", "enlev", "retir", "effac", "annul", "vire", "degage", "jette", "oublie"];
const EDIT: &[&str] = &["modifi", "chang", "corrig", "rectifi", "remplac", "decal", "deplac", "report", "avanc", "repouss", "boug"];
const MOVE: &[&str] = &["decal", "deplac", "report", "avanc", "repouss", "boug"];
const SWITCH: &[&str] = &["activ", "desactiv", "ouvr", "lanc", "demarr", "envoi", "envoy", "allum", "etei", "arret", "coup", "stop", "met", "ferm", "baiss", "monte", "augment", "diminu", "regl"];
/// Éteindre, et rallumer.
const OFF: &[&str] = &["desactiv", "coup", "enlev", "retir", "arret", "etei", "stop", "ferm", "vire", "tais", "taire", "silence"];
const ON: &[&str] = &["activ", "reactiv", "allum", "rallum", "remet", "met", "relanc", "lanc", "repren", "reprend", "demarr", "jou", "continu", "play"];

/// Mot d'une famille, hors noms et participes (« modification », « supprimées »).
fn stem(w: &str, list: &[&str]) -> bool {
    (w == "cree" || w.ends_with("fier") || !["tion", "tions", "ment", "ments", "ee", "ees", "eur", "eurs", "ier", "iers"].iter().any(|e| w.ends_with(e))) && list.iter().any(|k| w.starts_with(k))
}
fn like(p: &str, list: &[&str]) -> bool {
    p.split_whitespace().any(|w| stem(w, list))
}
const EVENTS: &[&str] = &["rendez-vous", "rdv", "evenement", "evenements", "reunion", "agenda", "planning", "calendrier", "rappel"];
const MONEY: &[&str] = &["depense", "depenses", "transaction", "transactions", "operation", "operations", "achat", "paiement", "revenu", "revenus", "salaire", "epargne"];

/// Verbe d'action employé comme un ordre, et non au passé (« combien j'ai ajouté »).
fn verb(p: &str, list: &[&str]) -> bool {
    let w: Vec<&str> = p.split_whitespace().collect();
    w.iter().enumerate().any(|(i, x)| {
        stem(x, list) && !(i > 0 && matches!(w[i - 1], "ai" | "as" | "a" | "ont" | "avons" | "avez" | "ete" | "est" | "sont" | "la" | "ma" | "une" | "cette" | "le" | "au" | "mon" | "en" | "d" | "les" | "des" | "mes" | "un"))
    })
}

/// La phrase commence-t-elle par un ordre ? (« Jarvis, tu peux éteindre… »)
fn starts(p: &str, list: &[&str]) -> bool {
    const POLITE: &[&str] = &["jarvis", "ok", "okay", "hey", "stp", "svp", "s", "il", "te", "plait", "vous", "tu", "peux", "peux-tu", "pourrais", "pourrais-tu", "pouvez", "pouvez-vous", "est-ce", "que", "alors", "bon", "et", "veux", "voudrais", "je", "j", "aimerais", "maintenant", "vas-y"];
    p.split_whitespace().find(|w| !POLITE.contains(w)).map(|w| stem(w, list)).unwrap_or(false)
}

/// La phrase demande-t-elle d'agir ? Sert à ne jamais laisser l'IA prétendre l'avoir fait.
pub fn wants_action(q: &str) -> bool {
    let p = flat(q);
    // « note », « programme » ou « mets » sont trop courants : seuls, ils ne suffisent pas.
    let add: Vec<&str> = ADD.iter().copied().filter(|w| !matches!(*w, "note" | "programm" | "cale")).collect();
    let past = is(&p, &["combien", "quand", "pourquoi", "qu est-ce", "quels", "quelles", "quel", "quelle"]);
    // « Commande une pizza » est un ordre ; « commandes du mois », une question sur la boutique.
    re!(BUY, r"\b(?:commande[sz]?|commander|achete[sz]?|acheter|reserve[sz]?|reserver|appelle[sz]?|appeler)[ -](?:un|une|moi|nous)\b");
    !past && (BUY.is_match(&p) || verb(&p, &add) || verb(&p, REMOVE) || verb(&p, EDIT) || starts(&p, SWITCH))
}

/// « Oui » ou « non » à une fiche en attente. `None` : autre chose.
pub fn consent(q: &str) -> Option<bool> {
    let p = flat(q);
    let words: Vec<&str> = p.split_whitespace().filter(|w| !matches!(*w, "jarvis" | "merci" | "c" | "est" | "s" | "il" | "te" | "plait" | "le" | "ca" | "je" | "tu" | "peux")).collect();
    const YES: &[&str] = &["oui", "ouais", "confirme", "confirmer", "confirmes", "valide", "valider", "vas-y", "ok", "okay", "d", "accord", "bon", "parfait", "fais-le", "exact", "exactement"];
    const NO: &[&str] = &["non", "annule", "annuler", "laisse", "tomber", "stop", "pas", "arrete"];
    if words.is_empty() || words.len() > 4 {
        return None;
    }
    if words.iter().any(|w| NO.contains(w)) && words.iter().all(|w| NO.contains(w) || YES.contains(w)) {
        return Some(false);
    }
    words.iter().all(|w| YES.contains(w)).then_some(true)
}

// ---------------- Conversation ----------------

/// Politesses et petites phrases d'une conversation : Pulse y répond lui-même, tout de suite.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Talk {
    Thanks,
    Hello,
    HowAreYou,
    /// « Jarvis ? », « tu m'entends ? »
    There,
    Repeat,
    Bye,
}

/// La phrase sans les mots qui ne changent rien (« bon alors Jarvis… »).
fn bare(p: &str, skip: &[&str]) -> String {
    let start = |w: &&str| matches!(*w, "bon" | "alors" | "et" | "hey" | "he" | "eh" | "ah" | "oh" | "bah" | "ben" | "dis" | "allez");
    p.split_whitespace().filter(|w| !matches!(*w, "jarvis" | "ok" | "okay" | "euh") && !skip.contains(w)).skip_while(start).collect::<Vec<_>>().join(" ")
}

pub fn small_talk(q: &str) -> Option<Talk> {
    re!(BYE, r"^(?:(?:c est (?:bon|tout)|merci|super|parfait|voila|d accord|je te laisse|je vous laisse|salut) )*(?:au revoir|a (?:plus(?: tard)?|bientot|demain|toute|(?:toute|tout) a l heure|la prochaine)|bye(?: bye)?|ciao|tchao|bonne (?:nuit|soiree|journee)|je te laisse|je vous laisse|c est tout(?: pour (?:le moment|l instant|aujourd hui|moi))?)(?: (?:merci|a toi|a vous|salut))*$");
    re!(THANKS, r"^(?:(?:super|parfait|genial|nickel|top|c est (?:bon|gentil|parfait|super)|non|oui|d accord|tres bien) )*(?:merci|je te remercie|je vous remercie)(?: (?:beaucoup|bien|a toi|a vous|c est gentil|mille fois|infiniment))*$");
    re!(HELLO, r"^(?:re|bonjour|bonsoir|salut|coucou|hello|yo|rebonjour)(?: (?:a toi|a vous|mon ami))?$");
    re!(HOW, r"^(?:(?:bonjour|bonsoir|salut|coucou|hello|yo) )?(?:(?:comment )?ca va|comment (?:vas-tu|tu vas|allez-vous|vous allez)|tu vas bien|vous allez bien|(?:c est )?la forme)(?: (?:bien|toi|vous|aujourd hui|ce matin|ce soir))*$");
    re!(THERE, r"^(?:allo|(?:est-ce que )?(?:tu es|t es|vous etes) (?:la|toujours la|encore la)|(?:est-ce que )?(?:tu m|vous m) (?:entends|entendez|ecoutes|ecoutez)(?: bien)?|il y a quelqu un)?$");
    re!(REPEAT, r"^(?:(?:tu peux|peux-tu|vous pouvez|pouvez-vous) )?(?:repete[rsz]?|repetez|redis|redire|redites)(?:[ -](?:moi|le|la|ca|s il (?:te|vous) plait|stp|svp|la (?:reponse|phrase)|encore))*$|^(?:pardon|comment|quoi|hein|(?:je n |j )ai (?:pas|rien) (?:compris|entendu|suivi))$");
    let p = flat(q);
    // « Jarvis » seul : il est appelé. Une phrase vide ne l'est pas.
    if p.trim().is_empty() {
        return None;
    }
    let t = bare(&p, &[]);
    [(&*THANKS, Talk::Thanks), (&*BYE, Talk::Bye), (&*HELLO, Talk::Hello), (&*HOW, Talk::HowAreYou), (&*THERE, Talk::There), (&*REPEAT, Talk::Repeat)].into_iter().find(|(r, _)| r.is_match(&t)).map(|(_, t)| t).filter(|k| *k != Talk::There || !t.is_empty() || is(&p, &["jarvis"]))
}

/// Commencer un appel (« on s'appelle ? »), ou raccrocher.
fn phone(p: &str) -> Option<bool> {
    re!(PICK_UP, r"^(?:(?:pass|met|lanc|activ|demarr|commenc|ouvr)\w*(?:-toi)? (?:(?:moi|toi|nous|en|le|un|une|la) )*(?:mode )?(?:appel|conversation)(?: vocale?)?|mode (?:appel|conversation)|on s appelle|appelle[sz]?[- ]moi|appelons-nous|(?:je veux|je voudrais|j aimerais|on peut) (?:t |vous |s )?(?:appeler|parler|discuter)|(?:parlons|discutons)(?: un peu)?)$");
    re!(HANG_UP, r"^(?:raccroche[rsz]?|(?:termin|coup|arret|fini|quitt|ferm|stopp?|desactiv)\w* (?:le |l |la |cet |cette |notre )?(?:mode )?(?:appel|conversation|communication)|fin (?:de |d )?(?:l )?appel)$");
    let t = bare(p, &["tu", "peux", "vous", "pouvez", "maintenant", "stp", "svp", "s", "il", "te", "plait", "merci", "c", "est"]);
    let u = bare(p, &["maintenant", "stp", "svp", "merci"]);
    if HANG_UP.is_match(&t) {
        return Some(false);
    }
    (PICK_UP.is_match(&t) || PICK_UP.is_match(&u)).then_some(true)
}

// ---------------- Nombres écrits en lettres ----------------

fn number_word(w: &str) -> Option<u32> {
    const W: &[(&str, u32)] = &[
        ("un", 1), ("une", 1), ("deux", 2), ("trois", 3), ("quatre", 4), ("cinq", 5), ("six", 6), ("sept", 7), ("huit", 8), ("neuf", 9), ("dix", 10), ("onze", 11), ("douze", 12),
        ("treize", 13), ("quatorze", 14), ("quinze", 15), ("seize", 16), ("vingt", 20), ("vingts", 20), ("trente", 30), ("quarante", 40), ("cinquante", 50), ("soixante", 60),
        ("cent", 100), ("cents", 100), ("mille", 1000),
    ];
    W.iter().find(|(k, _)| *k == w).map(|(_, v)| *v)
}

/// « vingt-cinq euros » → « 25 euros ». Seulement devant une unité, pour ne pas toucher aux noms.
fn with_digits(q: &str) -> String {
    let words: Vec<String> = q.replace('’', "'").replace("d'une ", "de une ").replace("d'un ", "de un ").split_whitespace().map(String::from).collect();
    let mut out: Vec<String> = vec![];
    let mut i = 0;
    while i < words.len() {
        let (mut j, mut total, mut cur, mut any) = (i, 0u32, 0u32, false);
        while j < words.len() {
            let w = norm(&words[j]);
            let parts: Vec<&str> = w.split('-').collect();
            let and = w == "et" && any && words.get(j + 1).map(|n| number_word(norm(n).split('-').next().unwrap_or("")).is_some()).unwrap_or(false);
            if !and && !parts.iter().all(|p| number_word(p).is_some() || (*p == "et" && parts.len() > 1)) {
                break;
            }
            for v in parts.iter().filter_map(|p| number_word(p)) {
                match v {
                    1000 => (total, cur) = (total + cur.max(1) * 1000, 0),
                    100 => cur = cur.max(1) * 100,
                    20 if cur % 100 == 4 => cur += 76,
                    v => cur += v,
                }
                any = true;
            }
            j += 1;
        }
        let unit = words.get(j).map(|w| norm(w)).unwrap_or_default();
        if any && ["euro", "balles", "€", "heure", "minute", "jour", "semaine", "pour", "%", "h"].iter().any(|u| unit.starts_with(u)) {
            out.push((total + cur).to_string());
            i = j;
        } else {
            out.push(words[i].clone());
            i += 1;
        }
    }
    out.join(" ")
}

// ---------------- Lecture morceau par morceau ----------------

/// Phrase dont on retire ce qui est compris : à la fin, il reste le libellé.
struct Phrase {
    orig: Vec<char>,
    norm: Vec<char>,
}

struct Found {
    date: NaiveDate,
    /// « du 12 », « de demain » : désigne l'existant, pas la nouvelle date.
    origin: bool,
    time: Option<NaiveTime>,
}

fn at(h: u32, m: u32) -> Option<NaiveTime> {
    NaiveTime::from_hms_opt(h, m, 0)
}

impl Phrase {
    fn new(q: &str) -> Self {
        let clean = |c: char| match c {
            '’' => '\'',
            '\u{a0}' | '\u{202f}' => ' ',
            c => c,
        };
        let orig: Vec<char> = with_digits(q).chars().map(clean).collect();
        let norm = orig.iter().map(|c| crate::finance::norm(&c.to_string()).chars().next().unwrap_or(*c)).collect();
        Phrase { orig, norm }
    }
    fn text(&self) -> String {
        self.norm.iter().collect()
    }
    fn find(&self, re: &Regex) -> Option<(usize, usize, Vec<Option<String>>)> {
        let t = self.text();
        let c = re.captures(&t)?;
        let m = c.get(0)?;
        let (a, n) = (t[..m.start()].chars().count(), m.as_str().chars().count());
        Some((a, a + n, c.iter().map(|g| g.map(|g| g.as_str().to_string())).collect()))
    }
    fn blank(&mut self, a: usize, b: usize) {
        for i in a..b {
            self.orig[i] = ' ';
            self.norm[i] = ' ';
        }
    }
    fn take(&mut self, re: &Regex) -> Option<Vec<Option<String>>> {
        let (a, b, g) = self.find(re)?;
        self.blank(a, b);
        Some(g)
    }

    /// Prochaine date de la phrase, de gauche à droite. `future` : sens d'un jour sans précision.
    fn date(&mut self, today: NaiveDate, future: bool) -> Option<Found> {
        let mut best: Option<(usize, usize, Found)> = None;
        for (kind, re) in [&*NUMERIC, &*WRITTEN, &*NEAR, &*IN_DAYS, &*WEEKDAY, &*DAY_ONLY].into_iter().enumerate() {
            let Some((a, b, g)) = self.find(re) else { continue };
            // À position égale, le motif le plus long décrit mieux la date.
            if best.as_ref().map(|(x, y, _)| a > *x || (a == *x && b <= *y)).unwrap_or(false) {
                continue;
            }
            let s = |i: usize| g.get(i).cloned().flatten().unwrap_or_default();
            let n = |i: usize| s(i).parse::<u32>().unwrap_or(1);
            let origin = matches!(s(1).trim(), "de" | "du" | "d'");
            let (mut date, mut time) = (None, None);
            match kind {
                0 => date = pick(today, future, s(4).parse::<i32>().ok().map(|y| if y < 100 { 2000 + y } else { y }), n(3), n(2)),
                1 => {
                    let m = MONTHS.split('|').position(|m| m == s(3)).unwrap_or(0) as u32 + 1;
                    date = pick(today, future, s(4).parse().ok(), m, n(2));
                }
                2 => {
                    let (d, t) = match s(2).as_str() {
                        "apres-demain" => (2, None),
                        "avant-hier" => (-2, None),
                        "demain" => (1, None),
                        "hier" => (-1, None),
                        "ce soir" => (0, at(20, 0)),
                        "ce matin" => (0, at(9, 0)),
                        "ce midi" => (0, at(12, 0)),
                        "cet apres-midi" => (0, at(14, 0)),
                        _ => (0, None),
                    };
                    date = Some(today + Duration::days(d));
                    time = t;
                }
                3 => {
                    let k = if s(1) == "dans" { 1 } else { -1 };
                    let days = if s(3).starts_with("sem") { 7 } else if s(3) == "mois" { 30 } else { 1 };
                    date = Some(today + Duration::days(k * n(2) as i64 * days));
                }
                4 => {
                    let i = DAYS.split('|').position(|d| d == s(2)).unwrap_or(0) as i64;
                    let now = today.weekday().num_days_from_monday() as i64;
                    let back = s(3).contains("dernier") || s(3).contains("passe") || (!future && !s(3).contains("prochain"));
                    let d = if back { -((now - i - 1).rem_euclid(7) + 1) } else { (i - now - 1).rem_euclid(7) + 1 };
                    date = Some(today + Duration::days(d));
                }
                _ if s(3).is_empty() => {
                    // « le 24 » : le plus proche dans le bon sens.
                    let (mut y, mut m) = (today.year(), today.month());
                    for _ in 0..3 {
                        let d = NaiveDate::from_ymd_opt(y, m, n(2));
                        if let Some(d) = d.filter(|d| if future { *d >= today } else { *d <= today }) {
                            date = Some(d);
                            break;
                        }
                        (y, m) = match (future, m) {
                            (true, 12) => (y + 1, 1),
                            (true, m) => (y, m + 1),
                            (false, 1) => (y - 1, 12),
                            (false, m) => (y, m - 1),
                        };
                    }
                }
                _ => {}
            }
            if let Some(date) = date {
                best = Some((a, b, Found { date, origin, time }));
            }
        }
        let (a, b, f) = best?;
        self.blank(a, b);
        Some(f)
    }

    /// Heure de début, heure de fin, durée en minutes.
    fn time(&mut self) -> (Option<NaiveTime>, Option<NaiveTime>, Option<i64>) {
        let num = |s: &Option<String>| s.as_ref().and_then(|s| s.parse::<u32>().ok());
        let minutes = self.take(&LASTS).map(|g| {
            let n = num(&g[1]).unwrap_or(0) as i64;
            if g[2].as_deref().unwrap_or("").starts_with('h') { n * 60 + num(&g[3]).unwrap_or(0) as i64 } else { n }
        });
        if let Some(g) = self.take(&RANGE) {
            return (at(num(&g[1]).unwrap_or(99), num(&g[2]).unwrap_or(0)), at(num(&g[3]).unwrap_or(99), num(&g[4]).unwrap_or(0)), minutes);
        }
        let mut t = self.take(&TIME).and_then(|g| at(num(&g[1]).unwrap_or(99), num(&g[2]).unwrap_or(0)));
        let part = self.take(&MOMENT).and_then(|g| g[1].clone());
        if let (Some(x), Some(p)) = (t, &part) {
            // « 8 heures du soir ».
            if p.starts_with("soir") && chrono::Timelike::hour(&x) < 12 {
                t = Some(x + Duration::hours(12));
            }
        }
        let t = t
            .or_else(|| self.take(&NOON).and_then(|g| at(if g[1].as_deref() == Some("midi") { 12 } else { 0 }, 0)))
            .or(match part.as_deref() {
                Some("matin" | "matinee") => at(9, 0),
                Some("apres-midi") => at(14, 0),
                Some(_) => at(20, 0),
                None => None,
            });
        (t, None, minutes)
    }

    fn amount(&mut self) -> Option<i64> {
        let g = self.take(&AMOUNT)?;
        let whole: i64 = g[1].as_ref()?.replace(' ', "").parse().ok()?;
        let cents = g[2].clone().or(g[3].clone()).map(|c| format!("{c:0<2}")).and_then(|c| c.parse::<i64>().ok()).unwrap_or(0);
        whole.checked_mul(100)?.checked_add(cents).filter(|c| *c > 0 && *c < 100_000_000_00)
    }

    /// Ce qui reste, sans les mots de liaison de chaque côté.
    fn label(&self, lead: &[&str]) -> String {
        const LINK: &[&str] = &[
            "jarvis", "ok", "okay", "alors", "euh", "non", "oui", "te", "tu", "peux", "peux-tu", "pourrais", "pouvez", "pouvez-vous", "vous", "veux", "voudrais", "je", "moi", "me", "que", "qu", "un", "une",
            "le", "la", "les", "l", "de", "du", "des", "d", "mon", "ma", "mes", "ce", "cette", "nouveau", "nouvelle", "nouvel", "appele", "appelee", "intitule", "intitulee", "nomme", "qui", "s", "il", "faut", "est-ce", "a", "au", "aux",
            "en", "pour", "dans", "sur", "avec", "et", "mets", "met", "mettre", "mets-moi", "ajoute-moi", "note-moi", "j", "ai", "vers", "passe", "derniere", "dernier", "categorie",
        ];
        let text: String = self.orig.iter().collect();
        let words: Vec<(String, String)> = text
            .split_whitespace()
            .flat_map(|w| {
                // « d'essence » : la liaison se retire sans abîmer le mot.
                match w.split_once('\'') {
                    Some((a, b)) if a.chars().count() <= 2 && !b.is_empty() => vec![(format!("{a}'"), norm(a)), (b.to_string(), norm(b))],
                    _ => vec![(w.to_string(), norm(w))],
                }
            })
            .map(|(o, n)| (o, n.trim_matches(|c: char| !c.is_alphanumeric()).to_string()))
            .collect();
        let verbs = |n: &str| stem(n, ADD) || stem(n, REMOVE) || stem(n, EDIT);
        let loose = |n: &str| n.is_empty() || LINK.contains(&n);
        let a = words.iter().position(|(_, n)| !(loose(n) || verbs(n) || lead.contains(&n.as_str()))).unwrap_or(words.len());
        let b = words.iter().rposition(|(_, n)| !loose(n)).map(|i| i + 1).unwrap_or(0).max(a);
        let joined = words[a..b].iter().map(|(o, _)| o.as_str()).collect::<Vec<_>>().join(" ").replace("' ", "'");
        joined.trim_matches(|c: char| !(c.is_alphanumeric() || matches!(c, '(' | ')' | '!' | '+'))).to_string()
    }
}

/// Date sans année : la plus proche dans le bon sens.
fn pick(today: NaiveDate, future: bool, year: Option<i32>, m: u32, d: u32) -> Option<NaiveDate> {
    if let Some(y) = year {
        return NaiveDate::from_ymd_opt(y, m, d);
    }
    let this = NaiveDate::from_ymd_opt(today.year(), m, d)?;
    match future {
        true if this < today => NaiveDate::from_ymd_opt(today.year() + 1, m, d),
        false if this > today => NaiveDate::from_ymd_opt(today.year() - 1, m, d),
        _ => Some(this),
    }
}

const TX_LEAD: &[&str] = &[
    "depense", "depenses", "depensé", "transaction", "transactions", "operation", "operations", "achat", "paiement", "revenu", "revenus", "paye", "recu", "chez", "somme", "montant", "euros", "euro", "cote", "epargne",
];
const EVENT_LEAD: &[&str] = &["evenement", "evenements", "agenda", "planning", "calendrier", "rappel", "creneau"];
const MEETING: &[&str] = &["rendez-vous", "rdv"];

fn target(ph: &Phrase, p: &str, cents: Option<i64>, date: Option<NaiveDate>, event: bool) -> Target {
    let lead: Vec<&str> = if event { [EVENT_LEAD, MEETING, &["chez"]].concat() } else { [TX_LEAD, EVENT_LEAD, MEETING].concat() };
    let mut text = ph.label(&lead);
    if text.is_empty() && event && is(p, &["reunion"]) {
        text = "réunion".into();
    }
    Target { text, cents, date, last: is(p, &["derniere", "dernier"]) }
}

fn expense_category(p: &str) -> Option<&'static str> {
    intent::category(p).map(|(id, _)| id)
}

fn capital(s: &str) -> String {
    super::tools::capital(s)
}

// ---------------- Ordres ----------------

pub fn parse(q: &str, today: NaiveDate) -> Vec<Request> {
    // Deux ordres en un, chacun avec son verbe : « ajoute… et supprime… ».
    static AND: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\s+(?:et|puis)\s+(?:puis\s+|aussi\s+)?").expect("motif valide"));
    let parts: Vec<&str> = AND.split(q).collect();
    if parts.len() > 1 {
        let found: Vec<Option<Request>> = parts.iter().map(|x| parse_one(x, today)).collect();
        if found.iter().all(Option::is_some) {
            return found.into_iter().flatten().take(4).collect();
        }
    }
    parse_one(q, today).into_iter().collect()
}

fn parse_one(q: &str, today: NaiveDate) -> Option<Request> {
    let digits = with_digits(q);
    let p = flat(&digits);
    let plain = p.trim().trim_start_matches("ok ").trim_start_matches("jarvis ").to_string();
    if UNDO.is_match(&plain) {
        return Some(Request::Undo);
    }
    if let Some(start) = phone(&p) {
        return Some(Request::Call(start));
    }
    if is(&p, &["combien", "quand", "pourquoi", "quel", "quelle", "quels", "quelles"]) {
        return None;
    }
    if let Some(t) = tell(q) {
        return Some(t);
    }
    if let Some(m) = media(&p) {
        return Some(Request::Media(m));
    }
    let set = like(&p, &["met", "pass", "fix", "defini", "augment", "baiss", "monte", "limit"]);
    let (add, remove) = (verb(&p, ADD), verb(&p, REMOVE));
    // « Mets la dépense Amazon dans la catégorie loisirs » : une modification, pas un ajout.
    let edit = verb(&p, EDIT) || (set && !add && is(&p, &["categorie", "la depense", "ma depense", "la transaction", "l operation"]));

    if is(&p, &["budget", "budgets"]) && (set || add || remove || edit) {
        let mut ph = Phrase::new(q);
        let cents = if remove { Some(0) } else { ph.amount() };
        return Some(Request::Budget { category: expense_category(&p), cents });
    }
    if let Some(s) = setting(&p) {
        return Some(s);
    }
    if let Some(x) = page(&p) {
        return Some(Request::Page(x));
    }
    if let Some(x) = launch(q, &p) {
        return Some(x);
    }

    let money = is(&p, MONEY) || is(&p, &["euro", "euros", "balles"]) || digits.contains('€');
    let event = is(&p, EVENTS) || EVENTS.iter().any(|e| p.contains(&format!(" {e}s ")));
    let mut ph = Phrase::new(q);
    ph.take(&DIARY);
    while ph.take(&PLEASE).is_some() {}

    if remove && !(is(&p, &["mode", "theme"])) {
        let date = ph.date(today, event || !money).map(|f| f.date);
        if event {
            ph.time();
            return Some(Request::RemoveEvent(target(&ph, &p, None, date, true)));
        }
        let cents = ph.amount();
        let t = target(&ph, &p, cents, date, false);
        if money {
            return Some(Request::RemoveTx(t));
        }
        return (!t.text.is_empty()).then_some(Request::Remove(t));
    }

    if edit && (money || is(&p, &["categorie"])) && !verb(&p, MOVE) {
        let category = ph.take(&IN_CATEGORY).and_then(|g| g[1].clone()).and_then(|c| expense_category(&c));
        let (a, b) = (ph.date(today, false), ph.date(today, false));
        let (old_date, new_date) = match (a, b) {
            (Some(a), Some(b)) => (Some(a.date), Some(b.date)),
            (Some(a), None) if a.origin || ph.find(&AMOUNT).is_some() || category.is_some() => (Some(a.date), None),
            (Some(a), None) => (None, Some(a.date)),
            _ => (None, None),
        };
        let (x, y) = (ph.amount(), ph.amount());
        let (old, new) = if y.is_some() { (x, y) } else { (None, x) };
        return Some(Request::EditTx { target: target(&ph, &p, old, old_date, false), cents: new, category, date: new_date });
    }
    if edit {
        let shift = ph.take(&SHIFT).map(|g| {
            let n = g[1].as_ref().and_then(|n| n.parse::<i64>().ok()).unwrap_or(0);
            let unit = match g[2].as_deref().unwrap_or("") {
                u if u.starts_with('h') => 60,
                u if u.starts_with("jour") => 1440,
                u if u.starts_with("sem") => 10_080,
                _ => 1,
            };
            if like(&p, &["avanc"]) { -n * unit } else { n * unit }
        });
        let (a, b) = (ph.date(today, true), ph.date(today, true));
        let (time, _, _) = ph.time();
        let (old, new) = match (a, b) {
            (Some(a), Some(b)) => (Some(a.date), Some(b)),
            (Some(a), None) if a.origin => (Some(a.date), None),
            (a, _) => (None, a),
        };
        let time = time.or(new.as_ref().and_then(|n| n.time));
        let known = event || verb(&p, MOVE);
        if !known || (shift.is_none() && time.is_none() && new.is_none()) {
            return None;
        }
        return Some(Request::MoveEvent { target: target(&ph, &p, None, old, true), date: new.map(|n| n.date), time, shift });
    }

    // « Mets 50 euros de côté », « mets un rendez-vous demain ».
    let aside = is(&p, &["cote", "epargne"]);
    if !(add || (like(&p, &["met"]) && (event || aside))) {
        return None;
    }
    if money && !(event && ph.find(&AMOUNT).is_none()) {
        let category = ph.take(&IN_CATEGORY).and_then(|g| g[1].clone()).and_then(|c| expense_category(&c)).or_else(|| expense_category(&p));
        let date = ph.date(today, false).map(|f| f.date).unwrap_or(today);
        let cents = ph.amount();
        let kind = if aside { "saving" } else if is(&p, &["revenu", "revenus", "salaire", "recu", "gagne", "remboursement", "touche"]) { "income" } else { "expense" };
        let category = match kind {
            "expense" => category,
            "income" if is(&p, &["salaire"]) => Some("salaire"),
            "income" if is(&p, &["remboursement"]) => Some("remboursement"),
            _ => None,
        };
        return Some(Request::AddTx { kind, cents, category, label: capital(&ph.label(TX_LEAD)), date });
    }
    let found = ph.date(today, true);
    let (time, end, minutes) = ph.time();
    // Sans mot d'agenda, une date passée ou absente ne suffit pas à en faire un événement.
    if !event && time.is_none() && found.as_ref().map(|f| f.date < today).unwrap_or(true) {
        return None;
    }
    let mut title = capital(&ph.label(EVENT_LEAD));
    if norm(&title).starts_with("rdv") {
        title = format!("Rendez-vous{}", &title[3..]);
    }
    Some(Request::AddEvent { title, date: found.as_ref().map(|f| f.date), time: time.or(found.and_then(|f| f.time)), end, minutes })
}

fn media(p: &str) -> Option<MediaAsk> {
    if is(p, &["voix", "jeu", "notifications", "animations", "micro"]) || is(p, MONEY) || is(p, EVENTS) {
        return None;
    }
    let song = is(p, &["musique", "musiques", "music", "zik", "chanson", "chansons", "titre", "morceau", "piste", "video", "son", "lecture", "spotify", "deezer", "playlist", "podcast"]);
    let sound = is(p, &["volume", "son", "musique", "fort", "haut"]);
    let few = p.split_whitespace().filter(|w| !matches!(*w, "jarvis" | "stp" | "svp" | "merci" | "ok")).count() <= 3;
    let skip = like(p, &["pass", "chang", "saut", "zapp", "met", "va", "skip"]);

    // Suivant et précédent d'abord : « passe à la suivante », « change de musique », « une autre chanson ».
    if like(p, &["precedent"]) && (song || few) || (song && (is(p, &["d avant"]) || like(p, &["revien", "retour"]))) {
        return Some(MediaAsk::Previous);
    }
    if (like(p, &["suivant", "prochain", "next"]) && (song || skip)) || (song && !is(p, &["volume"]) && (like(p, &["zapp", "saut", "chang", "skip"]) || is(p, &["autre"]) || (like(p, &["pass"]) && is(p, &["cette", "la", "ce"])))) {
        return Some(MediaAsk::Next);
    }

    // Volume : un niveau, une variation, ou une impression (« c'est trop fort »).
    if sound {
        let n = || PERCENT.captures(p.trim()).and_then(|c| c[1].parse::<i64>().ok()).filter(|n| *n <= 100);
        let up = like(p, &["monte", "augment", "hauss", "pouss"]) || is(p, &["plus fort", "plus haut", "pas assez fort"]);
        let down = like(p, &["baiss", "diminu", "redui", "descen"]) || is(p, &["moins fort", "moins haut", "trop fort", "plus bas", "doucement"]);
        if is(p, &["a fond", "au maximum", "au max"]) {
            return Some(MediaAsk::Volume(100));
        }
        if is(p, &["a la moitie", "moitie"]) && (up || down || like(p, &["met", "regl"])) {
            return Some(MediaAsk::Volume(50));
        }
        if up || down {
            // « Baisse le volume à 30 » vise un niveau, « baisse de 10 » une variation.
            return Some(match n() {
                Some(n) if is(p, &["a"]) => MediaAsk::Volume(n),
                Some(n) => MediaAsk::Louder(if up && !down { n } else { -n }),
                None => MediaAsk::Louder(if up && !down { 15 } else { -15 }),
            });
        }
        if is(p, &["volume", "son"]) {
            if let (Some(n), true) = (n(), few || like(p, &["met", "pass", "regl"])) {
                return Some(MediaAsk::Volume(n));
            }
        }
    }

    // « Pose » : « pause » mal entendu ou mal écrit.
    if is(p, &["pause", "pose"]) && (few || song || like(p, &["met", "fai"])) {
        return Some(MediaAsk::Pause);
    }
    if song && (like(p, OFF) || is(p, &["plus de musique", "plus de son", "assez"])) {
        return Some(MediaAsk::Pause);
    }
    // « Lance Spotify » ouvre l'application ; « lance la musique » reprend la lecture.
    let named = is(p, &["spotify", "deezer"]) && !is(p, &["musique", "lecture", "chanson", "playlist"]);
    if song && !named && !is(p, &["volume", "son"]) && (like(p, ON) || is(p, &["de la musique"])) && !like(p, &["ouvr"]) {
        return Some(MediaAsk::Play);
    }
    None
}

/// « Ouvre Spotify », « lance Rocket League », « va sur YouTube », « cherche des recettes sur internet ».
fn launch(q: &str, p: &str) -> Option<Request> {
    re!(WHERE, r"\b(?:sur|avec) (internet|google|le web|le net|youtube|you tube)\b");
    re!(POLITE, r"^(?:ok |okay |jarvis |est-ce que |tu peux |peux-tu |pourrais-tu |tu pourrais |vous pouvez |pouvez-vous |je veux |je voudrais |j'aimerais |maintenant )+");
    re!(OPEN, r"^(ouvre[sz]?|ouvrir|ouvrez|lance[srz]?|lancer|lancez|demarre[srz]?|execute[rz]?|joue[rz]?|jouer|va|vas|aller|emmene|affiche[rz]?|connecte|mets?|mettre)(?:-moi| moi)?\b");
    let mut ph = Phrase::new(q);
    while ph.take(&PLEASE).is_some() {}
    // Ponctuation et politesse en tête.
    let tidy = |ph: &Phrase| -> (String, String) {
        let o: String = ph.orig.iter().collect();
        let o = o.replace([',', '!', '?'], " ").split_whitespace().collect::<Vec<_>>().join(" ").trim_end_matches('.').to_string();
        let n: String = o.chars().map(|c| norm(&c.to_string()).chars().next().unwrap_or(c)).collect();
        let k = POLITE.find(&n).map(|m| n[..m.end()].chars().count()).unwrap_or(0);
        (o.chars().skip(k).collect(), n.chars().skip(k).collect())
    };
    if like(p, &["cherch", "recherch", "trouv"]) {
        let g = ph.take(&WHERE)?;
        let what = ph.label(&["cherche", "chercher", "cherches", "recherche", "rechercher", "trouve", "trouver", "google", "infos"]);
        return (!what.is_empty()).then_some(Request::Search { what, youtube: g[1].as_deref().unwrap_or("").starts_with("you") });
    }
    let (orig, plain) = tidy(&ph);
    let m = OPEN.captures(&plain)?;
    let verb = m[1].to_string();
    let rest: String = orig.chars().skip(plain[..m.get(0)?.end()].chars().count()).collect();
    let site = is(p, &["site", "page web", "site web", "internet"]) || p.contains(" va sur ") || p.contains(" vas sur ") || p.contains(" aller sur ");
    const FILL: &[&str] = &["le", "la", "les", "l", "un", "une", "mon", "ma", "mes", "de", "du", "des", "d", "sur", "a", "au", "aux", "jeu", "application", "appli", "app", "logiciel", "programme", "site", "page", "web", "internet", "partie", "moi", "s"];
    let words: Vec<&str> = rest.split_whitespace().collect();
    let skip = words.iter().take_while(|w| FILL.contains(&norm(w).as_str())).count();
    let mut name = words[skip..].join(" ");
    for k in ["l'", "L'", "d'", "l’", "d’"] {
        name = name.strip_prefix(k).unwrap_or(&name).to_string();
    }
    let name = name.trim_start_matches("application ").trim_start_matches("appli ").trim_matches(|c: char| matches!(c, '«' | '»' | '"' | ' ')).to_string();
    let shape = flat(&name);
    // « Mets Netflix », « joue à Hades », « va sur… » : seulement pour un nom, pas pour tout le reste.
    let usual = match verb.as_str() {
        v if v.starts_with("met") => is(&shape, &["spotify", "deezer", "youtube", "netflix", "twitch", "disney", "discord", "crunchyroll"]),
        v if v.starts_with("jou") => rest.trim_start().starts_with(['à', 'a']) || rest.trim_start().starts_with("au "),
        "va" | "vas" | "aller" | "emmene" | "connecte" => site,
        v if v.starts_with("affich") => site,
        _ => true,
    };
    let few = shape.split_whitespace().count();
    if !usual || name.is_empty() || few > 6 || is(&shape, MONEY) {
        return None;
    }
    Some(Request::Open { name, web: site })
}

/// Destinataire quand aucun nom n'est donné : il n'y a qu'une personne possible.
pub const THEM: &str = "lui";

/// « Envoie à Sam : j'arrive », « laisse-lui un message : bonne nuit », « dis à Sam que j'arrive ».
fn tell(q: &str) -> Option<Request> {
    // 1 : « lui » avant · 2 : verbe · 3 : « lui » après · 4 : « un message » · 5 : « à » · 6 : la suite
    re!(TELL, r"(?i)^\s*(?:ok\s+)?(?:jarvis\s*,?\s+)?(?:(?:est-ce que\s+)?tu peux\s+|peux-tu\s+|je veux\s+|je voudrais\s+)?(lui\s+)?(envoie[sz]?|envoyer|envoi|laisse[sz]?|laisser|écri[st]|ecri[st]|écrire|ecrire|di[st]|dire|réponds?|reponds?|répondre|repondre|préviens|previens|prévenir|prevenir)(?:[-\s](lui)\b)?\s*((?:un|le|ce)\s+(?:petit\s+)?(?:message|mot|texto|sms)\b\s*)?((?:à|a|au|aux|pour)\s+)?(.+)$");
    re!(SPLIT, r"(?i)\s*(?::|»|,)\s*|(?:^|\s+)(?:que\s+|qu['’]\s*)|\s+(?:un message|le message|ce message)\s*:?\s*");
    re!(LATER, r"(?i)^(?:demain|ce soir|son réveil|plus tard|quand)\b.*$|\s+pour\s+.*$");
    let c = TELL.captures(q.trim())?;
    let (them, noun, to_whom) = (c.get(1).or(c.get(3)).is_some(), c.get(4).is_some(), c.get(5).is_some());
    let verb = norm(&c[2]);
    // « Laisse la musique, … » n'est pas un message.
    if !(them || noun || (to_whom && !verb.starts_with("laiss")) || verb.starts_with("prev")) {
        return None;
    }
    let rest = c[6].trim();
    re!(EMPTY, r"(?i)^-|^(?:un|le|ce)\s+(?:petit\s+)?(?:message|mot|texto|sms)$");
    if EMPTY.is_match(rest) {
        return None;
    }
    let (to, text) = match SPLIT.find(rest) {
        Some(m) if !them || rest[..m.start()].trim().is_empty() || (to_whom && LATER.is_match(rest[..m.start()].trim())) => (rest[..m.start()].trim(), &rest[m.end()..]),
        // « dis-lui bonne nuit », « dis-lui bonne nuit, à demain »
        _ if them && !to_whom => ("", rest),
        _ => return None,
    };
    let text = text.trim_matches(|c: char| matches!(c, '«' | '»' | '"' | '“' | '”') || c.is_whitespace());
    let to = LATER.replace(to, "").trim().to_string();
    let to = if to.is_empty() && (them || noun) { THEM.to_string() } else { to };
    // Un prénom, pas une phrase ; et jamais « dis-moi que… ».
    let ok = !to.is_empty() && to.split_whitespace().count() <= 3 && !["moi", "nous", "toi", "vous"].contains(&norm(&to).split(' ').next().unwrap_or(""));
    (ok && !text.is_empty()).then(|| Request::Tell { to, text: text.into() })
}

/// « J'ai des messages ? », « quoi de neuf côté messages ». Lu par Pulse, jamais donné à l'IA.
pub fn asks_messages(q: &str) -> bool {
    let p = flat(q);
    is(&p, &["message", "messages"]) && !starts(&p, SWITCH) && (is(&p, &["ai", "ai-je", "recu", "nouveau", "nouveaux", "lis", "lire", "lis-moi", "montre", "quels", "non lus", "a ecrit"]) || p.split_whitespace().count() <= 3)
}

fn page(p: &str) -> Option<&'static str> {
    if !(like(p, &["ouvr", "retourn"]) || is(p, &["va", "aller"]) || (like(p, &["affich", "montr"]) && is(p, &["page"]))) || is(p, &["site", "internet", "google", "application", "windows"]) {
        return None;
    }
    const PAGES: &[(&str, &[&str])] = &[
        ("home", &["accueil"]),
        ("business", &["business", "boutique", "shopify"]),
        ("finances", &["finances", "finance"]),
        ("agenda", &["agenda", "planning", "calendrier"]),
        ("pc", &["pc"]),
        ("media", &["media", "musique"]),
        ("friends", &["amis", "messages"]),
        ("settings", &["parametres", "reglages"]),
    ];
    PAGES.iter().find(|(_, k)| is(p, k)).map(|(id, _)| *id)
}

fn setting(p: &str) -> Option<Request> {
    let off = like(p, OFF) || is(p, &["plus de"]);
    let on = !off && like(p, ON);
    let act = on || off || like(p, &["pass", "chang", "modifi", "regl", "bascul", "veu", "voudr"]);
    if !act {
        return None;
    }
    let make = |area, key, value: Value, label, shown: &str| Some(Request::Setting { area, key, value, label, shown: shown.into() });
    if is(p, &["theme", "mode", "en", "interface", "ecran"]) && !is(p, &["couleur", "accent"]) {
        if is(p, &["sombre", "fonce", "nuit", "noir"]) {
            return make("ui", "theme", json!("dark"), "Thème", "Sombre");
        }
        if is(p, &["clair", "jour", "blanc"]) {
            return make("ui", "theme", json!("light"), "Thème", "Clair");
        }
    }
    if is(p, &["couleur", "accent", "accentuation"]) {
        const COLORS: &[(&[&str], &str, &str)] = &[
            (&["pervenche", "violet", "violette", "mauve"], "#a5b0ff", "Pervenche"),
            (&["glacier", "bleu", "bleue"], "#8fd8ff", "Glacier"),
            (&["menthe", "vert", "verte"], "#7ee2b8", "Menthe"),
            (&["ambre", "orange", "jaune"], "#ffc978", "Ambre"),
            (&["rose"], "#ff9ec4", "Rose"),
            (&["argent", "gris", "grise", "blanc"], "#d9dbe2", "Argent"),
        ];
        let (_, hex, name) = COLORS.iter().find(|(k, ..)| is(p, k))?;
        return make("ui", "accent", json!(hex), "Couleur d'accentuation", name);
    }
    if is(p, &["animations", "animation"]) {
        if is(p, &["reduites", "reduis", "moins"]) {
            return make("ui", "motion", json!("reduced"), "Animations", "Réduites");
        }
        return make("ui", "motion", json!(if off { "off" } else { "full" }), "Animations", if off { "Désactivées" } else { "Activées" });
    }
    let number = || PERCENT.captures(p.trim()).and_then(|c| c[1].parse::<i64>().ok());
    if is(p, &["voix"]) && is(p, &["volume"]) {
        let n = number()?.clamp(10, 100);
        return make("voice", "volume", json!(n as f64 / 100.0), "Volume de la voix", &format!("{n} %"));
    }
    if is(p, &["taille"]) && is(p, &["interface", "texte", "pulse"]) {
        let n = number()?.clamp(85, 120);
        return make("ui", "scale", json!(n as f64 / 100.0), "Taille de l'interface", &format!("{n} %"));
    }
    if !on && !off {
        return None;
    }
    let state = if on { "Activé" } else { "Désactivé" };
    if is(p, &["notifications", "notification"]) {
        return make("ui", "notifications", json!(on), "Notifications", if on { "Activées" } else { "Désactivées" });
    }
    if p.contains(" mode jeu ") {
        return make("ui", "gameMode", json!(on), "Mode jeu", state);
    }
    if p.contains(" mises a jour auto") || p.contains(" mise a jour auto") {
        return make("ui", "autoUpdate", json!(on), "Mises à jour automatiques", if on { "Activées" } else { "Désactivées" });
    }
    if p.contains(" mot d activation ") {
        return make("voice", "wake", json!(on), "Mot d'activation « OK Jarvis »", state);
    }
    if p.contains(" reponse vocale ") || p.contains(" reponses vocales ") || (off && is(p, &["voix"])) {
        return make("voice", "reply", json!(on), "Répondre à voix haute", state);
    }
    None
}

// ---------------- Avec l'IA locale ----------------

/// Intentions que l'IA peut reconnaître, et la phrase type que Pulse comprend à coup sûr.
const INTENTS: &[(&str, &str)] = &[
    ("musique_pause", "mets la musique en pause"),
    ("musique_reprendre", "relance la musique"),
    ("musique_suivante", "musique suivante"),
    ("musique_precedente", "musique précédente"),
    ("volume_monter", "monte le volume"),
    ("volume_baisser", "baisse le volume"),
    ("theme_clair", "mets le thème clair"),
    ("theme_sombre", "mets le thème sombre"),
    ("notifications_activer", "active les notifications"),
    ("notifications_couper", "désactive les notifications"),
    ("reponse_vocale_activer", "active la réponse vocale"),
    ("reponse_vocale_couper", "désactive la réponse vocale"),
    ("annuler_derniere_action", "annule"),
];

/// Consigne donnée à l'IA locale quand Pulse n'a pas compris la phrase.
pub const ROUTER: &str = "Tu devines ce que veut l'utilisateur d'une application de bureau (finances, agenda, musique, réglages). \
Choisis une seule action. Si la phrase est une question, une remarque ou une demande d'information, action = \"question\". \
Si c'est un ordre qu'aucune action ne couvre, action = \"impossible\". \
Recopie les mots de la phrase tels quels dans les champs, sans les convertir ni les compléter, et laisse vide (\"\") ce qui n'est pas dit. \
« nom » : le libellé, le titre, l'application, le site ou la recherche, sans verbe, date ni montant. Les champs « nouveau_ » et « nouvelle_ » servent seulement à une modification.\n\
Exemples : « fais taire cette chanson » : musique_pause. « j'entends rien » : volume_monter. « ça pique les yeux » : theme_sombre. \
« combien il me reste ? » : question. « commande une pizza » : impossible. « colle un truc chez le coiffeur jeudi 14h » : ajouter_evenement, nom « coiffeur », date « jeudi », heure « 14h ».";

pub fn fields_schema() -> Value {
    let s = json!({ "type": "string" });
    let mut actions = vec!["question", "impossible", "ajouter_transaction", "supprimer_transaction", "modifier_transaction", "ajouter_evenement", "supprimer_evenement", "deplacer_evenement", "ouvrir_application_ou_jeu", "ouvrir_site", "chercher_sur_internet"];
    actions.extend(INTENTS.iter().map(|(k, _)| *k));
    json!({
        "type": "object",
        "properties": {
            "action": { "type": "string", "enum": actions },
            "type": { "type": "string", "enum": ["depense", "revenu", "epargne", ""] },
            "nom": s, "montant": s, "categorie": s, "date": s, "heure": s, "nouveau_montant": s, "nouvelle_date": s, "nouvelle_heure": s
        },
        "required": ["action", "type", "nom", "montant", "categorie", "date", "heure", "nouveau_montant", "nouvelle_date", "nouvelle_heure"]
    })
}

pub fn from_fields(v: &Value, question: &str, today: NaiveDate) -> Option<Request> {
    let mut allowed = Allowed::default();
    allowed.add(question);
    allowed.add(&with_digits(question));
    // Un nombre absent de la phrase a été inventé : le champ est ignoré.
    let field = |k: &str| v[k].as_str().map(str::trim).filter(|s| !s.is_empty() && allowed.unknown(s).is_empty()).map(String::from);
    let amount = |k: &str| {
        field(k).and_then(|s| {
            let s = if norm(&s).contains("eur") || s.contains('€') { s } else { format!("{s} €") };
            Phrase::new(&s).amount()
        })
    };
    let date = |k: &str, future: bool| field(k).and_then(|s| Phrase::new(&s).date(today, future)).map(|f| f.date);
    let time = |k: &str| field(k).and_then(|s| Phrase::new(&s).time().0);
    let name = field("nom").unwrap_or_default();
    if let Some((_, phrase)) = INTENTS.iter().find(|(k, _)| v["action"] == *k) {
        return parse(phrase, today).pop();
    }
    let category = field("categorie").and_then(|c| expense_category(&c));
    let target = |event: bool| Target { text: name.clone(), cents: amount("montant"), date: date("date", event), last: is(&flat(question), &["derniere", "dernier"]) };
    Some(match v["action"].as_str()? {
        "ajouter_transaction" => {
            let kind = match v["type"].as_str() {
                Some("revenu") => "income",
                Some("epargne") => "saving",
                _ => "expense",
            };
            Request::AddTx { kind, cents: amount("montant"), category: category.filter(|_| kind == "expense"), label: capital(&name), date: date("date", false).unwrap_or(today) }
        }
        "ouvrir_application_ou_jeu" | "ouvrir_site" if !name.is_empty() => Request::Open { web: v["action"] == "ouvrir_site", name },
        "chercher_sur_internet" if !name.is_empty() => Request::Search { what: name, youtube: false },
        "supprimer_transaction" => Request::RemoveTx(target(false)),
        "modifier_transaction" => Request::EditTx { target: target(false), cents: amount("nouveau_montant"), category, date: date("nouvelle_date", false) },
        "ajouter_evenement" => Request::AddEvent { title: capital(&name), date: date("date", true), time: time("heure"), end: None, minutes: None },
        "supprimer_evenement" => Request::RemoveEvent(Target { cents: None, ..target(true) }),
        "deplacer_evenement" => {
            let (d, t) = (date("nouvelle_date", true), time("nouvelle_heure"));
            if d.is_none() && t.is_none() {
                return None;
            }
            Request::MoveEvent { target: Target { cents: None, ..target(true) }, date: d, time: t, shift: None }
        }
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> NaiveDate {
        s.parse().unwrap()
    }
    /// Mardi 22 décembre 2026.
    fn p(q: &str) -> Option<Request> {
        let mut r = parse(q, d("2026-12-22"));
        assert!(r.len() < 2, "{q} : {r:?}");
        r.pop()
    }
    fn tx(kind: &'static str, cents: i64, category: Option<&'static str>, label: &str, date: &str) -> Option<Request> {
        Some(Request::AddTx { kind, cents: Some(cents), category, label: label.into(), date: d(date) })
    }
    fn ev(title: &str, date: &str, time: Option<(u32, u32)>) -> Option<Request> {
        Some(Request::AddEvent { title: title.into(), date: Some(d(date)), time: time.and_then(|(h, m)| at(h, m)), end: None, minutes: None })
    }
    fn t(text: &str) -> Target {
        Target { text: text.into(), ..Default::default() }
    }

    #[test]
    fn adds_transactions() {
        for (q, want) in [
            ("Ajoute une dépense de 25 euros au restaurant hier", tx("expense", 2500, Some("restaurants"), "Restaurant", "2026-12-21")),
            ("OK Jarvis, ajoute une transaction de 12,50 € chez Amazon", tx("expense", 1250, None, "Amazon", "2026-12-22")),
            ("ajoute vingt-cinq euros de courses lundi", tx("expense", 2500, Some("alimentation"), "Courses", "2026-12-21")),
            ("Note que j'ai dépensé 8 euros 40 en transport le 3 décembre", tx("expense", 840, Some("transport"), "Transport", "2026-12-03")),
            ("note 25 € de resto hier", tx("expense", 2500, Some("restaurants"), "Resto", "2026-12-21")),
            ("crée une dépense de 12 euros de parking", tx("expense", 1200, None, "Parking", "2026-12-22")),
            ("rajoute le kebab d'hier pour 9 balles", tx("expense", 900, None, "Kebab", "2026-12-21")),
            ("ajoute un revenu de 1 200 euros, salaire", tx("income", 120000, Some("salaire"), "Salaire", "2026-12-22")),
            ("mets 50 euros de côté", tx("saving", 5000, None, "", "2026-12-22")),
            ("Tu peux ajouter une dépense de soixante-quinze euros pour le cadeau de Léa ?", tx("expense", 7500, None, "Cadeau de Léa", "2026-12-22")),
            ("ajoute une dépense de 30 € dans la catégorie loisirs pour le cinéma le 24/11", tx("expense", 3000, Some("loisirs"), "Cinéma", "2026-11-24")),
        ] {
            assert_eq!(p(q), want, "{q}");
        }
        assert!(matches!(p("ajoute une dépense au restaurant"), Some(Request::AddTx { cents: None, .. })));
    }

    #[test]
    fn adds_events() {
        for (q, want) in [
            ("Ajoute un rendez-vous chez le dentiste demain à 15h", ev("Rendez-vous chez le dentiste", "2026-12-23", Some((15, 0)))),
            ("ajoute réunion fournisseur vendredi à 9 h 30 dans mon agenda", ev("Réunion fournisseur", "2026-12-25", Some((9, 30)))),
            ("mets un rdv coiffeur le 5 janvier à quinze heures", ev("Rendez-vous coiffeur", "2027-01-05", Some((15, 0)))),
            ("Ajoute à mon planning repas de Noël le 25 décembre", ev("Repas de Noël", "2026-12-25", None)),
            ("ajoute un événement cinéma ce soir", ev("Cinéma", "2026-12-22", Some((20, 0)))),
            ("planifie sport après-demain matin", ev("Sport", "2026-12-24", Some((9, 0)))),
            ("ajoute un rendez-vous banque dans deux semaines à midi", ev("Rendez-vous banque", "2027-01-05", Some((12, 0)))),
        ] {
            assert_eq!(p(q), want, "{q}");
        }
        assert_eq!(
            p("ajoute une réunion mercredi de 14h à 16h"),
            Some(Request::AddEvent { title: "Réunion".into(), date: Some(d("2026-12-23")), time: at(14, 0), end: at(16, 0), minutes: None })
        );
        assert_eq!(p("rajoute le kebab d'hier"), None, "ni montant ni agenda : à préciser");
        assert!(matches!(p("ajoute sport demain à 18h pendant 2 heures"), Some(Request::AddEvent { minutes: Some(120), .. })));
    }

    #[test]
    fn removes_and_edits() {
        for (q, want) in [
            ("Supprime la dépense Sushi", Request::RemoveTx(t("Sushi"))),
            ("vire la dépense Sushi", Request::RemoveTx(t("Sushi"))),
            ("bouge le dentiste à vendredi 16h", Request::MoveEvent { target: t("dentiste"), date: Some(d("2026-12-25")), time: at(16, 0), shift: None }),
            ("enlève la transaction de 32 euros d'hier", Request::RemoveTx(Target { cents: Some(3200), date: Some(d("2026-12-21")), ..t("") })),
            ("supprime ma dernière dépense", Request::RemoveTx(Target { last: true, ..t("") })),
            ("annule mon rendez-vous chez le dentiste", Request::RemoveEvent(t("dentiste"))),
            ("supprime le rendez-vous de demain", Request::RemoveEvent(Target { date: Some(d("2026-12-23")), ..t("") })),
            ("supprime le repas de Noël de mon agenda", Request::RemoveEvent(t("repas de Noël"))),
            ("supprime Netflix", Request::Remove(t("Netflix"))),
            ("change la dépense Sushi à 30 euros", Request::EditTx { target: t("Sushi"), cents: Some(3000), category: None, date: None }),
            ("mets la dépense Amazon dans la catégorie loisirs", Request::EditTx { target: t("Amazon"), cents: None, category: Some("loisirs"), date: None }),
            ("décale le dentiste à vendredi 16h", Request::MoveEvent { target: t("dentiste"), date: Some(d("2026-12-25")), time: at(16, 0), shift: None }),
            ("décale mon rendez-vous de demain à 17h", Request::MoveEvent { target: Target { date: Some(d("2026-12-23")), ..t("") }, date: None, time: at(17, 0), shift: None }),
            ("avance la réunion d'une heure", Request::MoveEvent { target: t("réunion"), date: None, time: None, shift: Some(-60) }),
            ("reporte le dentiste de deux jours", Request::MoveEvent { target: t("dentiste"), date: None, time: None, shift: Some(2880) }),
            ("mets le budget restaurants à 150 euros", Request::Budget { category: Some("restaurants"), cents: Some(15000) }),
            ("supprime le budget loisirs", Request::Budget { category: Some("loisirs"), cents: Some(0) }),
            ("annule", Request::Undo),
            ("Jarvis, annule ça", Request::Undo),
        ] {
            assert_eq!(p(q), Some(want), "{q}");
        }
    }

    #[test]
    fn controls_pulse() {
        for (q, want) in [
            ("mets en pause", MediaAsk::Pause),
            // La phrase d'origine, et toutes les façons courantes de le dire.
            ("éteints la musique", MediaAsk::Pause),
            ("éteins la musique", MediaAsk::Pause),
            ("met la musique en pose", MediaAsk::Pause),
            ("tu peux éteindre la musique s'il te plaît ?", MediaAsk::Pause),
            ("arrête le son", MediaAsk::Pause),
            ("stop la musique", MediaAsk::Pause),
            ("je veux plus de musique, coupe", MediaAsk::Pause),
            ("enlève la musiqe", MediaAsk::Pause),
            ("pause", MediaAsk::Pause),
            ("rallume la musique", MediaAsk::Play),
            ("remets la chanson", MediaAsk::Play),
            ("mets de la musique", MediaAsk::Play),
            ("reprends la lecture", MediaAsk::Play),
            ("change de musique", MediaAsk::Next),
            ("mets une autre chanson", MediaAsk::Next),
            ("zappe ce morceau", MediaAsk::Next),
            ("passe cette musique", MediaAsk::Next),
            ("remets la chanson d'avant", MediaAsk::Previous),
            ("c'est trop fort", MediaAsk::Louder(-15)),
            ("mets plus fort", MediaAsk::Louder(15)),
            ("augmente un peu le volume", MediaAsk::Louder(15)),
            ("volume à fond", MediaAsk::Volume(100)),
            ("son à 40", MediaAsk::Volume(40)),
            ("mets la musique moins fort", MediaAsk::Louder(-15)),
            ("coupe la musique", MediaAsk::Pause),
            ("musique suivante", MediaAsk::Next),
            ("passe à la chanson suivante", MediaAsk::Next),
            ("mets le volume à 30 %", MediaAsk::Volume(30)),
            ("baisse le son", MediaAsk::Louder(-15)),
            ("monte le volume de 10", MediaAsk::Louder(10)),
            ("relance la musique", MediaAsk::Play),
        ] {
            assert_eq!(p(q), Some(Request::Media(want)), "{q}");
        }
        for (q, key, value) in [
            ("mets le thème clair", "theme", json!("light")),
            ("passe en mode sombre", "theme", json!("dark")),
            ("je voudrais le thème noir", "theme", json!("dark")),
            ("coupe les notifications", "notifications", json!(false)),
            ("rallume les notifications", "notifications", json!(true)),
            ("arrête les animations", "motion", json!("off")),
            ("change la couleur en vert", "accent", json!("#7ee2b8")),
            ("désactive les animations", "motion", json!("off")),
            ("désactive les notifications", "notifications", json!(false)),
            ("active le mode jeu", "gameMode", json!(true)),
            ("désactive le mot d'activation", "wake", json!(false)),
            ("mets le volume de ta voix à 50 %", "volume", json!(0.5)),
        ] {
            assert!(matches!(p(q), Some(Request::Setting { key: k, value: v, .. }) if k == key && v == value), "{q} : {:?}", p(q));
        }
        for (q, name, web) in [
            ("ouvre Spotify", "Spotify", false),
            ("Lance Rocket League", "Rocket League", false),
            ("tu peux ouvrir l'application Discord ?", "Discord", false),
            ("Jarvis, lance-moi le jeu Hades II s'il te plaît", "Hades II", false),
            ("démarre Google Chrome.", "Google Chrome", false),
            ("va sur YouTube", "YouTube", true),
            ("ouvre le site de la SNCF", "SNCF", true),
            ("ouvre la page web leboncoin point fr", "leboncoin point fr", true),
            ("mets Netflix", "Netflix", false),
            ("je veux jouer à Marvel Rivals", "Marvel Rivals", false),
            ("lance une partie de Valorant", "Valorant", false),
        ] {
            assert_eq!(p(q), Some(Request::Open { name: name.into(), web }), "{q}");
        }
        assert_eq!(p("cherche des recettes de crêpes sur internet"), Some(Request::Search { what: "recettes de crêpes".into(), youtube: false }));
        assert_eq!(p("cherche lofi hip hop sur YouTube"), Some(Request::Search { what: "lofi hip hop".into(), youtube: true }));
        assert_eq!(p("nettoie mon PC"), None);
        for (q, to, text) in [
            ("Envoie à Sam : j'arrive", "Sam", "j'arrive"),
            ("Jarvis, dis à Sam que j'arrive dans 5 minutes", "Sam", "j'arrive dans 5 minutes"),
            ("envoie un message à Léa Martin : on joue ce soir ?", "Léa Martin", "on joue ce soir ?"),
            ("tu peux écrire à Sam que c'est bon", "Sam", "c'est bon"),
            ("Préviens Sam que je suis en retard, désolé", "Sam", "je suis en retard, désolé"),
            ("réponds à Sam : ouais, mets la musique", "Sam", "ouais, mets la musique"),
            // Il n'y a qu'une personne : son nom est facultatif.
            ("laisse un message à Sam pour demain : bonne nuit, à demain", "Sam", "bonne nuit, à demain"),
            ("laisse-lui un message : pense à la commande", "lui", "pense à la commande"),
            ("envoie-lui un message pour demain matin : bien dormi ?", "lui", "bien dormi ?"),
            ("laisse un message pour demain : le colis est arrivé", "lui", "le colis est arrivé"),
            ("envoie un message : je vais dormir", "lui", "je vais dormir"),
            ("dis-lui que j'arrive", "lui", "j'arrive"),
            ("tu peux lui dire que j'arrive", "lui", "j'arrive"),
            ("dis-lui bonne nuit, à demain", "lui", "bonne nuit, à demain"),
            ("Jarvis, réponds-lui : d'accord", "lui", "d'accord"),
        ] {
            assert_eq!(p(q), Some(Request::Tell { to: to.into(), text: text.into() }), "{q}");
        }
        // Pas des messages : une question, une remarque, un ordre ordinaire.
        for q in ["dis-moi que tout va bien", "dis-moi combien j'ai dépensé", "envoie Discord", "écris-moi un poème", "dis bonjour", "laisse la musique, baisse le son", "laisse tomber", "envoie un message", "envoie-lui un message", "préviens-moi demain, j'ai rendez-vous", "écris une note pour demain : pain"] {
            assert!(!matches!(p(q), Some(Request::Tell { .. })), "{q}");
        }
        for q in ["J'ai des messages ?", "lis mes messages", "nouveaux messages", "est-ce que j'ai reçu un message", "Messages ?"] {
            assert!(asks_messages(q), "{q}");
        }
        for q in ["ouvre les messages", "combien j'ai dépensé", "envoie un message à Sam : ok"] {
            assert!(!asks_messages(q), "{q}");
        }
        assert_eq!(p("ouvre mes messages"), Some(Request::Page("friends")));
        assert_eq!(p("ouvre l'agenda"), Some(Request::Page("agenda")));
        assert_eq!(p("ouvre les paramètres"), Some(Request::Page("settings")));
    }

    #[test]
    fn holds_a_conversation() {
        for (q, want) in [
            ("Merci beaucoup Jarvis.", Talk::Thanks),
            ("C'est bon, merci !", Talk::Thanks),
            ("Bonjour Jarvis", Talk::Hello),
            ("Salut Jarvis, ça va ?", Talk::HowAreYou),
            ("Comment vas-tu ?", Talk::HowAreYou),
            ("Jarvis ?", Talk::There),
            ("Tu m'entends ?", Talk::There),
            ("Tu peux répéter, s'il te plaît ?", Talk::Repeat),
            ("Pardon ?", Talk::Repeat),
            ("Au revoir Jarvis", Talk::Bye),
            ("C'est tout, merci.", Talk::Bye),
            ("Allez, à plus tard !", Talk::Bye),
            ("Bonne nuit", Talk::Bye),
        ] {
            assert_eq!(small_talk(q), Some(want), "{q}");
        }
        for q in ["Merci d'ajouter 25 € au restaurant", "Bonjour, combien j'ai dépensé hier ?", "Comment va ma boutique ?", "Ça va être juste ce mois-ci ?", "Quoi de neuf ?", "OK", "", "Comment je fais pour connecter Shopify ?", "À demain midi, mets un rendez-vous"] {
            assert_eq!(small_talk(q), None, "{q}");
        }
        for (q, want) in [
            ("On s'appelle ?", true),
            ("Jarvis, passe en mode appel", true),
            ("lance un appel", true),
            ("Appelle-moi", true),
            ("raccroche", false),
            ("Tu peux raccrocher, merci", false),
            ("Termine l'appel", false),
            ("coupe la conversation", false),
        ] {
            assert_eq!(p(q), Some(Request::Call(want)), "{q}");
        }
        for q in ["annule l'appel avec le dentiste", "ajoute un appel avec Sam demain à 15h", "appelle Maman", "passe en mode sombre", "coupe la musique"] {
            assert!(!matches!(p(q), Some(Request::Call(_))), "{q}");
        }
    }

    #[test]
    fn leaves_questions_alone() {
        for q in [
            "Combien j'ai dépensé en restaurants ce mois-ci ?",
            "Donne-moi l'actu de mes stats",
            "Qu'est-ce qui a changé depuis hier ?",
            "Quels sont mes rendez-vous de la semaine ?",
            "Les derniers buffs et nerfs de Luna Snow",
            "Montre mon agenda",
            "Mon PC chauffe ?",
            "Le planning de demain",
            "J'ai ajouté combien de dépenses ?",
            "Quelle musique passe en ce moment ?",
            "J'ai un rendez-vous demain ?",
            "Quelles modifications as-tu faites ?",
            "Commandes du mois",
            "Combien de commandes aujourd'hui ?",
            "Mes dernières dépenses",
        ] {
            assert_eq!(p(q), None, "{q}");
            assert!(!wants_action(q), "{q}");
        }
        for q in ["ferme tout", "supprime tout", "tu peux modifier mon salaire ?", "Ajoute un truc"] {
            assert!(wants_action(q), "{q}");
        }
    }

    #[test]
    fn handles_two_orders_and_consent() {
        let r = parse("Ajoute une dépense de 10 euros chez Lidl et supprime mon rendez-vous dentiste", d("2026-12-22"));
        assert!(matches!(&r[..], [Request::AddTx { .. }, Request::RemoveEvent(_)]), "{r:?}");
        // « et » dans un libellé : un seul ordre.
        assert_eq!(p("ajoute une dépense de 20 euros pain et fromage"), tx("expense", 2000, None, "Pain et fromage", "2026-12-22"));
        for (q, want) in [("Oui.", Some(true)), ("Jarvis, oui confirme", Some(true)), ("vas-y", Some(true)), ("Non", Some(false)), ("non annule", Some(false)), ("oui mais demain", None), ("Combien ?", None), ("ok jarvis", Some(true))] {
            assert_eq!(consent(q), want, "{q}");
        }
    }

    #[test]
    fn distrusts_the_model() {
        let today = d("2026-12-22");
        let f = |q: &str, v: Value| from_fields(&v, q, today);
        let v = json!({"action": "ajouter_transaction", "type": "depense", "nom": "sushis", "montant": "32", "categorie": "restaurants", "date": "hier", "heure": ""});
        assert_eq!(f("rajoute-moi les sushis d'hier, 32 balles", v.clone()), tx("expense", 3200, Some("restaurants"), "Sushis", "2026-12-21"));
        // Montant absent de la phrase : ignoré, il sera redemandé.
        assert!(matches!(f("rajoute-moi les sushis d'hier", v), Some(Request::AddTx { cents: None, .. })));
        assert!(wants_action("commande une pizza") && wants_action("commande-moi un taxi") && !wants_action("j'ai une commande"));
        assert_eq!(f("x", json!({"action": "question"})), None);
        // Intention devinée par l'IA : ramenée à une phrase que Pulse connaît.
        assert_eq!(f("fais-moi taire ce truc", json!({"action": "musique_pause"})), Some(Request::Media(MediaAsk::Pause)));
        for (_, phrase) in INTENTS {
            assert_eq!(parse(phrase, today).len(), 1, "{phrase}");
        }
        assert_eq!(f("x", json!({"action": "deplacer_evenement", "nom": "dentiste"})), None);
    }

    /// Phrases au hasard, accents et symboles compris : aucune ne doit provoquer d'erreur interne.
    #[test]
    fn survives_any_sentence() {
        const W: &[&str] = &["ouvre", "Ouvre-moi", "lance", "éteins", "ÉTEINS", "mets", "va", "sur", "le", "site", "l'", "d’", "«", "»", "İstanbul", "ß", "œuf", "👾", "…", "%", "€", "25", "1 000,50", "99999999999999999999", "à", "15h", "h", ":", ",", "demain", "hier", "31", "février", "32/13", "dépense", "Sushi", "et", "puis", "budget", "volume", "son", "cherche", "internet", "youtube", "jouer", "à", "Hades", "II", "-", "--", "point", "fr", "/", "\\", "\u{a0}", "\u{301}", "supprime", "décale", "de", "moins", "rendez-vous", "annule", "oui", "Jarvis", "?", "."];
        let mut seed = 7u64;
        let mut next = |n: usize| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (seed >> 33) as usize % n
        };
        let today = NaiveDate::from_ymd_opt(2026, 12, 22).unwrap();
        for _ in 0..6000 {
            let q = (0..next(9)).map(|_| W[next(W.len())]).collect::<Vec<_>>().join(if next(4) == 0 { "" } else { " " });
            let _ = (parse(&q, today), wants_action(&q), consent(&q));
            let _ = (crate::launcher::page(&q, &[]), crate::jarvis::voice::heard::correct(&q, &["Marvel Rivals".into()]), crate::jarvis::voice::heard::after_wake(&q));
            let _ = crate::jarvis::intent::guess(&q, Some("Hades II"), &[], today);
        }
    }
}
