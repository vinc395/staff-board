//! The people who sign in, their sessions and what they chose for themselves.

use rusqlite::{Connection, OptionalExtension, Row, params};
use serde_json::{Value, json};

use crate::{Error, Me, Result, Tx, Via, line, no, now};

#[derive(Debug, Clone)]
pub struct Person {
    pub id: i64,
    pub username: String,
    pub name: String,
    pub password: String,
    pub owner: bool,
    pub active: bool,
    pub must_change: bool,
    /// Sealed by the program; none without a second sign-in step.
    pub second_step: Option<String>,
    pub second_step_last: i64,
    pub prefs: Value,
}

impl Person {
    pub fn me(&self) -> Me {
        Me { id: self.id, username: self.username.clone(), name: self.name.clone(), owner: self.owner, via: Via::Person }
    }
}

const COLUMNS: &str = "id, username, name, password, role, active, must_change, second_step, second_step_last, prefs";

fn person(r: &Row) -> rusqlite::Result<Person> {
    Ok(Person {
        id: r.get(0)?,
        username: r.get(1)?,
        name: r.get(2)?,
        password: r.get(3)?,
        owner: r.get::<_, String>(4)? == "owner",
        active: r.get(5)?,
        must_change: r.get(6)?,
        second_step: r.get(7)?,
        second_step_last: r.get(8)?,
        prefs: serde_json::from_str(&r.get::<_, String>(9)?).unwrap_or_else(|_| json!({})),
    })
}

pub fn by_id(c: &Connection, id: i64) -> Result<Person> {
    c.prepare_cached(&format!("SELECT {COLUMNS} FROM people WHERE id = ?1"))?.query_row([id], person).optional()?.ok_or(Error::Gone)
}

pub fn by_username(c: &Connection, username: &str) -> Result<Option<Person>> {
    Ok(c.prepare_cached(&format!("SELECT {COLUMNS} FROM people WHERE username = ?1"))?.query_row([username.trim()], person).optional()?)
}

pub fn all(c: &Connection) -> Result<Vec<Person>> {
    let mut q = c.prepare_cached(&format!("SELECT {COLUMNS} FROM people ORDER BY active DESC, name COLLATE NOCASE"))?;
    Ok(q.query_map([], person)?.collect::<Result<_, _>>()?)
}

pub fn any(c: &Connection) -> Result<bool> {
    Ok(c.query_row("SELECT EXISTS (SELECT 1 FROM people)", [], |r| r.get(0))?)
}

/// Sign-in names are short and plain, so they can be mentioned as @name.
fn username_of(typed: &str) -> Result<String> {
    let t = typed.trim().to_lowercase();
    let fine = (2..=30).contains(&t.chars().count()) && t.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_')) && t.starts_with(|c: char| c.is_ascii_alphanumeric());
    if fine { Ok(t) } else { no("A sign-in name has 2 to 30 letters, digits, dots or dashes, without spaces, for example aisyah.") }
}

pub fn add(tx: &Tx, username: &str, name: &str, password_hash: &str, owner: bool, must_change: bool) -> Result<i64> {
    let (username, name) = (username_of(username)?, line(name, "a name", 80)?);
    if by_username(tx, &username)?.is_some() {
        return no(format!("Someone signs in as {username} already. Choose another sign-in name."));
    }
    tx.execute(
        "INSERT INTO people (username, name, password, role, must_change, created) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![username, name, password_hash, if owner { "owner" } else { "member" }, must_change, now()],
    )?;
    Ok(tx.last_insert_rowid())
}

