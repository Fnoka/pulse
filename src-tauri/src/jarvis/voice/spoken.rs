//! Texte écrit → texte prononçable. Selon le modèle, une voix hésite sur les chiffres et les symboles :
//! on les écrit donc en toutes lettres, comme on les dirait.
use regex::{Captures, Regex};
use std::sync::LazyLock;

const UNITS: [&str; 17] =
    ["zéro", "un", "deux", "trois", "quatre", "cinq", "six", "sept", "huit", "neuf", "dix", "onze", "douze", "treize", "quatorze", "quinze", "seize"];
const TENS: [&str; 7] = ["", "", "vingt", "trente", "quarante", "cinquante", "soixante"];

fn below_100(n: u64) -> String {
    match n {
        0..=16 => UNITS[n as usize].into(),
        17..=19 => format!("dix-{}", UNITS[n as usize - 10]),
        20..=69 => match n % 10 {
            0 => TENS[n as usize / 10].into(),
            1 => format!("{} et un", TENS[n as usize / 10]),
            u => format!("{}-{}", TENS[n as usize / 10], UNITS[u as usize]),
        },
        71 => "soixante et onze".into(),
        70..=79 => format!("soixante-{}", below_100(n - 60)),
        80 => "quatre-vingts".into(),
        _ => format!("quatre-vingt-{}", below_100(n - 80)),
    }
}

/// Nombre entier en toutes lettres.
pub fn number(n: u64) -> String {
    let join = |head: String, rest: u64| if rest == 0 { head } else { format!("{head} {}", number(rest)) };
    match n {
        0..=99 => below_100(n),
        100..=999 => {
            let (h, r) = (n / 100, n % 100);
            let head = match h {
                1 => "cent".into(),
                _ if r == 0 => format!("{} cents", UNITS[h as usize]),
                _ => format!("{} cent", UNITS[h as usize]),
            };
            join(head, r)
        }
        1000..=999_999 => {
            let k = n / 1000;
            // « deux cent mille », « quatre-vingt mille » : pas de s devant « mille ».
            let head = number(k);
            let head = if head.ends_with("cents") || head.ends_with("vingts") { head.trim_end_matches('s').to_string() } else { head };
            join(if k == 1 { "mille".into() } else { format!("{head} mille") }, n % 1000)
        }
        1_000_000..=999_999_999 => {
            let m = n / 1_000_000;
            join(format!("{} million{}", number(m), if m > 1 { "s" } else { "" }), n % 1_000_000)
        }
        _ => {
            let m = n / 1_000_000_000;
            join(format!("{} milliard{}", number(m), if m > 1 { "s" } else { "" }), n % 1_000_000_000)
        }
    }
}

fn feminine(s: String) -> String {
    s.strip_suffix("un").map(|h| format!("{h}une")).unwrap_or(s)
}

/// Partie décimale : les zéros de tête se disent (« virgule zéro cinq »).
fn decimals(d: &str) -> String {
    let zeros = d.len() - d.trim_start_matches('0').len();
    let mut out = vec!["zéro".to_string(); zeros];
    if let Ok(n) = d[zeros..].parse() {
        out.push(number(n));
    }
    out.join(" ")
}

fn digits(s: &str) -> u64 {
    s.chars().filter(char::is_ascii_digit).collect::<String>().parse().unwrap_or(0)
}

fn sign(s: &str) -> &'static str {
    match s {
        "+" => "plus ",
        "-" | "−" => "moins ",
        _ => "",
    }
}

fn plural(n: u64, word: &str) -> String {
    if n > 1 { format!("{word}s") } else { word.into() }
}

/// Entier avec séparateurs de milliers, puis décimales éventuelles.
const NUM: &str = r"(\d{1,3}(?:[ \u{a0}\u{202f}]\d{3})+|\d+)(?:,(\d+))?";
const S: &str = r"[ \u{a0}\u{202f}]?";

