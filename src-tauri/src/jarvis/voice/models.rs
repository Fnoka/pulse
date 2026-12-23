//! Téléchargement du modèle de reconnaissance vocale, une seule fois et avec accord. Fichiers vérifiés par empreinte.
use crate::error::{AppError, AppResult};
use sha2::{Digest, Sha256};
use std::io::Write;
use std::path::{Path, PathBuf};

const BASE: &str = "https://github.com/k2-fsa/sherpa-onnx/releases/download";

pub struct Model {
    pub folder: &'static str,
    path: &'static str,
    sha256: &'static str,
    pub bytes: u64,
    /// Fichiers indispensables, pour savoir si l'installation est complète.
    files: &'static [&'static str],
}

/// Reconnaissance vocale : NVIDIA Parakeet v3, 25 langues dont le français (CC-BY 4.0).
pub const EARS: Model = Model {
    folder: "sherpa-onnx-nemo-parakeet-tdt-0.6b-v3-int8",
    path: "asr-models",
    sha256: "a2bc508667e1016024d4a335627c1f3d866a0b9e70a2279fed299b18e756e3d1",
    bytes: 488_251_891,
    files: &["encoder.int8.onnx", "decoder.int8.onnx", "joiner.int8.onnx", "tokens.txt"],
};
/// Voix de synthèse des essais : elle parle, la reconnaissance réécoute. N'est plus installée depuis la 1.1.
#[cfg(test)]
pub const MOUTH: Model = Model {
    folder: "sherpa-onnx-supertonic-3-tts-int8-2026-05-11",
    path: "tts-models",
    sha256: "82fa96f91c4ef8abaae3a14a3f4153facf88bed821d1f7331cec2700f432c427",
    bytes: 128_774_318,
    files: &[
        "duration_predictor.int8.onnx", "text_encoder.int8.onnx", "vector_estimator.int8.onnx", "vocoder.int8.onnx", "tts.json", "unicode_indexer.bin", "voice.bin",
    ],
};

/// Ancienne voix locale, à effacer du disque.
pub const RETIRED: &str = "sherpa-onnx-supertonic-3-tts-int8-2026-05-11";

impl Model {
    pub fn dir(&self, root: &Path) -> PathBuf {
        root.join(self.folder)
    }
    pub fn installed(&self, root: &Path) -> bool {
        self.files.iter().all(|f| self.dir(root).join(f).is_file())
    }
    pub fn file(&self, root: &Path, name: &str) -> Option<String> {
        Some(self.dir(root).join(name).to_string_lossy().into_owned())
    }

    /// Télécharge, vérifie puis décompresse. `progress` : octets reçus, puis `None` pendant l'installation.
    pub async fn install(&self, root: &Path, mut progress: impl FnMut(Option<u64>)) -> AppResult<()> {
        std::fs::create_dir_all(root)?;
        let archive = root.join(format!("{}.part", self.folder));
        let result = self.fetch(&archive, &mut progress).await;
        if let Err(e) = result {
            let _ = std::fs::remove_file(&archive);
            return Err(e);
        }
        progress(None);
        let (root, folder, from) = (root.to_path_buf(), self.folder, archive.clone());
        let done = tauri::async_runtime::spawn_blocking(move || unpack(&from, &root, folder)).await.map_err(|e| AppError::msg(e.to_string()))?;
        let _ = std::fs::remove_file(&archive);
        done
    }

    async fn fetch(&self, to: &Path, progress: &mut impl FnMut(Option<u64>)) -> AppResult<()> {
        let url = format!("{BASE}/{}/{}.tar.bz2", self.path, self.folder);
        let http = reqwest::Client::builder().connect_timeout(std::time::Duration::from_secs(15)).read_timeout(std::time::Duration::from_secs(60)).build()?;
        let mut r = http.get(url).send().await?.error_for_status()?;
        let mut file = std::io::BufWriter::new(std::fs::File::create(to)?);
        let (mut hash, mut got) = (Sha256::new(), 0u64);
        while let Some(chunk) = r.chunk().await? {
            hash.update(&chunk);
            file.write_all(&chunk)?;
            got += chunk.len() as u64;
            progress(Some(got));
        }
        file.flush()?;
        let sum: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
        if sum != self.sha256 {
            return Err(AppError::msg("Le fichier téléchargé est incomplet ou modifié : il a été supprimé. Réessayez."));
        }
        Ok(())
    }
}

/// Décompresse à côté, puis met en place d'un coup : jamais d'installation à moitié faite.
fn unpack(archive: &Path, root: &Path, folder: &str) -> AppResult<()> {
    let tmp = root.join("en-cours");
    let _ = std::fs::remove_dir_all(&tmp);
    let file = std::io::BufReader::new(std::fs::File::open(archive)?);
    tar::Archive::new(bzip2::read::BzDecoder::new(file)).unpack(&tmp)?;
    let target = root.join(folder);
    let _ = std::fs::remove_dir_all(&target);
    std::fs::rename(tmp.join(folder), &target)?;
    // Extraits sonores de démonstration, inutiles ici.
    let _ = std::fs::remove_dir_all(target.join("test_wavs"));
    let _ = std::fs::remove_dir_all(&tmp);
    Ok(())
}
