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

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    /// Répond une fois et renvoie la requête reçue.
    async fn serve(status: &str, body: Vec<u8>) -> (String, tokio::task::JoinHandle<String>) {
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", l.local_addr().unwrap());
        let status = status.to_string();
        let h = tokio::spawn(async move {
            let (mut s, _) = l.accept().await.unwrap();
            let mut buf = vec![0u8; 16_384];
            let mut n = s.read(&mut buf).await.unwrap();
            if buf.starts_with(b"POST") && !buf[..n].ends_with(b"}") {
                n += s.read(&mut buf[n..]).await.unwrap();
            }
            let head = format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
            s.write_all(head.as_bytes()).await.unwrap();
            s.write_all(&body).await.unwrap();
            String::from_utf8_lossy(&buf[..n]).to_string()
        });
        (url, h)
    }

    #[tokio::test]
    async fn talks_to_the_service() {
        let (url, h) = serve("200 OK", br#"{"voices":[{"voice_id":"abc","name":"Essai"},{"name":"incomplet"}]}"#.to_vec()).await;
        assert_eq!(voices(&url, "cle").await.unwrap(), [Voice { id: "abc".into(), name: "Essai".into() }]);
        assert!(h.await.unwrap().contains("xi-api-key: cle"));

        let (url, h) = serve("200 OK", [16384i16.to_le_bytes(), (-32768i16).to_le_bytes()].concat()).await;
        let s = say(&url, "cle", "abc", "bonjour", 2.0).await.unwrap();
        assert_eq!((s.samples, s.rate), (vec![0.5, -1.0], RATE));
        let sent = h.await.unwrap();
        assert!(sent.starts_with("POST /v1/text-to-speech/abc?output_format=pcm_24000") && sent.contains("bonjour") && sent.contains("1.2"), "{sent}");

        let (url, _h) = serve("401 Unauthorized", vec![]).await;
        assert!(say(&url, "cle", "abc", "x", 1.0).await.err().unwrap().to_string().contains("refuse la clé"));
        // Identifiant douteux : rien n'est envoyé.
        assert!(say("http://127.0.0.1:9", "cle", "../autre", "x", 1.0).await.err().unwrap().to_string().contains("Choisissez une voix"));
    }
}
