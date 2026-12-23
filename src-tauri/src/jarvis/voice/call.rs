//! L'appel : une conversation à la voix, qui continue jusqu'à ce qu'on raccroche.
//!
//! Le micro reste ouvert. Un détecteur de parole repère chaque phrase ; elle est comprise sur ce PC,
//! puis oubliée. Quand Jarvis parle dans des haut-parleurs, le micro l'entend aussi : on connaît son
//! texte, donc ce qui lui ressemble est écarté. Le reste lui coupe la parole.
use super::heard;
use super::wake::{detector, BLOCK, RATE};
use crate::error::AppResult;
use crate::finance::norm;
use sherpa_onnx::VoiceActivityDetector;
use std::collections::VecDeque;
use std::path::Path;

const fn secs(hundredths: usize) -> usize {
    RATE as usize / 100 * hundredths
}
/// Son gardé avant le début détecté de la parole.
const BEFORE: usize = secs(50);
/// Silences, en plus des 0,35 s du détecteur : on regarde, on répond, ou on laisse finir une phrase en suspens.
const LOOK: usize = secs(10);
const SHORT: usize = secs(40);
const LONG: usize = secs(140);
const LONGEST: usize = secs(2500);
/// Pendant que Jarvis parle : son à examiner, puis son gardé d'un examen à l'autre.
const FIRST_CHECK: usize = secs(110);
const NEXT_CHECK: usize = secs(65);
const KEPT: usize = secs(70);
/// Une voix plus forte que la sienne arrive : on repart juste avant elle, sinon ses premiers mots se perdent dans l'écho.
const RISE: f32 = 1.35;
const LEAD: usize = 7 * BLOCK;
const BURST: usize = secs(75);
/// Une phrase cinq fois moins forte que d'habitude vient d'ailleurs (chanson, télévision, autre pièce).
const FAR: f32 = 0.2;

#[derive(Debug, PartialEq)]
pub enum Step {
    Nothing,
    /// Quelqu'un commence à parler.
    Talking,
    /// Finalement rien d'utile : un bruit, un « euh », ou la voix de Jarvis.
    Silence,
    /// On lui coupe la parole : la suite arrive dans `Said`.
    Interrupt,
    /// « Stop » ou « attends », sans rien d'autre : il se tait, et abandonne la réponse qu'il préparait.
    Hush,
    Said(String),
}

/// Ce que fait Jarvis au moment d'un son.
#[derive(Clone, Copy, Default)]
pub struct Moment<'a> {
    /// Ce qu'il est en train de dire.
    pub script: Option<&'a str>,
    /// Il attend un « oui » ou un « non ».
    pub asking: bool,
}

pub struct Call {
    vad: VoiceActivityDetector,
    before: VecDeque<f32>,
    clip: Vec<f32>,
    talking: bool,
    quiet: usize,
    /// Texte compris pendant le silence en cours.
    draft: Option<String>,
    check: usize,
    /// Texte que Jarvis disait pendant cette phrase, et s'il s'est tu depuis.
    over: Option<String>,
    past: bool,
    /// On lui a coupé la parole.
    cut: bool,
    /// Une voix plus forte que la sienne vient d'arriver.
    burst: bool,
    /// Quelqu'un l'interrompt peut-être : à confirmer.
    doubt: bool,
    /// Le micro entend-il les haut-parleurs ? Blocs où Jarvis parlait, et ceux où une voix y était captée.
    spoke: usize,
    caught: usize,
    /// Niveau de sa voix dans le micro, puis celui des phrases qu'on lui dit : les dernières fois.
    echoes: VecDeque<f32>,
    levels: VecDeque<f32>,
    /// Niveau des trois derniers blocs.
    recent: VecDeque<f32>,
}

fn keep(list: &mut VecDeque<f32>, x: f32, most: usize) {
    list.push_back(x);
    if list.len() > most {
        list.pop_front();
    }
}

fn median(list: &VecDeque<f32>) -> f32 {
    let mut v: Vec<f32> = list.iter().copied().collect();
    v.sort_by(f32::total_cmp);
    v.get(v.len() / 2).copied().unwrap_or(0.0)
}

fn rms(s: &[f32]) -> f32 {
    (s.iter().map(|x| x * x).sum::<f32>() / s.len().max(1) as f32).sqrt()
}

