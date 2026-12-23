//! Amis et messages entre deux Pulse.
//!
//! Désactivé tant que l'utilisateur n'a pas choisi un nom. Le relais (`serveur/`) ne transporte que
//! des enveloppes chiffrées ; finances, agenda, ventes et état du PC ne passent jamais par ici.
//! Le texte d'un ami n'est jamais donné à une IA.
mod crypto;
mod link;
mod store;

use crate::{
    db::Db,
    error::{AppError, AppResult},
    games, secrets, settings,
};
use crypto::{Card, Code, Identity, Letter};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, State};
use tokio::sync::{mpsc::UnboundedSender, Notify};

const CONFIG: &str = "friends.config";
const SECRET: &str = "friends.identity";
const MAX_TEXT: usize = 2000;
const DAY: i64 = 86_400_000;

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Config {
    pub enabled: bool,
    pub name: String,
    /// Jarvis peut lire les messages à voix haute : leur texte part alors chez ElevenLabs.
    pub aloud: bool,
}

#[derive(Default)]
pub struct FriendsState {
    asks: Mutex<Option<UnboundedSender<link::Ask>>>,
    online: AtomicBool,
    /// Réglages changés ou message à envoyer.
    wake: Notify,
    /// Conversation affichée à l'écran.
    viewing: Mutex<Option<String>>,
    /// Arrivés pendant une partie : annoncés après.
    held: Mutex<Vec<String>>,
}

pub fn now() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

/// Un nom sur une ligne, sans espaces en trop, de longueur raisonnable.
pub fn tidy_name(s: &str) -> String {
    let t: String = s.split_whitespace().collect::<Vec<_>>().join(" ").chars().filter(|c| !c.is_control()).take(30).collect();
    if t.is_empty() { "Sans nom".into() } else { t }
}

pub fn config(app: &AppHandle) -> Config {
    settings::get_raw(&app.state::<Db>(), CONFIG).ok().flatten().and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default()
}
fn save(app: &AppHandle, c: &Config) -> AppResult<()> {
    settings::set_raw(&app.state::<Db>(), CONFIG, &serde_json::to_value(c)?)?;
    app.state::<FriendsState>().wake.notify_one();
    changed(app);
    Ok(())
}
fn identity(_: &AppHandle) -> AppResult<Option<Identity>> {
    Ok(secrets::get(SECRET)?.and_then(|s| Identity::from_text(&s)))
}
fn mine(app: &AppHandle) -> AppResult<Identity> {
    identity(app)?.filter(|_| config(app).enabled).ok_or_else(|| AppError::msg("Activez d'abord les amis dans la page Amis."))
}
fn changed(app: &AppHandle) {
    let _ = app.emit("friends://changed", ());
}

pub fn start(app: &AppHandle) {
    tauri::async_runtime::spawn(link::run(app.clone()));
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(5)).await;
            if games::is_playing(&app) {
                continue;
            }
            let held = std::mem::take(&mut *app.state::<FriendsState>().held.lock());
            if !held.is_empty() {
                notify(&app, "Pendant votre partie", &summary(&held));
            }
        }
    });
}

/// « 3 messages de Sam et Léa ».
fn summary(from: &[String]) -> String {
    let mut names: Vec<&str> = vec![];
    for n in from {
        if !names.contains(&n.as_str()) {
            names.push(n);
        }
    }
    let who = match names.as_slice() {
        [] => return "Aucun nouveau message".into(),
        [a] => a.to_string(),
        [all @ .., last] => format!("{} et {last}", all.join(", ")),
    };
    format!("{} de {who}", if from.len() > 1 { format!("{} messages", from.len()) } else { "1 message".into() })
}

fn notify(app: &AppHandle, title: &str, body: &str) {
    use tauri_plugin_notification::NotificationExt;
    if settings::ui_bool(&app.state::<Db>(), "notifications", true) {
        let _ = app.notification().builder().title(title).body(body).show();
    }
}

fn focused(app: &AppHandle) -> bool {
    app.get_webview_window("main").map(|w| w.is_visible().unwrap_or(false) && w.is_focused().unwrap_or(false)).unwrap_or(false)
}

