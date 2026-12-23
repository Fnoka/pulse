//! Messages entre deux Pulse, et deux seulement.
//!
//! Désactivé tant que l'utilisateur n'a pas choisi un nom. Le relais (`serveur/`) ne transporte que
//! des enveloppes chiffrées ; finances, agenda, ventes et état du PC ne passent jamais par ici.
//! Le texte reçu n'est jamais donné à une IA.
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
/// Réponse de Jarvis tant que rien n'est relié.
pub const UNLINKED: &str = "Votre Pulse n'est pas encore relié à un autre. Ça se passe dans la page Messages.";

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
    identity(app)?.filter(|_| config(app).enabled).ok_or_else(|| AppError::msg("Reliez d'abord vos deux Pulse dans la page Messages."))
}
/// Un seul autre Pulse : il faut délier le premier avant d'en relier un nouveau.
fn free(app: &AppHandle) -> AppResult<()> {
    match store::person(&app.state::<Db>())? {
        Some(p) => Err(AppError::msg(format!("Votre Pulse est déjà relié à {}. Déliez-le d'abord.", p.name))),
        None => Ok(()),
    }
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

/// Annonce un événement par Windows si Pulse n'est pas devant ; après la partie si un jeu tourne.
/// Dans Pulse, la notification du haut suit les non lus et les demandes.
fn announce(app: &AppHandle, name: &str, body: &str, message: bool) {
    changed(app);
    if games::is_playing(app) {
        if message {
            app.state::<FriendsState>().held.lock().push(name.into());
        }
    } else if !focused(app) {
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
                log::warn!("demande illisible");
                return Ok(());
            };
            // Un Pulse n'est relié qu'à un seul autre : une deuxième demande est refusée d'office.
            if store::person(&db)?.is_some_and(|p| p.id != from) {
                store::uninvite(&db, r)?;
                store::queue(&db, from, &json!({ "t": "remove", "id": from }))?;
                app.state::<FriendsState>().wake.notify_one();
                return Ok(());
            }
            store::put(&db, &card, "asking", now())?;
            store::uninvite(&db, r)?;
            announce(app, &tidy_name(&card.name), "Veut relier son Pulse au vôtre. Confirmez dans Pulse.", false);
        }
        ("accepted", Some(f)) if f.state == "waiting" => {
            store::set_state(&db, from, "friend")?;
            announce(app, &f.name, "Vos deux Pulse sont reliés.", false);
            let _ = app.emit("friends://linked", &f.name);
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
                announce(app, &tidy_name(&l.name), &short(&l.text, 140), true);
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

/// La personne reliée, une fois confirmée : (identifiant, nom).
pub fn partner(app: &AppHandle) -> Option<(String, String)> {
    let p = store::person(&app.state::<Db>()).ok().flatten()?;
    (config(app).enabled && p.state == "friend").then_some((p.id, p.name))
}

/// Le nom demandé est-il celui-ci, à une faute d'écoute près ?
pub fn same_name(name: &str, wanted: &str) -> bool {
    use crate::finance::norm;
    let (n, w) = (norm(name), norm(wanted).trim().to_string());
    !w.is_empty() && n.split(' ').chain([n.as_str()]).any(|p| p == w || (w.chars().count() >= 4 && crate::jarvis::voice::distance(p, &w) <= 1))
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
    let f = store::get(&db, to)?.filter(|f| f.state == "friend").ok_or_else(|| AppError::msg("Vos deux Pulse ne sont pas reliés."))?;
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

/// Active les messages, ou change le nom et les réglages. L'identité est créée la première fois.
#[tauri::command]
pub fn friends_configure(app: AppHandle, name: String, aloud: bool) -> AppResult<()> {
    if name.trim().is_empty() {
        return Err(AppError::msg("Choisissez le nom que verra l'autre personne."));
    }
    if identity(&app)?.is_none() {
        secrets::set(SECRET, &Identity::new().to_text())?;
    }
    save(&app, &Config { enabled: true, name: tidy_name(&name), aloud })
}

#[tauri::command]
pub async fn friends_invite(app: AppHandle) -> AppResult<String> {
    let me = mine(&app)?;
    free(&app)?;
    let code = Code::new();
    let card = code.seal(&me.card(&config(&app).name)).ok_or_else(|| AppError::msg("Le code n'a pas pu être créé."))?;
    // Enregistré avant l'envoi : une réponse très rapide doit pouvoir être lue.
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

/// Tape le code de l'autre personne. Renvoie son nom ; il doit encore confirmer.
#[tauri::command]
pub async fn friends_join(app: AppHandle, code: String) -> AppResult<String> {
    let me = mine(&app)?;
    free(&app)?;
    let code = Code::parse(&code).ok_or_else(|| AppError::msg("Un code contient 16 lettres et chiffres, par exemple ABCD-EFGH-JKMN-PQRS."))?;
    let card = code.seal(&me.card(&config(&app).name)).ok_or_else(|| AppError::msg("Le code n'a pas pu être lu."))?;
    let r = link::ask(&app, json!({ "t": "redeem", "lookup": code.lookup(), "card": card })).await?;
    let card = r["card"].as_str().and_then(|c| code.open::<Card>(c)).filter(|c| c.is_from(r["owner"].as_str().unwrap_or(""))).ok_or_else(|| AppError::msg("Ce code ne correspond à personne."))?;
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

/// Délie les deux Pulse et efface la conversation de ce PC.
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

/// Messages lus depuis la notification en haut de Pulse.
#[tauri::command]
pub fn friends_read(app: AppHandle, id: String) -> AppResult<()> {
    if store::seen(&app.state::<Db>(), &id)? {
        changed(&app);
    }
    Ok(())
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

/// Arrête les messages : tout est effacé, sur le relais puis ici.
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
    fn recognizes_the_name() {
        for (name, said) in [("Sam", "sam"), ("Léa Martin", "lea"), ("Léa Martin", "Léa Martin"), ("Samuel", "samuell")] {
            assert!(same_name(name, said), "{name} / {said}");
        }
        for (name, said) in [("Sam", "Paul"), ("Sam", ""), ("Samuel", "Sam"), ("Léa", "maman")] {
            assert!(!same_name(name, said), "{name} / {said}");
        }
    }
}