/// Niveau de la voix dans un son : la moyenne de ses moments les plus forts, quelle que soit sa durée.
fn loudness(s: &[f32]) -> f32 {
    let mut v: Vec<f32> = s.chunks(BLOCK).map(rms).collect();
    v.sort_by(|a, b| b.total_cmp(a));
    v.truncate(6);
    v.iter().sum::<f32>() / v.len().max(1) as f32
}

impl Call {
    pub fn new(folder: &Path) -> AppResult<Self> {
        Ok(Call {
            vad: detector(folder)?,
            before: VecDeque::new(),
            clip: vec![],
            talking: false,
            quiet: 0,
            draft: None,
            check: 0,
            over: None,
            past: false,
            cut: false,
            burst: false,
            doubt: false,
            spoke: 0,
            caught: 0,
            echoes: VecDeque::new(),
            levels: VecDeque::new(),
            recent: VecDeque::new(),
        })
    }

    /// Oublie la phrase en cours.
    fn clear(&mut self) {
        self.clip = vec![];
        (self.quiet, self.draft, self.over) = (0, None, None);
        (self.talking, self.past, self.cut, self.burst, self.doubt) = (false, false, false, false, false);
    }

    /// Micro coupé, ou pris par autre chose : rien de ce qui a été entendu n'est gardé.
    pub fn reset(&mut self) {
        self.vad.reset();
        self.vad.clear();
        self.before.clear();
        self.clear();
    }

    /// Jarvis parle dans des haut-parleurs. Au casque, le micro ne capte rien pendant qu'il parle.
    fn echo(&self) -> bool {
        self.spoke >= 15 && self.caught * 2 > self.spoke && !self.echoes.is_empty()
    }

    fn last(&mut self, len: usize) {
        let extra = self.clip.len().saturating_sub(len);
        self.clip.drain(..extra);
    }

    /// Avance d'un bloc de son. `hear` : reconnaissance vocale.
    pub fn feed(&mut self, block: &[f32], now: Moment, hear: impl Fn(&[f32]) -> String) -> Step {
        debug_assert!(block.len() <= BLOCK);
        self.vad.accept_waveform(block);
        while !self.vad.is_empty() {
            self.vad.pop();
        }
        let speaking = self.vad.detected();
        keep(&mut self.recent, rms(block), 3);
        if now.script.is_some() && !self.cut {
            self.spoke += 1;
            self.caught += usize::from(speaking);
            // Un casque branché en cours d'appel est remarqué au bout de quelques phrases.
            if self.spoke > 600 {
                (self.spoke, self.caught) = (self.spoke / 2, self.caught / 2);
            }
        }
        if !self.talking {
            self.before.extend(block);
            let extra = self.before.len().saturating_sub(BEFORE);
            self.before.drain(..extra);
            if !speaking {
                return Step::Nothing;
            }
            self.clip = self.before.drain(..).collect();
            self.talking = true;
            self.over = now.script.map(String::from);
            self.check = self.clip.len() + FIRST_CHECK - BEFORE;
            return if now.script.is_some() { Step::Nothing } else { Step::Talking };
        }
        self.clip.extend(block);
        if speaking {
            (self.quiet, self.draft) = (0, None);
        } else {
            self.quiet += block.len();
        }
        match now.script {
            Some(script) if !self.cut => self.listen_over(script, now.asking, hear),
            _ if self.over.is_some() && !self.cut && !self.past => {
                // Jarvis vient de se taire : dans des haut-parleurs, ce qui précède n'est que sa voix.
                self.past = true;
                if self.echo() {
                    self.last(secs(30));
                }
                Step::Talking
            }
            _ => self.listen(now.asking, hear),
        }
    }

