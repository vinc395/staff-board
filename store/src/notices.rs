//! What people are told, and the devices it still has to reach.
//!
//! [`tell`] writes the notice and one delivery for each of the person's devices, in the same
//! transaction as what it is about. So nothing is lost when the program stops: a delivery is only
//! taken away when a push service took it, or the phone said it has it.

use chrono::{DateTime, Duration, Local, NaiveDateTime, NaiveTime, TimeZone, Utc};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};

use crate::{Error, Result, Tx, line, no, now, people, utc};

/// The kinds people can turn off, with what they are called. ("security" and "backup" can't be.)
pub const KINDS: &[(&str, &str)] = &[
    ("assigned", "A card is given to me"),
    ("mention", "Someone mentions me"),
    ("comment", "Comments on my cards"),
    ("moved", "My cards are moved, completed or changed"),
    ("due", "Before a card of mine is due"),
    ("digest", "Daily summary of what is due and overdue"),
    ("nudge", "Someone sends me a reminder"),
    ("board", "I am added to a board"),
];

/// A notice that found no device in so many days is only kept in the list.
const LASTS: i64 = 3;

pub struct Notice<'a> {
    pub kind: &'a str,
    pub card: Option<i64>,
    pub board: Option<i64>,
    pub actor: Option<i64>,
    pub title: &'a str,
    pub body: &'a str,
    pub link: &'a str,
}

/// When quiet hours end, if `at` is inside them.
pub fn quiet_until(prefs: &Value, at: NaiveDateTime) -> Option<NaiveDateTime> {
    let time = |k: &str| NaiveTime::parse_from_str(prefs["quiet"][k].as_str()?, "%H:%M").ok();
    let (from, to) = (time("from")?, time("to")?);
    let (day, t) = (at.date(), at.time());
    if from == to {
        None
    } else if from < to {
        (t >= from && t < to).then(|| day.and_time(to))
    } else if t >= from {
        Some((day + Duration::days(1)).and_time(to))
    } else {
        (t < to).then(|| day.and_time(to))
    }
}

pub fn local_to_utc(t: NaiveDateTime) -> DateTime<Utc> {
    // (An hour that a clock change skips: the one after it.)
    Local.from_local_datetime(&t).earliest().or_else(|| Local.from_local_datetime(&(t + Duration::hours(1))).earliest()).map_or_else(|| Utc.from_utc_datetime(&t), |t| t.with_timezone(&Utc))
}

pub fn tell(tx: &Tx, person: i64, n: &Notice) -> Result<Option<i64>> {
    if n.actor == Some(person) {
        return Ok(None);
    }
    let p = people::by_id(tx, person)?;
    let off = p.prefs["off"].as_array().is_some_and(|o| o.iter().any(|k| k == n.kind));
    if !p.active || off {
        return Ok(None);
    }
    let wait = if matches!(n.kind, "test" | "security") { None } else { quiet_until(&p.prefs, Local::now().naive_local()).map(|t| utc(local_to_utc(t))) };
    let short = |s: &str, most: usize| if s.chars().count() > most { format!("{}…", s.chars().take(most - 1).collect::<String>()) } else { s.to_string() };
    tx.execute(
        "INSERT INTO notices (person, kind, card, board, actor, title, body, link, created, not_before) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        params![person, n.kind, n.card, n.board, n.actor, short(n.title, 120), short(n.body, 400), n.link, now(), wait],
    )?;
    let id = tx.last_insert_rowid();
    tx.execute("INSERT INTO deliveries (notice, device, next_try) SELECT ?1, id, ?3 FROM devices WHERE person = ?2", params![id, person, wait.unwrap_or_else(now)])?;
    tx.news_for(person);
    Ok(Some(id))
}

/// Someone changed their quiet hours: what was held back is sent when the new ones end, or now.
pub fn hold_again(tx: &Tx, person: i64) -> Result<()> {
    let until = quiet_until(&people::by_id(tx, person)?.prefs, Local::now().naive_local()).map(|t| utc(local_to_utc(t)));
    let t = now();
    tx.execute("UPDATE notices SET not_before = ?2 WHERE person = ?1 AND not_before > ?3", params![person, until, t])?;
    tx.execute("UPDATE deliveries SET next_try = ?2 WHERE tries = 0 AND next_try > ?3 AND device IN (SELECT id FROM devices WHERE person = ?1)", params![person, until.as_ref().unwrap_or(&t), t])?;
    tx.news_for(person);
    Ok(())
}

