//! La voix de Jarvis : ElevenLabs, avec la clé et la voix de l'utilisateur.
//! Le texte lu, montants compris, part chez ElevenLabs ; la voix de l'utilisateur, jamais.
use super::audio::Sound;
use crate::{
    error::{AppError, AppResult},
    secrets,
};
use regex::Regex;
use serde_json::{json, Value};
use std::sync::LazyLock;

const SECRET: &str = "elevenlabs.api_key";
const URL: &str = "https://api.elevenlabs.io";
pub const RATE: u32 = 24_000;

/// Une seule connexion, gardée ouverte : la réponse suivante part plus vite.
static HTTP: LazyLock<reqwest::Client> = LazyLock::new(|| reqwest::Client::builder().timeout(std::time::Duration::from_secs(20)).build().unwrap_or_default());

pub fn has_key() -> bool {
    matches!(secrets::get(SECRET), Ok(Some(k)) if !k.is_empty())
}
pub fn set_key(key: Option<&str>) -> AppResult<()> {
    match key.map(str::trim) {
        None => secrets::delete(SECRET),
        Some(k) => secrets::set(SECRET, k),
    }
}

pub struct Service {
    url: String,
    key: String,
}

/// Refus d'ElevenLabs, ou service injoignable (statut 0).
#[derive(Debug)]
pub struct Refusal {
    status: u16,
    why: String,
}

impl Refusal {
    fn is(&self, words: &[&str]) -> bool {
        words.iter().any(|w| self.why.contains(w))
    }
}

impl From<Refusal> for AppError {
    fn from(r: Refusal) -> Self {
        AppError::msg(match r.status {
            0 => "ElevenLabs ne répond pas : vérifiez la connexion internet.".to_string(),
            // Les deux s'affichent sur la même page d'ElevenLabs.
            _ if r.is(&["api_key_id_used"]) => "C'est l'identifiant de la clé, pas la clé. La vraie commence par « sk_ » et ne s'affiche qu'à sa création.".into(),
            _ if r.is(&["permission"]) => "Cette clé n'a pas le droit de faire parler une voix. Créez-en une avec l'accès « Text to Speech ».".into(),
            _ if r.is(&["quota", "credit"]) => "Il n'y a plus de crédits ElevenLabs.".into(),
            _ if r.is(&["paid_plan", "free_users"]) => "Votre abonnement ElevenLabs ne permet pas d'utiliser cette voix.".into(),
            _ if r.is(&["voice"]) => "Voix introuvable. Vérifiez l'identifiant ; si elle vient de la bibliothèque ElevenLabs, ajoutez-la d'abord à vos voix.".into(),
            401 | 403 => "ElevenLabs refuse cette clé.".into(),
            _ if r.is(&["api_key", "authentication"]) => "ElevenLabs refuse cette clé.".into(),
            402 => "Votre abonnement ElevenLabs ne permet pas cette demande.".into(),
            429 | 500..=599 => "ElevenLabs est débordé, réessayez dans un instant.".into(),
            c => format!("ElevenLabs a renvoyé une erreur ({c})."),
        })
    }
}

async fn send(r: reqwest::RequestBuilder) -> Result<reqwest::Response, Refusal> {
    let r = r.send().await.map_err(|e| {
        log::warn!("ElevenLabs : {e}");
        Refusal { status: 0, why: String::new() }
    })?;
    if r.status().is_success() {
        return Ok(r);
    }
    let status = r.status().as_u16();
    // Le motif est dans « status », « code », ou directement dans « detail ».
    let d = r.json::<Value>().await.unwrap_or_default()["detail"].take();
    let why = [&d["status"], &d["code"], &d].iter().filter_map(|v| v.as_str()).collect::<Vec<_>>().join(" ").to_lowercase();
    Err(Refusal { status, why })
}