/// Annonce un événement : dans Pulse s'il est devant, sinon par Windows ; après la partie si un jeu tourne.
fn announce(app: &AppHandle, friend: &str, name: &str, body: &str, message: bool) {
    changed(app);
    if games::is_playing(app) {
        if message {
            app.state::<FriendsState>().held.lock().push(name.into());
        }
    } else if focused(app) {
        if app.state::<FriendsState>().viewing.lock().as_deref() != Some(friend) || !message {
            let _ = app.emit("friends://news", json!({ "id": friend, "name": name, "text": body }));
        }
    } else {
        notify(app, name, body);
    }
}

fn short(s: &str, n: usize) -> String {
    let flat = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= n { flat } else { flat.chars().take(n).collect::<String>().trim_end().to_string() + "…" }
}

/// Événement remis par le relais. Une enveloppe qui ne s'ouvre pas est ignorée.
fn handle(app: &AppHandle, me: &Identity, e: &Value) -> AppResult<()> {
    let db = app.state::<Db>();
    let get = |k: &str| e[k].as_str().unwrap_or("");
    let (from, r, body) = (get("from"), get("ref"), get("body"));
    let friend = store::get(&db, from)?;
    match (get("t"), friend) {
        ("request", _) => {
            let Some(card) = link::card_for(&db, r)?.and_then(|c| c.open::<Card>(body)).filter(|c| c.is_from(from)) else {
                log::warn!("demande d'ami illisible");
                return Ok(());
            };
            store::put(&db, &card, "asking", now())?;
            store::uninvite(&db, r)?;
            announce(app, from, &tidy_name(&card.name), "Veut vous ajouter à ses amis. Confirmez dans Pulse.", false);
        }
        ("accepted", Some(f)) if f.state == "waiting" => {
            store::set_state(&db, from, "friend")?;
            announce(app, from, &f.name, "Vous êtes maintenant amis.", false);
        }
        ("removed", Some(f)) => {
            if f.state == "friend" {
                store::end(&db, from)?;
            } else if f.state != "gone" {
                store::erase(&db, from)?;
            }
            changed(app);
        }
        ("message", Some(f)) if f.state != "gone" => {
            let Some(l) = me.read(&f.key, from, r, body) else {
                log::warn!("message illisible");
                return Ok(());
            };
            // L'heure du relais, si celle de l'autre PC est fantaisiste.
            let at = e["at"].as_i64().unwrap_or_else(now);
            let at = if (l.at - at).abs() < 31 * DAY && l.at <= at + 120_000 { l.at } else { at };
            let l = Letter { text: l.text.chars().take(MAX_TEXT).collect(), ..l };
            if tidy_name(&l.name) != f.name && !l.name.trim().is_empty() {
                store::rename(&db, from, &l.name)?;
            }
            if store::receive(&db, &l, at)? {
                if focused(app) && app.state::<FriendsState>().viewing.lock().as_deref() == Some(from) {
                    store::seen(&db, from)?;
                }
                announce(app, from, &tidy_name(&l.name), &short(&l.text, 140), true);
            }
        }
        ("delivered", Some(_)) => {
            store::mark(&db, from, r, "delivered")?;
            changed(app);
        }
        _ => {}
    }
    Ok(())
}

// ---------------- Pour Jarvis ----------------

/// Amis confirmés dont le nom ressemble à celui demandé.
pub fn named(app: &AppHandle, wanted: &str) -> AppResult<Vec<(String, String)>> {
    let list = store::all(&app.state::<Db>())?;
    Ok(best(list.into_iter().filter(|f| f.state == "friend").map(|f| (f.id, f.name)).collect(), wanted))
}

fn best(list: Vec<(String, String)>, wanted: &str) -> Vec<(String, String)> {
    use crate::finance::norm;
    let w = norm(wanted).trim().to_string();
    let exact: Vec<_> = list.iter().filter(|(_, n)| norm(n) == w).cloned().collect();
    if !exact.is_empty() || w.is_empty() {
        return exact;
    }
    list.into_iter()
        .filter(|(_, n)| norm(n).split(' ').chain([norm(n).as_str()]).any(|p| p == w || (w.chars().count() >= 4 && crate::jarvis::voice::distance(p, &w) <= 1)))
        .collect()
}

pub fn is_on(app: &AppHandle) -> bool {
    config(app).enabled
}

