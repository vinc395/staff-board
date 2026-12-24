//! Boards, their lists and labels, and who may do what on them.
//!
//! An owner of Staff Board can open every board. Everyone else sees the boards they were added to,
//! and those open to all.

use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};

use crate::notices::{self, Notice};
use crate::{Error, Me, Result, Tx, between, line, log, no, now, people};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Role {
    Viewer,
    Member,
    Admin,
}

impl Role {
    pub fn word(self) -> &'static str {
        match self {
            Role::Viewer => "viewer",
            Role::Member => "member",
            Role::Admin => "admin",
        }
    }
    fn of(word: &str) -> Option<Self> {
        Some(match word {
            "viewer" => Role::Viewer,
            "member" => Role::Member,
            "admin" => Role::Admin,
            _ => return None,
        })
    }
}

pub const COLOURS: &[&str] = &["rust", "amber", "green", "teal", "blue", "violet", "rose", "slate"];

fn colour(typed: &str) -> &str {
    if COLOURS.contains(&typed) { typed } else { "slate" }
}

/// What `me` may do on a board; none when they can't see it. (Whether there is one isn't said.)
pub fn role(c: &Connection, me: &Me, board: i64) -> Result<Option<Role>> {
    let found: Option<(bool, Option<String>)> = c
        .prepare_cached("SELECT b.open_to_all, p.role FROM boards b LEFT JOIN board_people p ON p.board = b.id AND p.person = ?2 WHERE b.id = ?1")?
        .query_row(params![board, me.id], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()?;
    let Some((open, own)) = found else { return Ok(None) };
    Ok(if me.owner { Some(Role::Admin) } else { own.as_deref().and_then(Role::of).or(open.then_some(Role::Member)) })
}

pub fn may_see(c: &Connection, me: &Me, board: i64) -> Result<Role> {
    role(c, me, board)?.ok_or(Error::Gone)
}

/// Whether `me` may do this on an open board.
pub fn may(c: &Connection, me: &Me, board: i64, least: Role) -> Result<()> {
    let has = may_see(c, me, board)?;
    if has < least {
        return Err(Error::NotAllowed(match has {
            Role::Viewer => "You can look at this board, but not change it.".into(),
            _ => "Only an administrator of this board can do that.".to_string(),
        }));
    }
    let closed: bool = c.query_row("SELECT closed FROM boards WHERE id = ?1", [board], |r| r.get(0))?;
    if closed { no("This board is closed. Open it again to change it.") } else { Ok(()) }
}

/// Who can see a board: they can be given its cards and mentioned on it.
pub fn people_on(c: &Connection, board: i64) -> Result<Vec<Value>> {
    let mut q = c.prepare_cached(
        "SELECT p.id, p.username, p.name, bp.role FROM people p JOIN boards b ON b.id = ?1 LEFT JOIN board_people bp ON bp.board = b.id AND bp.person = p.id
         WHERE p.active = 1 AND (bp.person IS NOT NULL OR b.open_to_all = 1 OR p.role = 'owner') ORDER BY p.name COLLATE NOCASE",
    )?;
    let rows = q.query_map([board], |r| Ok(json!({"id": r.get::<_, i64>(0)?, "username": r.get::<_, String>(1)?, "name": r.get::<_, String>(2)?, "role": r.get::<_, Option<String>>(3)?})))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

pub fn is_on(c: &Connection, board: i64, person: i64) -> Result<bool> {
    Ok(people_on(c, board)?.iter().any(|p| p["id"] == person))
}

pub fn list(c: &Connection, me: &Me, closed: bool) -> Result<Vec<Value>> {
    let mut q = c.prepare_cached(
        "SELECT b.id, b.name, b.description, b.colour, b.open_to_all, b.closed, COALESCE(m.starred, 0), bp.role,
           (SELECT COUNT(*) FROM cards k JOIN lists l ON l.id = k.list WHERE k.board = b.id AND k.archived = 0 AND k.done = 0 AND l.archived = 0),
           (SELECT COUNT(*) FROM cards k JOIN card_people cp ON cp.card = k.id AND cp.person = ?1 JOIN lists l ON l.id = k.list WHERE k.board = b.id AND k.archived = 0 AND k.done = 0 AND l.archived = 0),
           (SELECT COUNT(*) FROM cards k JOIN lists l ON l.id = k.list WHERE k.board = b.id AND k.archived = 0 AND k.done = 0 AND l.archived = 0 AND (k.due < ?4 OR (length(k.due) > 10 AND k.due < ?5)))
         FROM boards b LEFT JOIN board_people bp ON bp.board = b.id AND bp.person = ?1 LEFT JOIN board_marks m ON m.board = b.id AND m.person = ?1
         WHERE b.closed = ?2 AND (?3 OR b.open_to_all = 1 OR bp.person IS NOT NULL) ORDER BY COALESCE(m.starred, 0) DESC, b.name COLLATE NOCASE",
    )?;
    // A date without a time is overdue the day after; one with a time, from that time on.
    let at = chrono::Local::now().format("%Y-%m-%dT%H:%M").to_string();
    let today = at[..10].to_string();
    let rows = q.query_map(params![me.id, closed, me.owner, today, at], |r| {
        Ok(json!({"id": r.get::<_, i64>(0)?, "name": r.get::<_, String>(1)?, "description": r.get::<_, String>(2)?, "colour": r.get::<_, String>(3)?, "open_to_all": r.get::<_, bool>(4)?,
            "closed": r.get::<_, bool>(5)?, "starred": r.get::<_, bool>(6)?, "on_it": r.get::<_, Option<String>>(7)?.is_some(), "role": r.get::<_, Option<String>>(7)?, "open_cards": r.get::<_, i64>(8)?, "mine": r.get::<_, i64>(9)?, "overdue": r.get::<_, i64>(10)?}))
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// A board as its page shows it.
pub fn full(c: &Connection, me: &Me, id: i64, archived: bool) -> Result<Value> {
    let role = may_see(c, me, id)?;
    let mut b = c.query_row("SELECT name, description, colour, open_to_all, closed FROM boards WHERE id = ?1", [id], |r| {
        Ok(json!({"id": id, "name": r.get::<_, String>(0)?, "description": r.get::<_, String>(1)?, "colour": r.get::<_, String>(2)?, "open_to_all": r.get::<_, bool>(3)?, "closed": r.get::<_, bool>(4)?}))
    })?;
    let own: Option<(bool, bool)> = c.prepare_cached("SELECT starred, watching FROM board_marks WHERE board = ?1 AND person = ?2")?.query_row(params![id, me.id], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
    b["starred"] = json!(own.is_some_and(|o| o.0));
    b["watching"] = json!(own.is_some_and(|o| o.1));
    b["role"] = json!(role.word());
    b["people"] = json!(people_on(c, id)?);
    b["labels"] = json!(labels(c, id)?);
    b["lists"] = json!(lists(c, id, archived)?);
    b["cards"] = json!(crate::cards::on_board(c, id, archived)?);
    Ok(b)
}

pub fn labels(c: &Connection, board: i64) -> Result<Vec<Value>> {
    let mut q = c.prepare_cached("SELECT id, name, colour FROM labels WHERE board = ?1 ORDER BY id")?;
    let rows = q.query_map([board], |r| Ok(json!({"id": r.get::<_, i64>(0)?, "name": r.get::<_, String>(1)?, "colour": r.get::<_, String>(2)?})))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

pub fn lists(c: &Connection, board: i64, archived: bool) -> Result<Vec<Value>> {
    let mut q = c.prepare_cached("SELECT id, name, card_limit, archived FROM lists WHERE board = ?1 AND (?2 OR archived = 0) ORDER BY pos, id")?;
    let rows = q.query_map(params![board, archived], |r| Ok(json!({"id": r.get::<_, i64>(0)?, "name": r.get::<_, String>(1)?, "limit": r.get::<_, Option<i64>>(2)?, "archived": r.get::<_, bool>(3)?})))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// So many lists can be made at once.
const MOST_LISTS: usize = 100;

pub fn create(tx: &Tx, me: &Me, name: &str, colour_typed: &str, open_to_all: bool, first_lists: &[&str]) -> Result<i64> {
    let name = line(name, "a name for the board", 100)?;
    if first_lists.len() > MOST_LISTS {
        return no(format!("A board starts with {MOST_LISTS} lists at most."));
    }
    tx.execute("INSERT INTO boards (name, colour, open_to_all, created) VALUES (?1, ?2, ?3, ?4)", params![name, colour(colour_typed), open_to_all, now()])?;
    let id = tx.last_insert_rowid();
    if me.id > 0 {
        tx.execute("INSERT INTO board_people (board, person, role) VALUES (?1, ?2, 'admin')", params![id, me.id])?;
    }
    for (n, l) in first_lists.iter().enumerate() {
        tx.execute("INSERT INTO lists (board, name, pos) VALUES (?1, ?2, ?3)", params![id, line(l, "a name for the list", 100)?, (n as f64 + 1.0) * 1024.0])?;
    }
    for (name, c) in [("Urgent", "rose"), ("Waiting", "amber"), ("Question", "blue")] {
        tx.execute("INSERT INTO labels (board, name, colour) VALUES (?1, ?2, ?3)", params![id, name, c])?;
    }
    log(tx, me, Some(id), None, "board.created", &format!("made the board {name}"))?;
    Ok(id)
}

pub fn edit(tx: &Tx, me: &Me, id: i64, v: &Value) -> Result<()> {
    // Starring and watching are one's own business, and give nobody a place on the board.
    for column in ["starred", "watching"] {
        if let Some(on) = v[column].as_bool() {
            may_see(tx, me, id)?;
            tx.execute(&format!("INSERT INTO board_marks (board, person, {column}) VALUES (?1, ?2, ?3) ON CONFLICT (board, person) DO UPDATE SET {column} = ?3"), params![id, me.id, on])?;
            tx.touched(id);
        }
    }
    if ["name", "description", "colour", "open_to_all", "closed"].iter().all(|k| v[*k].is_null()) {
        return Ok(());
    }
    if v["closed"] == false {
        if may_see(tx, me, id)? < Role::Admin {
            return Err(Error::NotAllowed("Only an administrator of this board can do that.".into()));
        }
        tx.execute("UPDATE boards SET closed = 0 WHERE id = ?1", [id])?;
        log(tx, me, Some(id), None, "board.opened", "opened the board again")?;
    }
    may(tx, me, id, Role::Admin)?;
    if let Some(n) = v["name"].as_str() {
        let n = line(n, "a name for the board", 100)?;
        tx.execute("UPDATE boards SET name = ?2 WHERE id = ?1", params![id, n])?;
        log(tx, me, Some(id), None, "board.renamed", &format!("called the board {n}"))?;
    }
    if let Some(d) = v["description"].as_str() {
        tx.execute("UPDATE boards SET description = ?2 WHERE id = ?1", params![id, d.trim().chars().take(4000).collect::<String>()])?;
        log(tx, me, Some(id), None, "board.described", "changed the board's description")?;
    }
    if let Some(c) = v["colour"].as_str() {
        tx.execute("UPDATE boards SET colour = ?2 WHERE id = ?1", params![id, colour(c)])?;
        tx.touched(id);
    }
    if let Some(o) = v["open_to_all"].as_bool() {
        tx.execute("UPDATE boards SET open_to_all = ?2 WHERE id = ?1", params![id, o])?;
        log(tx, me, Some(id), None, "board.access", if o { "opened the board to everyone" } else { "limited the board to the people on it" })?;
        only_those_who_see(tx, Some(id))?;
    }
    if v["closed"] == true {
        tx.execute("UPDATE boards SET closed = 1 WHERE id = ?1", [id])?;
        log(tx, me, Some(id), None, "board.closed", "closed the board")?;
    }
    Ok(())
}

/// After a board was limited, someone was taken off it, or an owner became a member: whoever can't
/// see a board any more doesn't keep its cards either, and hears nothing more of them.
pub fn only_those_who_see(tx: &Tx, board: Option<i64>) -> Result<()> {
    for table in ["card_people", "card_watchers"] {
        tx.execute(
            &format!(
                "DELETE FROM {table} WHERE NOT EXISTS (SELECT 1 FROM cards k JOIN boards b ON b.id = k.board JOIN people p ON p.id = {table}.person
                 WHERE k.id = {table}.card AND (b.open_to_all = 1 OR p.role = 'owner' OR EXISTS (SELECT 1 FROM board_people m WHERE m.board = b.id AND m.person = p.id)))
                 AND (?1 IS NULL OR card IN (SELECT id FROM cards WHERE board = ?1))"
            ),
            [board],
        )?;
    }
    Ok(())
}

/// Give someone a place on the board, another role, or (without a role) take them off it.
pub fn set_person(tx: &Tx, me: &Me, board: i64, person: i64, role: Option<&str>) -> Result<()> {
    may(tx, me, board, Role::Admin)?;
    let who = people::by_id(tx, person)?;
    match role {
        Some(word) => {
            let Some(role) = Role::of(word) else { return no("Choose administrator, member or viewer.") };
            let new = !tx.prepare_cached("SELECT 1 FROM board_people WHERE board = ?1 AND person = ?2")?.exists(params![board, person])?;
            tx.execute("INSERT INTO board_people (board, person, role) VALUES (?1, ?2, ?3) ON CONFLICT (board, person) DO UPDATE SET role = ?3", params![board, person, role.word()])?;
            log(tx, me, Some(board), None, "board.person", &format!("made {} {} of the board", who.name, match role { Role::Admin => "an administrator", Role::Member => "a member", Role::Viewer => "a viewer" }))?;
            if new {
                let name: String = tx.query_row("SELECT name FROM boards WHERE id = ?1", [board], |r| r.get(0))?;
                notices::tell(tx, person, &Notice { kind: "board", card: None, board: Some(board), actor: Some(me.id), title: &name, body: &format!("{} added you to this board.", me.name), link: &format!("/b/{board}") })?;
            }
        }
        None => {
            tx.execute("DELETE FROM board_people WHERE board = ?1 AND person = ?2", params![board, person])?;
            only_those_who_see(tx, Some(board))?;
            log(tx, me, Some(board), None, "board.person", &format!("took {} off the board", who.name))?;
        }
    }
    Ok(())
}

// ----- lists -------------------------------------------------------------------------------------------

pub fn board_of_list(c: &Connection, list: i64) -> Result<i64> {
    c.prepare_cached("SELECT board FROM lists WHERE id = ?1")?.query_row([list], |r| r.get(0)).optional()?.ok_or(Error::Gone)
}

pub fn add_list(tx: &Tx, me: &Me, board: i64, name: &str) -> Result<i64> {
    may(tx, me, board, Role::Member)?;
    let name = line(name, "a name for the list", 100)?;
    let last: Option<f64> = tx.query_row("SELECT MAX(pos) FROM lists WHERE board = ?1", [board], |r| r.get(0))?;
    tx.execute("INSERT INTO lists (board, name, pos) VALUES (?1, ?2, ?3)", params![board, name, last.unwrap_or(0.0) + 1024.0])?;
    let id = tx.last_insert_rowid();
    log(tx, me, Some(board), None, "list.added", &format!("added the list {name}"))?;
    Ok(id)
}

/// A position before `before` (at the end without one), among rows in order.
pub(crate) fn place(rows: &[(i64, f64)], before: Option<i64>) -> Result<(usize, Option<f64>)> {
    let at = match before {
        Some(b) => rows.iter().position(|r| r.0 == b).ok_or(Error::Gone)?,
        None => rows.len(),
    };
    Ok((at, between(at.checked_sub(1).map(|i| rows[i].1), rows.get(at).map(|r| r.1))))
}

pub fn edit_list(tx: &Tx, me: &Me, id: i64, v: &Value) -> Result<()> {
    let board = board_of_list(tx, id)?;
    may(tx, me, board, Role::Member)?;
    let had: String = tx.query_row("SELECT name FROM lists WHERE id = ?1", [id], |r| r.get(0))?;
    if let Some(n) = v["name"].as_str() {
        let n = line(n, "a name for the list", 100)?;
        if n != had {
            tx.execute("UPDATE lists SET name = ?2 WHERE id = ?1", params![id, n])?;
            log(tx, me, Some(board), None, "list.renamed", &format!("renamed the list {had} to {n}"))?;
        }
    }
    if let Some(l) = v.get("limit") {
        let l = l.as_i64().filter(|n| *n > 0);
        tx.execute("UPDATE lists SET card_limit = ?2 WHERE id = ?1", params![id, l])?;
        tx.touched(board);
    }
    if let Some(a) = v["archived"].as_bool() {
        tx.execute("UPDATE lists SET archived = ?2 WHERE id = ?1", params![id, a])?;
        log(tx, me, Some(board), None, "list.archived", &format!("{} the list {had}", if a { "archived" } else { "brought back" }))?;
    }
    if let Some(before) = v.get("before") {
        let mut q = tx.prepare("SELECT id, pos FROM lists WHERE board = ?1 AND id <> ?2 ORDER BY pos, id")?;
        let mut rows: Vec<(i64, f64)> = q.query_map(params![board, id], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?;
        let (at, pos) = place(&rows, before.as_i64())?;
        match pos {
            Some(p) => {
                tx.execute("UPDATE lists SET pos = ?2 WHERE id = ?1", params![id, p])?;
            }
            None => {
                rows.insert(at, (id, 0.0));
                for (n, (l, _)) in rows.iter().enumerate() {
                    tx.execute("UPDATE lists SET pos = ?2 WHERE id = ?1", params![l, (n as f64 + 1.0) * 1024.0])?;
                }
            }
        }
        tx.touched(board);
    }
    all_cards(tx, me, board, id, &had, v)
}

/// What can be done with all cards of a list at once. Nobody's phone rings for each of them.
fn all_cards(tx: &Tx, me: &Me, board: i64, list: i64, name: &str, v: &Value) -> Result<()> {
    let many = |n: usize| if n == 1 { "1 card".to_string() } else { format!("{n} cards") };
    if let Some(by) = v["sort"].as_str() {
        let (order, words) = match by {
            "due" => ("due IS NULL, due, pos", "by due date"),
            "title" => ("title COLLATE NOCASE, pos", "by title"),
            "newest" => ("created DESC, id DESC", "newest first"),
            _ => return no("Sort by due date, title or age."),
        };
        let ids: Vec<i64> = tx.prepare(&format!("SELECT id FROM cards WHERE list = ?1 ORDER BY archived, {order}"))?.query_map([list], |r| r.get(0))?.collect::<Result<_, _>>()?;
        for (n, id) in ids.iter().enumerate() {
            tx.execute("UPDATE cards SET pos = ?2 WHERE id = ?1", params![id, (n as f64 + 1.0) * 1024.0])?;
        }
        log(tx, me, Some(board), None, "list.sorted", &format!("sorted the list {name} {words}"))?;
    }
    if v["archive_done"] == true {
        let n = tx.execute("UPDATE cards SET archived = 1, updated = ?2, version = version + 1 WHERE list = ?1 AND done = 1 AND archived = 0", params![list, now()])?;
        log(tx, me, Some(board), None, "list.cleared", &format!("archived {} that were completed in {name}", many(n)))?;
    }
    if let Some(to) = v["cards_to"].as_i64() {
        let (target, there, archived): (i64, String, bool) = tx.query_row("SELECT board, name, archived FROM lists WHERE id = ?1", [to], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).optional()?.ok_or(Error::Gone)?;
        if target != board || archived || to == list {
            return no("Choose another list of this board.");
        }
        let last: f64 = tx.query_row("SELECT COALESCE(MAX(pos), 0) FROM cards WHERE list = ?1", [to], |r| r.get(0))?;
        let ids: Vec<i64> = tx.prepare("SELECT id FROM cards WHERE list = ?1 AND archived = 0 ORDER BY pos, id")?.query_map([list], |r| r.get(0))?.collect::<Result<_, _>>()?;
        for (n, id) in ids.iter().enumerate() {
            tx.execute("UPDATE cards SET list = ?2, pos = ?3, updated = ?4, version = version + 1 WHERE id = ?1", params![id, to, last + (n as f64 + 1.0) * 1024.0, now()])?;
        }
        log(tx, me, Some(board), None, "list.emptied", &format!("moved {} from {name} to {there}", many(ids.len())))?;
    }
    Ok(())
}

// ----- the whole board: a copy, or gone ----------------------------------------------------------------

/// A new board like this one: its lists and labels, and its open cards when `cards` is set. Whoever
/// copies it is its administrator; a board that only some may see doesn't become open to all.
pub fn copy(tx: &Tx, me: &Me, id: i64, name: &str, cards: bool) -> Result<i64> {
    may_see(tx, me, id)?;
    let (description, colour, open): (String, String, bool) = tx.query_row("SELECT description, colour, open_to_all FROM boards WHERE id = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
    let new = create(tx, me, name, &colour, open, &[])?;
    tx.execute("UPDATE boards SET description = ?2 WHERE id = ?1", params![new, description])?;
    tx.execute("DELETE FROM labels WHERE board = ?1", [new])?;
    tx.execute("INSERT INTO labels (board, name, colour) SELECT ?2, name, colour FROM labels WHERE board = ?1 ORDER BY id", params![id, new])?;
    let lists: Vec<(i64, String, f64, Option<i64>)> =
        tx.prepare("SELECT id, name, pos, card_limit FROM lists WHERE board = ?1 AND archived = 0 ORDER BY pos, id")?.query_map([id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?.collect::<Result<_, _>>()?;
    for (had, name, pos, limit) in lists {
        tx.execute("INSERT INTO lists (board, name, pos, card_limit) VALUES (?1, ?2, ?3, ?4)", params![new, name, pos, limit])?;
        let list = tx.last_insert_rowid();
        if cards {
            let open: Vec<i64> = tx.prepare_cached("SELECT id FROM cards WHERE list = ?1 AND archived = 0 AND done = 0 ORDER BY pos, id")?.query_map([had], |r| r.get(0))?.collect::<Result<_, _>>()?;
            for k in open {
                crate::cards::copy_quietly(tx, me, k, list)?;
            }
        }
    }
    Ok(new)
}

/// Delete a closed board for good. Returns the content of attachments that nothing uses any more.
pub fn remove(tx: &Tx, me: &Me, id: i64) -> Result<Vec<String>> {
    may_see(tx, me, id)?;
    if !me.owner {
        return Err(Error::NotAllowed("Only an owner of Staff Board can delete a board for good.".into()));
    }
    let (name, closed): (String, bool) = tx.query_row("SELECT name, closed FROM boards WHERE id = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?)))?;
    if !closed {
        return no("Close the board first. A closed board can be deleted for good.");
    }
    let cards: Vec<i64> = tx.prepare("SELECT id FROM cards WHERE board = ?1")?.query_map([id], |r| r.get(0))?.collect::<Result<_, _>>()?;
    let mut hashes = Vec::new();
    for k in &cards {
        hashes.extend(crate::cards::wipe(tx, *k)?);
    }
    for sql in ["DELETE FROM notices WHERE board = ?1", "DELETE FROM activity WHERE board = ?1", "DELETE FROM labels WHERE board = ?1", "DELETE FROM lists WHERE board = ?1", "DELETE FROM board_marks WHERE board = ?1", "DELETE FROM board_people WHERE board = ?1", "DELETE FROM boards WHERE id = ?1"] {
        tx.execute(sql, [id])?;
    }
    crate::security::note(tx, Some(me.id), "board", &format!("deleted the board {name} with its {} cards for good", cards.len()), "")?;
    tx.touched(id);
    crate::cards::unused(tx, hashes)
}

// ----- labels ------------------------------------------------------------------------------------------

pub fn add_label(tx: &Tx, me: &Me, board: i64, name: &str, c: &str) -> Result<i64> {
    may(tx, me, board, Role::Member)?;
    tx.execute("INSERT INTO labels (board, name, colour) VALUES (?1, ?2, ?3)", params![board, line(name, "a name for the label", 40)?, colour(c)])?;
    let id = tx.last_insert_rowid();
    tx.touched(board);
    Ok(id)
}

pub fn edit_label(tx: &Tx, me: &Me, id: i64, v: &Value) -> Result<()> {
    let board: i64 = tx.query_row("SELECT board FROM labels WHERE id = ?1", [id], |r| r.get(0)).optional()?.ok_or(Error::Gone)?;
    may(tx, me, board, Role::Member)?;
    if v["remove"] == true {
        tx.execute("DELETE FROM card_labels WHERE label = ?1", [id])?;
        tx.execute("DELETE FROM labels WHERE id = ?1", [id])?;
    }
    if let Some(n) = v["name"].as_str() {
        tx.execute("UPDATE labels SET name = ?2 WHERE id = ?1", params![id, line(n, "a name for the label", 40)?])?;
    }
    if let Some(c) = v["colour"].as_str() {
        tx.execute("UPDATE labels SET colour = ?2 WHERE id = ?1", params![id, colour(c)])?;
    }
    tx.touched(board);
    Ok(())
}

pub fn activity(c: &Connection, me: &Me, board: i64, before: Option<i64>, most: usize) -> Result<Vec<Value>> {
    may_see(c, me, board)?;
    let mut q = c.prepare_cached(
        "SELECT a.id, p.name, a.via, a.words, a.at, a.card, k.title, k.number FROM activity a LEFT JOIN people p ON p.id = a.person LEFT JOIN cards k ON k.id = a.card
         WHERE a.board = ?1 AND a.id < ?2 ORDER BY a.id DESC LIMIT ?3",
    )?;
    let rows = q.query_map(params![board, before.unwrap_or(i64::MAX), most as i64], |r| {
        Ok(json!({"id": r.get::<_, i64>(0)?, "who": r.get::<_, Option<String>>(1)?, "via": r.get::<_, String>(2)?, "words": r.get::<_, String>(3)?, "at": r.get::<_, String>(4)?,
            "card": r.get::<_, Option<i64>>(5)?, "title": r.get::<_, Option<String>>(6)?, "number": r.get::<_, Option<i64>>(7)?}))
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}