macro_rules! re {
    ($name:ident, $($pattern:tt)+) => {
        static $name: LazyLock<Regex> = LazyLock::new(|| Regex::new(&format!($($pattern)+)).expect("motif valide"));
    };
}
re!(URL, r"https?://\S+");
re!(DATE, r"\b(\d{{1,2}})/(\d{{1,2}})/(\d{{4}})\b");
re!(FIRST, r"\b1er\b|\b1 (janvier|février|mars|avril|mai|juin|juillet|août|septembre|octobre|novembre|décembre)\b");
re!(MONEY, r"([+\-−]?){NUM}{S}(€|\$|£)");
re!(PERCENT, r"([+\-−]?){NUM}{S}%");
re!(CLOCK, r"\b(\d{{1,2}})(?::|{S}h{S})(\d{{2}})(?:{S}min)?\b");
re!(HOURS, r"\b(\d+){S}h\b");
re!(UNIT, r"([+\-−]?){NUM}{S}(°C|km/h|Go|Mo|To|GHz|MHz|Mb/s|kb/s|min|ms|s|j)(?:[^\p{{L}}\d]|$)");
re!(VERSION, r"\b(\d+)\.(\d+)\b");
re!(PLAIN, r"([+\-−]?){NUM}(?:{S}(\p{{L}}+))?");
re!(ACRONYM, r"\b(CPU|GPU|RAM|SSD|FPS|max|min|vs|n°)\b");

re!(SPACES, r"\s+");
re!(LOOSE, r" ([,.])");
re!(REPEATED, r"[,.!?:](?:\s*[,.!?:])+\s*|,\s*");

/// Noms féminins courants dans les réponses de Jarvis, pour dire « une » et non « un ».
const FEMININE: &[&str] = &[
    "commande", "commandes", "opération", "opérations", "partie", "parties", "minute", "minutes", "seconde", "secondes", "heure", "heures", "vente", "ventes",
    "nouvelle", "nouvelles", "autre", "dépense", "dépenses", "visite", "visites", "semaine", "semaines", "année", "années", "réunion", "application",
    "applications", "journée", "fois", "notification",
];

fn money(c: &Captures) -> String {
    let n = digits(&c[2]);
    let cents = c.get(3).map(|d| format!("{:0<2}", d.as_str())).and_then(|d| d.get(..2).and_then(|d| d.parse::<u64>().ok())).unwrap_or(0);
    let unit = match &c[4] {
        "$" => "dollar",
        "£" => "livre",
        _ => "euro",
    };
    let s = sign(&c[1]);
    if n == 0 && cents > 0 {
        return format!("{s}{} {}", number(cents), plural(cents, "centime"));
    }
    let of = if n >= 1_000_000 && n % 1_000_000 == 0 { if unit == "euro" { "d'" } else { "de " } } else { "" };
    let main = if unit == "livre" { feminine(number(n)) } else { number(n) };
    let tail = if cents > 0 { format!(" {}", number(cents)) } else { String::new() };
    format!("{s}{main} {of}{}{tail}", plural(n, unit))
}

fn decimal(c: &Captures) -> String {
    let int = number(digits(&c[2]));
    match c.get(3).map(|d| d.as_str().trim_end_matches('0')).filter(|d| !d.is_empty()) {
        Some(d) => format!("{}{int} virgule {}", sign(&c[1]), decimals(d)),
        None => format!("{}{int}", sign(&c[1])),
    }
}

fn hours(n: u64) -> String {
    format!("{} {}", feminine(number(n)), plural(n, "heure"))
}

