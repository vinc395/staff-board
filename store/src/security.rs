//! What owners can look up afterwards: sign-ins and refusals, first passwords, who may do what, and
//! what was opened to the internet. Written with the change itself. No password, code or key is ever
//! in it.

use rusqlite::{Connection, params};
use serde_json::{Value, json};

use crate::{Result, Tx, now};

/// So many lines are kept, the newest ones. Wrong passwords are counted apart, so that someone who
/// keeps trying can't push the rest out.
const MOST: i64 = 4000;
const MOST_WRONG: i64 = 1000;
pub const WRONG: &str = "wrong";
const IN: &str = "in";

/// `what` is a short word to tell kinds apart; `words` say what `person` did, or what happened to them.
pub fn note(tx: &Tx, person: Option<i64>, what: &str, words: &str, place: &str) -> Result<()> {
    let short = |s: &str, most: usize| s.chars().filter(|c| !c.is_control()).take(most).collect::<String>();
    tx.execute("INSERT INTO security (at, person, what, words, place) VALUES (?1, ?2, ?3, ?4, ?5)", params![now(), person.filter(|p| *p > 0), what, short(words, 300), short(place, 120)])?;
    Ok(())
}

/// Someone signed in. True when it is a kind of device they never used before (and not their first).
pub fn signed_in(tx: &Tx, person: i64, device: &str, place: &str) -> Result<bool> {
    let words = format!("signed in with {}", device.replacen("A ", "a ", usize::from(device.starts_with("A "))));
    let there = |sql: &str, given: &[&dyn rusqlite::ToSql]| -> Result<bool> { Ok(tx.prepare_cached(sql)?.exists(given)?) };
    let ever = there("SELECT 1 FROM sessions WHERE person = ?1 UNION ALL SELECT 1 FROM security WHERE person = ?1 AND what = 'in'", &[&person])?;
    let known = there("SELECT 1 FROM sessions WHERE person = ?1 AND device = ?2 UNION ALL SELECT 1 FROM security WHERE person = ?1 AND what = 'in' AND words = ?3", &[&person, &device, &words])?;
    note(tx, Some(person), IN, &words, place)?;
    Ok(ever && !known)
}

pub fn list(c: &Connection, before: Option<i64>, most: usize) -> Result<Vec<Value>> {
    let mut q = c.prepare_cached("SELECT s.id, s.at, p.name, s.what, s.words, s.place FROM security s LEFT JOIN people p ON p.id = s.person WHERE s.id < ?1 ORDER BY s.id DESC LIMIT ?2")?;
    let rows = q.query_map(params![before.unwrap_or(i64::MAX), most as i64], |r| {
        Ok(json!({"id": r.get::<_, i64>(0)?, "at": r.get::<_, String>(1)?, "who": r.get::<_, Option<String>>(2)?, "what": r.get::<_, String>(3)?, "words": r.get::<_, String>(4)?, "place": r.get::<_, String>(5)?}))
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

pub fn tidy(tx: &Tx) -> Result<()> {
    for (which, most) in [("what = ?1", MOST_WRONG), ("what <> ?1", MOST)] {
        tx.execute(&format!("DELETE FROM security WHERE {which} AND id <= (SELECT id FROM security WHERE {which} ORDER BY id DESC LIMIT 1 OFFSET ?2)"), params![WRONG, most])?;
    }
    Ok(())
}