pub fn change(tx: &Tx, id: i64, name: Option<&str>, owner: Option<bool>, active: Option<bool>) -> Result<()> {
    let had = by_id(tx, id)?;
    if let Some(n) = name {
        tx.execute("UPDATE people SET name = ?2 WHERE id = ?1", params![id, line(n, "a name", 80)?])?;
    }
    if let Some(o) = owner {
        tx.execute("UPDATE people SET role = ?2 WHERE id = ?1", params![id, if o { "owner" } else { "member" }])?;
        if !o && had.owner {
            crate::boards::only_those_who_see(tx, None)?;
        }
    }
    if let Some(a) = active {
        tx.execute("UPDATE people SET active = ?2 WHERE id = ?1", params![id, a])?;
        if !a {
            // Whoever left is signed out everywhere, and their phone hears nothing more.
            tx.execute("DELETE FROM sessions WHERE person = ?1", [id])?;
            end_keys(tx, id)?;
        }
    }
    let owners: i64 = tx.query_row("SELECT COUNT(*) FROM people WHERE role = 'owner' AND active = 1", [], |r| r.get(0))?;
    if owners == 0 {
        return no(format!("{} is the only owner. Make someone else an owner first.", had.name));
    }
    Ok(())
}

/// What goes on without signing in: phones and browsers that are told, AI assistants, the calendar's
/// address. Whoever had someone's password for a while could have made one for themselves.
fn end_keys(tx: &Tx, id: i64) -> Result<()> {
    for sql in ["DELETE FROM devices WHERE person = ?1", "DELETE FROM ai_keys WHERE person = ?1", "DELETE FROM feeds WHERE person = ?1"] {
        tx.execute(sql, [id])?;
    }
    tx.news_for(id);
    Ok(())
}

/// A new password. Everywhere else this person is signed in ends, except the session `keep`; so does
/// everything that has a key of its own. (A page or app that stays signed in registers again.)
pub fn set_password(tx: &Tx, id: i64, hash: &str, must_change: bool, keep: Option<&str>) -> Result<()> {
    tx.execute("UPDATE people SET password = ?2, must_change = ?3 WHERE id = ?1", params![id, hash, must_change])?;
    tx.execute("DELETE FROM sessions WHERE person = ?1 AND hash IS NOT ?2", params![id, keep])?;
    end_keys(tx, id)
}

pub fn set_second_step(tx: &Tx, id: i64, sealed: Option<&str>, recovery: &[String]) -> Result<()> {
    tx.execute("UPDATE people SET second_step = ?2, second_step_last = 0 WHERE id = ?1", params![id, sealed])?;
    tx.execute("DELETE FROM recovery_codes WHERE person = ?1", [id])?;
    for h in recovery {
        tx.execute("INSERT INTO recovery_codes (person, hash) VALUES (?1, ?2)", params![id, h])?;
    }
    Ok(())
}

/// Whether this code's half minute wasn't used before; it is from now on.
pub fn use_step(tx: &Tx, id: i64, step: i64) -> Result<bool> {
    Ok(tx.execute("UPDATE people SET second_step_last = ?2 WHERE id = ?1 AND second_step_last < ?2", params![id, step])? == 1)
}

pub fn use_recovery(tx: &Tx, id: i64, hash: &str) -> Result<bool> {
    Ok(tx.execute("DELETE FROM recovery_codes WHERE person = ?1 AND hash = ?2", params![id, hash])? == 1)
}

/// What people choose for themselves. Unknown words are left out.
pub fn set_prefs(tx: &Tx, id: i64, given: &Value) -> Result<()> {
    let mut p = by_id(tx, id)?.prefs;
    for key in ["off", "quiet", "digest", "theme"] {
        if let Some(v) = given.get(key) {
            p[key] = v.clone();
        }
    }
    let time = |v: &Value| v.as_str().is_some_and(|s| chrono::NaiveTime::parse_from_str(s, "%H:%M").is_ok());
    if !p["quiet"].is_null() && !(time(&p["quiet"]["from"]) && time(&p["quiet"]["to"])) {
        return no("Quiet hours need two times, for example 20:00 and 07:00.");
    }
    if p["digest"].as_str().is_some_and(|s| !s.is_empty()) && !time(&p["digest"]) {
        return no("The daily summary needs a time, for example 12:00.");
    }
    tx.execute("UPDATE people SET prefs = ?2 WHERE id = ?1", params![id, p.to_string()])?;
    if given.get("quiet").is_some() {
        crate::notices::hold_again(tx, id)?;
    }
    Ok(())
}

// ----- sessions ----------------------------------------------------------------------------------------

/// So long a device stays signed in without being used.
const STAYS: i64 = 30;

