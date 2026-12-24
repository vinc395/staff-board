//! Cards: what is on them, moving and completing them, and telling the people they concern.
//!
//! Dates are the office's own wall clock: "2026-12-24", or "2026-12-24T17:00" with a time. A card's
//! completion is its own mark and doesn't move it to another list.

use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};

use crate::boards::{self, Role, is_on, may, may_see};
use crate::notices::{self, Notice};
use crate::{Error, Me, Result, Tx, line, log, no, now, people, repeats};

/// So many items can be put on a checklist at once.
pub const MOST_ITEMS: usize = 200;

/// The cards of a board, as small as the board's page needs them.
pub fn on_board(c: &Connection, board: i64, archived: bool) -> Result<Vec<Value>> {
    let mut q = c.prepare_cached(
        "SELECT k.id, k.list, k.number, k.title, k.start, k.due, k.done, k.archived, k.description <> '',
           (SELECT json_group_array(label) FROM card_labels WHERE card = k.id), (SELECT json_group_array(person) FROM card_people WHERE card = k.id),
           (SELECT COUNT(*) FROM checks x JOIN checklists y ON y.id = x.checklist WHERE y.card = k.id), (SELECT COUNT(*) FROM checks x JOIN checklists y ON y.id = x.checklist WHERE y.card = k.id AND x.done = 1),
           (SELECT COUNT(*) FROM comments WHERE card = k.id), (SELECT COUNT(*) FROM attachments WHERE card = k.id), k.repeats
         FROM cards k WHERE k.board = ?1 AND (?2 OR k.archived = 0) ORDER BY k.pos, k.id",
    )?;
    let ids = |r: &rusqlite::Row, n: usize| -> rusqlite::Result<Value> { Ok(serde_json::from_str(&r.get::<_, String>(n)?).unwrap_or_else(|_| json!([]))) };
    let rows = q.query_map(params![board, archived], |r| {
        Ok(json!({"id": r.get::<_, i64>(0)?, "list": r.get::<_, i64>(1)?, "number": r.get::<_, i64>(2)?, "title": r.get::<_, String>(3)?, "start": r.get::<_, Option<String>>(4)?, "due": r.get::<_, Option<String>>(5)?,
            "done": r.get::<_, bool>(6)?, "archived": r.get::<_, bool>(7)?, "text": r.get::<_, bool>(8)?, "labels": ids(r, 9)?, "people": ids(r, 10)?,
            "checks": r.get::<_, i64>(11)?, "checked": r.get::<_, i64>(12)?, "comments": r.get::<_, i64>(13)?, "files": r.get::<_, i64>(14)?, "repeats": r.get::<_, Option<String>>(15)?.as_deref().and_then(repeats::words)}))
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

pub fn board_of(c: &Connection, card: i64) -> Result<i64> {
    c.prepare_cached("SELECT board FROM cards WHERE id = ?1")?.query_row([card], |r| r.get(0)).optional()?.ok_or(Error::Gone)
}

/// Everything on one card.
pub fn full(c: &Connection, me: &Me, id: i64) -> Result<Value> {
    let board = board_of(c, id)?;
    let role = may_see(c, me, board)?;
    let mut k = c.query_row(
        "SELECT k.number, k.title, k.description, k.start, k.due, k.done, k.done_at, k.archived, k.list, l.name, b.name, k.created, k.updated, k.version, p.name, b.closed, b.colour, k.repeats,
           (SELECT z.name FROM lists z WHERE z.id = k.repeat_list), l.archived
         FROM cards k JOIN lists l ON l.id = k.list JOIN boards b ON b.id = k.board LEFT JOIN people p ON p.id = k.created_by WHERE k.id = ?1",
        [id],
        |r| {
            Ok(json!({"id": id, "board": board, "number": r.get::<_, i64>(0)?, "title": r.get::<_, String>(1)?, "description": r.get::<_, String>(2)?, "start": r.get::<_, Option<String>>(3)?,
                "due": r.get::<_, Option<String>>(4)?, "done": r.get::<_, bool>(5)?, "done_at": r.get::<_, Option<String>>(6)?, "archived": r.get::<_, bool>(7)?, "list": r.get::<_, i64>(8)?,
                "list_name": r.get::<_, String>(9)?, "board_name": r.get::<_, String>(10)?, "created": r.get::<_, String>(11)?, "updated": r.get::<_, String>(12)?, "version": r.get::<_, i64>(13)?,
                "created_by": r.get::<_, Option<String>>(14)?, "closed": r.get::<_, bool>(15)?, "colour": r.get::<_, String>(16)?, "repeats": r.get::<_, Option<String>>(17)?,
                "repeat_list": r.get::<_, Option<String>>(18)?, "list_archived": r.get::<_, bool>(19)?}))
        },
    )?;
    k["role"] = json!(role.word());
    k["watching"] = json!(c.prepare_cached("SELECT 1 FROM card_watchers WHERE card = ?1 AND person = ?2")?.exists(params![id, me.id])?);
    let many = |sql: &str, f: &dyn Fn(&rusqlite::Row) -> rusqlite::Result<Value>| -> Result<Vec<Value>> { Ok(c.prepare_cached(sql)?.query_map([id], |r| f(r))?.collect::<Result<_, _>>()?) };
    k["people"] = json!(many("SELECT p.id, p.name, p.username FROM card_people c JOIN people p ON p.id = c.person WHERE c.card = ?1 ORDER BY p.name", &|r| Ok(json!({"id": r.get::<_, i64>(0)?, "name": r.get::<_, String>(1)?, "username": r.get::<_, String>(2)?})))?);
    k["labels"] = json!(many("SELECT l.id, l.name, l.colour FROM card_labels c JOIN labels l ON l.id = c.label WHERE c.card = ?1 ORDER BY l.id", &|r| Ok(json!({"id": r.get::<_, i64>(0)?, "name": r.get::<_, String>(1)?, "colour": r.get::<_, String>(2)?})))?);
    let mut checklists = many("SELECT id, name FROM checklists WHERE card = ?1 ORDER BY pos, id", &|r| Ok(json!({"id": r.get::<_, i64>(0)?, "name": r.get::<_, String>(1)?, "items": []})))?;
    for l in &mut checklists {
        let mut q = c.prepare_cached("SELECT id, text, done FROM checks WHERE checklist = ?1 ORDER BY pos, id")?;
        l["items"] = json!(q.query_map([l["id"].as_i64()], |r| Ok(json!({"id": r.get::<_, i64>(0)?, "text": r.get::<_, String>(1)?, "done": r.get::<_, bool>(2)?})))?.collect::<Result<Vec<_>, _>>()?);
    }
    k["checklists"] = json!(checklists);
    let mine = me.id;
    k["comments"] = json!(many("SELECT m.id, COALESCE(p.name, m.by_name), m.via, m.text, m.created, m.edited, m.person FROM comments m LEFT JOIN people p ON p.id = m.person WHERE m.card = ?1 ORDER BY m.created DESC, m.id DESC", &|r| {
        Ok(json!({"id": r.get::<_, i64>(0)?, "who": r.get::<_, Option<String>>(1)?, "via": r.get::<_, String>(2)?, "text": r.get::<_, String>(3)?, "created": r.get::<_, String>(4)?, "edited": r.get::<_, Option<String>>(5)?.is_some(), "mine": r.get::<_, Option<i64>>(6)? == Some(mine), "person": r.get::<_, Option<i64>>(6)?}))
    })?);
    k["files"] = json!(many("SELECT id, name, kind, bytes, link, created, hash IS NOT NULL FROM attachments WHERE card = ?1 ORDER BY id DESC", &|r| {
        Ok(json!({"id": r.get::<_, i64>(0)?, "name": r.get::<_, String>(1)?, "kind": r.get::<_, String>(2)?, "bytes": r.get::<_, i64>(3)?, "link": r.get::<_, Option<String>>(4)?, "created": r.get::<_, String>(5)?, "kept": r.get::<_, bool>(6)?}))
    })?);
    k["activity"] = json!(many("SELECT p.name, a.via, a.words, a.at FROM activity a LEFT JOIN people p ON p.id = a.person WHERE a.card = ?1 ORDER BY a.id DESC LIMIT 60", &|r| {
        Ok(json!({"who": r.get::<_, Option<String>>(0)?, "via": r.get::<_, String>(1)?, "words": r.get::<_, String>(2)?, "at": r.get::<_, String>(3)?}))
    })?);
    Ok(k)
}

/// A date as it is kept, from what a page, an assistant or an import gave.
pub fn date(typed: &str) -> Result<String> {
    let t = typed.trim().replace(' ', "T");
    if let Ok(d) = chrono::NaiveDate::parse_from_str(&t, "%Y-%m-%d") {
        return Ok(d.format("%Y-%m-%d").to_string());
    }
    for f in ["%Y-%m-%dT%H:%M", "%Y-%m-%dT%H:%M:%S"] {
        if let Ok(d) = chrono::NaiveDateTime::parse_from_str(&t, f) {
            return Ok(d.format("%Y-%m-%dT%H:%M").to_string());
        }
    }
    no(format!("“{typed}” isn't a date. Write it like 2026-12-24 or 2026-12-24 17:00."))
}

/// A date in words, for a notification and for what happened to a card. (Never "today" or "tomorrow":
/// a message can wait for the end of someone's quiet hours, and the history is read much later.)
pub fn day_words(due: &str) -> String {
    use chrono::Datelike;
    let Some(d) = due.get(..10).and_then(|d| chrono::NaiveDate::parse_from_str(d, "%Y-%m-%d").ok()) else { return due.to_string() };
    let day = d.format(if d.year() == chrono::Local::now().year() { "%a %-d %b" } else { "%a %-d %b %Y" });
    match due.get(11..16) {
        Some(t) => format!("{day} at {t}"),
        None => day.to_string(),
    }
}

/// Everyone a card concerns: those it is given to, who watch it, and who watch the whole board.
fn concerned(c: &Connection, card: i64) -> Result<Vec<i64>> {
    let mut q = c.prepare_cached(
        "SELECT person FROM card_people WHERE card = ?1 UNION SELECT person FROM card_watchers WHERE card = ?1
         UNION SELECT m.person FROM board_marks m JOIN cards k ON k.board = m.board WHERE k.id = ?1 AND m.watching = 1",
    )?;
    Ok(q.query_map([card], |r| r.get(0))?.collect::<Result<_, _>>()?)
}

struct About {
    title: String,
    board: i64,
    board_name: String,
}

fn about(c: &Connection, card: i64) -> Result<About> {
    Ok(c.prepare_cached("SELECT k.title, k.board, b.name FROM cards k JOIN boards b ON b.id = k.board WHERE k.id = ?1")?.query_row([card], |r| Ok(About { title: r.get(0)?, board: r.get(1)?, board_name: r.get(2)? }))?)
}

/// Notify `who` about a card; not those who can no longer see it.
fn tell(tx: &Tx, me: &Me, who: &[i64], kind: &str, card: i64, body: &str) -> Result<()> {
    if me.via == crate::Via::Import {
        return Ok(());
    }
    let a = about(tx, card)?;
    // (What the assistant does for someone is theirs too: they aren't told of it.)
    for p in who {
        if is_on(tx, a.board, *p)? {
            notices::tell(tx, *p, &Notice { kind, card: Some(card), board: Some(a.board), actor: Some(me.id), title: &a.title, body: &format!("{body}\n{}", a.board_name), link: &format!("/b/{}/c/{card}", a.board) })?;
        }
    }
    Ok(())
}

/// The people named as @name in a text, among those on the board.
fn mentioned(c: &Connection, board: i64, text: &str) -> Result<Vec<i64>> {
    let mut names = Vec::new();
    let mut before = ' ';
    for (at, ch) in text.char_indices() {
        if ch == '@' && !before.is_alphanumeric() {
            let name: String = text[at + 1..].chars().take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_')).collect();
            names.push(name.trim_end_matches(['.', '-', '_']).to_lowercase());
        }
        before = ch;
    }
    if names.is_empty() {
        return Ok(Vec::new());
    }
    Ok(boards::people_on(c, board)?.iter().filter(|p| names.iter().any(|n| p["username"] == *n)).filter_map(|p| p["id"].as_i64()).collect())
}

fn touch(tx: &Tx, card: i64) -> Result<()> {
    tx.execute("UPDATE cards SET updated = ?2, version = version + 1 WHERE id = ?1", params![card, now()])?;
    Ok(())
}

fn position(tx: &Tx, list: i64, card: i64, before: Option<i64>) -> Result<f64> {
    let mut q = tx.prepare_cached("SELECT id, pos FROM cards WHERE list = ?1 AND id <> ?2 ORDER BY pos, id")?;
    let mut rows: Vec<(i64, f64)> = q.query_map(params![list, card], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?;
    let (at, pos) = boards::place(&rows, before)?;
    if let Some(p) = pos {
        return Ok(p);
    }
    // They have come too close together: spread the whole list out again.
    rows.insert(at, (card, 0.0));
    for (n, (id, _)) in rows.iter().enumerate() {
        tx.execute("UPDATE cards SET pos = ?2 WHERE id = ?1", params![id, (n as f64 + 1.0) * 1024.0])?;
    }
    Ok((at as f64 + 1.0) * 1024.0)
}

fn next_number(tx: &Tx, board: i64) -> Result<i64> {
    Ok(tx.query_row("UPDATE boards SET next_number = next_number + 1 WHERE id = ?1 RETURNING next_number - 1", [board], |r| r.get(0))?)
}

pub fn add(tx: &Tx, me: &Me, list: i64, title: &str, more: &Value) -> Result<i64> {
    let board = boards::board_of_list(tx, list)?;
    may(tx, me, board, Role::Member)?;
    let title = line(title, "a title for the card", 300)?;
    if tx.query_row("SELECT archived FROM lists WHERE id = ?1", [list], |r| r.get(0))? {
        return no("That list is archived. Choose another one.");
    }
    let number = next_number(tx, board)?;
    let pos = position(tx, list, 0, more["before"].as_i64())?;
    tx.execute(
        "INSERT INTO cards (board, list, number, title, pos, created_by, created, updated) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7)",
        params![board, list, number, title, pos, (me.id > 0).then_some(me.id), now()],
    )?;
    let id = tx.last_insert_rowid();
    log(tx, me, Some(board), Some(id), "card.added", "added this card")?;
    if let Some(m) = more.as_object() {
        let mut m = m.clone();
        for k in ["title", "list", "before", "version"] {
            m.remove(k);
        }
        if !m.is_empty() {
            edit(tx, me, id, &Value::Object(m))?;
        }
    }
    let list_name: String = tx.query_row("SELECT name FROM lists WHERE id = ?1", [list], |r| r.get(0))?;
    let watching: Vec<i64> = tx.prepare_cached("SELECT person FROM board_marks WHERE board = ?1 AND watching = 1")?.query_map([board], |r| r.get(0))?.collect::<Result<_, _>>()?;
    tell(tx, me, &watching, "moved", id, &format!("{} added this card to {list_name}.", me.name))?;
    Ok(id)
}

fn numbers(v: &Value) -> Vec<i64> {
    v.as_array().into_iter().flatten().filter_map(Value::as_i64).collect()
}

/// Change a card: only what is given. Move it with `list` and `before` (a card, or null for the end).
pub fn edit(tx: &Tx, me: &Me, id: i64, v: &Value) -> Result<()> {
    let mut board = board_of(tx, id)?;
    // Watching is one's own business, also for someone who may only look.
    if let Some(w) = v["watching"].as_bool() {
        may_see(tx, me, board)?;
        if w {
            tx.execute("INSERT OR IGNORE INTO card_watchers (card, person) VALUES (?1, ?2)", params![id, me.id])?;
        } else {
            tx.execute("DELETE FROM card_watchers WHERE card = ?1 AND person = ?2", params![id, me.id])?;
        }
        tx.touched(board);
    }
    if !v.as_object().is_some_and(|m| m.keys().any(|k| !matches!(k.as_str(), "watching" | "version"))) {
        return Ok(());
    }
    may(tx, me, board, Role::Member)?;
    type Had = (String, String, Option<String>, Option<String>, bool, bool, i64, i64, Option<String>);
    let (title, description, due, start, done, archived, list, version, again): Had = tx.query_row("SELECT title, description, due, start, done, archived, list, version, repeats FROM cards WHERE id = ?1", [id], |r| {
        Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?, r.get(7)?, r.get(8)?))
    })?;
    // Only a text can be lost by writing over it; everything else is one choice.
    if v["version"].as_i64().is_some_and(|had| had != version) && v["description"].as_str().is_some_and(|d| d != description) {
        return Err(Error::Stale("Someone changed this card while you were writing. Copy your text, open the card again and put it in.".into()));
    }
    let who = &me.name;
    let mut news: Vec<String> = Vec::new();

    if let Some(t) = v["title"].as_str() {
        let t = line(t, "a title for the card", 300)?;
        if t != title {
            tx.execute("UPDATE cards SET title = ?2 WHERE id = ?1", params![id, t])?;
            log(tx, me, Some(board), Some(id), "card.title", &format!("renamed this card from {title}"))?;
        }
    }
    if let Some(d) = v["description"].as_str()
        && d != description
    {
        if d.chars().count() > 50_000 {
            return no("The description is too long.");
        }
        tx.execute("UPDATE cards SET description = ?2 WHERE id = ?1", params![id, d])?;
        log(tx, me, Some(board), Some(id), "card.description", "changed the description")?;
        let had = mentioned(tx, board, &description)?;
        let new: Vec<i64> = mentioned(tx, board, d)?.into_iter().filter(|p| !had.contains(p)).collect();
        tell(tx, me, &new, "mention", id, &format!("{who} mentioned you in the description."))?;
    }
    for (key, had) in [("start", &start), ("due", &due)] {
        let Some(given) = v.get(key) else { continue };
        let given = match given.as_str().map(str::trim).filter(|s| !s.is_empty()) {
            Some(s) => Some(date(s)?),
            None => None,
        };
        if given == *had {
            continue;
        }
        tx.execute(&format!("UPDATE cards SET {key} = ?2 WHERE id = ?1"), params![id, given])?;
        let words = match (&given, key) {
            (Some(d), "due") => format!("made it due {}", day_words(d)),
            (None, "due") => "removed the due date".into(),
            (Some(d), _) => format!("set the start to {}", day_words(d)),
            (None, _) => "removed the start date".into(),
        };
        log(tx, me, Some(board), Some(id), "card.dates", &words)?;
        if key == "due" {
            news.push(words);
            // (Work that comes back keeps to the day it was given last; without a date it can't.)
            let day = given.as_deref().and_then(|d| d.get(8..10)).and_then(|d| d.parse::<i64>().ok());
            tx.execute("UPDATE cards SET repeat_day = ?2, repeats = CASE WHEN ?2 IS NULL THEN NULL ELSE repeats END WHERE id = ?1", params![id, day])?;
        }
    }
    if let Some(given) = v.get("repeats") {
        let given = given.as_str().filter(|s| !s.is_empty());
        if given.is_some_and(|g| repeats::words(g).is_none()) {
            return no(format!("A card can repeat {}.", repeats::KINDS.iter().map(|k| k.1).collect::<Vec<_>>().join(", ")));
        }
        if given != again.as_deref() {
            let (when, over): (Option<String>, bool) = tx.query_row("SELECT due, done FROM cards WHERE id = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?)))?;
            if given.is_some() && when.is_none() {
                return no("Give the card a due date first: the next one is made with the date after it.");
            }
            if given.is_some() && over && v["done"] != false {
                return no("This card is completed. Open it again to make it repeat.");
            }
            tx.execute("UPDATE cards SET repeats = ?2, repeat_list = list, repeat_day = CAST(substr(due, 9, 2) AS INTEGER) WHERE id = ?1", params![id, given])?;
            log(tx, me, Some(board), Some(id), "card.repeats", &given.and_then(repeats::words).map_or("made it no longer repeat".into(), |w| format!("made it repeat {w}")))?;
        }
    }
    let mut completed = false;
    if let Some(d) = v["done"].as_bool()
        && d != done
    {
        tx.execute("UPDATE cards SET done = ?2, done_at = ?3 WHERE id = ?1", params![id, d, d.then(now)])?;
        let words = if d { "completed this card" } else { "reopened this card" };
        log(tx, me, Some(board), Some(id), "card.done", words)?;
        news.push(words.into());
        completed = d;
    }
    if let Some(a) = v["archived"].as_bool()
        && a != archived
    {
        if !a && tx.query_row("SELECT archived FROM lists WHERE id = ?1", [v["list"].as_i64().unwrap_or(list)], |r| r.get(0))? {
            return no("The list this card was on is archived too. Bring the list back first, or choose another list for the card.");
        }
        tx.execute("UPDATE cards SET archived = ?2 WHERE id = ?1", params![id, a])?;
        let words = if a { "archived this card" } else { "brought this card back" };
        log(tx, me, Some(board), Some(id), "card.archived", words)?;
        news.push(words.into());
    }
    let to = v["list"].as_i64().unwrap_or(list);
    if to != list || v.get("before").is_some() {
        let target = boards::board_of_list(tx, to)?;
        if to != list && tx.query_row("SELECT archived FROM lists WHERE id = ?1", [to], |r| r.get(0))? {
            return no("That list is archived. Choose another one.");
        }
        if target != board {
            may(tx, me, target, Role::Member)?;
            carry(tx, me, id, board, target)?;
        }
        let pos = position(tx, to, id, v["before"].as_i64())?;
        tx.execute("UPDATE cards SET list = ?2, pos = ?3 WHERE id = ?1", params![id, to, pos])?;
        tx.touched(board);
        tx.touched(target);
        if target != board {
            tx.execute("UPDATE cards SET repeat_list = ?2 WHERE id = ?1", params![id, to])?;
            board = target;
            news.push(format!("moved this card to the board {}", about(tx, id)?.board_name));
        } else if to != list {
            let name = |l: i64| tx.query_row("SELECT name FROM lists WHERE id = ?1", [l], |r| r.get::<_, String>(0));
            let (from, to) = (name(list)?, name(to)?);
            log(tx, me, Some(board), Some(id), "card.moved", &format!("moved this card from {from} to {to}"))?;
            news.push(format!("moved this card to {to}"));
        }
    }
    if v["labels"].is_array() {
        tx.execute("DELETE FROM card_labels WHERE card = ?1", [id])?;
        for l in numbers(&v["labels"]) {
            tx.execute("INSERT OR IGNORE INTO card_labels (card, label) SELECT ?1, id FROM labels WHERE id = ?2 AND board = ?3", params![id, l, board])?;
        }
        tx.touched(board);
    }
    let mut newly = Vec::new();
    if v["people"].is_array() {
        let had: Vec<i64> = tx.prepare_cached("SELECT person FROM card_people WHERE card = ?1")?.query_map([id], |r| r.get(0))?.collect::<Result<_, _>>()?;
        let mut wanted = numbers(&v["people"]);
        wanted.sort_unstable();
        wanted.dedup();
        for p in had.iter().filter(|p| !wanted.contains(p)) {
            tx.execute("DELETE FROM card_people WHERE card = ?1 AND person = ?2", params![id, p])?;
            log(tx, me, Some(board), Some(id), "card.person", &format!("took {} off this card", people::by_id(tx, *p)?.name))?;
        }
        for p in wanted.iter().filter(|p| !had.contains(p)) {
            if !is_on(tx, board, *p)? {
                return no("Add this person to the board first.");
            }
            tx.execute("INSERT INTO card_people (card, person) VALUES (?1, ?2)", params![id, p])?;
            log(tx, me, Some(board), Some(id), "card.person", &if *p == me.id { "took this card".to_string() } else { format!("gave this card to {}", people::by_id(tx, *p)?.name) })?;
            newly.push(*p);
        }
    }
    touch(tx, id)?;
    let when: Option<String> = tx.query_row("SELECT due FROM cards WHERE id = ?1", [id], |r| r.get(0))?;
    let due_words = when.map(|d| format!(" It is due {}.", day_words(&d))).unwrap_or_default();
    tell(tx, me, &newly, "assigned", id, &format!("{who} gave you this card.{due_words}"))?;
    if completed && let Some(next) = come_back(tx, me, id)? {
        news.push(format!("so the next one is due {next}"));
    }
    if !news.is_empty() {
        let rest: Vec<i64> = concerned(tx, id)?.into_iter().filter(|p| !newly.contains(p)).collect();
        tell(tx, me, &rest, "moved", id, &format!("{who} {}.", news.join(" and ")))?;
    }
    Ok(())
}

// ----- the same card again: on another board, as a copy, or next time ------------------------------------

/// This card's labels, as another board has them: by name, and made there when they are missing.
fn labels_on(tx: &Tx, card: i64, board: i64) -> Result<Vec<i64>> {
    let had: Vec<(i64, i64, String, String)> =
        tx.prepare_cached("SELECT l.id, l.board, l.name, l.colour FROM card_labels c JOIN labels l ON l.id = c.label WHERE c.card = ?1 ORDER BY l.id")?.query_map([card], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?.collect::<Result<_, _>>()?;
    let mut out = Vec::new();
    for (id, on, name, colour) in had {
        if on == board {
            out.push(id);
            continue;
        }
        let same: Option<i64> = tx.prepare_cached("SELECT id FROM labels WHERE board = ?1 AND name = ?2 COLLATE NOCASE ORDER BY colour <> ?3, id LIMIT 1")?.query_row(params![board, name, colour], |r| r.get(0)).optional()?;
        out.push(match same {
            Some(l) => l,
            None => {
                tx.execute("INSERT INTO labels (board, name, colour) VALUES (?1, ?2, ?3)", params![board, name, colour])?;
                tx.last_insert_rowid()
            }
        });
    }
    Ok(out)
}

/// Take a card to another board, with everything on it. Whoever can't see that board doesn't keep it,
/// and neither board's people learn from it what the other one is called.
fn carry(tx: &Tx, me: &Me, id: i64, from: i64, to: i64) -> Result<()> {
    let labels = labels_on(tx, id, to)?;
    let title = about(tx, id)?.title;
    tx.execute("DELETE FROM card_labels WHERE card = ?1", [id])?;
    tx.execute("UPDATE cards SET board = ?2, number = ?3 WHERE id = ?1", params![id, to, next_number(tx, to)?])?;
    for l in labels {
        tx.execute("INSERT OR IGNORE INTO card_labels (card, label) VALUES (?1, ?2)", params![id, l])?;
    }
    // (What happened to it goes along: the old board would go on showing its title otherwise.)
    tx.execute("UPDATE activity SET board = ?2 WHERE card = ?1", params![id, to])?;
    tx.execute("UPDATE notices SET board = ?2, link = ?3 WHERE card = ?1", params![id, to, format!("/b/{to}/c/{id}")])?;
    boards::only_those_who_see(tx, Some(to))?;
    log(tx, me, Some(from), None, "card.left", &format!("moved the card {title} to another board"))?;
    log(tx, me, Some(to), Some(id), "card.moved", "brought this card over from another board")
}

/// A new card with what is on this one: texts, dates, labels, people who can see it there, checklists
/// with nothing ticked, files. Not its comments. Nobody is told.
fn double(tx: &Tx, me: &Me, id: i64, to: i64, title: &str, start: Option<&str>, due: Option<&str>, before: Option<i64>) -> Result<i64> {
    let board = boards::board_of_list(tx, to)?;
    let (number, pos, t) = (next_number(tx, board)?, position(tx, to, 0, before)?, now());
    tx.execute(
        "INSERT INTO cards (board, list, number, title, description, pos, start, due, repeat_day, created_by, created, updated)
         SELECT ?2, ?3, ?4, ?5, description, ?6, ?7, ?8, CAST(substr(?8, 9, 2) AS INTEGER), ?9, ?10, ?10 FROM cards WHERE id = ?1",
        params![id, board, to, number, title, pos, start, due, (me.id > 0).then_some(me.id), t],
    )?;
    let new = tx.last_insert_rowid();
    for l in labels_on(tx, id, board)? {
        tx.execute("INSERT OR IGNORE INTO card_labels (card, label) VALUES (?1, ?2)", params![new, l])?;
    }
    for table in ["card_people", "card_watchers"] {
        let who: Vec<i64> = tx.prepare_cached(&format!("SELECT person FROM {table} WHERE card = ?1"))?.query_map([id], |r| r.get(0))?.collect::<Result<_, _>>()?;
        for p in who {
            if is_on(tx, board, p)? {
                tx.execute(&format!("INSERT INTO {table} (card, person) VALUES (?1, ?2)"), params![new, p])?;
            }
        }
    }
    let lists: Vec<(i64, String, f64)> = tx.prepare_cached("SELECT id, name, pos FROM checklists WHERE card = ?1 ORDER BY pos, id")?.query_map([id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<Result<_, _>>()?;
    for (had, name, pos) in lists {
        tx.execute("INSERT INTO checklists (card, name, pos) VALUES (?1, ?2, ?3)", params![new, name, pos])?;
        tx.execute("INSERT INTO checks (checklist, text, done, pos) SELECT ?2, text, 0, pos FROM checks WHERE checklist = ?1 ORDER BY pos, id", params![had, tx.last_insert_rowid()])?;
    }
    tx.execute("INSERT INTO attachments (card, name, kind, bytes, hash, link, person, created) SELECT ?2, name, kind, bytes, hash, link, person, created FROM attachments WHERE card = ?1 ORDER BY id", params![id, new])?;
    Ok(new)
}

/// Copy a card to a list, also of another board. Those who have it are told, as with any new card.
pub fn copy(tx: &Tx, me: &Me, id: i64, to: i64, title: Option<&str>) -> Result<i64> {
    let from = board_of(tx, id)?;
    may_see(tx, me, from)?;
    let board = boards::board_of_list(tx, to)?;
    may(tx, me, board, Role::Member)?;
    let (had, start, due, list, archived): (String, Option<String>, Option<String>, i64, bool) =
        tx.query_row("SELECT k.title, k.start, k.due, k.list, l.archived FROM cards k JOIN lists l ON l.id = ?2 WHERE k.id = ?1", params![id, to], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))?;
    if archived {
        return no("That list is archived. Choose another one.");
    }
    let title = line(title.filter(|t| !t.trim().is_empty()).unwrap_or(&had), "a title for the card", 300)?;
    // Right below the one it was made from, when it stays in that list.
    let below: Option<i64> = if list == to { tx.query_row("SELECT z.id FROM cards z JOIN cards k ON k.id = ?1 WHERE z.list = k.list AND (z.pos, z.id) > (k.pos, k.id) ORDER BY z.pos, z.id LIMIT 1", [id], |r| r.get(0)).optional()? } else { None };
    let new = double(tx, me, id, to, &title, start.as_deref(), due.as_deref(), below)?;
    log(tx, me, Some(board), Some(new), "card.added", &if from == board { format!("made this card as a copy of {had}") } else { "made this card as a copy".to_string() })?;
    let who: Vec<i64> = tx.prepare_cached("SELECT person FROM card_people WHERE card = ?1")?.query_map([new], |r| r.get(0))?.collect::<Result<_, _>>()?;
    let when = due.map(|d| format!(" It is due {}.", day_words(&d))).unwrap_or_default();
    tell(tx, me, &who, "assigned", new, &format!("{} gave you this card.{when}", me.name))?;
    Ok(new)
}

/// For a copy of a whole board: the card, as it is, and nobody is told.
pub(crate) fn copy_quietly(tx: &Tx, me: &Me, id: i64, to: i64) -> Result<i64> {
    let (title, start, due): (String, Option<String>, Option<String>) = tx.query_row("SELECT title, start, due FROM cards WHERE id = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
    let new = double(tx, me, id, to, &title, start.as_deref(), due.as_deref(), None)?;
    tx.execute("UPDATE cards SET (repeats, repeat_day, repeat_list) = (SELECT repeats, repeat_day, ?3 FROM cards WHERE id = ?1) WHERE id = ?2", params![id, new, to])?;
    Ok(new)
}

/// A card that repeats was completed: make the next one. Returns its date in words.
fn come_back(tx: &Tx, me: &Me, id: i64) -> Result<Option<String>> {
    type Had = (Option<String>, Option<i64>, Option<i64>, i64, String, Option<String>, Option<String>);
    let (kind, keep, back_to, board, title, start, due): Had =
        tx.query_row("SELECT repeats, repeat_day, repeat_list, board, title, start, due FROM cards WHERE id = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?)))?;
    let (Some(kind), Some(due)) = (kind, due) else { return Ok(None) };
    let day = |s: &str| s.get(..10).and_then(|d| chrono::NaiveDate::parse_from_str(d, "%Y-%m-%d").ok());
    let Some(had) = day(&due) else { return Ok(None) };
    let keep = keep.and_then(|d| u32::try_from(d).ok()).unwrap_or(chrono::Datelike::day(&had));
    let Some(next) = repeats::next(&kind, had, keep, chrono::Local::now().date_naive()) else { return Ok(None) };
    let start = start.as_deref().and_then(|s| Some(format!("{}{}", day(s)? + (next - had), &s[10..])));
    let due = format!("{next}{}", &due[10..]);
    // Where it was when it was made to repeat, or the board's first list when that one is gone.
    let list: Option<i64> = tx
        .query_row("SELECT id FROM lists WHERE board = ?1 AND archived = 0 ORDER BY id <> ?2, pos, id LIMIT 1", params![board, back_to.unwrap_or(0)], |r| r.get(0))
        .optional()?;
    let Some(list) = list else { return Ok(None) };
    let new = double(tx, me, id, list, &title, start.as_deref(), Some(&due), None)?;
    // (Only the newest one repeats: opening this one again and completing it makes no second.)
    tx.execute("UPDATE cards SET repeats = ?2, repeat_day = ?3, repeat_list = ?4 WHERE id = ?1", params![new, kind, i64::from(keep), list])?;
    tx.execute("UPDATE cards SET repeats = NULL WHERE id = ?1", [id])?;
    log(tx, me, Some(board), Some(new), "card.added", &format!("completed the one before, and this is the next: it repeats {}", repeats::words(&kind).unwrap_or_default()))?;
    Ok(Some(day_words(&due)))
}

/// Take a card and everything on it out of the database. Returns the content of its attachments.
pub(crate) fn wipe(tx: &Tx, id: i64) -> Result<Vec<String>> {
    let hashes = tx.prepare_cached("SELECT hash FROM attachments WHERE card = ?1 AND hash IS NOT NULL")?.query_map([id], |r| r.get(0))?.collect::<Result<_, _>>()?;
    for sql in [
        "DELETE FROM notices WHERE card = ?1",
        "DELETE FROM activity WHERE card = ?1",
        "DELETE FROM reminded WHERE card = ?1",
        "DELETE FROM checks WHERE checklist IN (SELECT id FROM checklists WHERE card = ?1)",
        "DELETE FROM checklists WHERE card = ?1",
        "DELETE FROM comments WHERE card = ?1",
        "DELETE FROM attachments WHERE card = ?1",
        "DELETE FROM card_labels WHERE card = ?1",
        "DELETE FROM card_people WHERE card = ?1",
        "DELETE FROM card_watchers WHERE card = ?1",
        "DELETE FROM cards WHERE id = ?1",
    ] {
        tx.prepare_cached(sql)?.execute([id])?;
    }
    Ok(hashes)
}

/// Those of these contents that no attachment has any more.
pub fn unused(tx: &Tx, mut hashes: Vec<String>) -> Result<Vec<String>> {
    hashes.sort_unstable();
    hashes.dedup();
    let mut out = Vec::new();
    for h in hashes {
        if !tx.prepare_cached("SELECT 1 FROM attachments WHERE hash = ?1")?.exists([&h])? {
            out.push(h);
        }
    }
    Ok(out)
}

/// Delete an archived card for good. Returns the content of attachments that nothing uses any more.
pub fn remove(tx: &Tx, me: &Me, id: i64) -> Result<Vec<String>> {
    let board = board_of(tx, id)?;
    may(tx, me, board, Role::Admin)?;
    let (title, archived): (String, bool) = tx.query_row("SELECT title, archived FROM cards WHERE id = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?)))?;
    if !archived {
        return no("Archive the card first. An archived card can be deleted for good.");
    }
    let hashes = wipe(tx, id)?;
    log(tx, me, Some(board), None, "card.deleted", &format!("deleted the card {title} for good"))?;
    unused(tx, hashes)
}

// ----- checklists --------------------------------------------------------------------------------------

pub fn add_checklist(tx: &Tx, me: &Me, card: i64, name: &str, items: &[String]) -> Result<i64> {
    let board = board_of(tx, card)?;
    may(tx, me, board, Role::Member)?;
    let name = line(if name.trim().is_empty() { "Checklist" } else { name }, "a name", 100)?;
    let items: Vec<&String> = items.iter().filter(|i| !i.trim().is_empty()).collect();
    if items.len() > MOST_ITEMS {
        return no(format!("A checklist takes {MOST_ITEMS} items at once at most."));
    }
    let last: Option<f64> = tx.query_row("SELECT MAX(pos) FROM checklists WHERE card = ?1", [card], |r| r.get(0))?;
    tx.execute("INSERT INTO checklists (card, name, pos) VALUES (?1, ?2, ?3)", params![card, name, last.unwrap_or(0.0) + 1.0])?;
    let id = tx.last_insert_rowid();
    log(tx, me, Some(board), Some(card), "check.list", &format!("added the checklist {name}"))?;
    for i in items {
        add_item(tx, me, id, i)?;
    }
    touch(tx, card)?;
    Ok(id)
}

fn card_of_checklist(c: &Connection, checklist: i64) -> Result<(i64, String)> {
    c.query_row("SELECT card, name FROM checklists WHERE id = ?1", [checklist], |r| Ok((r.get(0)?, r.get(1)?))).optional()?.ok_or(Error::Gone)
}

pub fn edit_checklist(tx: &Tx, me: &Me, id: i64, name: Option<&str>) -> Result<()> {
    let (card, had) = card_of_checklist(tx, id)?;
    let board = board_of(tx, card)?;
    may(tx, me, board, Role::Member)?;
    match name {
        Some(n) => {
            tx.execute("UPDATE checklists SET name = ?2 WHERE id = ?1", params![id, line(n, "a name", 100)?])?;
        }
        None => {
            tx.execute("DELETE FROM checks WHERE checklist = ?1", [id])?;
            tx.execute("DELETE FROM checklists WHERE id = ?1", [id])?;
            log(tx, me, Some(board), Some(card), "check.list", &format!("removed the checklist {had}"))?;
        }
    }
    tx.touched(board);
    touch(tx, card)
}

pub fn add_item(tx: &Tx, me: &Me, checklist: i64, text: &str) -> Result<i64> {
    let (card, _) = card_of_checklist(tx, checklist)?;
    let board = board_of(tx, card)?;
    may(tx, me, board, Role::Member)?;
    let last: Option<f64> = tx.query_row("SELECT MAX(pos) FROM checks WHERE checklist = ?1", [checklist], |r| r.get(0))?;
    tx.execute("INSERT INTO checks (checklist, text, pos) VALUES (?1, ?2, ?3)", params![checklist, line(text, "an item", 500)?, last.unwrap_or(0.0) + 1.0])?;
    let id = tx.last_insert_rowid();
    tx.touched(board);
    touch(tx, card)?;
    Ok(id)
}

/// Tick or change an item, or take it away.
pub fn edit_item(tx: &Tx, me: &Me, id: i64, v: &Value) -> Result<()> {
    let (checklist, text, done): (i64, String, bool) = tx.query_row("SELECT checklist, text, done FROM checks WHERE id = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).optional()?.ok_or(Error::Gone)?;
    let (card, _) = card_of_checklist(tx, checklist)?;
    let board = board_of(tx, card)?;
    may(tx, me, board, Role::Member)?;
    if v["remove"] == true {
        tx.execute("DELETE FROM checks WHERE id = ?1", [id])?;
    }
    if let Some(before) = v.get("before") {
        let mut q = tx.prepare_cached("SELECT id, pos FROM checks WHERE checklist = ?1 AND id <> ?2 ORDER BY pos, id")?;
        let mut rows: Vec<(i64, f64)> = q.query_map(params![checklist, id], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?;
        let (at, _) = boards::place(&rows, before.as_i64())?;
        rows.insert(at, (id, 0.0));
        for (n, (i, _)) in rows.iter().enumerate() {
            tx.execute("UPDATE checks SET pos = ?2 WHERE id = ?1", params![i, n as f64 + 1.0])?;
        }
    }
    if let Some(t) = v["text"].as_str() {
        tx.execute("UPDATE checks SET text = ?2 WHERE id = ?1", params![id, line(t, "an item", 500)?])?;
    }
    if let Some(d) = v["done"].as_bool()
        && d != done
    {
        tx.execute("UPDATE checks SET done = ?2 WHERE id = ?1", params![id, d])?;
        log(tx, me, Some(board), Some(card), "check.done", &format!("{} {text}", if d { "ticked" } else { "unticked" }))?;
    }
    tx.touched(board);
    touch(tx, card)
}

/// Make an item a card of its own, in the same list: it was more than a tick.
pub fn item_to_card(tx: &Tx, me: &Me, id: i64) -> Result<i64> {
    let (checklist, text): (i64, String) = tx.query_row("SELECT checklist, text FROM checks WHERE id = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?))).optional()?.ok_or(Error::Gone)?;
    let (card, _) = card_of_checklist(tx, checklist)?;
    let list: i64 = tx.query_row("SELECT list FROM cards WHERE id = ?1", [card], |r| r.get(0))?;
    let title: String = text.chars().take(300).collect();
    let new = add(tx, me, list, &title, &if text.chars().count() > 300 { json!({"description": text}) } else { json!({}) })?;
    edit_item(tx, me, id, &json!({"remove": true}))?;
    Ok(new)
}

// ----- comments and files ------------------------------------------------------------------------------

fn comment_text(typed: &str) -> Result<&str> {
    let text = typed.trim();
    if text.is_empty() || text.chars().count() > 10_000 { no("Write a comment of up to 10,000 characters.") } else { Ok(text) }
}

pub fn comment(tx: &Tx, me: &Me, card: i64, text: &str) -> Result<i64> {
    let board = board_of(tx, card)?;
    may(tx, me, board, Role::Member)?;
    let text = comment_text(text)?;
    tx.execute("INSERT INTO comments (card, person, via, text, created) VALUES (?1, ?2, ?3, ?4, ?5)", params![card, me.id, me.via.word(), text, now()])?;
    let id = tx.last_insert_rowid();
    // Whoever takes part hears of the answers.
    tx.execute("INSERT OR IGNORE INTO card_watchers (card, person) VALUES (?1, ?2)", params![card, me.id])?;
    touch(tx, card)?;
    tx.touched(board);
    let named = mentioned(tx, board, text)?;
    tell(tx, me, &named, "mention", card, &format!("{}: {text}", me.name))?;
    let rest: Vec<i64> = concerned(tx, card)?.into_iter().filter(|p| !named.contains(p)).collect();
    tell(tx, me, &rest, "comment", card, &format!("{}: {text}", me.name))?;
    Ok(id)
}

/// Change one's own comment, or take it away (an administrator of the board can take away any).
pub fn edit_comment(tx: &Tx, me: &Me, id: i64, text: Option<&str>) -> Result<()> {
    let (card, person, had): (i64, Option<i64>, String) = tx.query_row("SELECT card, person, text FROM comments WHERE id = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).optional()?.ok_or(Error::Gone)?;
    let board = board_of(tx, card)?;
    may(tx, me, board, Role::Member)?;
    let mine = person == Some(me.id);
    if !mine && (text.is_some() || may_see(tx, me, board)? < Role::Admin) {
        return Err(Error::NotAllowed("Only the person who wrote a comment can change it.".into()));
    }
    match text {
        Some(t) => {
            let t = comment_text(t)?;
            if t == had {
                return Ok(());
            }
            tx.execute("UPDATE comments SET text = ?2, edited = ?3 WHERE id = ?1", params![id, t, now()])?;
            // Whoever is only named now hears of it now.
            let before = mentioned(tx, board, &had)?;
            let new: Vec<i64> = mentioned(tx, board, t)?.into_iter().filter(|p| !before.contains(p)).collect();
            tell(tx, me, &new, "mention", card, &format!("{}: {t}", me.name))?;
        }
        None => {
            log(tx, me, Some(board), Some(card), "comment.removed", "removed a comment")?;
            tx.execute("DELETE FROM comments WHERE id = ?1", [id])?;
        }
    }
    tx.touched(board);
    Ok(())
}

/// A name for an attachment, never refused: what is too long is cut, and its ending stays.
pub fn file_name(given: &str) -> String {
    let name = given.split_whitespace().collect::<Vec<_>>().join(" ");
    let n = name.chars().count();
    if n == 0 {
        return "file".into();
    }
    if n <= 200 {
        return name;
    }
    let end = name.rsplit_once('.').map(|e| e.1).filter(|e| e.len() <= 10 && e.chars().all(|c| c.is_ascii_alphanumeric())).map(|e| format!("….{e}")).unwrap_or("…".into());
    name.chars().take(200 - end.chars().count()).chain(end.chars()).collect()
}

pub fn attach(tx: &Tx, me: &Me, card: i64, name: &str, kind: &str, bytes: i64, hash: Option<&str>, link: Option<&str>) -> Result<i64> {
    let board = board_of(tx, card)?;
    may(tx, me, board, Role::Member)?;
    let name = file_name(name);
    tx.execute("INSERT INTO attachments (card, name, kind, bytes, hash, link, person, created) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)", params![card, name, kind, bytes, hash, link, (me.id > 0).then_some(me.id), now()])?;
    let id = tx.last_insert_rowid();
    if me.via != crate::Via::Import {
        log(tx, me, Some(board), Some(card), "file.added", &format!("attached {name}"))?;
        touch(tx, card)?;
        tell(tx, me, &concerned(tx, card)?, "comment", card, &format!("{} attached {name}.", me.name))?;
    }
    Ok(id)
}

pub struct Attached {
    pub name: String,
    pub kind: String,
    pub hash: String,
}

pub fn attached(c: &Connection, me: &Me, id: i64) -> Result<Attached> {
    let (card, a): (i64, Option<Attached>) = c
        .query_row("SELECT card, name, kind, hash FROM attachments WHERE id = ?1", [id], |r| {
            let hash: Option<String> = r.get(3)?;
            let (name, kind) = (r.get(1)?, r.get(2)?);
            Ok((r.get(0)?, hash.map(|hash| Attached { name, kind, hash })))
        })
        .optional()?
        .ok_or(Error::Gone)?;
    may_see(c, me, board_of(c, card)?)?;
    a.ok_or(Error::Gone)
}

/// Take an attachment off a card. Returns its content's fingerprint when nothing else uses it.
pub fn detach(tx: &Tx, me: &Me, id: i64) -> Result<Option<String>> {
    let (card, name, hash): (i64, String, Option<String>) = tx.query_row("SELECT card, name, hash FROM attachments WHERE id = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).optional()?.ok_or(Error::Gone)?;
    let board = board_of(tx, card)?;
    may(tx, me, board, Role::Member)?;
    tx.execute("DELETE FROM attachments WHERE id = ?1", [id])?;
    log(tx, me, Some(board), Some(card), "file.removed", &format!("removed {name}"))?;
    Ok(unused(tx, hash.into_iter().collect())?.pop())
}

/// Send the people on a card a reminder, now.
pub fn nudge(tx: &Tx, me: &Me, card: i64, person: Option<i64>, words: &str) -> Result<usize> {
    let board = board_of(tx, card)?;
    may(tx, me, board, Role::Member)?;
    let who: Vec<i64> = match person {
        Some(p) if is_on(tx, board, p)? => vec![p],
        Some(_) => return no("Add this person to the board first."),
        None => tx.prepare_cached("SELECT person FROM card_people WHERE card = ?1 AND person <> ?2")?.query_map(params![card, me.id], |r| r.get(0))?.collect::<Result<_, _>>()?,
    };
    if who.is_empty() {
        return no("Nobody else has this card, so there is nobody to remind.");
    }
    let words = words.trim();
    let body = if words.is_empty() { format!("{} reminds you of this card.", me.name) } else { format!("{}: {}", me.name, words.chars().take(300).collect::<String>()) };
    tell(tx, me, &who, "nudge", card, &body)?;
    log(tx, me, Some(board), Some(card), "card.nudge", &format!("sent a reminder to {} {}", who.len(), if who.len() == 1 { "person" } else { "people" }))?;
    Ok(who.len())
}

/// Every card of a board for a table: the board's name, and the cards by list, with names in place of
/// numbers.
pub fn for_table(c: &Connection, me: &Me, board: i64) -> Result<(String, Vec<Value>)> {
    may_see(c, me, board)?;
    let name = c.query_row("SELECT name FROM boards WHERE id = ?1", [board], |r| r.get(0))?;
    let mut q = c.prepare(
        "SELECT k.number, k.title, l.name, (SELECT json_group_array(z.name) FROM card_labels x JOIN labels z ON z.id = x.label WHERE x.card = k.id), (SELECT json_group_array(p.name) FROM card_people x JOIN people p ON p.id = x.person WHERE x.card = k.id),
           k.start, k.due, k.done, k.archived OR l.archived, (SELECT COUNT(*) FROM checks x JOIN checklists y ON y.id = x.checklist WHERE y.card = k.id AND x.done = 1), (SELECT COUNT(*) FROM checks x JOIN checklists y ON y.id = x.checklist WHERE y.card = k.id),
           k.repeats, k.description, k.created
         FROM cards k JOIN lists l ON l.id = k.list WHERE k.board = ?1 ORDER BY l.archived, l.pos, l.id, k.archived, k.pos, k.id",
    )?;
    let names = |r: &rusqlite::Row, n: usize| -> rusqlite::Result<Value> { Ok(serde_json::from_str(&r.get::<_, String>(n)?).unwrap_or_else(|_| json!([]))) };
    let rows = q.query_map([board], |r| {
        Ok(json!({"number": r.get::<_, i64>(0)?, "title": r.get::<_, String>(1)?, "list_name": r.get::<_, String>(2)?, "labels": names(r, 3)?, "people": names(r, 4)?, "start": r.get::<_, Option<String>>(5)?, "due": r.get::<_, Option<String>>(6)?,
            "done": r.get::<_, bool>(7)?, "archived": r.get::<_, bool>(8)?, "checked": r.get::<_, i64>(9)?, "checks": r.get::<_, i64>(10)?, "repeats": r.get::<_, Option<String>>(11)?.as_deref().and_then(repeats::words), "description": r.get::<_, String>(12)?, "created": r.get::<_, String>(13)?}))
    })?;
    Ok((name, rows.collect::<Result<_, _>>()?))
}

// ----- finding cards -----------------------------------------------------------------------------------

#[derive(Debug, Default, Clone)]
pub struct Find {
    pub words: String,
    pub board: Option<i64>,
    pub person: Option<i64>,
    /// Only open ones (`Some(false)`) or completed ones.
    pub done: Option<bool>,
    pub due_before: Option<String>,
    pub due_from: Option<String>,
    pub archived: bool,
    pub most: usize,
}

pub fn find(c: &Connection, me: &Me, f: &Find) -> Result<Vec<Value>> {
    let words: Vec<String> = f.words.split_whitespace().take(8).map(|w| format!("%{}%", w.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_"))).collect();
    let mut sql = String::from(
        "SELECT k.id, k.board, b.name, b.colour, l.name, k.number, k.title, k.due, k.done, k.archived, (SELECT json_group_array(p.name) FROM card_people x JOIN people p ON p.id = x.person WHERE x.card = k.id), k.list
         FROM cards k JOIN boards b ON b.id = k.board JOIN lists l ON l.id = k.list
         WHERE (?1 OR b.open_to_all = 1 OR EXISTS (SELECT 1 FROM board_people m WHERE m.board = b.id AND m.person = ?2)) AND b.closed = 0 AND (?3 OR (k.archived = 0 AND l.archived = 0))
           AND (?4 IS NULL OR k.board = ?4) AND (?5 IS NULL OR EXISTS (SELECT 1 FROM card_people z WHERE z.card = k.id AND z.person = ?5)) AND (?6 IS NULL OR k.done = ?6)
           AND (?7 IS NULL OR k.due < ?7) AND (?8 IS NULL OR k.due >= ?8)",
    );
    let mut given: Vec<Box<dyn rusqlite::ToSql>> = vec![Box::new(me.owner), Box::new(me.id), Box::new(f.archived), Box::new(f.board), Box::new(f.person), Box::new(f.done), Box::new(f.due_before.clone()), Box::new(f.due_from.clone())];
    for w in words {
        given.push(Box::new(w));
        let n = given.len();
        sql += &format!(" AND (k.title LIKE ?{n} ESCAPE '\\' OR k.description LIKE ?{n} ESCAPE '\\' OR EXISTS (SELECT 1 FROM comments m WHERE m.card = k.id AND m.text LIKE ?{n} ESCAPE '\\'))");
    }
    sql += &format!(" ORDER BY k.done, k.due IS NULL, k.due, k.updated DESC LIMIT {}", f.most.clamp(1, 2000));
    let mut q = c.prepare(&sql)?;
    let rows = q.query_map(rusqlite::params_from_iter(given.iter()), |r| {
        Ok(json!({"id": r.get::<_, i64>(0)?, "board": r.get::<_, i64>(1)?, "board_name": r.get::<_, String>(2)?, "colour": r.get::<_, String>(3)?, "list_name": r.get::<_, String>(4)?, "number": r.get::<_, i64>(5)?,
            "title": r.get::<_, String>(6)?, "due": r.get::<_, Option<String>>(7)?, "done": r.get::<_, bool>(8)?, "archived": r.get::<_, bool>(9)?, "people": serde_json::from_str::<Value>(&r.get::<_, String>(10)?).unwrap_or_default(), "list": r.get::<_, i64>(11)?}))
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}