/// Identifiant de voix : 20 lettres et chiffres, seuls ou dans une adresse copiée depuis ElevenLabs.
pub fn voice_id(text: &str) -> Option<String> {
    static ID: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\b[A-Za-z0-9]{20}\b").expect("motif valide"));
    ID.find(text.trim()).map(|m| m.as_str().to_string())
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Style {
    /// Modèle rapide : réponse plus prompte, deux fois moins de crédits, vitesse réglable.
    pub fast: bool,
    pub speed: f32,
}

impl Service {
    pub fn new(key: &str) -> Self {
        #[cfg(feature = "essai")]
        if let Ok(url) = std::env::var("PULSE_VOIX") {
            return Service { url, key: key.trim().into() };
        }
        Service { url: URL.into(), key: key.trim().into() }
    }
    /// Avec la clé rangée dans le coffre-fort de Windows.
    pub fn saved() -> AppResult<Self> {
        let key = secrets::get(SECRET)?.filter(|k| !k.is_empty()).ok_or_else(|| AppError::msg("Ajoutez votre clé ElevenLabs dans Paramètres, Voix."))?;
        Ok(Self::new(&key))
    }

    /// Teste la clé sans rien dépenser. Une clé limitée à la synthèse vocale est valable.
    pub async fn check(&self) -> Result<(), Refusal> {
        match send(HTTP.get(format!("{}/v1/voices", self.url)).header("xi-api-key", &self.key)).await {
            Err(r) if r.is(&["permission"]) => Ok(()),
            r => r.map(|_| ()),
        }
    }

    /// Nom de la voix. `None` : hors du compte, ou clé sans droit de lecture ; seul un essai dira si elle parle.
    pub async fn name(&self, voice: &str) -> Result<Option<String>, Refusal> {
        match send(HTTP.get(format!("{}/v1/voices/{voice}", self.url)).header("xi-api-key", &self.key)).await {
            Ok(r) => Ok(r.json::<Value>().await.ok().and_then(|v| v["name"].as_str().map(String::from))),
            Err(r) if r.is(&["voice", "permission"]) => Ok(None),
            Err(r) => Err(r),
        }
    }

    /// Fait lire un texte. La voix arrive par morceaux, donnés à `each` : on l'entend sans attendre la fin.
    pub async fn say(&self, voice: &str, text: &str, style: Style, mut each: impl FnMut(&[f32])) -> Result<Sound, Refusal> {
        let body = if style.fast {
            json!({ "text": text, "model_id": "eleven_flash_v2_5", "language_code": "fr", "voice_settings": { "speed": style.speed } })
        } else {
            // La vitesse n'existe pas pour ce modèle : il garde le rythme de la voix.
            json!({ "text": text, "model_id": "eleven_v4", "language_code": "fr" })
        };
        let ask = |end: &str| send(HTTP.post(format!("{}/v1/text-to-speech/{voice}{end}", self.url)).query(&[("output_format", "pcm_24000")]).header("xi-api-key", &self.key).json(&body));
        let mut r = match ask("/stream").await {
            // Refus sans rapport avec la clé, la voix ou l'abonnement : on demande le son entier, comme avant.
            Err(e) if matches!(e.status, 400 | 404 | 405 | 422) && !e.is(&["api_key", "authentication", "permission", "quota", "credit", "paid_plan", "free_users", "voice"]) => ask("").await?,
            r => r?,
        };
        let (mut samples, mut rest) = (Vec::<f32>::new(), Vec::<u8>::new());
        while let Some(b) = r.chunk().await.map_err(|_| Refusal { status: 0, why: String::new() })? {
            // Un morceau peut s'arrêter au milieu d'une valeur.
            rest.extend_from_slice(&b);
            let whole = rest.len() / 2 * 2;
            let from = samples.len();
            samples.extend(rest[..whole].chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0));
            rest.drain(..whole);
            each(&samples[from..]);
        }
        Ok(Sound { samples, rate: RATE })
    }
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

    fn at(url: String) -> Service {
        Service { url, key: "cle".into() }
    }
    const CALM: Style = Style { fast: false, speed: 1.0 };

    #[tokio::test]
    async fn talks_to_the_service() {
        let (url, h) = serve("200 OK", br#"{"voice_id":"abc","name":"Essai"}"#.to_vec()).await;
        assert_eq!(at(url).name("abc").await.unwrap().as_deref(), Some("Essai"));
        let sent = h.await.unwrap();
        assert!(sent.starts_with("GET /v1/voices/abc ") && sent.contains("xi-api-key: cle"));

        let pcm = [16384i16.to_le_bytes(), (-32768i16).to_le_bytes()].concat();
        let (url, h) = serve("200 OK", pcm.clone()).await;
        let mut heard = vec![];
        let s = at(url).say("abc", "bonjour", CALM, |x| heard.extend_from_slice(x)).await.unwrap();
        assert_eq!((s.samples, s.rate), (vec![0.5, -1.0], RATE));
        assert_eq!(heard, [0.5, -1.0], "entendu au fur et à mesure");
        let sent = h.await.unwrap();
        assert!(sent.starts_with("POST /v1/text-to-speech/abc/stream?output_format=pcm_24000") && sent.contains("bonjour") && sent.contains("eleven_v4") && !sent.contains("speed"), "{sent}");

        let (url, h) = serve("200 OK", pcm).await;
        at(url).say("abc", "bonjour", Style { fast: true, speed: 1.1 }, |_| {}).await.unwrap();
        let sent = h.await.unwrap();
        assert!(sent.contains("eleven_flash_v2_5") && sent.contains("\"speed\":1.1"), "{sent}");
    }

    /// Un modèle qui ne se lit pas au fil de l'eau : le son entier est demandé à la place.
    #[tokio::test]
    async fn falls_back_to_the_whole_sound() {
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", l.local_addr().unwrap());
        let h = tokio::spawn(async move {
            let mut paths = vec![];
            for (status, body) in [("400 Bad Request", br#"{"detail":{"status":"unsupported_model"}}"#.to_vec()), ("200 OK", 16384i16.to_le_bytes().to_vec())] {
                let (mut s, _) = l.accept().await.unwrap();
                let mut buf = vec![0u8; 8192];
                let mut n = s.read(&mut buf).await.unwrap();
                if !buf[..n].ends_with(b"}") {
                    n += s.read(&mut buf[n..]).await.unwrap();
                }
                paths.push(String::from_utf8_lossy(&buf[..n]).split(' ').nth(1).unwrap().to_string());
                s.write_all(format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).as_bytes()).await.unwrap();
                s.write_all(&body).await.unwrap();
            }
            paths
        });
        assert_eq!(at(url).say("abc", "x", CALM, |_| {}).await.unwrap().samples, [0.5]);
        assert_eq!(h.await.unwrap(), ["/v1/text-to-speech/abc/stream?output_format=pcm_24000", "/v1/text-to-speech/abc?output_format=pcm_24000"]);
    }

    /// Réponses réellement renvoyées par ElevenLabs : même statut 400, causes très différentes.
    #[tokio::test]
    async fn explains_refusals() {
        let body = |s: &str, c: &str| format!(r#"{{"detail":{{"type":"x","code":"{c}","message":"m","status":"{s}"}}}}"#).into_bytes();
        for (http, status, code, want) in [
            ("400 Bad Request", "api_key_id_used_as_api_key", "invalid_api_key", "« sk_ »"),
            ("401 Unauthorized", "invalid_api_key", "invalid_api_key", "refuse cette clé"),
            ("401 Unauthorized", "missing_permissions", "missing_permissions", "Text to Speech"),
            ("401 Unauthorized", "quota_exceeded", "quota_exceeded", "crédits"),
            ("402 Payment Required", "paid_plan_required", "paid_plan_required", "abonnement"),
            ("400 Bad Request", "voice_not_found", "voice_not_found", "Voix introuvable"),
            ("500 Oops", "", "", "débordé"),
        ] {
            let (url, _h) = serve(http, body(status, code)).await;
            let e: AppError = at(url).say("abc", "x", CALM, |_| {}).await.err().unwrap().into();
            assert!(e.to_string().contains(want), "{status} : {e}");
        }
        // Voix hors du compte : pas encore un échec, l'essai tranchera.
        let (url, _h) = serve("400 Bad Request", body("voice_not_found", "voice_not_found")).await;
        assert_eq!(at(url).name("abc").await.unwrap(), None);
        // Clé limitée à la synthèse vocale : acceptée. Identifiant de clé : refusé.
        let (url, _h) = serve("401 Unauthorized", body("missing_permissions", "missing_permissions")).await;
        assert!(at(url).check().await.is_ok());
        let (url, _h) = serve("400 Bad Request", body("api_key_id_used_as_api_key", "invalid_api_key")).await;
        assert!(at(url).check().await.is_err());
        let e: AppError = at("http://127.0.0.1:9".into()).check().await.err().unwrap().into();
        assert!(e.to_string().contains("connexion"));
    }

    #[test]
    fn reads_voice_ids() {
        let id = Some("JBFqnCBsd6RMkjVDRZzb".to_string());
        assert_eq!(voice_id("  JBFqnCBsd6RMkjVDRZzb\n"), id);
        assert_eq!(voice_id("https://elevenlabs.io/app/voice-library?voiceId=JBFqnCBsd6RMkjVDRZzb"), id);
        // Une clé collée au mauvais endroit, un nom ou un chemin ne sont pas des identifiants.
        for bad in ["sk_0123456789abcdef0123456789abcdef0123456789abcdef", "George", "../autre", "", "JBFqnCBsd6RMkjVDRZz"] {
            assert_eq!(voice_id(bad), None, "{bad}");
        }
    }

    /// Vrai service, à travers un relais qui ajoute la clé : PULSE_TEST_ELEVENLABS=<adresse>.
    /// Gratuit ; il ne fait parler une voix que si PULSE_TEST_ELEVENLABS_VOICE est donné.
    #[tokio::test]
    async fn agrees_with_the_real_service() {
        let Ok(url) = std::env::var("PULSE_TEST_ELEVENLABS") else { return };
        let s = at(url);
        s.check().await.unwrap();
        println!("voix connue : {:?}", s.name("JBFqnCBsd6RMkjVDRZzb").await.unwrap());
        assert_eq!(s.name("AAAAAAAAAAAAAAAAAAAA").await.unwrap(), None);
        // Une voix qui n'existe pas est refusée avant toute lecture : rien n'est dépensé.
        let e: AppError = s.say("AAAAAAAAAAAAAAAAAAAA", "x", CALM, |_| {}).await.err().unwrap().into();
        assert!(e.to_string().contains("Voix introuvable"), "{e}");
        if let Ok(voice) = std::env::var("PULSE_TEST_ELEVENLABS_VOICE") {
            let ears = std::env::var("PULSE_TEST_VOICE").ok().map(|r| super::super::engine::Ears::load(std::path::Path::new(&r)).unwrap());
            for (n, text) in std::env::var("PULSE_TEST_ELEVENLABS_SAY").unwrap_or("Vous avez dépensé 74,50 € en restaurants. Le budget est dépassé de 14,50 €.".into()).split('|').enumerate() {
                let sent = super::super::tone::direct(&super::super::spoken::plain(text), n);
                let t = std::time::Instant::now();
                let sound = s.say(&voice, &sent, CALM, |_| {}).await.unwrap();
                println!("envoyé  : {sent}\n   {:.1} s de son en {:.1} s", sound.seconds(), t.elapsed().as_secs_f32());
                if let Some(e) = &ears {
                    println!("entendu : {}", e.hear(&sound));
                }
            }
        }
    }
}
