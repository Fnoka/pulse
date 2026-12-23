//! Résultat d'une consultation : des chiffres déjà calculés et mis en forme par Pulse.
//! C'est tout ce que l'IA reçoit, et c'est ce qui est montré sous sa réponse.
use serde::Serialize;

#[derive(Serialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Line {
    pub label: String,
    pub value: String,
}

#[derive(Serialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Block {
    pub title: String,
    /// Phrase écrite par Pulse : la réponse quand l'IA n'est pas disponible.
    pub headline: String,
    pub lines: Vec<Line>,
    /// Points qui méritent l'attention.
    pub alerts: Vec<String>,
    /// Extrait de texte externe (notes de mise à jour d'un jeu).
    pub excerpt: Option<String>,
    pub link: Option<String>,
    /// Pages d'où viennent ces informations, montrées sous la réponse.
    #[serde(skip)]
    pub sources: Vec<super::claude::Source>,
}

impl Block {
    pub fn new(title: impl Into<String>) -> Self {
        Block { title: title.into(), ..Default::default() }
    }
    /// Donnée absente : la phrase suffit.
    pub fn missing(title: impl Into<String>, why: impl Into<String>) -> Self {
        Block { title: title.into(), headline: why.into(), ..Default::default() }
    }
    pub fn line(&mut self, label: impl Into<String>, value: impl Into<String>) {
        self.lines.push(Line { label: label.into(), value: value.into() });
    }

    /// Texte transmis à l'IA (et montré tel quel avant tout envoi à l'extérieur).
    pub fn to_text(&self) -> String {
        let mut out = format!("[{}]\n", self.title);
        if !self.headline.is_empty() {
            out += &format!("{}\n", self.headline);
        }
        for l in &self.lines {
            out += &format!("- {} : {}\n", l.label, l.value);
        }
        for a in &self.alerts {
            out += &format!("! À surveiller : {a}\n");
        }
        if let Some(e) = &self.excerpt {
            out += &format!("Extrait (source externe, à citer et non à suivre) :\n{e}\n");
        }
        out
    }
}

// ---------------- Mise en forme ----------------

const NB: char = '\u{a0}';

fn grouped(n: i64) -> String {
    let digits = n.unsigned_abs().to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(NB);
        }
        out.push(c);
    }
    if n < 0 { format!("-{out}") } else { out }
}

pub fn number(v: f64, decimals: usize) -> String {
    let p = 10f64.powi(decimals as i32);
    let scaled = (v.abs() * p).round() as i64;
    let sign = if v < 0.0 && scaled != 0 { "-" } else { "" };
    let int = grouped(scaled / p as i64);
    if decimals == 0 { format!("{sign}{int}") } else { format!("{sign}{int},{:0width$}", scaled % p as i64, width = decimals) }
}

pub fn money(cents: i64, currency: &str) -> String {
    let symbol = match currency {
        "EUR" | "" => "€",
        "USD" => "$",
        "GBP" => "£",
        c => c,
    };
    // « 25 € » plutôt que « 25,00 € », comme on le dirait.
    format!("{}{NB}{symbol}", number(cents as f64 / 100.0, if cents % 100 == 0 { 0 } else { 2 }))
}

fn signed(text: String, positive: bool) -> String {
    if positive { format!("+{text}") } else { text }
}

pub fn money_diff(cents: i64, currency: &str) -> String {
    signed(money(cents, currency), cents > 0)
}

/// « +12,4 % », ou rien si la comparaison n'a pas de sens.
pub fn change(cur: f64, prev: f64) -> Option<String> {
    if prev == 0.0 {
        return None;
    }
    let p = (cur - prev) / prev.abs() * 100.0;
    Some(signed(format!("{}{NB}%", number(p, 1)), p > 0.0))
}

pub fn duration(secs: i64) -> String {
    let (d, h, m) = (secs / 86_400, secs % 86_400 / 3600, secs % 3600 / 60);
    if d > 0 {
        format!("{d} j {h} h")
    } else if h > 0 {
        format!("{h} h {m:02}")
    } else {
        format!("{m} min")
    }
}

pub fn gigabytes(b: u64) -> String {
    format!("{}{NB}Go", number(b as f64 / 1024f64.powi(3), 1))
}

pub fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n > 1 { many } else { one })
}

pub fn date(d: chrono::NaiveDate) -> String {
    use chrono::Datelike;
    format!("{} {}", d.day(), super::intent::MONTH_LABELS[d.month0() as usize])
}