    /// Jarvis parle : est-ce lui qu'on entend, ou quelqu'un qui veut l'interrompre ?
    fn listen_over(&mut self, script: &str, asking: bool, hear: impl Fn(&[f32]) -> String) -> Step {
        self.over = Some(script.into());
        let echo = self.echo();
        let mine = median(&self.echoes);
        if echo && !self.burst && self.recent.iter().sum::<f32>() / 3.0 > mine * RISE {
            self.burst = true;
            self.last(LEAD);
            self.check = self.clip.len() + BURST;
        }
        let done = self.quiet >= LOOK;
        if !done && self.clip.len() < self.check {
            return Step::Nothing;
        }
        let text = hear(&self.clip);
        let level = loudness(&self.clip);
        // Dans des haut-parleurs, sa propre voix est parfois mal comprise : il faut aussi que le son soit plus fort qu'elle.
        match interrupts(&text, script, asking, done, !echo || self.burst || level > mine * 1.15) {
            Voice::Likely if echo && !self.doubt && !done => {
                // Un écho mal compris ressemble parfois à quelqu'un d'autre : on réécoute avec un peu plus de son.
                self.doubt = true;
                self.check = self.clip.len() + secs(35);
                return Step::Nothing;
            }
            Voice::Fine => self.doubt = false,
            _ => {
                self.cut = true;
                return Step::Interrupt;
            }
        }
        if !self.burst && is_echo(&text, script) {
            keep(&mut self.echoes, level, 5);
        }
        if done {
            self.clear();
            return Step::Nothing;
        }
        // Les mots à venir seraient noyés dans la voix de Jarvis : on ne garde que la fin.
        self.last(KEPT);
        self.burst = false;
        self.check = self.clip.len() + NEXT_CHECK;
        Step::Nothing
    }

    fn listen(&mut self, asking: bool, hear: impl Fn(&[f32]) -> String) -> Step {
        let late = self.clip.len() >= LONGEST;
        if self.quiet < LOOK && !late {
            return Step::Nothing;
        }
        let level = loudness(&self.clip);
        // Juste la fin de sa voix, qui résonne encore : la reconnaissance y inventerait un mot.
        if self.past && self.echo() && level < median(&self.echoes) * 0.5 {
            self.clear();
            return Step::Silence;
        }
        let text = match &self.draft {
            Some(t) => t.clone(),
            None => {
                let t = hear(&self.clip);
                self.draft = Some(t.clone());
                t
            }
        };
        if !late && self.quiet < if unfinished(&text) { LONG } else { SHORT } {
            return Step::Nothing;
        }
        let (over, cut, echo) = (self.over.take(), self.cut, self.echo());
        self.clear();
        let mut text = heard::after_wake(&text).filter(|t| !t.is_empty()).unwrap_or(text);
        if let Some(script) = over.filter(|_| echo) {
            if is_echo(&text, &script) {
                return Step::Silence;
            }
            text = without_echo(&text, &script);
        }
        if only_stop(&text) {
            // S'il attendait une réponse, « stop » veut dire « non » ; « attends » lui demande de patienter.
            let no = words(&text).iter().any(|w| ["stop", "stoppe", "arrete", "arretez", "arreter"].contains(&w.as_str()));
            return if asking && no { Step::Said("Non.".into()) } else { Step::Hush };
        }
        if cut {
            text = without_stop(&text, asking);
        }
        if !worth(&text, asking) || self.is_far(level) {
            return Step::Silence;
        }
        keep(&mut self.levels, level, 6);
        Step::Said(text)
    }

    /// Voix lointaine ? Comparée au deuxième plus fort niveau récent : un éclat de voix ne fausse pas tout.
    fn is_far(&mut self, level: f32) -> bool {
        let mut v: Vec<f32> = self.levels.iter().copied().collect();
        v.sort_by(|a, b| b.total_cmp(a));
        let far = v.get(1).map(|usual| level < usual * FAR).unwrap_or(false);
        if far {
            // Quelqu'un qui s'est éloigné du micro finit par être entendu.
            self.levels.iter_mut().for_each(|x| *x *= 0.85);
        }
        far
    }
}

// ---------------- Mots ----------------

fn words(t: &str) -> Vec<String> {
    norm(&t.replace(['’', '\''], " ")).split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(String::from).collect()
}

