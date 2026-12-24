//! Bringing Trello boards over, from the file Trello gives (Print, export and share › Export as JSON).
//!
//! Lists keep their order and names, archived ones too; a card's completion stays its own mark.
//! Importing the same board again only adds what isn't there yet: nothing done here since is
//! written over. Nobody is notified.

use std::collections::HashMap;

use chrono::{DateTime, Local};
use rusqlite::{OptionalExtension, params};
use serde_json::{Value, json};

use crate::{Me, Result, Tx, Via, log, no, now};

/// Trello's colours, in this program's.
fn colour(trello: &str) -> &'static str {
    match trello.split('_').next().unwrap_or("") {
        "green" => "green",
        "yellow" => "amber",
        "orange" => "rust",
        "red" | "pink" => "rose",
        "purple" => "violet",
        "blue" => "blue",
        "sky" | "lime" => "teal",
        _ => "slate",
    }
}

fn text<'a>(v: &'a Value, key: &str) -> &'a str {
    v[key].as_str().unwrap_or("").trim()
}

fn many<'a>(v: &'a Value, key: &str) -> impl Iterator<Item = &'a Value> {
    v[key].as_array().into_iter().flatten()
}

/// Trello's moments are in UTC; here a date is the office's own wall clock.
fn local(v: &Value) -> Option<String> {
    // (A day without a time, from another program: it stays that day.)
    if let Some(day) = v.as_str().filter(|s| s.len() == 10) {
        return crate::cards::date(day).ok();
    }
    let t = DateTime::parse_from_rfc3339(v.as_str()?).ok()?;
    Some(t.with_timezone(&Local).format("%Y-%m-%dT%H:%M").to_string())
}

fn moment(v: &Value) -> String {
    v.as_str().and_then(|s| DateTime::parse_from_rfc3339(s).ok()).map_or_else(now, |t| crate::utc(t.to_utc()))
}

pub fn looks_like_trello(b: &Value) -> bool {
    b["id"].is_string() && b["name"].is_string() && b["lists"].is_array() && b["cards"].is_array()
}

/// What a file holds, before anything is kept.
pub fn preview(board: &Value) -> Value {
    let people: Vec<Value> = many(board, "members").map(|m| json!({"id": m["id"], "name": m["fullName"], "username": m["username"]})).collect();
    let cards = many(board, "cards").count();
    json!({"id": board["id"], "name": board["name"], "closed": board["closed"] == true, "lists": many(board, "lists").count(), "cards": cards,
        "archived": many(board, "cards").filter(|c| c["closed"] == true).count(), "people": people,
        "files": many(board, "cards").map(|c| many(c, "attachments").count()).sum::<usize>(),
        "comments": many(board, "actions").filter(|a| a["type"] == "commentCard").count(),
        // Trello puts at most 1,000 actions in this file, so older comments can be missing.
        "comments_cut": many(board, "actions").count() >= 1000})
}

/// What a custom field says on a card.
fn field_words(field: &Value, item: &Value) -> Option<String> {
    let v = &item["value"];
    let said = if let Some(option) = item["idValue"].as_str() {
        many(field, "options").find(|o| o["id"] == option).map(|o| text(&o["value"], "text").to_string())?
    } else if v["checkbox"].is_string() {
        if v["checkbox"] == "true" { "yes".into() } else { "no".into() }
    } else if v["date"].is_string() {
        local(&v["date"])?.replace('T', " ")
    } else {
        v["text"].as_str().or(v["number"].as_str())?.to_string()
    };
    Some(format!("{}: {said}", text(field, "name")))
}