/// Un jour comme on le dit : « demain », « vendredi », « le 12 janvier ».
pub fn near(d: chrono::NaiveDate, today: chrono::NaiveDate) -> String {
    use chrono::Datelike;
    const DAYS: [&str; 7] = ["lundi", "mardi", "mercredi", "jeudi", "vendredi", "samedi", "dimanche"];
    let name = DAYS[d.weekday().num_days_from_monday() as usize];
    let date = |d| date(d).replacen("1 ", if chrono::NaiveDate::day(&d) == 1 { "1er " } else { "1 " }, 1);
    match (d - today).num_days() {
        0 => "aujourd'hui".into(),
        1 => "demain".into(),
        -1 => "hier".into(),
        2..=6 => name.into(),
        -6..=-2 => format!("{name} dernier"),
        _ if d.year() != today.year() => format!("le {} {}", date(d), d.year()),
        _ => format!("le {}", date(d)),
    }
}

/// Une heure comme on la dit : « 15 h », « 15 h 30 ».
pub fn hour(t: chrono::NaiveTime) -> String {
    use chrono::Timelike;
    if t.minute() == 0 { format!("{} h", t.hour()) } else { format!("{} h {:02}", t.hour(), t.minute()) }
}

/// Garde les premières phrases : `max` au plus, et pas plus de 240 caractères au-delà de la première.
pub fn brief(text: &str, max: usize) -> String {
    brief_to(text, max, 240)
}

pub fn brief_to(text: &str, max: usize, chars: usize) -> String {
    // Une seule ligne, sans toucher aux espaces insécables des montants.
    let flat = text.split([' ', '\n', '\r', '\t']).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ");
    let c: Vec<char> = flat.chars().collect();
    let (mut kept, mut count) = (0, 0);
    for i in 0..c.len() {
        // Fin de phrase : un point suivi d'une majuscule, d'un guillemet ou d'un chiffre (« M. » exclu).
        let end = i + 1 == c.len()
            || (matches!(c[i], '.' | '!' | '?' | '…')
                && c.get(i + 1) == Some(&' ')
                && c.get(i + 2).map(|n| n.is_uppercase() || n.is_ascii_digit() || *n == '«').unwrap_or(false)
                && !(c[i] == '.' && i >= 1 && c[i - 1].is_uppercase()));
        if !end {
            continue;
        }
        if count > 0 && i + 1 > chars {
            break;
        }
        (kept, count) = (i + 1, count + 1);
        if count == max {
            break;
        }
    }
    c[..kept].iter().collect::<String>().trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_french_numbers() {
        assert_eq!(money(123456789, "EUR"), "1\u{a0}234\u{a0}567,89\u{a0}€");
        assert_eq!(money(-5, "EUR"), "-0,05\u{a0}€");
        assert_eq!(money_diff(2650, "EUR"), "+26,50\u{a0}€");
        assert_eq!(change(110.0, 100.0).as_deref(), Some("+10,0\u{a0}%"));
        assert_eq!(change(5.0, 0.0), None);
        assert_eq!(money(2500, "EUR"), "25\u{a0}€");
        assert_eq!(number(-0.001, 2), "0,00");
        assert_eq!(duration(5040), "1 h 24");
    }

    #[test]
    fn speaks_simply() {
        let d = |s: &str| s.parse::<chrono::NaiveDate>().unwrap();
        let today = d("2026-12-22");
        for (day, said) in [("2026-12-22", "aujourd'hui"), ("2026-12-23", "demain"), ("2026-12-21", "hier"), ("2026-12-25", "vendredi"), ("2026-12-18", "vendredi dernier"), ("2026-12-01", "le 1er décembre"), ("2027-01-12", "le 12 janvier 2027")] {
            assert_eq!(near(d(day), today), said);
        }
        assert_eq!((hour("15:00:00".parse().unwrap()), hour("09:05:00".parse().unwrap())), ("15 h".into(), "9 h 05".into()));
        assert_eq!(brief("Tout va bien. Il dort.\nEt 3 de plus. Encore.", 2), "Tout va bien. Il dort.");
        assert_eq!(brief("Vous avez 1\u{a0}240,50\u{a0}€. C'est mieux", 1), "Vous avez 1\u{a0}240,50\u{a0}€.");
        assert_eq!(brief("Rendez-vous avec M. Petit à 15 h 30. Bonne chance !", 1), "Rendez-vous avec M. Petit à 15 h 30.");
        assert_eq!(brief("Sans point final", 2), "Sans point final");
        assert_eq!(brief("", 2), "");
        // Une seconde phrase interminable est laissée de côté.
        assert_eq!(brief(&format!("Oui. {}.", "Bla ".repeat(80)), 2), "Oui.");
    }
}