pub fn list(c: &Connection, person: i64, before: Option<i64>, most: usize) -> Result<Value> {
    let mut q = c.prepare_cached(
        "SELECT n.id, n.kind, n.title, n.body, n.link, n.created, n.read_at, a.name FROM notices n LEFT JOIN people a ON a.id = n.actor
         WHERE n.person = ?1 AND n.id < ?2 ORDER BY n.id DESC LIMIT ?3",
    )?;
    let rows = q.query_map(params![person, before.unwrap_or(i64::MAX), most as i64], |r| {
        Ok(json!({"id": r.get::<_, i64>(0)?, "kind": r.get::<_, String>(1)?, "title": r.get::<_, String>(2)?, "body": r.get::<_, String>(3)?, "link": r.get::<_, String>(4)?,
            "created": r.get::<_, String>(5)?, "read": r.get::<_, Option<String>>(6)?.is_some(), "actor": r.get::<_, Option<String>>(7)?}))
    })?;
    Ok(json!({"notices": rows.collect::<Result<Vec<_>, _>>()?, "unread": unread(c, person)?}))
}

pub fn unread(c: &Connection, person: i64) -> Result<i64> {
    Ok(c.prepare_cached("SELECT COUNT(*) FROM notices WHERE person = ?1 AND read_at IS NULL")?.query_row([person], |r| r.get(0))?)
}

/// The numbers of what is still unread, the newest ones: a phone takes the others off its screen.
pub fn still_unread(c: &Connection, person: i64) -> Result<Vec<i64>> {
    let mut q = c.prepare_cached("SELECT id FROM notices WHERE person = ?1 AND read_at IS NULL ORDER BY id DESC LIMIT 200")?;
    Ok(q.query_map([person], |r| r.get(0))?.collect::<Result<_, _>>()?)
}

/// Read: one, or everything up to `up_to`. Reading it somewhere means other devices needn't ring.
pub fn read(tx: &Tx, person: i64, one: Option<i64>, up_to: Option<i64>) -> Result<()> {
    let (from, to) = match (one, up_to) {
        (Some(id), _) => (id, id),
        (None, Some(id)) => (0, id),
        _ => return Ok(()),
    };
    tx.execute("DELETE FROM deliveries WHERE notice IN (SELECT id FROM notices WHERE person = ?1 AND id BETWEEN ?2 AND ?3 AND read_at IS NULL)", params![person, from, to])?;
    tx.execute("UPDATE notices SET read_at = ?4 WHERE person = ?1 AND id BETWEEN ?2 AND ?3 AND read_at IS NULL", params![person, from, to, now()])?;
    tx.news_for(person);
    Ok(())
}

// ----- devices -----------------------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct Device {
    pub id: i64,
    pub person: i64,
    pub kind: String,
    pub name: String,
    /// A browser's push address, an iPhone's token, or the fingerprint of an Android phone's own key.
    pub address: String,
    pub p256dh: Option<String>,
    pub auth: Option<String>,
}

fn device(r: &rusqlite::Row) -> rusqlite::Result<Device> {
    Ok(Device { id: r.get(0)?, person: r.get(1)?, kind: r.get(2)?, name: r.get(3)?, address: r.get(4)?, p256dh: r.get(5)?, auth: r.get(6)? })
}

/// At most so many devices for one person: the longest unused goes first.
const MOST_DEVICES: i64 = 12;

pub fn add_device(tx: &Tx, person: i64, kind: &str, name: &str, address: &str, keys: Option<(&str, &str)>) -> Result<i64> {
    if !["browser", "android", "ios"].contains(&kind) || address.is_empty() || address.len() > 2000 {
        return no("This device can't be registered.");
    }
    let name = line(name, "a name for the device", 80)?;
    // The same phone or browser again, perhaps with someone else signed in: it is theirs now.
    tx.execute("DELETE FROM devices WHERE address = ?1 AND person <> ?2", params![address, person])?;
    tx.execute(
        "INSERT INTO devices (person, kind, name, address, p256dh, auth, created, seen) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7)
         ON CONFLICT (address) DO UPDATE SET name = ?3, p256dh = ?5, auth = ?6, seen = ?7, trouble = NULL",
        params![person, kind, name, address, keys.map(|k| k.0), keys.map(|k| k.1), now()],
    )?;
    let id = tx.query_row("SELECT id FROM devices WHERE address = ?1", [address], |r| r.get(0))?;
    tx.execute("DELETE FROM devices WHERE person = ?1 AND id NOT IN (SELECT id FROM devices WHERE person = ?1 ORDER BY COALESCE(seen, created) DESC, id DESC LIMIT ?2)", params![person, MOST_DEVICES])?;
    Ok(id)
}

