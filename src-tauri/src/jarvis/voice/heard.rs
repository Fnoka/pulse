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
        (r"(?i)\bcombien (?:est-ce que )?j(?:['’ ]?ai|['’ ]?étais|['’ ]?avais|e) (?:d[ée]s? ?)?(?:pens[ée]e?s?|dispens[ée]s?)\b", "combien j'ai dépensé"),
        (r"(?i)\bpc\b|\bp[ée] ?c[ée]\b", "PC"),
        (r"(?i)\bnerves?\b|\bneufs? de (?:perso|personnage)", "nerfs"),
        (r"(?i)\bbeufs?\b|\bbuffes?\b", "buffs"),
    ]
    .into_iter()
    .map(|(r, to)| (Regex::new(r).expect("motif valide"), to))
    .collect()
});

/// « OK Jarvis », avec les façons dont la reconnaissance l'écrit quand il est dit à la française.
/// Les phrases voisines (« OK, j'arrive », « d'accord, j'avise », « Gervais ») sont exclues.
static WAKE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"\b(?:o\.? ?k\.?|okay|okai|okey?|oki|hoquet|hockey|au quai)[\s,.!?…-]*(?:et )?(?:d?j ?['’]? ?[ae]rvi(?:s|e|es|ce|sse)?|[jd]?j?[ae]rvy|g[ae]rv(?:is?|y|ice|isse)|jarbs?|javis|sharvis|charvis)\b",
    )
    .expect("motif valide")
});

/// Ce qui suit « OK Jarvis », ou `None` s'il n'a pas été dit.
pub fn after_wake(text: &str) -> Option<String> {
    let n = norm(text);
    let m = WAKE.find(&n)?;
    // `norm` garde le nombre de caractères : la position vaut aussi pour le texte d'origine.
    let end = n[..m.end()].chars().count();
    Some(text.chars().skip(end).collect::<String>().trim_start_matches(|c: char| !c.is_alphanumeric()).trim().to_string())
}

pub fn starts_with_ok(text: &str) -> bool {
    let n = norm(text);
    ["ok", "o k", "oki", "hoquet", "au quai"].iter().any(|k| n.trim_start().starts_with(k))
}

/// Nombre de lettres à changer pour passer d'un mot à l'autre.
pub fn distance(a: &str, b: &str) -> usize {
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

/// « 20 et 1 décembre » : vingt et un, écrit en deux fois.
fn numbers(t: &str) -> String {
    static SPLIT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\b([2-6])0 et 1\b").expect("motif valide"));
    SPLIT.replace_all(t, "${1}1").into_owned()
}

pub fn correct(text: &str, known: &[String]) -> String {
    let mut t = text.trim().to_string();
    for (r, to) in FIXES.iter() {
        t = r.replace_all(&t, *to).into_owned();
    }
    let t = names(&numbers(&t), known);
    let mut c = t.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn joins_split_numbers() {
        assert_eq!(correct("la dernière date du 20 et 1 décembre", &[]), "La dernière date du 21 décembre");
        assert_eq!(correct("entre 20 et 12 euros", &[]), "Entre 20 et 12 euros");
    }

    #[test]
    fn recognises_the_wake_phrase() {
        // Transcriptions réellement obtenues lors des essais.
        for (t, rest) in [
            ("Okay Jarvis.", ""),
            ("OK, Jarvis.", ""),
            ("Ok j'arvis, combien j'ai dépensé ce mois-ci ?", "combien j'ai dépensé ce mois-ci ?"),
            ("Ok Gervi, combien j'ai dépensé?", "combien j'ai dépensé?"),
            ("Okay, Jervis.", ""),
            ("au quai, Jarvis. Où en est mon épargne ?", "Où en est mon épargne ?"),
            ("Euh, OK Jarvis, état du PC", "état du PC"),
            ("Ok et Jarvis, quoi de neuf ?", "quoi de neuf ?"),
        ] {
            assert_eq!(after_wake(t).as_deref(), Some(rest), "{t}");
        }
        for t in [
            "Ok j'arrive dans cinq minutes.",
            "Au café, j'ai vu Gervais hier soir.",
            "D'accord, j'avise et je te rappelle.",
            "OK Gervais.",
            "Jarvis est un assistant dans un film.",
            "Ok, ça marche.",
            "Ok et j'arrive.",
            "Je dis j'arrive, j'arrive",
            "",
        ] {
            assert_eq!(after_wake(t), None, "{t}");
        }
        assert!(starts_with_ok("Ok.") && !starts_with_ok("Bonjour"));
    }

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
            ("Jarvis. Je te demande combien j'étais pensé dans toutes les catégories.", "Jarvis. Je te demande combien j'ai dépensé dans toutes les catégories."),
            ("combien j'ai des pensées ce mois-ci ?", "Combien j'ai dépensé ce mois-ci ?"),
            ("combien j'ai dépensé hier ?", "Combien j'ai dépensé hier ?"),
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
