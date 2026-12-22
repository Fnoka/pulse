//! Corrige les erreurs d'écoute fréquentes : mots de Pulse et noms de jeux connus.
use crate::finance::norm;
use regex::Regex;
use std::sync::LazyLock;

static FIXES: LazyLock<Vec<(Regex, &'static str)>> = LazyLock::new(|| {
    [
        (r"(?i)\bj['’ ]?arvi[es]?\b|\bjarvice\b|\bjervis\b|\bdjarvis\b", "Jarvis"),
        (r"(?i)\b(mes|de mes|des) (stars?|statues|states|statistes)\b", "$1 stats"),
        (r"(?i)\bde mesta(s)?\b", "de mes stats"),
        (r"(?i)\bla tu de\b|\bl['’]acte? (?:u )?de mes\b", "l'actu de mes"),
        (r"(?i)\b(shop(?:py|pi|ee|i)? ?(?:il )?fait|shopi ?faille?|chopi ?fa[iy]e?|shop ?if(?:y|aï)|shoppify)\b", "Shopify"),
        (r"(?i)\bmon p[ée]? s['’]échauffe\b", "mon PC chauffe"),
        (r"(?i)\bpc\b|\bp[ée] ?c[ée]\b", "PC"),
        (r"(?i)\bnerves?\b|\bneufs? de (?:perso|personnage)", "nerfs"),
        (r"(?i)\bbeufs?\b|\bbuffes?\b", "buffs"),
    ]
    .into_iter()
    .map(|(r, to)| (Regex::new(r).expect("motif valide"), to))
    .collect()
});

fn distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.chars().enumerate() {
        let mut prev = row[0];
        row[0] = i + 1;
        for (j, y) in b.iter().enumerate() {
            let cost = prev + usize::from(x != *y);
            prev = row[j + 1];
            row[j + 1] = cost.min(row[j] + 1).min(prev + 1);
        }
    }
    row[b.len()]
}

/// Remplace une suite de mots très proche d'un nom connu (« Marvel Revals » → « Marvel Rivals »).
fn names(text: &str, known: &[String]) -> String {
    let mut words: Vec<String> = text.split(' ').map(String::from).collect();
    for name in known {
        let n = name.split_whitespace().count();
        let target = norm(name);
        // Noms courts : trop de risques de confusion avec un mot courant.
        if target.chars().count() < 7 {
            continue;
        }
        let mut i = 0;
        while i + n <= words.len() {
            let joined = words[i..i + n].join(" ");
            let core = joined.trim_end_matches(|c: char| !c.is_alphanumeric());
            let d = distance(&norm(core), &target);
            if d > 0 && d * 5 <= target.chars().count() {
                let tail = joined[core.len()..].to_string();
                words.splice(i..i + n, [format!("{name}{tail}")]);
            }
            i += 1;
        }
    }
    words.join(" ")
}

pub fn correct(text: &str, known: &[String]) -> String {
    let mut t = text.trim().to_string();
    for (r, to) in FIXES.iter() {
        t = r.replace_all(&t, *to).into_owned();
    }
    let t = names(&t, known);
    let mut c = t.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixes_common_mistakes() {
        let games = ["Marvel Rivals".to_string(), "Hades II".into(), "Apex".into()];
        for (heard, want) in [
            // Erreurs réellement observées lors des essais.
            ("Jarvis, donne-moi l'actu de mes stars.", "Jarvis, donne-moi l'actu de mes stats."),
            ("J'arvi, donne-moi l'actu de Mesta.", "Jarvis, donne-moi l'actu de mes stats."),
            ("Combien de commandes Shop il fait aujourd'hui?", "Combien de commandes Shopify aujourd'hui?"),
            ("Combien de commandes Shopee fait aujourd'hui?", "Combien de commandes Shopify aujourd'hui?"),
            ("Mon p s'échauffe.", "Mon PC chauffe."),
            ("mon pc chauffe?", "Mon PC chauffe?"),
            ("les derniers nerfs de Luna Snow sur Marvel Revals?", "Les derniers nerfs de Luna Snow sur Marvel Rivals?"),
            // Rien à corriger.
            ("Combien j'ai dépensé en restaurant ce mois-ci?", "Combien j'ai dépensé en restaurant ce mois-ci?"),
            ("Quel est l'état des disques ?", "Quel est l'état des disques ?"),
        ] {
            assert_eq!(correct(heard, &games), want);
        }
        assert_eq!(correct("  ", &games), "");
    }
}