/// Non lus : ce qui s'affiche, et ce qui peut être lu à voix haute.
pub fn news(app: &AppHandle) -> AppResult<(String, Vec<(String, String)>, Option<String>)> {
    let list = store::unread(&app.state::<Db>())?;
    if list.is_empty() {
        return Ok(("Pas de nouveau message.".into(), vec![], None));
    }
    let said = format!("{}.", summary(&list.iter().map(|(n, _)| n.clone()).collect::<Vec<_>>()));
    // Sans l'accord de l'utilisateur, seuls le nombre et les prénoms partent chez ElevenLabs.
    let aloud = config(app).aloud.then(|| format!("{said} {}", list.iter().take(5).map(|(n, t)| format!("{n} : {}", short(t, 200))).collect::<Vec<_>>().join(". ")));
    Ok((said, list, aloud))
}

/// Écrit un message et le confie au relais ; il part dès que la connexion le permet.
pub fn send(app: &AppHandle, to: &str, text: &str) -> AppResult<()> {
    let text = text.trim();
    if text.is_empty() {
        return Err(AppError::msg("Le message est vide."));
    }
    if text.chars().count() > MAX_TEXT {
        return Err(AppError::msg(format!("Message trop long : {MAX_TEXT} caractères au plus.")));
    }
    let me = mine(app)?;
    let db = app.state::<Db>();
    let f = store::get(&db, to)?.filter(|f| f.state == "friend").ok_or_else(|| AppError::msg("Vous n'êtes pas amis."))?;
    let l = Letter { id: uuid::Uuid::new_v4().simple().to_string(), from: me.id(), to: to.into(), name: tidy_name(&config(app).name), text: text.into(), at: now() };
    let body = me.write(&f.key, &l).ok_or_else(|| AppError::msg("Le message n'a pas pu être chiffré."))?;
    store::write(&db, &l)?;
    store::queue(&db, to, &json!({ "t": "send", "to": to, "id": l.id, "body": body }))?;
    app.state::<FriendsState>().wake.notify_one();
    changed(app);
    Ok(())
}

// ---------------- Commandes ----------------

#[tauri::command]
pub fn friends_state(app: AppHandle) -> AppResult<Value> {
    let db = app.state::<Db>();
    let c = config(&app);
    let invites: Vec<Value> = store::invites(&db, now())?.into_iter().map(|(_, code, until)| json!({ "code": code, "until": until })).collect();
    Ok(json!({
        "config": c,
        "available": !link::server().is_empty(),
        "online": app.state::<FriendsState>().online.load(Ordering::Relaxed),
        "friends": store::all(&db)?,
        "invites": invites,
    }))
}

/// Active les amis, ou change le nom et les réglages. L'identité est créée la première fois.
#[tauri::command]
pub fn friends_configure(app: AppHandle, name: String, aloud: bool) -> AppResult<()> {
    if name.trim().is_empty() {
        return Err(AppError::msg("Choisissez le nom que verront vos amis."));
    }
    if identity(&app)?.is_none() {
        secrets::set(SECRET, &Identity::new().to_text())?;
    }
    save(&app, &Config { enabled: true, name: tidy_name(&name), aloud })
}

#[tauri::command]
pub async fn friends_invite(app: AppHandle) -> AppResult<String> {
    let me = mine(&app)?;
    let code = Code::new();
    let card = code.seal(&me.card(&config(&app).name)).ok_or_else(|| AppError::msg("Le code n'a pas pu être créé."))?;
    // Enregistré avant l'envoi : une réponse très rapide de l'ami doit pouvoir être lue.
    store::invite(&app.state::<Db>(), &code.lookup(), &code.shown(), now() + DAY)?;
    if let Err(e) = link::ask(&app, json!({ "t": "invite", "lookup": code.lookup(), "card": card })).await {
        store::uninvite(&app.state::<Db>(), &code.lookup())?;
        return Err(e);
    }
    changed(&app);
    Ok(code.shown())
}

#[tauri::command]
pub async fn friends_uninvite(app: AppHandle, code: String) -> AppResult<()> {
    let code = Code::parse(&code).ok_or_else(|| AppError::msg("Code inconnu"))?;
    link::ask(&app, json!({ "t": "cancel", "lookup": code.lookup() })).await?;
    store::uninvite(&app.state::<Db>(), &code.lookup())?;
    changed(&app);
    Ok(())
}

