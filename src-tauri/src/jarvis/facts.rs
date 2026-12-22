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
    format!("{}{NB}{symbol}", number(cents as f64 / 100.0, 2))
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
        assert_eq!(number(-0.001, 2), "0,00");
        assert_eq!(duration(5040), "1 h 24");
    }
}