pub fn start_session(tx: &Tx, person: i64, hash: &str, device: &str, outside: bool) -> Result<()> {
    let t = chrono::Utc::now();
    tx.execute("DELETE FROM sessions WHERE expires < ?1", [now()])?;
    tx.execute(
        "INSERT INTO sessions (hash, person, created, seen, expires, device, outside) VALUES (?1, ?2, ?3, ?3, ?4, ?5, ?6)",
        params![hash, person, now(), crate::utc(t + chrono::Duration::days(STAYS)), device.chars().take(120).collect::<String>(), outside],
    )?;
    Ok(())
}

/// Who a session belongs to, and when it was last used.
pub fn session(c: &Connection, hash: &str) -> Result<Option<(Person, String)>> {
    let found: Option<(i64, String)> =
        c.prepare_cached("SELECT person, seen FROM sessions WHERE hash = ?1 AND expires > ?2")?.query_row(params![hash, now()], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
    let Some((id, seen)) = found else { return Ok(None) };
    Ok(Some((by_id(c, id)?, seen)).filter(|(p, _)| p.active))
}

pub fn session_used(tx: &Tx, hash: &str) -> Result<()> {
    tx.execute("UPDATE sessions SET seen = ?2, expires = ?3 WHERE hash = ?1", params![hash, now(), crate::utc(chrono::Utc::now() + chrono::Duration::days(STAYS))])?;
    Ok(())
}

pub fn end_session(tx: &Tx, hash: &str) -> Result<()> {
    tx.execute("DELETE FROM sessions WHERE hash = ?1", [hash])?;
    Ok(())
}

/// End everything but this session: a lost phone hears nothing more either.
pub fn end_others(tx: &Tx, person: i64, keep: &str) -> Result<usize> {
    end_keys(tx, person)?;
    Ok(tx.execute("DELETE FROM sessions WHERE person = ?1 AND hash <> ?2", params![person, keep])?)
}

// ----- one's own dates, for another calendar --------------------------------------------------------------

/// A new address for someone's calendar; the one before ends. None: there is none any more.
pub fn set_feed(tx: &Tx, person: i64, hash: Option<&str>) -> Result<()> {
    tx.execute("DELETE FROM feeds WHERE person = ?1", [person])?;
    if let Some(h) = hash {
        tx.execute("INSERT INTO feeds (person, hash, created) VALUES (?1, ?2, ?3)", params![person, h, now()])?;
    }
    Ok(())
}

pub fn feed(c: &Connection, person: i64) -> Result<Option<Value>> {
    Ok(c.prepare_cached("SELECT created, seen FROM feeds WHERE person = ?1")?.query_row([person], |r| Ok(json!({"created": r.get::<_, String>(0)?, "seen": r.get::<_, Option<String>>(1)?}))).optional()?)
}

/// Whose calendar this is, when they may still sign in.
pub fn of_feed(c: &Connection, hash: &str) -> Result<Option<Person>> {
    let id: Option<i64> = c.prepare_cached("SELECT person FROM feeds WHERE hash = ?1")?.query_row([hash], |r| r.get(0)).optional()?;
    let Some(id) = id else { return Ok(None) };
    Ok(Some(by_id(c, id)?).filter(|p| p.active && !p.must_change))
}

pub fn feed_seen(tx: &Tx, person: i64) -> Result<()> {
    tx.execute("UPDATE feeds SET seen = ?2 WHERE person = ?1", params![person, now()])?;
    Ok(())
}

pub fn sessions(c: &Connection, person: i64, this: &str) -> Result<Vec<Value>> {
    let mut q = c.prepare_cached("SELECT hash, device, created, seen, outside FROM sessions WHERE person = ?1 AND expires > ?2 ORDER BY seen DESC")?;
    let rows = q.query_map(params![person, now()], |r| {
        Ok(json!({"this": r.get::<_, String>(0)? == this, "device": r.get::<_, String>(1)?, "created": r.get::<_, String>(2)?, "seen": r.get::<_, String>(3)?, "outside": r.get::<_, bool>(4)?}))
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}
