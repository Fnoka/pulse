//! La personne reliée, la conversation et les envois en attente, dans la base de ce PC.
use super::crypto::{Card, Letter};
use crate::{db::Db, error::AppResult};
use rusqlite::{params, OptionalExtension, Row};
use serde::Serialize;
use serde_json::Value;

/// waiting : j'ai tapé son code, il doit confirmer · asking : il a tapé le mien, à moi de confirmer ·
/// friend · gone : l'amitié est finie, la conversation reste lisible.
#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Friend {
    pub id: String,
    pub name: String,
    #[serde(skip)]
    pub key: String,
    pub state: String,
    pub last: Option<String>,
    pub last_mine: bool,
    pub at: i64,
    pub unread: i64,
}

/// waiting : pas encore parti · sent : chez le relais · delivered : arrivé sur l'autre PC · failed.
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Message {
    pub id: String,
    pub mine: bool,
    pub text: String,
    pub at: i64,
    pub state: String,
    pub seen: bool,
}

fn friend(r: &Row) -> rusqlite::Result<Friend> {
    Ok(Friend { id: r.get(0)?, name: r.get(1)?, key: r.get(2)?, state: r.get(3)?, at: r.get(4)?, last: r.get(5)?, last_mine: r.get::<_, Option<bool>>(6)?.unwrap_or(false), unread: r.get(7)? })
}
const FRIEND: &str = "SELECT f.id, f.name, f.key, f.state, COALESCE(m.at, f.at), m.text, m.mine,
        (SELECT COUNT(*) FROM friend_messages u WHERE u.friend = f.id AND u.mine = 0 AND u.seen = 0)
     FROM friends f LEFT JOIN friend_messages m ON m.rowid = (SELECT rowid FROM friend_messages x WHERE x.friend = f.id ORDER BY x.at DESC, x.rowid DESC LIMIT 1)";

pub fn all(db: &Db) -> AppResult<Vec<Friend>> {
    let c = db.0.lock();
    let mut st = c.prepare(&format!("{FRIEND} ORDER BY COALESCE(m.at, f.at) DESC"))?;
    let v = st.query_map([], friend)?.collect::<Result<_, _>>()?;
    Ok(v)
}

pub fn get(db: &Db, id: &str) -> AppResult<Option<Friend>> {
    Ok(db.0.lock().query_row(&format!("{FRIEND} WHERE f.id = ?1"), params![id], friend).optional()?)
}

/// La personne reliée à ce Pulse, ou en train de l'être. Il n'y en a qu'une.
pub fn person(db: &Db) -> AppResult<Option<Friend>> {
    Ok(all(db)?.into_iter().find(|f| f.state != "gone"))
}

/// Ajoute la personne, ou met à jour sa carte. La clé d'un ami confirmé ne change jamais en silence.
pub fn put(db: &Db, card: &Card, state: &str, now: i64) -> AppResult<()> {
    db.0.lock().execute(
        "INSERT INTO friends(id, name, key, state, at) VALUES(?1, ?2, ?3, ?4, ?5)
         ON CONFLICT(id) DO UPDATE SET name = excluded.name, key = excluded.key, state = excluded.state, at = excluded.at WHERE friends.state <> 'friend'",
        params![card.id, super::tidy_name(&card.name), card.key, state, now],
    )?;
    Ok(())
}

pub fn set_state(db: &Db, id: &str, state: &str) -> AppResult<()> {
    db.0.lock().execute("UPDATE friends SET state = ?2 WHERE id = ?1", params![id, state])?;
    Ok(())
}

pub fn rename(db: &Db, id: &str, name: &str) -> AppResult<()> {
    db.0.lock().execute("UPDATE friends SET name = ?2 WHERE id = ?1", params![id, super::tidy_name(name)])?;
    Ok(())
}

/// Efface la personne et sa conversation.
pub fn erase(db: &Db, id: &str) -> AppResult<()> {
    let c = db.0.lock();
    c.execute("DELETE FROM friend_messages WHERE friend = ?1", params![id])?;
    c.execute("DELETE FROM friends WHERE id = ?1", params![id])?;
    Ok(())
}