const FILLERS: &[&str] = &["euh", "heu", "hum", "hm", "hmm", "mm", "mmh", "mhm", "ah", "oh", "eh", "he", "hein", "pff", "bah", "ben", "bon", "uh", "um", "aha", /* mots anglais inventés sur un bruit */ "yeah", "thank", "thanks", "you", "so", "vine", "here"];
/// Ce qu'on dit en écoutant, sans vouloir interrompre ni rien demander.
const NODS: &[&str] = &["ok", "okay", "oui", "ouais", "ouaip", "d", "accord", "ca", "marche", "super", "cool", "bien", "tres", "parfait", "exact", "voila", "nickel", "genial", "je", "vois", "c", "est", "note", "compris", "entendu", "top", "alors"];
/// Ce qui fait taire Jarvis à coup sûr. « Atten » : « attends », souvent entendu ainsi.
const STOPS: &[&str] = &["stop", "stoppe", "attends", "attendez", "attend", "atten", "attent", "arrete", "arretez", "arreter", "chut", "silence", "tais", "taisez", "suffit", "jarvis", "pardon"];
/// Petits mots courants : ils ne disent pas qui parle, et la reconnaissance en invente quand elle entend mal.
const SMALL: &[&str] = &[
    "a", "ai", "as", "au", "aussi", "aux", "avec", "bien", "c", "ce", "cet", "cette", "comme", "d", "dans", "de", "des", "donc", "du", "elle", "en", "encore", "est", "et", "ete", "etre", "fait", "il", "ils", "j", "je", "l", "la", "le", "les", "leur", "m", "ma", "mais", "mes", "moins", "mon",
    "n", "ne", "nous", "on", "ont", "ou", "par", "pas", "peu", "plus", "pour", "puis", "qu", "quand", "que", "qui", "s", "sa", "se", "ses", "si", "son", "sont", "sur", "t", "ta", "tes", "ton", "tous", "tout", "tres", "tu", "un", "une", "va", "vous", "y",
];
const NUMBERS: &[&str] = &[
    "zero", "deux", "trois", "quatre", "cinq", "six", "sept", "huit", "neuf", "dix", "onze", "douze", "treize", "quatorze", "quinze", "seize", "vingt", "vingts", "trente", "quarante", "cinquante", "soixante", "cent", "cents", "mille", "virgule", "euro", "euros",
    "centimes", "pourcent", "degre", "degres", "heure", "heures", "h", "minute", "minutes",
];

/// Mot qui demande le silence.
fn stops(w: &str) -> bool {
    STOPS.contains(&w) && w != "jarvis"
}

/// « Attends, stop. » : seulement le silence. « Arrête la musique » est un ordre.
fn only_stop(text: &str) -> bool {
    let w = words(text);
    let small = |x: &String| stops(x) || x.chars().count() <= 4 || FILLERS.contains(&x.as_str()) || NODS.contains(&x.as_str()) || SMALL.contains(&x.as_str());
    w.len() <= 5 && w.iter().any(|x| stops(x) && x != "pardon") && w.iter().all(small)
}

fn like(a: &str, b: &str) -> bool {
    a == b || {
        let long = a.chars().count().max(b.chars().count());
        long >= 4 && heard::distance(a, b) * 5 <= long * 2
    }
}

/// Mots qui comptent, et ceux qui ne viennent pas du texte de Jarvis. Nombres et mots de liaison sont mis à part.
fn foreign(text: &str, script: &str) -> (usize, usize) {
    let known = words(script);
    let list: Vec<String> = words(text).into_iter().filter(|w| !SMALL.contains(&w.as_str()) && !NUMBERS.contains(&w.as_str()) && !FILLERS.contains(&w.as_str()) && !w.chars().any(|c| c.is_ascii_digit())).collect();
    // Les mots de deux lettres sont trop souvent mal compris pour prouver quoi que ce soit.
    let other = list.iter().filter(|w| w.len() > 2 && !known.iter().any(|k| like(w, k))).count();
    (other, list.len())
}

/// Est-ce la voix de Jarvis, revenue par les haut-parleurs ? Quelques mots mal compris sont tolérés.
fn is_echo(text: &str, script: &str) -> bool {
    let (known, heard) = (words(script), words(text));
    // « Oui », « non » ou « stop » ne sont jamais de lui, sauf si son texte les contient.
    if heard.is_empty() || heard.iter().any(|w| (STOPS.contains(&w.as_str()) || ["oui", "ouais", "non", "ok", "okay"].contains(&w.as_str())) && !known.contains(w)) {
        return false;
    }
    let (other, all) = foreign(text, script);
    let sure = heard.iter().any(|w| w.chars().count() >= 6 && known.iter().any(|k| like(w, k)));
    other * 4 <= all || (other == 1 && all <= 3 && sure)
}

