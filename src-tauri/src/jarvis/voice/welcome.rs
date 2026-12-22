//! Message de bienvenue dit pendant l'animation de lancement.
//! Préparé d'avance pour chaque moment de la journée : au lancement, il suffit de le jouer.
use super::audio::Sound;
use super::Config;
use crate::error::{AppError, AppResult};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

pub const MOMENTS: [&str; 3] = ["Bonjour", "Bon après-midi", "Bonsoir"];

pub fn moment(hour: u32) -> &'static str {
    match hour {
        5..=11 => MOMENTS[0],
        12..=17 => MOMENTS[1],
        _ => MOMENTS[2],
    }
}

pub fn text(moment: &str, name: &str) -> String {
    match name.trim() {
        "" => format!("{moment}, bienvenue."),
        n => format!("{moment} {n}, bienvenue."),
    }
}

/// Un fichier par phrase, voix et vitesse : changer un réglage en crée un nouveau.
pub fn file(folder: &Path, text: &str, c: &Config, online: bool) -> PathBuf {
    let voice = if online { c.online_voice.clone() } else { c.voice.to_string() };
    let hash: String = Sha256::digest(format!("{text}|{voice}|{:.2}", c.speed)).iter().take(12).map(|b| format!("{b:02x}")).collect();
    folder.join(format!("{hash}.pcm"))
}

pub fn save(path: &Path, s: &Sound) -> AppResult<()> {
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d)?;
    }
    let mut out = s.rate.to_le_bytes().to_vec();
    out.extend(s.samples.iter().flat_map(|x| ((x.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes()));
    std::fs::write(path, out)?;
    Ok(())
}

pub fn load(path: &Path) -> AppResult<Sound> {
    let b = std::fs::read(path)?;
    let (head, body) = b.split_at_checked(4).ok_or_else(|| AppError::msg("Fichier incomplet"))?;
    let rate = u32::from_le_bytes([head[0], head[1], head[2], head[3]]);
    if !(8_000..=96_000).contains(&rate) || body.len() < 2_000 {
        return Err(AppError::msg("Fichier incomplet"));
    }
    Ok(Sound { samples: body.chunks_exact(2).map(|x| i16::from_le_bytes([x[0], x[1]]) as f32 / 32768.0).collect(), rate })
}

/// Retire les anciens messages (autre nom, autre voix).
pub fn prune(folder: &Path, keep: &[PathBuf]) {
    for f in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        if f.path().extension().map(|e| e == "pcm").unwrap_or(false) && !keep.contains(&f.path()) {
            let _ = std::fs::remove_file(f.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn greets_at_the_right_time() {
        assert_eq!([4, 5, 11, 12, 17, 18, 23, 0].map(moment), ["Bonsoir", "Bonjour", "Bonjour", "Bon après-midi", "Bon après-midi", "Bonsoir", "Bonsoir", "Bonsoir"]);
        assert_eq!(text("Bonsoir", " Léa "), "Bonsoir Léa, bienvenue.");
        assert_eq!(text("Bonjour", ""), "Bonjour, bienvenue.");
    }

    #[test]
    fn keeps_only_current_messages() {
        let dir = std::env::temp_dir().join(format!("pulse-accueil-{}", uuid::Uuid::new_v4()));
        let c = Config::default();
        let (a, b) = (file(&dir, "Bonjour A", &c, false), file(&dir, "Bonjour B", &c, false));
        assert_ne!(a, b);
        assert_ne!(a, file(&dir, "Bonjour A", &Config { voice: 7, ..c.clone() }, false));
        let s = Sound { samples: vec![0.5; 4000], rate: 44_100 };
        save(&a, &s).unwrap();
        save(&b, &s).unwrap();
        let back = load(&a).unwrap();
        assert!(back.rate == 44_100 && back.samples.len() == 4000 && (back.samples[9] - 0.5).abs() < 1e-3);
        prune(&dir, &[b.clone()]);
        assert!(!a.exists() && b.exists());
        std::fs::write(&b, [1, 2]).unwrap();
        assert!(load(&b).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }
}