pub fn spoken(text: &str) -> String {
    let t = URL.replace_all(text, "");
    let t = DATE.replace_all(&t, |c: &Captures| {
        let m = c[2].parse::<usize>().ok().and_then(|m| super::super::intent::MONTH_LABELS.get(m.wrapping_sub(1)).copied());
        m.map(|m| format!("{} {m} {}", digits(&c[1]), &c[3])).unwrap_or_else(|| c[0].to_string())
    });
    let t = FIRST.replace_all(&t, |c: &Captures| c.get(1).map(|m| format!("premier {}", m.as_str())).unwrap_or_else(|| "premier".into()));
    let t = MONEY.replace_all(&t, money);
    let t = PERCENT.replace_all(&t, |c: &Captures| format!("{} pour cent", decimal(c)));
    let t = CLOCK.replace_all(&t, |c: &Captures| {
        let m = digits(&c[2]);
        if m == 0 { hours(digits(&c[1])) } else { format!("{} {}", hours(digits(&c[1])), number(m)) }
    });
    let t = HOURS.replace_all(&t, |c: &Captures| hours(digits(&c[1])));
    let t = UNIT.replace_all(&t, |c: &Captures| {
        let n = digits(&c[2]);
        let word = match &c[4] {
            "°C" => plural(n, "degré"),
            "km/h" => format!("{} heure", plural(n, "kilomètre")),
            "Go" => plural(n, "gigaoctet"),
            "Mo" => plural(n, "mégaoctet"),
            "To" => plural(n, "téraoctet"),
            "GHz" => "gigahertz".into(),
            "MHz" => "mégahertz".into(),
            "Mb/s" => "mégabits par seconde".into(),
            "kb/s" => "kilobits par seconde".into(),
            "min" => plural(n, "minute"),
            "ms" => plural(n, "milliseconde"),
            "s" => plural(n, "seconde"),
            _ => plural(n, "jour"),
        };
        let value = if matches!(&c[4], "min" | "ms" | "s") { feminine(decimal(c)) } else { decimal(c) };
        // Le caractère qui suit l'unité a été lu avec elle : on le remet.
        let next = c[0].chars().last().filter(|x| !x.is_alphanumeric()).map(String::from).unwrap_or_default();
        format!("{value} {word}{next}")
    });
    let t = VERSION.replace_all(&t, |c: &Captures| format!("{} point {}", number(digits(&c[1])), number(digits(&c[2]))));
    let t = PLAIN.replace_all(&t, |c: &Captures| {
        let next = c.get(4).map(|w| w.as_str()).unwrap_or("");
        let n = decimal(c);
        let n = if c.get(3).is_none() && FEMININE.contains(&next.to_lowercase().as_str()) { feminine(n) } else { n };
        if next.is_empty() { n } else { format!("{n} {next}") }
    });
    let t = ACRONYM.replace_all(&t, |c: &Captures| {
        match &c[1] {
            "CPU" => "processeur",
            "GPU" => "carte graphique",
            "RAM" => "mémoire vive",
            "SSD" => "disque",
            "FPS" => "images par seconde",
            "max" => "maximum",
            "min" => "minimum",
            "vs" => "contre",
            _ => "numéro",
        }
        .to_string()
    });
    let mut out = String::with_capacity(t.len());
    for c in t.chars() {
        match c {
            '«' | '»' | '"' | '*' | '_' | '`' | '#' | '•' | '“' | '”' => out.push(' '),
            '(' | ')' | ';' | '–' | '—' => out.push(','),
            '…' => out.push('.'),
            '\u{a0}' | '\u{202f}' => out.push(' '),
            '’' => out.push('\''),
            c => out.push(c),
        }
    }
    // Ponctuation et espaces en double, laissés par les remplacements.
    let out = SPACES.replace_all(&out, " ");
    let out = LOOSE.replace_all(&out, "$1");
    let out = REPEATED.replace_all(&out, |c: &Captures| {
        // Entre deux signes, le plus fort l'emporte.
        c[0].chars().filter(|x| !x.is_whitespace()).max_by_key(|x| ".!?:".contains(*x)).map(|x| format!("{x} ")).unwrap_or_default()
    });
    out.trim_matches(|c: char| c.is_whitespace() || c == ',').to_string()
}

/// Texte pour le modèle v4, qui lit lui-même chiffres et symboles : on ne retire que ce qui ne se dit pas.
/// Les crochets d'un libellé deviennent des virgules, pour ne pas passer pour une indication de jeu.
pub fn plain(text: &str) -> String {
    let t = URL.replace_all(text, "");
    let mut flat = String::with_capacity(t.len());
    for c in t.chars() {
        match c {
            '*' | '_' | '`' | '#' | '•' | '\u{a0}' | '\u{202f}' => flat.push(' '),
            '[' | ']' | '(' | ')' | '{' | '}' | '<' | '>' | '|' => flat.push_str(", "),
            c => flat.push(c),
        }
    }
    let t = flat;
    let t = SPACES.replace_all(&t, " ");
    let t = LOOSE.replace_all(&t, "$1");
    // « Titre,, suite » : une seule virgule.
    let mut out = String::with_capacity(t.len());
    for c in t.chars() {
        if !(c == ',' && out.trim_end().ends_with(',')) {
            out.push(c);
        }
    }
    out.trim_matches(|c: char| c.is_whitespace() || c == ',').to_string()
}