/// Fin d'une amitié : la conversation reste, ce qui n'était pas parti ne partira plus.
pub fn end(db: &Db, id: &str) -> AppResult<()> {
    let c = db.0.lock();
    c.execute("DELETE FROM friend_outbox WHERE friend = ?1", params![id])?;
    c.execute("UPDATE friend_messages SET state = 'failed' WHERE friend = ?1 AND state = 'waiting'", params![id])?;
    c.execute("UPDATE friends SET state = 'gone' WHERE id = ?1", params![id])?;
    Ok(())
}

pub fn messages(db: &Db, id: &str) -> AppResult<Vec<Message>> {
    let c = db.0.lock();
    let mut st = c.prepare("SELECT id, mine, text, at, state, seen FROM (SELECT rowid AS n, * FROM friend_messages WHERE friend = ?1 ORDER BY at DESC, rowid DESC LIMIT 300) ORDER BY at, n")?;
    let v = st.query_map(params![id], |r| Ok(Message { id: r.get(0)?, mine: r.get(1)?, text: r.get(2)?, at: r.get(3)?, state: r.get(4)?, seen: r.get(5)? }))?.collect::<Result<_, _>>()?;
    Ok(v)
}

/// Message reçu. `false` s'il était déjà là (renvoi).
pub fn receive(db: &Db, l: &Letter, at: i64) -> AppResult<bool> {
    Ok(db.0.lock().execute("INSERT OR IGNORE INTO friend_messages(id, friend, mine, text, at, state, seen) VALUES(?1, ?2, 0, ?3, ?4, 'delivered', 0)", params![l.id, l.from, l.text, at])? > 0)
}

pub fn write(db: &Db, l: &Letter) -> AppResult<()> {
    db.0.lock().execute("INSERT INTO friend_messages(id, friend, mine, text, at, state, seen) VALUES(?1, ?2, 1, ?3, ?4, 'waiting', 1)", params![l.id, l.to, l.text, l.at])?;
    Ok(())
}

/// Avance l'état d'un message envoyé, sans jamais revenir en arrière.
pub fn mark(db: &Db, friend: &str, id: &str, state: &str) -> AppResult<()> {
    db.0.lock().execute("UPDATE friend_messages SET state = ?3 WHERE id = ?1 AND friend = ?2 AND mine = 1 AND state <> 'delivered'", params![id, friend, state])?;
    Ok(())
}

pub fn seen(db: &Db, friend: &str) -> AppResult<bool> {
    Ok(db.0.lock().execute("UPDATE friend_messages SET seen = 1 WHERE friend = ?1 AND seen = 0", params![friend])? > 0)
}

/// Messages non lus, du plus ancien au plus récent : (ami, texte).
pub fn unread(db: &Db) -> AppResult<Vec<(String, String)>> {
    let c = db.0.lock();
    let mut st = c.prepare("SELECT f.name, m.text FROM friend_messages m JOIN friends f ON f.id = m.friend WHERE m.mine = 0 AND m.seen = 0 ORDER BY m.at, m.rowid LIMIT 200")?;
    let v = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?;
    Ok(v)
}

// ---------------- À remettre au relais ----------------

