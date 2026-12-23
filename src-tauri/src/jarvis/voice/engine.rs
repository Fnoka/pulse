//! Reconnaissance vocale, sur le processeur uniquement.
use super::audio::Sound;
use super::models::EARS;
#[cfg(test)]
use super::models::MOUTH;
use crate::error::{AppError, AppResult};
use sherpa_onnx::{OfflineRecognizer, OfflineRecognizerConfig};
#[cfg(test)]
use sherpa_onnx::{GenerationConfig, OfflineTts, OfflineTtsConfig};
use std::path::Path;

pub struct Ears(OfflineRecognizer);
/// Voix de synthèse des essais.
#[cfg(test)]
pub struct Mouth(OfflineTts);

/// La moitié des cœurs au plus : le jeu ou l'application en cours garde l'autre.
fn threads() -> i32 {
    std::thread::available_parallelism().map(|n| (n.get() / 2).clamp(1, 4)).unwrap_or(2) as i32
}

impl Ears {
    pub fn load(root: &Path) -> AppResult<Self> {
        if !EARS.installed(root) {
            return Err(AppError::msg("La reconnaissance vocale n'est pas installée."));
        }
        let mut c = OfflineRecognizerConfig::default();
        c.model_config.transducer.encoder = EARS.file(root, "encoder.int8.onnx");
        c.model_config.transducer.decoder = EARS.file(root, "decoder.int8.onnx");
        c.model_config.transducer.joiner = EARS.file(root, "joiner.int8.onnx");
        c.model_config.tokens = EARS.file(root, "tokens.txt");
        c.model_config.model_type = Some("nemo_transducer".into());
        c.model_config.provider = Some("cpu".into());
        c.model_config.num_threads = threads();
        OfflineRecognizer::create(&c).map(Ears).ok_or_else(|| AppError::msg("La reconnaissance vocale n'a pas pu démarrer."))
    }

    pub fn hear(&self, s: &Sound) -> String {
        let stream = self.0.create_stream();
        stream.accept_waveform(s.rate as i32, &s.samples);
        self.0.decode(&stream);
        stream.get_result().map(|r| r.text.trim().to_string()).unwrap_or_default()
    }
}

#[cfg(test)]
impl Mouth {
    pub fn load(root: &Path) -> AppResult<Self> {
        if !MOUTH.installed(root) {
            return Err(AppError::msg("La voix de Jarvis n'est pas installée."));
        }
        let mut c = OfflineTtsConfig::default();
        let s = &mut c.model.supertonic;
        s.duration_predictor = MOUTH.file(root, "duration_predictor.int8.onnx");
        s.text_encoder = MOUTH.file(root, "text_encoder.int8.onnx");
        s.vector_estimator = MOUTH.file(root, "vector_estimator.int8.onnx");
        s.vocoder = MOUTH.file(root, "vocoder.int8.onnx");
        s.tts_json = MOUTH.file(root, "tts.json");
        s.unicode_indexer = MOUTH.file(root, "unicode_indexer.bin");
        s.voice_style = MOUTH.file(root, "voice.bin");
        c.model.provider = Some("cpu".into());
        c.model.num_threads = threads();
        OfflineTts::create(&c).map(Mouth).ok_or_else(|| AppError::msg("La voix de Jarvis n'a pas pu démarrer."))
    }

    /// `text` : déjà écrit en toutes lettres (voir `spoken`).
    pub fn say(&self, text: &str, voice: u8, speed: f32) -> AppResult<Sound> {
        let config = GenerationConfig {
            sid: voice as i32,
            speed,
            num_steps: 8,
            extra: Some([("lang".to_string(), serde_json::json!("fr"))].into()),
            ..Default::default()
        };
        let audio = self.0.generate_with_config(text, &config, None::<fn(&[f32], f32) -> bool>).ok_or_else(|| AppError::msg("La voix n'a pas pu lire ce texte."))?;
        let mut samples = audio.samples().to_vec();
        level(&mut samples);
        Ok(Sound { samples, rate: audio.sample_rate() as u32 })
    }
}

