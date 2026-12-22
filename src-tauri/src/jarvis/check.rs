//! Contrôle des chiffres : tout nombre écrit par l'IA doit exister dans les données consultées.

use std::collections::HashSet;

/// Nombre lu dans un texte, avec sa précision (nombre de décimales).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Num {
    value: f64,
    decimals: u32,
}

#[derive(Debug)]
struct Token {
    text: String,
    /// Lectures possibles : « 3 500 » peut être un seul nombre ou deux.
    readings: Vec<Vec<Num>>,
}

fn is_space(c: char) -> bool {
    matches!(c, ' ' | '\u{a0}' | '\u{202f}' | '\u{2009}')
}

fn simple(s: &str) -> Option<Num> {
    let s = match (s.rfind(','), s.rfind('.')) {
        // Les deux séparateurs : le dernier est celui des décimales.
        (Some(c), Some(p)) if c > p => s.replace('.', "").replace(',', "."),
        (Some(_), Some(_)) => s.replace(',', ""),
        _ => s.replace(',', "."),
    };
    let decimals = s.split_once('.').map(|(_, d)| d.len() as u32).unwrap_or(0);
    s.parse().ok().map(|value| Num { value, decimals })
}

fn tokens(text: &str) -> Vec<Token> {
    let c: Vec<char> = text.chars().collect();
    let digit = |i: usize| c.get(i).map(|x| x.is_ascii_digit()).unwrap_or(false);
    let mut out = vec![];
    let mut i = 0;
    while i < c.len() {
        if !c[i].is_ascii_digit() {
            i += 1;
            continue;
        }
        let start = i;
        let mut parts: Vec<String> = vec![String::new()];
        loop {
            let cur = parts.last_mut().unwrap();
            if digit(i) {
                cur.push(c[i]);
                i += 1;
            } else if i < c.len() && matches!(c[i], '.' | ',') && digit(i + 1) {
                cur.push(c[i]);
                i += 1;
            } else if i < c.len()
                && is_space(c[i])
                && digit(i + 1)
                && digit(i + 2)
                && digit(i + 3)
                && !digit(i + 4)
                && !cur.contains(['.', ','])
                && (parts.len() > 1 || parts[0].len() <= 3)
            {
                // Séparateur de milliers : exactement trois chiffres après l'espace.
                parts.push(String::new());
                i += 1;
            } else {
                break;
            }
        }
        let mut readings = vec![];
        if let Some(n) = simple(&parts.concat()) {
            readings.push(vec![n]);
        }
        if parts.len() > 1 {
            readings.push(parts.iter().filter_map(|p| simple(p)).collect());
        }
        out.push(Token { text: c[start..i].iter().collect(), readings });
    }
    out
}

const WORDS: &[(&str, f64)] = &[
    ("trois", 3.0), ("quatre", 4.0), ("cinq", 5.0), ("six", 6.0), ("sept", 7.0), ("huit", 8.0), ("neuf", 9.0), ("dix", 10.0),
    ("onze", 11.0), ("douze", 12.0), ("treize", 13.0), ("quatorze", 14.0), ("quinze", 15.0), ("seize", 16.0), ("vingt", 20.0),
    ("trente", 30.0), ("quarante", 40.0), ("cinquante", 50.0), ("soixante", 60.0), ("cent", 100.0), ("cents", 100.0), ("mille", 1000.0),
];

fn words(text: &str) -> Vec<(String, f64)> {
    let lower = text.to_lowercase();
    let list: Vec<&str> = lower.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    list.iter()
        .enumerate()
        .filter_map(|(i, w)| {
            // « quoi de neuf », « pour cent » : ce ne sont pas des quantités.
            if (*w == "neuf" && i > 0 && list[i - 1] == "de") || (*w == "cent" && i > 0 && list[i - 1] == "pour") {
                return None;
            }
            WORDS.iter().find(|(k, _)| k == w).map(|(k, v)| (k.to_string(), *v))
        })
        .collect()
}