pub fn queue(db: &Db, friend: &str, body: &Value) -> AppResult<()> {
    db.0.lock().execute("INSERT INTO friend_outbox(friend, body) VALUES(?1, ?2)", params![friend, body.to_string()])?;
    Ok(())
}
pub fn next_out(db: &Db) -> AppResult<Option<(i64, String, Value)>> {
    let row: Option<(i64, String, String)> = db.0.lock().query_row("SELECT n, friend, body FROM friend_outbox ORDER BY n LIMIT 1", [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).optional()?;
    Ok(row.map(|(n, f, b)| (n, f, serde_json::from_str(&b).unwrap_or(Value::Null))))
}
pub fn sent(db: &Db, n: i64) -> AppResult<()> {
    db.0.lock().execute("DELETE FROM friend_outbox WHERE n = ?1", params![n])?;
    Ok(())
}

// ---------------- Invitations ----------------

pub fn invite(db: &Db, lookup: &str, code: &str, until: i64) -> AppResult<()> {
    db.0.lock().execute("INSERT INTO friend_invites(lookup, code, until) VALUES(?1, ?2, ?3)", params![lookup, code, until])?;
    Ok(())
}
pub fn invites(db: &Db, now: i64) -> AppResult<Vec<(String, String, i64)>> {
    let c = db.0.lock();
    c.execute("DELETE FROM friend_invites WHERE until < ?1", params![now])?;
    let mut st = c.prepare("SELECT lookup, code, until FROM friend_invites ORDER BY until DESC")?;
    let v = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<Result<_, _>>()?;
    Ok(v)
}
pub fn uninvite(db: &Db, lookup: &str) -> AppResult<()> {
    db.0.lock().execute("DELETE FROM friend_invites WHERE lookup = ?1", params![lookup])?;
    Ok(())
}

pub fn wipe(db: &Db) -> AppResult<()> {
    db.0.lock().execute_batch("DELETE FROM friend_messages; DELETE FROM friends; DELETE FROM friend_outbox; DELETE FROM friend_invites;")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::crypto::Identity;
    use super::*;
    use serde_json::json;

    #[test]
    fn keeps_a_conversation() {
        let dir = std::env::temp_dir().join(format!("pulse-amis-{}", uuid::Uuid::new_v4()));
        let db = Db::open(&dir.join("t.db")).unwrap();
        let (me, sam) = (Identity::new(), Identity::new());
        let card = sam.card("  Sam\n le   grand ");
        put(&db, &card, "asking", 10).unwrap();
        assert_eq!(get(&db, &sam.id()).unwrap().unwrap().name, "Sam le grand");
        set_state(&db, &sam.id(), "friend").unwrap();
        // Une autre carte ne remplace pas la clé d'un ami confirmé.
        let pirate = Identity::new();
        put(&db, &pirate.card("Pirate"), "asking", 11).unwrap();
        erase(&db, &pirate.id()).unwrap();
        let mut fake = card.clone();
        fake.key = "autre".into();
        put(&db, &fake, "asking", 11).unwrap();
        assert_eq!(get(&db, &sam.id()).unwrap().unwrap().key, card.key);
        assert!(person(&db).unwrap().is_some());

        let l = |id: &str, from: &str, to: &str, text: &str, at| Letter { id: id.into(), from: from.into(), to: to.into(), name: String::new(), text: text.into(), at };
        write(&db, &l("m1", &me.id(), &sam.id(), "Salut", 20)).unwrap();
        queue(&db, &sam.id(), &json!({ "t": "send", "id": "m1" })).unwrap();
        assert!(receive(&db, &l("m2", &sam.id(), &me.id(), "Yo", 0), 30).unwrap());
        assert!(!receive(&db, &l("m2", &sam.id(), &me.id(), "Yo", 0), 31).unwrap(), "déjà reçu");
        let f = get(&db, &sam.id()).unwrap().unwrap();
        assert_eq!((f.last.as_deref(), f.last_mine, f.unread, f.at), (Some("Yo"), false, 1, 30));
        assert_eq!(unread(&db).unwrap(), [("Sam le grand".into(), "Yo".into())]);
        assert!(seen(&db, &sam.id()).unwrap() && !seen(&db, &sam.id()).unwrap());

        let (n, to, body) = next_out(&db).unwrap().unwrap();
        assert_eq!((to, body["id"].as_str()), (sam.id(), Some("m1")));
        mark(&db, &sam.id(), "m1", "delivered").unwrap();
        mark(&db, &sam.id(), "m1", "sent").unwrap();
        assert_eq!(messages(&db, &sam.id()).unwrap().iter().map(|m| (m.id.as_str(), m.state.as_str())).collect::<Vec<_>>(), [("m1", "delivered"), ("m2", "delivered")]);
        sent(&db, n).unwrap();
        assert!(next_out(&db).unwrap().is_none());

        write(&db, &l("m3", &me.id(), &sam.id(), "Tu es là ?", 40)).unwrap();
        queue(&db, &sam.id(), &json!({ "t": "send", "id": "m3" })).unwrap();
        end(&db, &sam.id()).unwrap();
        assert!(next_out(&db).unwrap().is_none());
        assert_eq!(messages(&db, &sam.id()).unwrap()[2].state, "failed");
        // Déliés : la place est libre pour quelqu'un d'autre.
        assert!(person(&db).unwrap().is_none());
        invite(&db, "l", "CODE", 100).unwrap();
        assert_eq!((invites(&db, 50).unwrap().len(), invites(&db, 101).unwrap().len()), (1, 0));
        wipe(&db).unwrap();
        assert!(all(&db).unwrap().is_empty());
        drop(db);
        let _ = std::fs::remove_dir_all(dir);
    }
}