/// Phrases à dire l'une après l'autre : la première part sans attendre la suite.
pub fn sentences(text: &str) -> Vec<String> {
    const LONG: usize = 180;
    let mut out: Vec<String> = vec![];
    let mut cur = String::new();
    let chars: Vec<char> = text.chars().collect();
    for (i, &c) in chars.iter().enumerate() {
        if c == '\n' {
            out.push(std::mem::take(&mut cur));
            continue;
        }
        cur.push(c);
        let end = chars.get(i + 1).map(|n| n.is_whitespace()).unwrap_or(true);
        if end && (matches!(c, '.' | '!' | '?') || (cur.chars().count() > LONG && matches!(c, ',' | ':'))) {
            out.push(std::mem::take(&mut cur));
        }
    }
    out.push(cur);
    out.iter().map(|s| s.trim().to_string()).filter(|s| s.chars().any(char::is_alphanumeric)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_numbers() {
        for (n, w) in [
            (0, "zéro"), (17, "dix-sept"), (21, "vingt et un"), (70, "soixante-dix"), (71, "soixante et onze"), (77, "soixante-dix-sept"), (80, "quatre-vingts"),
            (81, "quatre-vingt-un"), (91, "quatre-vingt-onze"), (99, "quatre-vingt-dix-neuf"), (100, "cent"), (200, "deux cents"), (201, "deux cent un"),
            (1000, "mille"), (1240, "mille deux cent quarante"), (2026, "deux mille vingt-six"), (3000, "trois mille"), (80_000, "quatre-vingt mille"), (200_000, "deux cent mille"),
            (3_300, "trois mille trois cents"), (13_420, "treize mille quatre cent vingt"), (1_000_000, "un million"), (2_500_000, "deux millions cinq cent mille"),
        ] {
            assert_eq!(number(n), w);
        }
    }

    #[test]
    fn speaks_like_a_person() {
        for (t, w) in [
            ("1\u{a0}240,50\u{a0}€ ce mois-ci", "mille deux cent quarante euros cinquante ce mois-ci"),
            ("+24,50 € (+49,0 %)", "plus vingt-quatre euros cinquante, plus quarante-neuf pour cent"),
            ("0,50 €, 1 € et 1\u{202f}000\u{202f}000 €", "cinquante centimes, un euro et un million d'euros"),
            ("-12,4 % ; 0,05 %", "moins douze virgule quatre pour cent, zéro virgule zéro cinq pour cent"),
            ("à 14:05, puis 21:00", "à quatorze heures cinq, puis vingt et une heures"),
            ("Vous avez joué 1 h 24.", "Vous avez joué une heure vingt-quatre."),
            ("48 °C, 3,1 Go sur 7,8 Go", "quarante-huit degrés, trois virgule un gigaoctets sur sept virgule huit gigaoctets"),
            ("45 min.", "quarante-cinq minutes."),
            ("1 commande et 21 parties", "une commande et vingt et une parties"),
            ("1 budget", "un budget"),
            ("le 1 décembre et le 22 décembre 2026", "le premier décembre et le vingt-deux décembre deux mille vingt-six"),
            ("le 03/12/2026", "le trois décembre deux mille vingt-six"),
            ("« Version 5.5 » du PC", "Version cinq point cinq du PC"),
            ("Voir https://exemple.fr/a.", "Voir"),
            ("« Restaurants »\u{a0}: dépassé…", "Restaurants : dépassé."),
        ] {
            assert_eq!(spoken(t), w, "{t}");
        }
        assert!(!spoken("Processeur à 12 %, 3 500 tours, RTX 4060 Ti, 90 j, 2 s").chars().any(|c| c.is_ascii_digit() || c == '%'));
    }

    #[test]
    fn keeps_figures_for_v4() {
        assert_eq!(plain("1\u{a0}240,50\u{a0}€ le 21/12, voir https://exemple.fr/a."), "1 240,50 € le 21/12, voir");
        // Un libellé ne peut pas glisser une indication de jeu.
        assert_eq!(plain("Dîner [shouting] chez Sam (20 h)"), "Dîner, shouting, chez Sam, 20 h");
        assert!(!plain("[gunshot] x").contains('['));
    }

    #[test]
    fn splits_sentences() {
        assert_eq!(sentences("Bonjour. Tout va bien ! Et vous ?\nÀ surveiller : rien."), ["Bonjour.", "Tout va bien !", "Et vous ?", "À surveiller : rien."]);
        let long = format!("{}, {}, fin", "mot ".repeat(50).trim(), "mot ".repeat(10).trim());
        assert_eq!(sentences(&long).len(), 2);
        assert!(sentences(" . \n").is_empty());
    }
}