/// Ensemble des nombres autorisés (données consultées, question posée).
#[derive(Default, Clone)]
pub struct Allowed(Vec<f64>);

impl Allowed {
    pub fn add(&mut self, text: &str) {
        for t in tokens(text) {
            self.0.extend(t.readings.iter().flatten().map(|n| n.value));
        }
        self.0.extend(words(text).into_iter().map(|(_, v)| v));
    }

    /// Accepte la valeur exacte ou son arrondi à la précision écrite (« 125 € » pour 124,50 €).
    fn has(&self, n: Num) -> bool {
        let p = 10f64.powi(n.decimals as i32);
        self.0.iter().any(|v| {
            let same = |x: f64| (x / p - n.value).abs() < 1e-6;
            (v - n.value).abs() < 1e-6 || same((v * p).round()) || same((v * p).floor())
        })
    }

    /// Nombres de la réponse introuvables dans les données (vide = réponse valable).
    pub fn unknown(&self, answer: &str) -> Vec<String> {
        let mut seen = HashSet::new();
        // Numéros de liste en début de ligne : « 1. », « 2) ».
        let cleaned: String = answer
            .lines()
            .map(|l| {
                let t = l.trim_start();
                let n = t.chars().take_while(|c| c.is_ascii_digit()).count();
                let rest = &t[n..];
                if (1..=2).contains(&n) && (rest.starts_with(". ") || rest.starts_with(") ")) { &rest[2..] } else { l }
            })
            .collect::<Vec<_>>()
            .join("\n");
        let mut bad: Vec<String> = tokens(&cleaned)
            .into_iter()
            .filter(|t| !t.readings.iter().any(|r| !r.is_empty() && r.iter().all(|n| self.has(*n))))
            .map(|t| t.text)
            .collect();
        bad.extend(words(&cleaned).into_iter().filter(|(_, v)| !self.has(Num { value: *v, decimals: 0 })).map(|(w, _)| w));
        bad.retain(|b| seen.insert(b.clone()));
        bad
    }
}

pub fn has_number(text: &str) -> bool {
    !tokens(text).is_empty() || !words(text).is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unknown(data: &str, answer: &str) -> Vec<String> {
        let mut a = Allowed::default();
        a.add(data);
        a.unknown(answer)
    }

    #[test]
    fn accepts_numbers_from_the_data() {
        let data = "Restaurants : 1\u{a0}234,50 € (mois dernier : 98,00 €, +12,4 %) — 7 opérations, le 22 décembre 2026 à 14:05";
        for ok in [
            "Vous avez dépensé 1 234,50 € en 7 fois.",
            "Environ 1235 €, soit 12 % de plus.",
            "1\u{202f}234,5 € contre 98 €.",
            "Rendez-vous le 22 décembre à 14 h 05.",
            "Sept opérations, voilà qui creuse.",
            "1. 98 €\n2. 7 opérations",
            "Rien de neuf, monsieur.",
        ] {
            assert_eq!(unknown(data, ok), Vec::<String>::new(), "{ok}");
        }
    }

    #[test]
    fn rejects_invented_numbers() {
        let data = "Restaurants : 124,50 € ; mois dernier : 98,00 €";
        assert_eq!(unknown(data, "Vous avez dépensé 142,50 €."), ["142,50"]);
        assert_eq!(unknown(data, "Soit 26,50 € de plus que les 98 € du mois dernier."), ["26,50"]);
        assert_eq!(unknown(data, "Cela fait douze repas."), ["douze"]);
        assert_eq!(unknown(data, "124,5 € et 3 500 €"), ["3 500"]);
        assert_eq!(unknown(data, "120 €"), ["120"], "un arrondi à la dizaine n'est pas dans les données");
    }

    #[test]
    fn reads_ambiguous_groups() {
        // « le 22 100 € » : deux nombres séparés, tous deux connus.
        assert!(unknown("22 décembre : 100 €", "le 22 100 € de plus").is_empty());
        assert_eq!(unknown("22 décembre", "le 22 100 € de plus"), ["22 100"]);
    }
}