pub fn devices(c: &Connection, person: i64) -> Result<Vec<Value>> {
    let mut q = c.prepare_cached("SELECT id, kind, name, created, seen, last_ok, trouble, (SELECT COUNT(*) FROM deliveries WHERE device = devices.id) FROM devices WHERE person = ?1 ORDER BY id DESC")?;
    let rows = q.query_map([person], |r| {
        Ok(json!({"id": r.get::<_, i64>(0)?, "kind": r.get::<_, String>(1)?, "name": r.get::<_, String>(2)?, "created": r.get::<_, String>(3)?, "seen": r.get::<_, Option<String>>(4)?,
            "last_ok": r.get::<_, Option<String>>(5)?, "trouble": r.get::<_, Option<String>>(6)?, "waiting": r.get::<_, i64>(7)?}))
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

pub fn remove_device(tx: &Tx, person: i64, id: i64) -> Result<()> {
    if tx.execute("DELETE FROM devices WHERE id = ?1 AND person = ?2", params![id, person])? == 0 { Err(Error::Gone) } else { Ok(()) }
}

/// The device with this address, when its person may still sign in.
pub fn device_at(c: &Connection, address: &str) -> Result<Option<Device>> {
    let q = "SELECT d.id, d.person, d.kind, d.name, d.address, d.p256dh, d.auth FROM devices d JOIN people p ON p.id = d.person WHERE d.address = ?1 AND p.active = 1";
    Ok(c.prepare_cached(q)?.query_row([address], device).optional()?)
}

pub fn device_seen(tx: &Tx, id: i64) -> Result<()> {
    tx.execute("UPDATE devices SET seen = ?2, trouble = NULL WHERE id = ?1", params![id, now()])?;
    Ok(())
}

// ----- deliveries --------------------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct Delivery {
    pub notice: i64,
    pub device: Device,
    pub tries: i64,
    pub message: Value,
}

const MESSAGE: &str = "l.notice, l.tries, n.kind, n.title, n.body, n.link, n.created, (SELECT COUNT(*) FROM notices u WHERE u.person = n.person AND u.read_at IS NULL)";

fn delivery(r: &rusqlite::Row) -> rusqlite::Result<Delivery> {
    let id: i64 = r.get(7)?;
    Ok(Delivery {
        notice: id,
        device: device(r)?,
        tries: r.get(8)?,
        message: json!({"id": id, "kind": r.get::<_, String>(9)?, "title": r.get::<_, String>(10)?, "body": r.get::<_, String>(11)?, "link": r.get::<_, String>(12)?, "created": r.get::<_, String>(13)?, "unread": r.get::<_, i64>(14)?}),
    })
}

/// What has to go out now through a push service (browsers and iPhones).
pub fn to_send(c: &Connection, most: i64) -> Result<Vec<Delivery>> {
    let mut q = c.prepare_cached(&format!(
        "SELECT d.id, d.person, d.kind, d.name, d.address, d.p256dh, d.auth, {MESSAGE} FROM deliveries l JOIN devices d ON d.id = l.device JOIN notices n ON n.id = l.notice
         WHERE d.kind <> 'android' AND l.next_try <= ?1 ORDER BY l.next_try, l.notice LIMIT ?2"
    ))?;
    Ok(q.query_map(params![now(), most], delivery)?.collect::<Result<_, _>>()?)
}

/// What one Android phone hasn't got yet.
pub fn waiting_for(c: &Connection, device: i64) -> Result<Vec<Delivery>> {
    let mut q = c.prepare_cached(&format!(
        "SELECT d.id, d.person, d.kind, d.name, d.address, d.p256dh, d.auth, {MESSAGE} FROM deliveries l JOIN devices d ON d.id = l.device JOIN notices n ON n.id = l.notice
         WHERE l.device = ?1 AND l.next_try <= ?2 ORDER BY l.notice LIMIT 50"
    ))?;
    Ok(q.query_map(params![device, now()], delivery)?.collect::<Result<_, _>>()?)
}

pub fn delivered(tx: &Tx, device: i64, notices: &[i64]) -> Result<()> {
    for n in notices {
        tx.execute("DELETE FROM deliveries WHERE device = ?1 AND notice = ?2", params![device, n])?;
    }
    tx.execute("UPDATE devices SET last_ok = ?2, trouble = NULL WHERE id = ?1", params![device, now()])?;
    Ok(())
}

/// It didn't work this time: again later, each time a little later (half a minute up to an hour).
pub fn try_later(tx: &Tx, device: i64, notice: i64, tries: i64, why: &str) -> Result<()> {
    let wait = (30_i64 << tries.clamp(0, 7)).min(3600);
    tx.execute("UPDATE deliveries SET tries = tries + 1, next_try = ?3 WHERE device = ?1 AND notice = ?2", params![device, notice, utc(Utc::now() + Duration::seconds(wait))])?;
    tx.execute("UPDATE devices SET trouble = ?2 WHERE id = ?1", params![device, why.chars().take(200).collect::<String>()])?;
    Ok(())
}

/// The push service says this browser or phone no longer listens.
pub fn device_gone(tx: &Tx, device: i64) -> Result<()> {
    tx.execute("DELETE FROM devices WHERE id = ?1", [device])?;
    Ok(())
}

/// Old deliveries stop, and notices nobody needs any more go.
pub fn tidy(tx: &Tx) -> Result<()> {
    let before = |days: i64| utc(Utc::now() - Duration::days(days));
    tx.execute("DELETE FROM deliveries WHERE notice IN (SELECT id FROM notices WHERE COALESCE(not_before, created) < ?1)", [before(LASTS)])?;
    tx.execute("DELETE FROM notices WHERE created < ?1", [before(120)])?;
    tx.execute("DELETE FROM reminded WHERE at < ?1", [before(400)])?;
    crate::security::tidy(tx)?;
    Ok(())
}