/// Même volume perçu d'une phrase à l'autre.
#[cfg(test)]
fn level(s: &mut [f32]) {
    let rms = (s.iter().map(|x| x * x).sum::<f32>() / s.len().max(1) as f32).sqrt();
    if rms > 1e-4 {
        let gain = (0.09 / rms).min(6.0);
        s.iter_mut().for_each(|x| *x = (*x * gain).clamp(-0.98, 0.98));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::finance::norm;
    use crate::jarvis::voice::{heard, spoken};

    /// « OK Jarvis » avec les vrais modèles : réveil, question comprise, et aucune fausse alerte.
    #[test]
    fn wakes_up() {
        use crate::jarvis::voice::wake::{Step, Wake, BLOCK, RATE};
        let Ok(root) = std::env::var("PULSE_TEST_VOICE") else { return };
        let root = std::path::PathBuf::from(root);
        let (ears, mouth) = (Ears::load(&root).unwrap(), Mouth::load(&root).unwrap());
        let mut wake = Wake::new(&root).unwrap();
        let mut run = |parts: &[(&str, f32)], voice: u8| {
            let mut s = vec![0.0f32; RATE as usize];
            for (text, pause) in parts {
                let v = mouth.say(text, voice, 1.0).unwrap();
                let r = sherpa_onnx::LinearResampler::create(v.rate as i32, RATE as i32).unwrap();
                s.extend(r.resample(&v.samples, true));
                s.extend(vec![0.0; (RATE as f32 * pause) as usize]);
            }
            wake.reset();
            let hear = |x: &[f32]| ears.hear(&Sound { samples: x.to_vec(), rate: RATE });
            s.chunks_exact(BLOCK).map(|b| wake.feed(b, hear)).filter(|x| *x != Step::Nothing).collect::<Vec<_>>()
        };
        let mut good = 0;
        for voice in [2, 4, 6, 7] {
            // D'une traite, puis avec une pause entre l'appel et la question.
            for parts in [&[("OK Jarvis, combien j'ai dépensé en restaurants ce mois-ci ?", 2.0)][..], &[("OK Jarvis.", 1.5), ("Combien j'ai dépensé en restaurants ce mois-ci ?", 2.0)][..]] {
                let r = run(parts, voice);
                println!("voix {voice} -> {r:?}");
                good += usize::from(matches!(&r[..], [Step::Woke, Step::Question(q)] if q.contains("restaurant") && !q.contains("arvi")));
            }
            for t in ["OK, j'arrive dans cinq minutes.", "Au café, j'ai vu Gervais hier soir.", "Hier, j'ai regardé une vidéo sur les marchés, et c'était assez long."] {
                assert_eq!(run(&[(t, 1.5)], voice), [], "fausse alerte : {t}");
            }
        }
        assert!(good >= 6, "réveils réussis : {good} sur 8");
        let alone = (0..3).any(|_| run(&[("OK Jarvis.", 8.0)], 6) == [Step::Woke, Step::GaveUp]);
        assert!(alone, "sans question, l'écoute doit s'arrêter d'elle-même");
    }

    /// Orthographe à laquelle la voix de synthèse des essais lit bien les nombres.
    /// Celle de Jarvis (ElevenLabs) reçoit le français normal.
    fn for_test_voice(text: &str) -> String {
        let t = text.replace("quatre-vingts", "quatrevingt").replace("quatre-vingt-", "quatrevingt ");
        regex::Regex::new(r"\b(dix|vingt|trente|quarante|cinquante)-").unwrap().replace_all(&t, "$1 ").into_owned()
    }

    /// Aller-retour réel, si les modèles sont là : PULSE_TEST_VOICE=<dossier des modèles>.
    /// La voix lit, la reconnaissance réécoute : les chiffres doivent ressortir intacts.
    #[test]
    fn round_trip() {
        let Ok(root) = std::env::var("PULSE_TEST_VOICE") else { return };
        let root = std::path::PathBuf::from(root);
        let (ears, mouth) = (Ears::load(&root).unwrap(), Mouth::load(&root).unwrap());
        for (text, want) in [
            ("Votre boutique a réalisé 1 240,50 € ce mois-ci, en 18 commandes.", &["1240,50", "18 commande"][..]),
            ("Le budget « Restaurants » est dépassé de 14,50 €.", &["14,50"]),
            ("Processeur à 12 %, carte graphique à 48 °C.", &["12", "48"]),
            ("Un point fournisseur vous attend à 14:05.", &["14h05"]),
            ("Vous avez joué 3 h 45 en tout, sur 14 parties.", &["3h45", "14 partie"]),
            ("La dernière opération date du 21 décembre.", &["21 decembre"]),
            ("Soit +24,50 € (+49,0 %) par rapport au mois dernier.", &["24,50", "49"]),
        ] {
            // La voix varie d'une lecture à l'autre : une bonne lecture sur trois suffit.
            let ok = (0..3).any(|_| {
                let mut back = String::new();
                for s in spoken::sentences(text) {
                    back += &heard::correct(&ears.hear(&mouth.say(&for_test_voice(&spoken::spoken(&s)), 6, 1.0).unwrap()), &[]);
                }
                println!("{text}\n   -> {back}");
                let got = norm(&back).replace(['\u{a0}', '\u{202f}'], " ").replace(" h ", "h").replace("€", "").replace(':', "h");
                want.iter().all(|w| got.contains(w))
            });
            assert!(ok, "chiffres perdus : {text}");
        }
        for q in ["Jarvis, donne-moi l'actu de mes stats.", "Combien j'ai dépensé en restaurants ce mois-ci ?", "Combien de commandes Shopify aujourd'hui ?"] {
            let t = std::time::Instant::now();
            let same = |a: &str| norm(a).replace([' ', '?', '.', ','], "").replace("restaurants", "restaurant");
            let ok = (0..3).any(|_| {
                let back = heard::correct(&ears.hear(&mouth.say(&for_test_voice(&spoken::spoken(q)), 7, 1.0).unwrap()), &[]);
                println!("{q} -> {back} ({:?})", t.elapsed());
                same(&back) == same(q)
            });
            assert!(ok, "question mal comprise : {q}");
        }
    }
}
