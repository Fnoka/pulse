//! Voix en ligne facultative (ElevenLabs), avec la clé de l'utilisateur. Désactivée par défaut :
//! le texte lu, montants compris, part alors chez ElevenLabs.
use super::audio::Sound;
use crate::{
    error::{AppError, AppResult},
    secrets,
};
use serde::Serialize;
use serde_json::{json, Value};

const SECRET: &str = "elevenlabs.api_key";
pub const URL: &str = "https://api.elevenlabs.io";
const RATE: u32 = 24_000;

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Voice {
    pub id: String,
    pub name: String,
}

pub fn has_key() -> bool {
    matches!(secrets::get(SECRET), Ok(Some(k)) if !k.is_empty())
}
pub fn set_key(key: Option<&str>) -> AppResult<()> {
    match key.map(str::trim) {
        None => secrets::delete(SECRET),
        Some(k) if k.len() < 20 || k.contains(char::is_whitespace) => Err(AppError::msg("Cette clé ElevenLabs n'a pas le bon format.")),
        Some(k) => secrets::set(SECRET, k),
    }
}
pub fn key() -> AppResult<String> {
    secrets::get(SECRET)?.filter(|k| !k.is_empty()).ok_or_else(|| AppError::msg("Aucune clé ElevenLabs enregistrée."))
}

fn http() -> AppResult<reqwest::Client> {
    Ok(reqwest::Client::builder().timeout(std::time::Duration::from_secs(20)).build()?)
}

async fn check(r: reqwest::Response) -> AppResult<reqwest::Response> {
    match r.status().as_u16() {
        200..=299 => Ok(r),
        401 | 403 => Err(AppError::msg("ElevenLabs refuse la clé, ou elle n'a pas les autorisations nécessaires (voix et synthèse vocale).")),
        402 | 429 => Err(AppError::msg("Votre quota ElevenLabs est atteint.")),
        c => Err(AppError::msg(format!("ElevenLabs a renvoyé une erreur ({c})."))),
    }
}

/// Voix disponibles sur le compte. Sert aussi à tester la clé, sans rien dépenser.
pub async fn voices(url: &str, key: &str) -> AppResult<Vec<Voice>> {
    let v: Value = check(http()?.get(format!("{url}/v1/voices")).header("xi-api-key", key).send().await?).await?.json().await?;
    Ok(v["voices"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| Some(Voice { id: v["voice_id"].as_str()?.into(), name: v["name"].as_str()?.into() }))
        .collect())
}

pub async fn say(url: &str, key: &str, voice: &str, text: &str, speed: f32) -> AppResult<Sound> {
    if voice.is_empty() || !voice.chars().all(|c| c.is_ascii_alphanumeric()) {
        return Err(AppError::msg("Choisissez une voix en ligne dans Paramètres, Voix."));
    }
    let r = http()?
        .post(format!("{url}/v1/text-to-speech/{voice}"))
        .query(&[("output_format", "pcm_24000")])
        .header("xi-api-key", key)
        .json(&json!({ "text": text, "model_id": "eleven_multilingual_v2", "voice_settings": { "speed": speed.clamp(0.7, 1.2) } }))
        .send()
        .await?;
    let bytes = check(r).await?.bytes().await?;
    let samples = bytes.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0).collect();
    Ok(Sound { samples, rate: RATE })
}