/// Quelqu'un veut-il prendre la parole pendant que Jarvis parle ?
#[derive(Clone, Copy, Debug, PartialEq)]
enum Voice {
    /// Non : c'est Jarvis, ou quelqu'un qui acquiesce.
    Fine,
    /// Sans doute : des mots qui ne sont pas de lui.
    Likely,
    /// « Stop », « attends » : aucun doute.
    Sure,
}

/// `done` : la phrase est finie ; `louder` : c'est plus fort que la voix de Jarvis.
fn interrupts(text: &str, script: &str, asking: bool, done: bool, louder: bool) -> Voice {
    let known = words(script);
    let mut heard = words(text);
    let new = |list: &[&str]| heard.iter().any(|w| list.contains(&w.as_str()) && !known.iter().any(|k| like(w, k)));
    if new(STOPS) {
        return Voice::Sure;
    }
    if !louder {
        return Voice::Fine;
    }
    if new(&["non"]) || (asking && new(&["oui", "ouais", "vas", "ok", "okay", "accord"])) {
        return Voice::Likely;
    }
    if !done {
        // Le dernier mot est coupé en plein milieu : il est souvent mal compris.
        heard.pop();
    }
    if heard.iter().all(|w| NODS.contains(&w.as_str()) || FILLERS.contains(&w.as_str())) {
        return Voice::Fine;
    }
    let (other, all) = foreign(&heard.join(" "), script);
    if other >= 2 && other * 2 >= all { Voice::Likely } else { Voice::Fine }
}

/// Retire du début les mots de Jarvis, jusqu'au premier qui n'est pas de lui.
fn without_echo(text: &str, script: &str) -> String {
    let known = words(script);
    let mine = |w: &str| words(w).iter().all(|x| FILLERS.contains(&x.as_str()) || NUMBERS.contains(&x.as_str()) || x.chars().any(|c| c.is_ascii_digit()) || known.iter().any(|k| like(x, k)));
    let list: Vec<&str> = text.split_whitespace().collect();
    let from = list.iter().position(|w| !mine(w)).unwrap_or(list.len());
    list[from..].join(" ")
}

/// « Attends, stop. » a fait son effet : seul ce qui suit est une demande.
fn without_stop(text: &str, asking: bool) -> String {
    let skip = |w: &str| words(w).iter().all(|x| stops(x) || FILLERS.contains(&x.as_str()) || (!asking && ["ok", "okay", "toi", "vous", "deux", "secondes", "seconde", "une"].contains(&x.as_str())));
    let list: Vec<&str> = text.split_whitespace().collect();
    let from = list.iter().position(|w| !skip(w)).unwrap_or(list.len());
    // « Arrête la musique » reste un ordre.
    if from > 0 && from < list.len() && words(list[from]).first().map(|w| SMALL.contains(&w.as_str())).unwrap_or(false) {
        return text.to_string();
    }
    list[from..].join(" ")
}

/// La phrase mérite-t-elle une réponse ? « Euh » ou « OK, super » n'en attendent pas.
fn worth(text: &str, asking: bool) -> bool {
    let w = words(text);
    let filler = |x: &String| FILLERS.contains(&x.as_str());
    if w.iter().all(|x| filler(x) && !(asking && x == "bon")) {
        return false;
    }
    if asking {
        return true;
    }
    !only_stop(text) && !w.iter().all(|x| filler(x) || NODS.contains(&x.as_str()))
}

