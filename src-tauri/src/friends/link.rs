//! Connexion au relais : une seule, gardée ouverte tant que Pulse tourne, reprise toute seule.
use super::{config, crypto::Code, crypto::Identity, handle, identity, now, store, FriendsState};
use crate::{
    db::Db,
    error::{AppError, AppResult},
};
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};
use tokio::sync::{mpsc, oneshot};
use tokio_tungstenite::tungstenite::{protocol::WebSocketConfig, Message as Frame};

/// Relais de Pulse (dossier `serveur`). Vide, la page Messages indique qu'il n'est pas ouvert.
const SERVER: &str = "wss://pulse-relais.pulse-amis.workers.dev/ws";

const PING: Duration = Duration::from_secs(40);
/// Sans nouvelles depuis ce délai (veille, Wi-Fi perdu), la connexion est refaite.
const SILENCE: Duration = Duration::from_secs(100);
const REPLY: Duration = Duration::from_secs(12);

pub fn server() -> String {
    // Essais seulement : un relais local.
    #[cfg(any(debug_assertions, feature = "essai"))]
    if let Ok(u) = std::env::var("PULSE_RELAIS") {
        return u;
    }
    SERVER.into()
}

/// Demande faite depuis l'écran, qui attend sa réponse.
pub struct Ask {
    pub body: Value,
    pub done: oneshot::Sender<Result<Value, String>>,
}

pub async fn ask(app: &AppHandle, body: Value) -> AppResult<Value> {
    let (done, reply) = oneshot::channel();
    let offline = || AppError::msg("Pas de connexion au serveur des messages. Réessayez dans un instant.");
    app.state::<FriendsState>().asks.lock().as_ref().ok_or_else(offline)?.send(Ask { body, done }).map_err(|_| offline())?;
    match tokio::time::timeout(REPLY, reply).await {
        Ok(Ok(Ok(v))) => Ok(v),
        Ok(Ok(Err(why))) => Err(AppError::msg(explain(&why))),
        _ => Err(offline()),
    }
}

/// Motifs du relais, dits à l'utilisateur.
fn explain(why: &str) -> String {
    match why {
        "code inconnu" => "Ce code n'existe pas, a expiré ou a déjà servi.".into(),
        "votre propre code" => "C'est votre propre code : donnez-le à l'autre personne.".into(),
        "déjà amis" => "Vos deux Pulse sont déjà reliés.".into(),
        "trop d'invitations en cours" => "Vous avez déjà cinq codes en attente. Supprimez-en un.".into(),
        "trop d'amis" => "Ce Pulse est déjà relié.".into(),
        "demande périmée" => "Cette demande n'est plus valable.".into(),
        "trop de demandes" => "Trop de demandes à la fois. Réessayez dans quelques secondes.".into(),
        w => format!("Le serveur des messages a refusé : {w}."),
    }
}

pub async fn run(app: AppHandle) {
    let st = app.state::<FriendsState>();
    let mut fails = 0u32;
    loop {
        let me = if config(&app).enabled && !server().is_empty() { identity(&app).ok().flatten() } else { None };
        let Some(me) = me else {
            st.wake.notified().await;
            fails = 0;
            continue;
        };
        let began = Instant::now();
        let end = session(&app, &me).await;
        *st.asks.lock() = None;
        if st.online.swap(false, Ordering::Relaxed) {
            let _ = app.emit("friends://changed", ());
        }
        if let Err(e) = end {
            log::info!("relais des messages : {e}");
        }
        fails = if began.elapsed() > Duration::from_secs(60) { 0 } else { (fails + 1).min(7) };
        // 3 s, 6 s, 12 s… jusqu'à cinq minutes ; un message à envoyer relance tout de suite.
        let pause = Duration::from_secs((3u64 << fails.saturating_sub(1)).min(300));
        let _ = tokio::time::timeout(pause, st.wake.notified()).await;
    }
}

type Failure = Box<dyn std::error::Error + Send + Sync>;

