//! What is told by the clock: cards that are due soon, and the daily summary.
//!
//! [`run`] is asked every minute. It writes down what it told, so nobody hears the same twice, also
//! when the program was closed in between.

use chrono::{Duration, NaiveDate, NaiveDateTime, NaiveTime};
use rusqlite::params;

use crate::cards::day_words;
use crate::notices::{self, Notice};
use crate::{Result, Tx, now, people};

/// The daily summary comes at noon, unless someone chose another time or none.
pub const DIGEST: &str = "12:00";

/// Which reminder of a date is due at `at`, if any.
///
/// With a time: a day before (not when that is long past), and an hour before. Without one: on the
/// morning of the day.
pub fn step(due: &str, at: NaiveDateTime) -> Option<&'static str> {
    if due.len() == 10 {
        let day = NaiveDate::parse_from_str(due, "%Y-%m-%d").ok()?;
        let (from, to) = (day.and_hms_opt(8, 0, 0)?, day.and_hms_opt(18, 0, 0)?);
        return (at >= from && at < to).then_some("today");
    }
    let t = NaiveDateTime::parse_from_str(due, "%Y-%m-%dT%H:%M").ok()?;
    let left = t - at;
    if left <= Duration::zero() {
        None
    } else if left <= Duration::hours(1) {
        Some("hour")
    } else if left <= Duration::hours(24) && left > Duration::hours(12) {
        Some("day")
    } else {
        None
    }
}

fn once(tx: &Tx, card: i64, person: i64, due: &str, step: &str) -> Result<bool> {
    Ok(tx.execute("INSERT OR IGNORE INTO reminded (card, person, due, step, at) VALUES (?1, ?2, ?3, ?4, ?5)", params![card, person, due, step, now()])? == 1)
}

pub fn run(tx: &Tx, at: NaiveDateTime) -> Result<usize> {
    let mut told = 0;
    let day = |d: i64| (at.date() + Duration::days(d)).format("%Y-%m-%d").to_string();
    let soon: Vec<(i64, i64, String, String, i64, String)> = tx
        .prepare_cached(
            "SELECT k.id, k.board, k.title, k.due, cp.person, b.name FROM cards k JOIN card_people cp ON cp.card = k.id JOIN lists l ON l.id = k.list JOIN boards b ON b.id = k.board
             WHERE k.due >= ?1 AND k.due < ?2 AND k.done = 0 AND k.archived = 0 AND l.archived = 0 AND b.closed = 0",
        )?
        .query_map(params![day(0), day(2)], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)))?
        .collect::<Result<_, _>>()?;
    for (card, board, title, due, person, board_name) in soon {
        let Some(step) = step(&due, at) else { continue };
        if !crate::boards::is_on(tx, board, person)? {
            continue;
        }
        if once(tx, card, person, &due, step)? {
            let body = format!("Due {}.\n{board_name}", day_words(&due));
            told += usize::from(notices::tell(tx, person, &Notice { kind: "due", card: Some(card), board: Some(board), actor: None, title: &title, body: &body, link: &format!("/b/{board}/c/{card}") })?.is_some());
        }
    }
    told += digests(tx, at)?;
    Ok(told)
}

/// Each person's own open cards that are overdue or due today or tomorrow. Nobody gets an empty summary, and
/// completed or archived cards aren't in it.
fn digests(tx: &Tx, at: NaiveDateTime) -> Result<usize> {
    let day = |n: i64| (at.date() + Duration::days(n)).format("%Y-%m-%d").to_string();
    let (today, tomorrow, after) = (day(0), day(1), day(2));
    let mut told = 0;
    for p in people::all(tx)?.into_iter().filter(|p| p.active) {
        let Ok(time) = NaiveTime::parse_from_str(p.prefs["digest"].as_str().unwrap_or(DIGEST), "%H:%M") else { continue };
        let since = at - at.date().and_time(time);
        // (A server that was off at noon still sends it in the afternoon, not at midnight.)
        if since < Duration::zero() || since > Duration::hours(6) {
            continue;
        }
        let mine: Vec<(String, String)> = tx
            .prepare_cached(
                "SELECT k.title, k.due FROM cards k JOIN card_people cp ON cp.card = k.id AND cp.person = ?1 JOIN lists l ON l.id = k.list JOIN boards b ON b.id = k.board
                 WHERE k.due < ?2 AND k.done = 0 AND k.archived = 0 AND l.archived = 0 AND b.closed = 0
                   AND (?3 OR b.open_to_all = 1 OR EXISTS (SELECT 1 FROM board_people m WHERE m.board = b.id AND m.person = ?1)) ORDER BY k.due",
            )?
            .query_map(params![p.id, after, p.owner], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<Result<_, _>>()?;
        if mine.is_empty() || !once(tx, 0, p.id, &today, "digest")? {
            continue;
        }
        let late = mine.iter().filter(|(_, d)| d.as_str() < today.as_str()).count();
        let next = mine.iter().filter(|(_, d)| d.as_str() >= tomorrow.as_str()).count();
        let title = [(mine.len() - late - next, "due today"), (late, "overdue"), (next, "due tomorrow")].iter().filter(|(n, _)| *n > 0).map(|(n, w)| format!("{n} {w}")).collect::<Vec<_>>().join(", ");
        let mut body: Vec<String> = mine.iter().take(4).map(|(t, d)| format!("{t} ({})", day_words(d))).collect();
        if mine.len() > 4 {
            body.push(format!("and {} more", mine.len() - 4));
        }
        told += usize::from(notices::tell(tx, p.id, &Notice { kind: "digest", card: None, board: None, actor: None, title: &title, body: &body.join("\n"), link: "/mine" })?.is_some());
    }
    Ok(told)
}