/// Phrase laissée en suspens (« combien j'ai dépensé en… ») : on laisse le temps de finir.
fn unfinished(text: &str) -> bool {
    const OPEN: &[&str] = &[
        "et", "ou", "mais", "donc", "alors", "car", "parce", "que", "qu", "qui", "quoi", "si", "comme", "de", "du", "des", "d", "la", "le", "les", "l", "un", "une", "mon", "ma", "mes", "ton", "ta", "tes", "son", "sa", "ses", "ce", "cette", "ces", "pour", "par", "sur", "sous", "dans",
        "en", "a", "au", "aux", "avec", "sans", "entre", "vers", "est", "ai", "j", "je", "c", "combien", "jarvis", "euh", "heu", "genre", "ajoute", "mets", "supprime", "annule", "lance", "ouvre", "enleve", "retire", "decale", "deplace", "peux", "voudrais", "veux", "aimerais",
    ];
    let t = text.trim_end();
    if t.ends_with(',') || t.ends_with('…') || t.ends_with("...") {
        return true;
    }
    // « C'est quoi ? » est une vraie question, « combien ? » aussi.
    let w = words(t);
    !t.ends_with('?') && w.last().map(|l| OPEN.contains(&l.as_str())).unwrap_or(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCRIPT: &str = "Vous avez dépensé 74,50 € en restaurants ce mois-ci, soit 14,50 € de plus que le mois dernier.";

    fn fine(text: &str, script: &str, asking: bool, done: bool, louder: bool) -> bool {
        interrupts(text, script, asking, done, louder) == Voice::Fine
    }

    #[test]
    fn knows_its_own_voice() {
        for t in ["Vous avez dépensé 74 euros 50 en restaurants.", "En restaurant ce mois-ci, soit quatorze", "Avait dépensé", "de plus que le mois dernier", "Dépenser 74,50 euros en restaurants, ce moi ci"] {
            assert!(is_echo(t, SCRIPT) && fine(t, SCRIPT, false, true, true), "{t}");
        }
        for t in ["Attends.", "Atten stop.", "Stop, stop.", "Non, je voulais dire en transport.", "Jarvis ?", "Et le pétrole, il a monté ?", "dépensé 74 euros Attends attends"] {
            assert!(!fine(t, SCRIPT, false, true, true), "{t}");
        }
        // On acquiesce sans l'interrompre ; mais « oui » répond à sa question.
        for t in ["Oui.", "OK, d'accord.", "Ouais ouais", "Hum.", ""] {
            assert!(fine(t, SCRIPT, false, true, true), "{t}");
        }
        assert!(!fine("Oui.", "25 € en restaurants, hier. Je note ?", true, true, true));
        // Sa propre voix mal comprise : pas plus forte que d'habitude, donc ce n'est personne.
        assert!(fine("Avec some a vingt ours et mimosa", "Un dîner avec Sam à 20 h.", false, true, false));
        assert!(fine("Le processeur est un peu plus de la", "Tout va bien, le processeur est à 12 %.", false, false, true));
        assert!(fine("La carte graphique est assez.", "La carte graphique est à 71 °C.", false, false, true));
        assert!(fine("Maintenant vous avez le dentier", "Demain, vous avez le dentiste à 15 h.", false, false, true));
        assert!(fine("Quelqu'un vous attends à la boutique", "Un point fournisseur vous attend à 14 h.", false, true, false));
        assert!(!is_echo("Oui, note.", "25 € en restaurants, hier. Je note ?") && !is_echo("Oui ajoute-le", "25 € en restaurants, hier. Je l'ajoute ?"));
    }

    #[test]
    fn keeps_what_was_really_said() {
        assert_eq!(without_echo("en restaurants non, plutôt en transports", SCRIPT), "non, plutôt en transports");
        assert_eq!(without_stop("Attends, stop. Combien le mois dernier ?", false), "Combien le mois dernier ?");
        assert_eq!(without_stop("Arrête la musique.", false), "Arrête la musique.");
        assert_eq!(without_stop("Stop.", false), "");
        assert_eq!(without_stop("Atten stop.", false), "");
        for t in ["Atten stop.", "Aton stop.", "Attends, stop, stop.", "Tais-toi.", "Chut !"] {
            assert!(only_stop(t) && !worth(t, false), "{t}");
        }
        for t in ["Arrête la musique.", "Pardon ?", "Jarvis ?", "Stop, et demain ?", "La carte graphique est assez chaude"] {
            assert!(!only_stop(t) && worth(t, false), "{t}");
        }
        assert!(!worth("Euh…", false) && !worth("OK, super.", false) && !worth("Stop.", false) && !worth("", true));
        assert!(worth("Oui.", true) && worth("Ok", true) && worth("Merci.", false) && worth("Jarvis ?", false) && worth("Et demain ?", false));
    }

    #[test]
    fn waits_for_the_end_of_a_sentence() {
        for t in ["Combien j'ai dépensé en", "Ajoute", "Combien j'ai dépensé en…", "Et", "Je voudrais", "Jarvis"] {
            assert!(unfinished(t), "{t}");
        }
        for t in ["Combien j'ai dépensé en restaurants ?", "Oui.", "C'est quoi ?", "Raccroche.", "Musique suivante"] {
            assert!(!unfinished(t), "{t}");
        }
    }
}