/// `people`: Trello's members, and who they are here. `files`: attachments that came along, by
/// Trello's number for them: fingerprint, kind and size.
pub fn trello(tx: &Tx, me: &Me, b: &Value, people: &HashMap<String, i64>, files: &HashMap<String, (String, String, i64)>) -> Result<Value> {
    if !looks_like_trello(b) {
        return no("This isn't a board from Trello. In Trello, open the board's menu, then Print, export and share, then Export as JSON.");
    }
    let me = &Me { via: Via::Import, ..me.clone() };
    let source = format!("trello:{}", text(b, "id"));
    let name: String = text(b, "name").chars().take(100).collect();
    let had: Option<i64> = tx.query_row("SELECT id FROM boards WHERE source = ?1", [&source], |r| r.get(0)).optional()?;
    let (mut lists_added, mut cards_added, mut kept, mut comments, mut unmatched, mut files_kept, mut links, mut homeless) = (0, 0, 0, 0, 0, 0, 0, 0);
    let board = match had {
        Some(id) => id,
        None => {
            tx.execute(
                "INSERT INTO boards (name, description, colour, closed, source, created) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![if name.is_empty() { "Trello board" } else { &name }, text(b, "desc"), colour(b["prefs"]["background"].as_str().unwrap_or("blue")), false, source, now()],
            )?;
            let id = tx.last_insert_rowid();
            tx.execute("INSERT INTO board_people (board, person, role) VALUES (?1, ?2, 'admin')", params![id, me.id])?;
            log(tx, me, Some(id), None, "board.imported", "brought this board over from Trello")?;
            id
        }
    };
    // (Open while the cards go in: nothing can be put on a closed board.)
    let closed = if had.is_some() { tx.query_row("SELECT closed FROM boards WHERE id = ?1", [board], |r| r.get(0))? } else { b["closed"] == true };
    tx.execute("UPDATE boards SET closed = 0 WHERE id = ?1", [board])?;
    for p in people.values() {
        tx.execute("INSERT OR IGNORE INTO board_people (board, person, role) SELECT ?1, id, 'member' FROM people WHERE id = ?2 AND active = 1", params![board, p])?;
    }

    let mut lists: HashMap<String, i64> = HashMap::new();
    let mut in_order: Vec<&Value> = many(b, "lists").collect();
    in_order.sort_by(|a, b| a["pos"].as_f64().unwrap_or(1e18).total_cmp(&b["pos"].as_f64().unwrap_or(1e18)));
    let start: f64 = tx.query_row("SELECT COALESCE(MAX(pos), 0) FROM lists WHERE board = ?1", [board], |r| r.get(0))?;
    for (n, l) in in_order.iter().enumerate() {
        let id = text(l, "id");
        let had: Option<i64> = tx.query_row("SELECT id FROM lists WHERE board = ?1 AND source = ?2", params![board, id], |r| r.get(0)).optional()?;
        let here = match had {
            Some(h) => h,
            None => {
                let name: String = text(l, "name").chars().take(100).collect();
                tx.execute("INSERT INTO lists (board, name, pos, archived, source) VALUES (?1, ?2, ?3, ?4, ?5)", params![board, if name.is_empty() { "List" } else { &name }, start + (n as f64 + 1.0) * 1024.0, l["closed"] == true, id])?;
                lists_added += 1;
                tx.last_insert_rowid()
            }
        };
        lists.insert(id.to_string(), here);
    }

    let mut labels: HashMap<String, i64> = HashMap::new();
    for l in many(b, "labels") {
        let id = text(l, "id");
        let had: Option<i64> = tx.query_row("SELECT id FROM labels WHERE board = ?1 AND source = ?2", params![board, id], |r| r.get(0)).optional()?;
        let here = match had {
            Some(h) => h,
            None => {
                let word = text(l, "color");
                let name = if text(l, "name").is_empty() { word } else { text(l, "name") };
                tx.execute("INSERT INTO labels (board, name, colour, source) VALUES (?1, ?2, ?3, ?4)", params![board, name.chars().take(40).collect::<String>(), colour(word), id])?;
                tx.last_insert_rowid()
            }
        };
        labels.insert(id.to_string(), here);
    }

    let names: HashMap<&str, &str> = many(b, "members").map(|m| (text(m, "id"), text(m, "fullName"))).collect();
    let fields: HashMap<&str, &Value> = many(b, "customFields").map(|f| (text(f, "id"), f)).collect();
    let mut checklists: HashMap<&str, Vec<&Value>> = HashMap::new();
    for k in many(b, "checklists") {
        checklists.entry(text(k, "idCard")).or_default().push(k);
    }
    let mut said: HashMap<&str, Vec<&Value>> = HashMap::new();
    for a in many(b, "actions").filter(|a| a["type"] == "commentCard") {
        said.entry(text(&a["data"]["card"], "id")).or_default().push(a);
    }

    let mut cards: Vec<&Value> = many(b, "cards").collect();
    cards.sort_by_key(|c| c["idShort"].as_i64().unwrap_or(i64::MAX));
    for c in cards {
        let id = text(c, "id");
        if !id.is_empty() && tx.prepare_cached("SELECT 1 FROM cards WHERE source = ?1")?.exists([id])? {
            kept += 1;
            continue;
        }
        let Some(list) = lists.get(text(c, "idList")) else {
            homeless += 1;
            continue;
        };
        let mut description = text(c, "desc").to_string();
        let more: Vec<String> = many(c, "customFieldItems").filter_map(|i| field_words(fields.get(text(i, "idCustomField"))?, i)).collect();
        // Whoever has no place here yet is named, so that no assignment is lost without a word.
        let missing: Vec<&str> = many(c, "idMembers").filter_map(Value::as_str).filter(|m| !people.contains_key(*m)).map(|m| names.get(m).copied().unwrap_or("someone no longer on the board")).collect();
        let mut tail = more;
        if !missing.is_empty() {
            unmatched += 1;
            tail.push(format!("On this card in Trello: {}", missing.join(", ")));
        }
        if !tail.is_empty() {
            description = format!("{description}\n\n{}", tail.join("\n")).trim().to_string();
        }
        let title: String = text(c, "name").split_whitespace().collect::<Vec<_>>().join(" ").chars().take(300).collect();
        // Trello's own number, unless another card has it here already.
        let wanted = c["idShort"].as_i64().filter(|n| *n > 0);
        let free = |n: i64| -> Result<bool> { Ok(!tx.prepare_cached("SELECT 1 FROM cards WHERE board = ?1 AND number = ?2")?.exists(params![board, n])?) };
        let number = match wanted {
            Some(n) if free(n)? => n,
            _ => tx.query_row("SELECT next_number FROM boards WHERE id = ?1", [board], |r| r.get(0))?,
        };
        tx.execute("UPDATE boards SET next_number = MAX(next_number, ?2 + 1) WHERE id = ?1", params![board, number])?;
        let done = c["dueComplete"] == true;
        let t = moment(&c["dateLastActivity"]);
        tx.execute(
            "INSERT INTO cards (board, list, number, title, description, pos, start, due, done, done_at, archived, created, updated, source) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?12, ?13)",
            params![board, list, number, if title.is_empty() { "Untitled" } else { &title }, description, c["pos"].as_f64().unwrap_or(1e9), local(&c["start"]), local(&c["due"]), done, done.then_some(&t), c["closed"] == true, t, id],
        )?;
        let card = tx.last_insert_rowid();
        cards_added += 1;
        for p in many(c, "idMembers").filter_map(|m| people.get(m.as_str()?)) {
            tx.execute("INSERT OR IGNORE INTO card_people (card, person) SELECT ?1, id FROM people WHERE id = ?2 AND active = 1", params![card, p])?;
        }
        for l in many(c, "idLabels").filter_map(|l| labels.get(l.as_str()?)) {
            tx.execute("INSERT OR IGNORE INTO card_labels (card, label) VALUES (?1, ?2)", params![card, l])?;
        }
        for k in checklists.get(id).into_iter().flatten() {
            tx.execute("INSERT INTO checklists (card, name, pos) VALUES (?1, ?2, ?3)", params![card, text(k, "name"), k["pos"].as_f64().unwrap_or(0.0)])?;
            let checklist = tx.last_insert_rowid();
            for i in many(k, "checkItems") {
                tx.execute("INSERT INTO checks (checklist, text, done, pos) VALUES (?1, ?2, ?3, ?4)", params![checklist, text(i, "name"), i["state"] == "complete", i["pos"].as_f64().unwrap_or(0.0)])?;
            }
        }
        for a in said.get(id).into_iter().flatten() {
            let who = people.get(text(&a["memberCreator"], "id"));
            tx.execute(
                "INSERT INTO comments (card, person, by_name, via, text, created, source) VALUES (?1, ?2, ?3, 'import', ?4, ?5, ?6)",
                params![card, who, text(&a["memberCreator"], "fullName"), text(&a["data"], "text"), moment(&a["date"]), text(a, "id")],
            )?;
            comments += 1;
        }
        for f in many(c, "attachments") {
            let (name, url) = (text(f, "name"), text(f, "url"));
            let name = if name.is_empty() { url } else { name };
            match files.get(text(f, "id")) {
                Some((hash, kind, bytes)) => {
                    files_kept += 1;
                    crate::cards::attach(tx, me, card, name, kind, *bytes, Some(hash), None).map(|_| ())?;
                }
                // Only a web address is a link that can be opened from a page.
                None if url.starts_with("https://") || url.starts_with("http://") => {
                    links += 1;
                    crate::cards::attach(tx, me, card, name, "link", 0, None, Some(url)).map(|_| ())?;
                }
                None => {}
            }
        }
    }
    tx.execute("UPDATE boards SET closed = ?2 WHERE id = ?1", params![board, closed])?;
    log(tx, me, Some(board), None, "board.imported", &format!("imported {cards_added} cards from Trello"))?;
    Ok(json!({"board": board, "name": name, "lists": lists_added, "cards": cards_added, "already_here": kept, "comments": comments, "files": files_kept, "links": links, "closed": closed, "cards_with_unmatched_people": unmatched, "without_a_list": homeless}))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Store, boards, cards, people};

    #[test]
    fn a_trello_board_comes_over_once_and_changes_here_stay() {
        let dir = std::env::temp_dir().join(format!("staff-board-import-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let s = Store::open(&dir).unwrap();
        let sam = s.change(|tx| people::add(tx, "sam", "Sam", "x", true, false)).unwrap();
        let me = s.read(|c| people::by_id(c, sam)).unwrap().me();
        let b = json!({"id": "B1", "name": "Site work", "lists": [{"id": "L2", "name": "Later", "pos": 9, "closed": true}, {"id": "L1", "name": "Now", "pos": 5}],
            "members": [{"id": "m1", "fullName": "Sam"}, {"id": "m2", "fullName": "Lee"}], "labels": [{"id": "q", "name": "", "color": "red_dark"}],
            "customFields": [{"id": "z", "name": "Zone", "type": "text"}],
            "cards": [{"id": "c7", "idShort": 7, "idList": "L1", "name": "Check rig", "desc": "Do it", "pos": 2, "due": "2027-01-05T18:30:00.000Z", "dueComplete": true, "idMembers": ["m1", "m2"], "idLabels": ["q"],
                "customFieldItems": [{"idCustomField": "z", "value": {"text": "North"}}], "attachments": [{"id": "f", "name": "a", "url": "https://example.invalid/a"}, {"id": "g", "name": "bad", "url": "javascript:alert(1)"}]},
              {"id": "c8", "idShort": 8, "idList": "L1", "name": "Old", "pos": 1, "closed": true}],
            "checklists": [{"id": "k", "idCard": "c7", "name": "QA", "checkItems": [{"name": "One", "state": "complete", "pos": 1}, {"name": "Two", "state": "incomplete", "pos": 2}]}],
            "actions": [{"id": "a1", "type": "commentCard", "date": "2026-12-01T01:00:00Z", "data": {"card": {"id": "c7"}, "text": "Hello"}, "memberCreator": {"id": "m2", "fullName": "Lee"}}]});
        let who = HashMap::from([("m1".to_string(), sam)]);
        let first = s.change(|tx| trello(tx, &me, &b, &who, &HashMap::new())).unwrap();
        assert_eq!((&first["cards"], &first["lists"], &first["comments"], &first["cards_with_unmatched_people"]), (&json!(2), &json!(2), &json!(1), &json!(1)));
        let id = first["board"].as_i64().unwrap();
        let seen = s.read(|c| boards::full(c, &me, id, false)).unwrap();
        assert_eq!(seen["lists"].as_array().unwrap().len(), 1, "the archived list stays archived");
        assert_eq!(seen["cards"].as_array().unwrap().len(), 1, "and so does the archived card");
        let card = seen["cards"][0]["id"].as_i64().unwrap();
        let k = s.read(|c| cards::full(c, &me, card)).unwrap();
        assert_eq!((k["number"].as_i64(), k["done"].as_bool(), k["checklists"][0]["items"][0]["done"].as_bool()), (Some(7), Some(true), Some(true)));
        assert_eq!(k["description"], "Do it\n\nZone: North\nOn this card in Trello: Lee");
        assert_eq!((k["comments"][0]["who"].as_str(), k["files"].as_array().unwrap().len()), (Some("Lee"), 1));
        s.change(|tx| cards::edit(tx, &me, card, &json!({"title": "Check the rig", "done": false}))).unwrap();
        let again = s.change(|tx| trello(tx, &me, &b, &who, &HashMap::new())).unwrap();
        assert_eq!((&again["cards"], &again["already_here"], &again["board"]), (&json!(0), &json!(2), &json!(id)));
        assert_eq!(s.read(|c| cards::full(c, &me, card)).unwrap()["title"], "Check the rig");
        assert_eq!(s.read(|c| crate::notices::unread(c, sam)).unwrap(), 0, "an import rings nobody's phone");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
