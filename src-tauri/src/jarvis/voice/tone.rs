//! Intonation de Jarvis : respirations, pauses et ton selon ce qu'il annonce.
//!
//! Le modèle v4 d'ElevenLabs joue des indications entre crochets, en anglais. Les autres modèles
//! les liraient à voix haute : elles ne leur sont jamais envoyées. Les règles suivent le sens de la
//! phrase, sans IA : le texte affiché ne change pas, et les mots prononcés non plus.
use super::spoken::sentences;
use crate::finance::norm;

/// Nombre de façons de dire une même phrase, pour ne pas la répéter à l'identique.
pub const TAKES: usize = 3;
/// Au-delà, une phrase contient une respiration.
const LONG: usize = 85;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Mood {
    Calm,
    /// Mauvaise nouvelle ou refus : plus grave, avec un souffle.
    Worry,
    /// Question : la voix monte.
    Ask,
    /// Bonne nouvelle, politesse.
    Warm,
}

impl Mood {
    fn of(s: &str) -> Self {
        let n = norm(&s.replace('’', "'"));
        let has = |list: &[&str]| list.iter().any(|k| n.contains(k));
        if n.trim_end().ends_with('?') {
            Mood::Ask
        } else if has(&[
            "depass", "debord", "ne reste que", "presque plein", "baiss", "de plus que le mois dernier", "souci", "ne repond pas", "n'arrive pas", "ne trouve", "je n'ai pas", "ne sais pas", "me depasse", "est ferme", "commence bientot",
        ]) {
            Mood::Worry
        } else if has(&["tout va bien", "tranquille", "c'est calme", "rien de prevu", "plaisir", "de rien", "bonjour", "bonsoir", "bravo", "tient bon", "tiennent", "d'epargne"]) {
            Mood::Warm
        } else {
            Mood::Calm
        }
    }

    fn tag(self, take: usize) -> &'static str {
        let list: [&str; TAKES] = match self {
            Mood::Calm => ["[calmly]", "[calmly]", "[softly]"],
            Mood::Worry => ["[sighs] [deep voice]", "[exhales] [concerned]", "[deep voice]"],
            Mood::Ask => ["[curious]", "[high voice]", "[warmly]"],
            Mood::Warm => ["[warmly]", "[happy]", "[chuckles] [warmly]"],
        };
        list[take % TAKES]
    }
}

/// Coupe une longue phrase à sa virgule ou à son « et » le plus proche du milieu.
fn breathe(s: &str) -> String {
    let c: Vec<char> = s.chars().collect();
    if c.len() < LONG {
        return s.to_string();
    }
    let ok = c.len() * 3 / 10..c.len() * 3 / 4;
    let cut = ok
        .filter(|&i| {
            // Une virgule suivie d'une espace n'est jamais celle d'un nombre.
            (c[i] == ',' && c.get(i + 1) == Some(&' ')) || (c[i] == ' ' && [" et ", " mais ", " puis "].iter().any(|k| c[i..].starts_with(&k.chars().collect::<Vec<_>>())))
        })
        .min_by_key(|&i| i.abs_diff(c.len() / 2));
    match cut {
        Some(i) => {
            let at = if c[i] == ',' { i + 1 } else { i };
            format!("{} [inhales]{}", c[..at].iter().collect::<String>(), c[at..].iter().collect::<String>())
        }
        None => s.to_string(),
    }
}

/// Mots réellement prononcés, une fois les indications retirées.
pub fn words(text: &str) -> String {
    let mut out = String::new();
    let mut tag = false;
    for c in text.chars() {
        match c {
            '[' => tag = true,
            ']' => tag = false,
            c if !tag => out.push(c),
            _ => {}
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Ajoute les indications. `take` : quelle façon de le dire.
pub fn direct(text: &str, take: usize) -> String {
    let mut out: Vec<String> = vec![];
    let mut mood = Mood::Calm;
    for (i, s) in sentences(text).iter().enumerate() {
        let next = Mood::of(s);
        let mut line = String::new();
        // Le ton dure jusqu'à la prochaine indication : on ne la répète pas.
        if next != mood {
            let tag = next.tag(take);
            // Un soupir ou un rire fait déjà la pause : les deux ensemble laissent plus de deux secondes de silence.
            if i > 0 && !["[sighs]", "[exhales]", "[chuckles]"].iter().any(|b| tag.starts_with(b)) {
                line += "[short pause] ";
            }
            line += tag;
            line.push(' ');
        } else if i > 0 && out.last().map(|l| l.chars().count() > 45).unwrap_or(false) {
            line += "[inhales] ";
        }
        mood = next;
        out.push(line + &breathe(s));
    }
    out.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn follows_the_meaning() {
        for (said, want) in [
            // Le ton change avec le propos, une seule fois.
            ("74,50 €. Le budget est dépassé de 14,50 €.", "74,50 €. [sighs] [deep voice] Le budget est dépassé de 14,50 €."),
            ("25 € en restaurants, hier. Je note ?", "25 € en restaurants, hier. [short pause] [curious] Je note ?"),
            ("Tout va bien, il est tranquille.", "[warmly] Tout va bien, il est tranquille."),
            ("C'est noté.", "C'est noté."),
            // Longue phrase : une respiration, jamais dans un montant.
            (
                "Demain, vous avez le dentiste à 15 h pour 1 240,50 €, puis un dîner avec Sam à 20 h au centre-ville.",
                "Demain, vous avez le dentiste à 15 h pour 1 240,50 €, [inhales] puis un dîner avec Sam à 20 h au centre-ville.",
            ),
        ] {
            assert_eq!(direct(said, 0), want);
        }
        // Une même phrase ne se dit pas toujours pareil.
        assert_ne!(direct("Rien de prévu demain.", 0), direct("Rien de prévu demain.", 1));
        assert_eq!(direct("", 0), "");
    }

    #[test]
    fn never_changes_the_words() {
        for t in [
            "1 240,50 € de ventes et 1 078,59 € de dépenses ce mois-ci. Depuis hier à 18:00, 2 nouvelles commandes. Le budget restaurants est dépassé de 14,50 €.",
            "Vous avez le dentiste demain à 15 h, puis un dîner avec Sam à 20 h, et une autre chose encore plus tard dans la soirée si tout va bien.",
            "Je ne trouve pas « Photoshop » sur ce PC. Je cherche sur internet ?",
            "Tranquille. Tout va bien. Bravo. Et vous ?",
        ] {
            for take in 0..TAKES {
                let d = direct(t, take);
                assert_eq!(words(&d), t, "{d}");
                assert!(d.matches('[').count() <= 2 * sentences(t).len() + 2, "trop d'indications : {d}");
            }
        }
    }
}
