//! Dialogue avec Ollama, l'IA locale (http://127.0.0.1:11434). Rien ne sort du PC.
use crate::error::{AppError, AppResult};
use serde::Serialize;
use serde_json::{json, Value};
use std::time::Duration;

pub const URL: &str = "http://127.0.0.1:11434";
/// Modèles conseillés pour 8 Go de mémoire vidéo, du préféré au plus léger.
pub const SUGGESTED: &[(&str, &str)] = &[("qwen3:8b", "5,2 Go, le plus fiable"), ("qwen3:4b", "2,5 Go, plus rapide et plus léger")];
/// Contexte réduit : assez pour une question et ses données, sans déborder de la carte graphique.
const CONTEXT: u32 = 6144;
const KEEP_ALIVE: &str = "5m";

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Model {
    pub name: String,
    pub size: u64,
    /// Sait appeler des fonctions : indispensable pour consulter les données.
    pub tools: bool,
    pub thinking: bool,
}

#[derive(Clone)]
pub struct Ollama {
    http: reqwest::Client,
    url: String,
}

pub struct Reply {
    pub content: String,
    pub calls: Vec<super::intent::Call>,
    pub message: Value,
}

impl Ollama {
    pub fn new(url: &str) -> Self {
        // Adresse locale : jamais par un proxy.
        let http = reqwest::Client::builder().no_proxy().connect_timeout(Duration::from_secs(2)).build().unwrap_or_default();
        Ollama { http, url: url.into() }
    }

    async fn post(&self, path: &str, body: &Value, timeout: u64) -> AppResult<Value> {
        let r = self.http.post(format!("{}{path}", self.url)).json(body).timeout(Duration::from_secs(timeout)).send().await?;
        Self::read(r).await
    }

    async fn read(r: reqwest::Response) -> AppResult<Value> {
        let status = r.status();
        let v: Value = r.json().await.unwrap_or(Value::Null);
        if !status.is_success() {
            return Err(AppError::msg(format!("Ollama : {}", v["error"].as_str().unwrap_or(status.as_str()))));
        }
        Ok(v)
    }

    async fn get(&self, path: &str) -> AppResult<Value> {
        Self::read(self.http.get(format!("{}{path}", self.url)).timeout(Duration::from_secs(5)).send().await?).await
    }

    pub async fn version(&self) -> AppResult<String> {
        Ok(self.get("/api/version").await?["version"].as_str().unwrap_or("?").to_string())
    }

    pub async fn models(&self) -> AppResult<Vec<Model>> {
        let list = self.get("/api/tags").await?;
        let mut out = vec![];
        for m in list["models"].as_array().into_iter().flatten().take(30) {
            let Some(name) = m["name"].as_str() else { continue };
            let show = self.post("/api/show", &json!({ "model": name }), 5).await.unwrap_or_default();
            let can = |c: &str| show["capabilities"].as_array().map(|a| a.iter().any(|x| x == c)).unwrap_or(false);
            out.push(Model { name: name.into(), size: m["size"].as_u64().unwrap_or(0), tools: can("tools"), thinking: can("thinking") });
        }
        Ok(out)
    }

    pub async fn chat(&self, model: &Model, messages: &[Value], tools: Option<&Value>) -> AppResult<Reply> {
        let mut body = json!({
            "model": model.name, "messages": messages, "stream": false, "keep_alive": KEEP_ALIVE,
            "options": { "temperature": 0.2, "num_ctx": CONTEXT, "num_predict": 700 }
        });
        if let Some(t) = tools {
            body["tools"] = t.clone();
        }
        if model.thinking {
            // Réponse directe : la réflexion multiplierait l'attente pour ces questions simples.
            body["think"] = json!(false);
        }
        let v = self.post("/api/chat", &body, 180).await?;
        let message = v["message"].clone();
        let calls = message["tool_calls"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|c| {
                let f = &c["function"];
                // Certains modèles renvoient les paramètres sous forme de texte.
                let args = match &f["arguments"] {
                    Value::String(s) => serde_json::from_str(s).unwrap_or(json!({})),
                    a if a.is_object() => a.clone(),
                    _ => json!({}),
                };
                Some(super::intent::Call { name: f["name"].as_str()?.to_string(), args })
            })
            .collect();
        Ok(Reply { content: message["content"].as_str().unwrap_or("").to_string(), calls, message })
    }