/// Tape le code d'un ami. Renvoie son nom ; il doit encore confirmer.
#[tauri::command]
pub async fn friends_join(app: AppHandle, code: String) -> AppResult<String> {
    let me = mine(&app)?;
    let code = Code::parse(&code).ok_or_else(|| AppError::msg("Un code contient 16 lettres et chiffres, par exemple ABCD-EFGH-JKMN-PQRS."))?;
    let card = code.seal(&me.card(&config(&app).name)).ok_or_else(|| AppError::msg("Le code n'a pas pu être lu."))?;
    let r = link::ask(&app, json!({ "t": "redeem", "lookup": code.lookup(), "card": card })).await?;
    let card = r["card"].as_str().and_then(|c| code.open::<Card>(c)).filter(|c| c.is_from(r["owner"].as_str().unwrap_or(""))).ok_or_else(|| AppError::msg("Ce code ne correspond pas à un ami."))?;
    store::put(&app.state::<Db>(), &card, "waiting", now())?;
    changed(&app);
    Ok(tidy_name(&card.name))
}

/// Répond à une demande.
#[tauri::command]
pub fn friends_answer(app: AppHandle, id: String, accept: bool) -> AppResult<()> {
    let db = app.state::<Db>();
    let f = store::get(&db, &id)?.filter(|f| f.state == "asking").ok_or_else(|| AppError::msg("Cette demande n'est plus valable."))?;
    if accept {
        store::queue(&db, &f.id, &json!({ "t": "accept", "id": f.id }))?;
        store::set_state(&db, &f.id, "friend")?;
    } else {
        store::queue(&db, &f.id, &json!({ "t": "remove", "id": f.id }))?;
        store::erase(&db, &f.id)?;
    }
    app.state::<FriendsState>().wake.notify_one();
    changed(&app);
    Ok(())
}

/// Retire un ami et efface la conversation de ce PC.
#[tauri::command]
pub fn friends_remove(app: AppHandle, id: String) -> AppResult<()> {
    let db = app.state::<Db>();
    let Some(f) = store::get(&db, &id)? else { return Ok(()) };
    if f.state != "gone" {
        store::end(&db, &id)?;
        store::queue(&db, &id, &json!({ "t": "remove", "id": id }))?;
    }
    store::erase(&db, &id)?;
    app.state::<FriendsState>().wake.notify_one();
    changed(&app);
    Ok(())
}

#[tauri::command]
pub fn friends_messages(db: State<'_, Db>, id: String) -> AppResult<Vec<store::Message>> {
    store::messages(&db, &id)
}

#[tauri::command]
pub fn friends_send(app: AppHandle, id: String, text: String) -> AppResult<()> {
    send(&app, &id, &text)
}

/// Conversation à l'écran : ses messages sont lus.
#[tauri::command]
pub fn friends_viewing(app: AppHandle, id: Option<String>) -> AppResult<()> {
    let read = match &id {
        Some(i) => store::seen(&app.state::<Db>(), i)?,
        None => false,
    };
    *app.state::<FriendsState>().viewing.lock() = id;
    if read {
        changed(&app);
    }
    Ok(())
}

/// Quitte les amis : tout est effacé, sur le relais puis ici.
#[tauri::command]
pub async fn friends_quit(app: AppHandle) -> AppResult<()> {
    link::ask(&app, json!({ "t": "forget" })).await?;
    store::wipe(&app.state::<Db>())?;
    secrets::delete(SECRET)?;
    save(&app, &Config::default())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sums_up_messages() {
        let s = |l: &[&str]| summary(&l.iter().map(|x| x.to_string()).collect::<Vec<_>>());
        assert_eq!(s(&["Sam"]), "1 message de Sam");
        assert_eq!(s(&["Sam", "Léa", "Sam"]), "3 messages de Sam et Léa");
        assert_eq!(short("a  b\n c", 10), "a b c");
        assert_eq!(short("abcdef", 3), "abc…");
        assert_eq!((tidy_name(" \n"), tidy_name("  Jean\tClaude ")), ("Sans nom".into(), "Jean Claude".into()));
    }

    #[test]
    fn finds_a_friend_by_name() {
        let l = || vec![("1".to_string(), "Sam".to_string()), ("2".into(), "Léa Martin".into()), ("3".into(), "Samuel".into())];
        let ids = |w: &str| best(l(), w).into_iter().map(|x| x.0).collect::<Vec<_>>();
        assert_eq!(ids("sam"), ["1"]);
        assert_eq!(ids("lea"), ["2"]);
        assert_eq!(ids("samuelle"), Vec::<String>::new());
        assert_eq!(ids("samuell"), ["3"]);
        assert!(ids("paul").is_empty() && ids("").is_empty());
    }
}
