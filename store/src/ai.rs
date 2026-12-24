//! Keys for AI assistants (MCP). A key acts as its person, on what that person can see.

use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};

use crate::people::{self, Person};
use crate::{Error, Result, Tx, line, now};

pub fn add(tx: &Tx, person: i64, name: &str, hash: &str, may_change: bool) -> Result<i64> {
    tx.execute("INSERT INTO ai_keys (person, name, hash, may_change, created) VALUES (?1, ?2, ?3, ?4, ?5)", params![person, line(name, "a name for the key", 60)?, hash, may_change, now()])?;
    Ok(tx.last_insert_rowid())
}

/// Whose key it is, whether it may change things, and its number.
pub fn whose(c: &Connection, hash: &str) -> Result<Option<(Person, bool, i64)>> {
    let found: Option<(i64, bool, i64)> = c.prepare_cached("SELECT person, may_change, id FROM ai_keys WHERE hash = ?1")?.query_row([hash], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).optional()?;
    let Some((person, may, id)) = found else { return Ok(None) };
    Ok(Some((people::by_id(c, person)?, may, id)).filter(|(p, _, _)| p.active && !p.must_change))
}

pub fn used(tx: &Tx, id: i64) -> Result<()> {
    tx.execute("UPDATE ai_keys SET seen = ?2 WHERE id = ?1", params![id, now()])?;
    Ok(())
}

pub fn list(c: &Connection, person: i64) -> Result<Vec<Value>> {
    let mut q = c.prepare_cached("SELECT id, name, may_change, created, seen FROM ai_keys WHERE person = ?1 ORDER BY id DESC")?;
    let rows = q.query_map([person], |r| {
        Ok(json!({"id": r.get::<_, i64>(0)?, "name": r.get::<_, String>(1)?, "may_change": r.get::<_, bool>(2)?, "created": r.get::<_, String>(3)?, "seen": r.get::<_, Option<String>>(4)?}))
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

pub fn remove(tx: &Tx, person: i64, id: i64) -> Result<()> {
    if tx.execute("DELETE FROM ai_keys WHERE id = ?1 AND person = ?2", params![id, person])? == 0 { Err(Error::Gone) } else { Ok(()) }
}