    /// Réponse contrainte à un format JSON : l'IA recopie des morceaux de phrase, rien de plus.
    pub async fn extract(&self, model: &Model, system: &str, text: &str, format: &Value) -> AppResult<Value> {
        let mut body = json!({
            "model": model.name, "stream": false, "keep_alive": KEEP_ALIVE, "format": format,
            "messages": [{ "role": "system", "content": system }, { "role": "user", "content": text }],
            "options": { "temperature": 0, "num_ctx": CONTEXT, "num_predict": 250 }
        });
        if model.thinking {
            body["think"] = json!(false);
        }
        let v = self.post("/api/chat", &body, 60).await?;
        serde_json::from_str(v["message"]["content"].as_str().unwrap_or("")).map_err(|_| AppError::msg("Réponse illisible"))
    }

    /// Charge le modèle à l'avance, pour une première réponse plus rapide.
    pub async fn warm(&self, model: &str) -> AppResult<()> {
        self.post("/api/generate", &json!({ "model": model, "keep_alive": KEEP_ALIVE, "options": { "num_ctx": CONTEXT } }), 120).await.map(|_| ())
    }

    /// Libère la mémoire de la carte graphique.
    pub async fn unload(&self, model: &str) -> AppResult<()> {
        self.post("/api/generate", &json!({ "model": model, "keep_alive": 0 }), 15).await.map(|_| ())
    }

    /// Modèles chargés : (nom, part sur la carte graphique de 0 à 1).
    pub async fn loaded(&self) -> AppResult<Vec<(String, f64)>> {
        let v = self.get("/api/ps").await?;
        Ok(v["models"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|m| {
                let size = m["size"].as_f64().filter(|s| *s > 0.0)?;
                Some((m["name"].as_str()?.to_string(), (m["size_vram"].as_f64().unwrap_or(0.0) / size).min(1.0)))
            })
            .collect())
    }

    /// Télécharge un modèle ; `progress` reçoit une valeur de 0 à 1.
    pub async fn pull(&self, model: &str, mut progress: impl FnMut(f64)) -> AppResult<()> {
        let mut r = self.http.post(format!("{}/api/pull", self.url)).json(&json!({ "model": model })).send().await?;
        let mut buf: Vec<u8> = vec![];
        let mut done = false;
        let mut open = true;
        while open {
            match r.chunk().await? {
                Some(chunk) => buf.extend_from_slice(&chunk),
                None => {
                    // Fin du flux : la dernière ligne peut arriver sans retour à la ligne.
                    open = false;
                    buf.push(b'\n');
                }
            }
            while let Some(i) = buf.iter().position(|b| *b == b'\n') {
                let line: Vec<u8> = buf.drain(..=i).collect();
                let v: Value = serde_json::from_slice(&line).unwrap_or(Value::Null);
                if let Some(e) = v["error"].as_str() {
                    return Err(AppError::msg(format!("Ollama : {e}")));
                }
                done |= v["status"] == "success";
                if let (Some(t), Some(c)) = (v["total"].as_f64().filter(|t| *t > 0.0), v["completed"].as_f64()) {
                    progress((c / t).min(1.0));
                }
            }
        }
        if done { Ok(()) } else { Err(AppError::msg("Le téléchargement s'est interrompu. Relancez-le : il reprendra où il en était.")) }
    }
}

/// Modèle à utiliser : celui choisi s'il est installé, sinon le meilleur disponible.
pub fn choose<'a>(models: &'a [Model], wanted: &str) -> Option<&'a Model> {
    let usable = || models.iter().filter(|m| m.tools);
    models
        .iter()
        .find(|m| !wanted.is_empty() && m.name == wanted && m.tools)
        .or_else(|| SUGGESTED.iter().find_map(|(n, _)| usable().find(|m| m.name == *n)))
        .or_else(|| usable().filter(|m| m.size < 7_000_000_000).max_by_key(|m| m.size))
        .or_else(|| usable().min_by_key(|m| m.size))
}