async fn session(app: &AppHandle, me: &Identity) -> Result<(), Failure> {
    let st = app.state::<FriendsState>();
    let db = app.state::<Db>();
    let url = server();
    let host = reqwest::Url::parse(&url)?;
    let host = match host.port() {
        Some(p) => format!("{}:{p}", host.host_str().unwrap_or("")),
        None => host.host_str().unwrap_or("").to_string(),
    };
    let limits = WebSocketConfig::default().max_message_size(Some(64 * 1024)).max_frame_size(Some(64 * 1024));
    let (ws, _) = tokio::time::timeout(Duration::from_secs(20), tokio_tungstenite::connect_async_with_config(url.as_str(), Some(limits), false)).await??;
    let (mut out, mut inp) = ws.split();

    let (tx, mut asks) = mpsc::unbounded_channel::<Ask>();
    let mut waiting: Vec<(String, Instant, oneshot::Sender<Result<Value, String>>)> = vec![];
    let mut asked = 0u64;
    // Envoi en cours : un seul à la fois, pour garder l'ordre.
    let mut flying: Option<(i64, String, Value, Instant)> = None;
    let mut hold = Instant::now();
    let mut heard = Instant::now();
    let mut ready = false;
    let mut tick = tokio::time::interval(Duration::from_secs(2));
    let mut pinged = Instant::now();

    loop {
        // Le prochain envoi en attente.
        if ready && flying.is_none() && Instant::now() >= hold {
            if let Some((n, friend, body)) = store::next_out(&db)? {
                let mut m = body.clone();
                m["ref"] = json!(format!("o{n}"));
                out.send(Frame::text(m.to_string())).await?;
                flying = Some((n, friend, body, Instant::now()));
            }
        }
        tokio::select! {
            f = inp.next() => {
                heard = Instant::now();
                let raw = match f {
                    Some(Ok(Frame::Text(t))) => t,
                    Some(Ok(Frame::Close(_))) | None => return Ok(()),
                    Some(Ok(_)) => continue,
                    Some(Err(e)) => return Err(e.into()),
                };
                if raw.as_str() == "pong" {
                    continue;
                }
                let m: Value = serde_json::from_str(&raw)?;
                match m["t"].as_str().unwrap_or("") {
                    "hello" => {
                        let sig = me.answer(&host, m["nonce"].as_str().unwrap_or(""));
                        out.send(Frame::text(json!({ "t": "auth", "id": me.id(), "sig": sig }).to_string())).await?;
                    }
                    "ready" => {
                        ready = true;
                        *st.asks.lock() = Some(tx.clone());
                        st.online.store(true, Ordering::Relaxed);
                        let _ = app.emit("friends://changed", ());
                    }
                    kind @ ("ok" | "error") => {
                        let r = m["ref"].as_str().unwrap_or("");
                        let why = m["why"].as_str().unwrap_or("").to_string();
                        if let Some(i) = waiting.iter().position(|w| w.0 == r) {
                            let _ = waiting.swap_remove(i).2.send(if kind == "ok" { Ok(m.clone()) } else { Err(why) });
                        } else if flying.as_ref().map(|f| r == format!("o{}", f.0)).unwrap_or(false) {
                            let (n, friend, body, _) = flying.take().unwrap();
                            if kind == "error" && matches!(why.as_str(), "trop de demandes" | "trop de messages en attente" | "erreur du serveur") {
                                hold = Instant::now() + Duration::from_secs(if why == "trop de demandes" { 10 } else { 120 });
                                continue;
                            }
                            store::sent(&db, n)?;
                            settle(app, &friend, &body, kind == "ok")?;
                        }
                    }
                    _ => {
                        handle(app, me, &m)?;
                        out.send(Frame::text(json!({ "t": "ack", "seqs": [m["seq"]] }).to_string())).await?;
                    }
                }
            }
            Some(a) = asks.recv() => {
                asked += 1;
                let r = format!("a{asked}");
                let mut m = a.body;
                m["ref"] = json!(r);
                out.send(Frame::text(m.to_string())).await?;
                waiting.push((r, Instant::now(), a.done));
            }
            _ = st.wake.notified() => {
                // Réglages changés, ou nouvel envoi : relus au tour suivant.
                if !config(app).enabled {
                    let _ = out.close().await;
                    return Ok(());
                }
            }
            _ = tick.tick() => {
                if !config(app).enabled {
                    let _ = out.close().await;
                    return Ok(());
                }
                waiting.retain(|w| w.1.elapsed() < REPLY);
                if heard.elapsed() > SILENCE || flying.as_ref().map(|f| f.3.elapsed() > SILENCE).unwrap_or(false) {
                    return Err("plus de réponse".into());
                }
                if pinged.elapsed() > PING {
                    pinged = Instant::now();
                    out.send(Frame::text("ping")).await?;
                }
            }
        }
    }
}

/// Résultat d'un envoi qui attendait.
fn settle(app: &AppHandle, friend: &str, body: &Value, ok: bool) -> AppResult<()> {
    let db = app.state::<Db>();
    match body["t"].as_str().unwrap_or("") {
        "send" => store::mark(&db, friend, body["id"].as_str().unwrap_or(""), if ok { "sent" } else { "failed" })?,
        // La demande a expiré avant d'être acceptée.
        "accept" if !ok => store::erase(&db, friend)?,
        _ => {}
    }
    let _ = app.emit("friends://changed", ());
    Ok(())
}

/// Invitation reçue du relais : la carte ne s'ouvre qu'avec le code donné à cette personne.
pub fn card_for(db: &Db, lookup: &str) -> AppResult<Option<Code>> {
    Ok(store::invites(db, now())?.into_iter().find(|(l, ..)| l == lookup).and_then(|(_, c, _)| Code::parse(&c)))
}
