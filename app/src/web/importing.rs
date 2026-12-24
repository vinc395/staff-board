//! Bringing boards over: a board Trello exported as JSON, a whole Trello workspace export (ZIP), or a
//! project of the earlier Staff Board candidate (TaskCraft). First a look at what is in the file, then
//! the owner says who is who, then it goes in (`board_store::import`).

use std::collections::HashMap;
use std::io::{Read, Seek};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use axum::Json;
use axum::extract::Multipart;
use axum::http::StatusCode;
use board_store::{import, people};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;

use super::files::{Coming, keep, kind_of, sweep};
use super::{Answer, App, Ctx, Given, No, no};

/// The largest export taken: a workspace with its attachments.
pub const LARGEST: usize = 2 << 30;
const LARGEST_JSON: u64 = 300 << 20;
const LARGEST_FILE: u64 = 200 << 20;
/// All boards' texts, and all attachments of one board, together. (A small ZIP can hold very much.)
const ALL_JSON: usize = 600 << 20;
const ALL_FILES: u64 = 20 << 30;
/// An export waits so long for the owner's word, and so many at once.
const WAITS: Duration = Duration::from_secs(3600);
const MOST_WAITING: usize = 3;

/// An export that was looked at and waits for the owner's word.
struct Export {
    since: Instant,
    from: Coming,
    zip: bool,
    boards: Vec<Value>,
    /// Attachments that came along: Trello's number for each, and its name in the ZIP.
    files: HashMap<String, String>,
}

#[derive(Default)]
pub struct Waiting(Mutex<HashMap<String, Arc<Export>>>);

impl Waiting {
    /// Forget those nobody said a word about; their files go with them.
    pub fn tidy(&self) {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).retain(|_, e| e.since.elapsed() < WAITS);
    }
}

fn wrong(e: anyhow::Error) -> No {
    No(StatusCode::BAD_REQUEST, format!("{e:#}."))
}

pub async fn look(ctx: Ctx, mut form: Multipart) -> Answer {
    let cut_off = |_| No(StatusCode::BAD_REQUEST, "The file didn't arrive whole. Try again.".into());
    let coming = Coming::new(&ctx.app)?;
    let mut size = 0;
    while let Some(mut field) = form.next_field().await.map_err(cut_off)? {
        if field.file_name().is_none() {
            continue;
        }
        let mut file = tokio::fs::File::create(&coming.0).await.map_err(No::ours)?;
        while let Some(bytes) = field.chunk().await.map_err(cut_off)? {
            size += bytes.len();
            file.write_all(&bytes).await.map_err(No::ours)?;
        }
        file.flush().await.map_err(No::ours)?;
        break;
    }
    if size == 0 {
        return no("Choose the file you exported from Trello.");
    }
    let export = tokio::task::spawn_blocking(move || read(coming)).await.map_err(No::ours)?.map_err(wrong)?;
    let everyone = ctx.app.store.read(people::all)?;
    let boards: Vec<Value> = export.boards.iter().map(import::preview).collect();
    // The same name here is most likely the same person; the owner has the last word.
    let mut who: Vec<Value> = Vec::new();
    for p in boards.iter().flat_map(|b| b["people"].as_array().cloned().unwrap_or_default()) {
        if who.iter().any(|w| w["id"] == p["id"]) {
            continue;
        }
        let same = |a: &str, b: &Value| b.as_str().is_some_and(|b| a.trim().eq_ignore_ascii_case(b.trim()));
        let here = everyone.iter().filter(|e| e.active).find(|e| same(&e.name, &p["name"]) || same(&e.username, &p["username"]));
        who.push(json!({"id": p["id"], "name": p["name"], "here": here.map(|e| e.id)}));
    }
    let ticket = crate::random_name();
    let files = export.files.len();
    let mut waiting = ctx.app.imports.0.lock().unwrap_or_else(|e| e.into_inner());
    waiting.retain(|_, e| e.since.elapsed() < WAITS);
    while waiting.len() >= MOST_WAITING {
        let Some(oldest) = waiting.iter().max_by_key(|(_, e)| e.since.elapsed()).map(|(k, _)| k.clone()) else { break };
        waiting.remove(&oldest);
    }
    waiting.insert(ticket.clone(), Arc::new(export));
    Ok(Json(json!({"ticket": ticket, "boards": boards, "people": who, "files": files})))
}

pub async fn go(ctx: Ctx, f: Given) -> Answer {
    let export = ctx.app.imports.0.lock().unwrap_or_else(|e| e.into_inner()).get(f.text("ticket")).cloned();
    let Some(export) = export else { return no("That took too long. Choose the file again.") };
    let who: HashMap<String, i64> = f.0["people"].as_object().into_iter().flatten().filter_map(|(k, v)| Some((k.clone(), v.as_i64()?))).collect();
    let chosen: Vec<String> = f.0["boards"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect();
    if chosen.is_empty() {
        return no("Choose at least one board.");
    }
    let (app, me, ticket) = (ctx.app.clone(), ctx.me.clone(), f.text("ticket").to_string());
    let done = tokio::task::spawn_blocking(move || -> Result<Vec<Value>, No> {
        let mut out = Vec::new();
        for b in export.boards.iter().filter(|b| b["id"].as_str().is_some_and(|id| chosen.iter().any(|c| c == id))) {
            let (files, coming) = bring_files(&app, &export, b).map_err(wrong)?;
            let done = app.store.change(|tx| {
                for (from, hash) in &coming {
                    keep(&app, &from.0, hash).map_err(|e| {
                        tracing::error!("keeping an attachment: {e}");
                        board_store::Error::No("The attachments can't be kept on this computer. Its disk may be full.".into())
                    })?;
                }
                import::trello(tx, &me, b, &who, &files)
            });
            // (Those of cards that were here already, or of a board that didn't get in.)
            sweep(&app, files.into_values().map(|f| f.0).collect());
            out.push(done?);
        }
        Ok(out)
    });
    let done = done.await.map_err(No::ours)??;
    ctx.app.imports.0.lock().unwrap_or_else(|e| e.into_inner()).remove(&ticket);
    Ok(Json(json!({"boards": done})))
}

// ----- reading an export -----------------------------------------------------------------------------------------

fn read(from: Coming) -> Result<Export> {
    let mut file = std::fs::File::open(&from.0)?;
    let mut start = [0; 4];
    let got = file.read(&mut start)?;
    file.rewind()?;
    let zip = got == 4 && start == *b"PK\x03\x04";
    let (boards, files) = if zip { from_zip(file)? } else { (vec![board_in(&json_in(file)?)?], HashMap::new()) };
    if boards.is_empty() {
        bail!("There are no boards in this file. Export a board from Trello as JSON, or a workspace as a ZIP file");
    }
    Ok(Export { since: Instant::now(), from, zip, boards, files })
}

fn json_in(from: impl Read) -> Result<Value> {
    let mut text = Vec::new();
    from.take(LARGEST_JSON).read_to_end(&mut text)?;
    let text = text.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&text);
    serde_json::from_slice(text).context("This file can't be read. It should be a board exported from Trello as JSON (not CSV)")
}

fn board_in(v: &Value) -> Result<Value> {
    if import::looks_like_trello(v) {
        return Ok(v.clone());
    }
    if v["format"] == "taskcraft-project" {
        return from_candidate(v);
    }
    bail!("This isn't a board from Trello. In Trello, open the board's menu, then Print, export and share, then Export as JSON")
}

fn from_zip(file: std::fs::File) -> Result<(Vec<Value>, HashMap<String, String>)> {
    let mut zip = zip::ZipArchive::new(file).context("The ZIP file is damaged")?;
    let names: Vec<String> = zip.file_names().filter_map(|n| Some(n.ok()?.to_string())).collect();
    let (mut boards, mut listed): (Vec<Value>, HashMap<String, String>) = Default::default();
    let mut read = 0;
    for n in names.iter().filter(|n| n.to_lowercase().ends_with(".json")) {
        read += zip.by_name(n)?.size() as usize;
        if read > ALL_JSON {
            bail!("The boards in this file are too large to bring over at once. Export them one by one");
        }
        let Ok(v) = json_in(zip.by_name(n)?) else { continue };
        if let Ok(b) = board_in(&v) {
            boards.push(b);
        } else if let Some(m) = v.as_object() {
            // (A list of which attachment is which file.)
            listed.extend(m.iter().filter_map(|(k, v)| Some((k.clone(), v.as_str().filter(|p| names.iter().any(|n| n == p))?.to_string()))));
        }
    }
    let mut files = HashMap::new();
    for id in boards.iter().flat_map(|b| b["cards"].as_array().into_iter().flatten()).flat_map(|c| c["attachments"].as_array().into_iter().flatten()).filter_map(|a| a["id"].as_str()) {
        let found = listed.get(id).cloned().or_else(|| names.iter().find(|n| id.len() > 8 && n.contains(id) && !n.ends_with('/') && !n.to_lowercase().ends_with(".json")).cloned());
        files.extend(found.map(|f| (id.to_string(), f)));
    }
    Ok((boards, files))
}

/// Copy the attachments of one board out of the export: number, then fingerprint, kind and size.
type Files = HashMap<String, (String, String, i64)>;

fn bring_files(app: &App, export: &Export, board: &Value) -> Result<(Files, Vec<(Coming, String)>)> {
    let (mut out, mut all, mut together) = (HashMap::new(), Vec::new(), 0);
    if !export.zip || export.files.is_empty() {
        return Ok((out, all));
    }
    let mut zip = zip::ZipArchive::new(std::fs::File::open(&export.from.0)?)?;
    for id in board["cards"].as_array().into_iter().flatten().flat_map(|c| c["attachments"].as_array().into_iter().flatten()).filter_map(|a| a["id"].as_str()) {
        let Some(name) = export.files.get(id) else { continue };
        let coming = Coming::new(app)?;
        let mut to = std::fs::File::create(&coming.0)?;
        let mut from = zip.by_name(name)?.take(LARGEST_FILE + 1);
        let size = std::io::copy(&mut from, &mut to)?;
        to.sync_all()?;
        drop(to);
        together += size;
        if together > ALL_FILES {
            bail!("The attachments of this board are larger than 20 GB together");
        }
        if size == 0 || size > LARGEST_FILE {
            tracing::warn!("an attachment in the export was left out: it is empty, or larger than 200 MB");
            continue;
        }
        let (mut f, mut hash, mut start) = (std::fs::File::open(&coming.0)?, Sha256::new(), [0; 16]);
        let got = f.read(&mut start)?;
        f.rewind()?;
        std::io::copy(&mut f, &mut hash)?;
        drop(f);
        let hash = hex::encode(hash.finalize());
        out.insert(id.to_string(), (hash.clone(), kind_of(&start[..got]).to_string(), size as i64));
        all.push((coming, hash));
    }
    Ok((out, all))
}

// ----- the earlier candidate -----------------------------------------------------------------------------------

/// A project of the candidate, in the shape of a Trello board. There, archived and completed cards of
/// one list had columns of their own ("01 · Work · Complete"); here they are one list again.
fn from_candidate(v: &Value) -> Result<Value> {
    let m = &v["model"];
    let project = &m["projects"][0];
    let id = project["id"].as_str().or(v["project"].as_str()).context("The project in this file has no number")?;
    let mut statuses: Vec<(&String, &str, bool)> = m["statuses"].as_object().into_iter().flatten().map(|(k, s)| (k, s["name"].as_str().unwrap_or("List"), s["category"] == "done")).collect();
    statuses.sort_by_key(|s| s.1.to_string());
    let list_of = |status: &str| status.rsplit_once(':').filter(|(_, f)| f.len() == 2 && f.bytes().all(|b| matches!(b, b'0' | b'1'))).map_or((status.to_string(), None), |(l, f)| (l.to_string(), Some((f.starts_with('1'), f.ends_with('1')))));
    let mut lists: Vec<Value> = Vec::new();
    for (k, name, _) in &statuses {
        let (list, flags) = list_of(k);
        if lists.iter().any(|l| l["id"] == list) {
            continue;
        }
        let mut name = *name;
        if flags.is_some() {
            for end in [" · Archived · Complete", " · Archived", " · Complete"] {
                name = name.strip_suffix(end).unwrap_or(name);
            }
            name = name.split_once(" · ").filter(|(n, _)| n.bytes().all(|b| b.is_ascii_digit())).map_or(name, |(_, n)| n);
        }
        lists.push(json!({"id": list, "name": name, "pos": lists.len()}));
    }
    let (mut cards, mut actions, mut labels): (Vec<Value>, Vec<Value>, Vec<String>) = Default::default();
    let fields = &m["fields"];
    for (n, i) in m["issues"].as_array().into_iter().flatten().enumerate() {
        let status = i["status"].as_str().unwrap_or("");
        let (list, flags) = list_of(status);
        let (archived, done) = flags.unwrap_or((false, statuses.iter().any(|s| s.0 == status && s.2)));
        let mut text = words_of(&i["description"]);
        for f in i["custom"].as_array().into_iter().flatten() {
            let name = f[0].as_str().map(|k| fields[k]["name"].as_str().unwrap_or(k));
            let said = match &f[1] {
                Value::String(s) => s.clone(),
                Value::Bool(b) => if *b { "yes" } else { "no" }.into(),
                Value::Null => continue,
                x => x.to_string(),
            };
            if let Some(name) = name {
                text += &format!("\n{}: {said}", name.split(" [").next().unwrap_or(name));
            }
        }
        let own: Vec<String> = i["labels"].as_array().into_iter().flatten().filter_map(|l| l.as_str().or(l["name"].as_str())).map(str::to_string).collect();
        for l in &own {
            if !labels.contains(l) {
                labels.push(l.clone());
            }
        }
        for c in i["comments"].as_array().into_iter().flatten() {
            let body = words_of(&c["body"]);
            let (by, said) = body.strip_prefix("Trello comment by ").and_then(|r| r.split_once(":\n")).map_or(("", body.as_str()), |(b, s)| (b, s));
            actions.push(json!({"id": c["id"], "type": "commentCard", "date": c["created"], "data": {"card": {"id": i["id"]}, "text": said}, "memberCreator": {"id": "", "fullName": by}}));
        }
        cards.push(json!({"id": i["id"], "idShort": i["number"], "idList": list, "name": i["title"], "desc": text.trim(), "pos": n, "closed": archived, "dueComplete": done, "due": day(&i["due"]), "start": day(&i["start"]), "idLabels": own, "idMembers": []}));
    }
    // (Under Trello's own number when it came from there, so a board isn't brought over twice.)
    let source = m["origin"].as_str().and_then(|o| o.strip_prefix("trello-board:")).unwrap_or(id);
    let labels: Vec<Value> = labels.iter().map(|l| json!({"id": l, "name": l, "color": "blue"})).collect();
    Ok(json!({"id": source, "name": project["name"], "desc": words_of(&project["description"]), "lists": lists, "cards": cards, "labels": labels, "actions": actions, "members": []}))
}

/// The candidate kept days without a time, and so does a card here.
fn day(v: &Value) -> Value {
    v.as_str().and_then(|s| s.get(..10)).filter(|d| chrono::NaiveDate::parse_from_str(d, "%Y-%m-%d").is_ok()).map_or(Value::Null, |d| json!(d))
}

/// The words of a text that is plain, or a document of paragraphs, lists and headings.
fn words_of(v: &Value) -> String {
    let body = v["body"].as_str().or(v.as_str()).unwrap_or("");
    match serde_json::from_str::<Value>(body) {
        Ok(doc) if v["format"] == "doc" || doc["type"] == "doc" => {
            let mut out = String::new();
            walk(&doc, &mut out, "");
            out.trim().to_string()
        }
        _ => body.to_string(),
    }
}

fn walk(n: &Value, out: &mut String, mark: &str) {
    let inside = || n["content"].as_array().into_iter().flatten();
    match n["type"].as_str().unwrap_or("") {
        "text" => {
            let text = n["text"].as_str().unwrap_or("");
            out.push_str(text);
            let link = n["marks"].as_array().into_iter().flatten().find_map(|m| m["attrs"]["href"].as_str());
            if let Some(l) = link.filter(|l| *l != text) {
                out.push_str(&format!(" ({l})"));
            }
        }
        "hardBreak" | "hard_break" => out.push('\n'),
        "listItem" | "list_item" | "taskItem" => {
            out.push_str("- ");
            inside().for_each(|c| walk(c, out, "- "));
        }
        "paragraph" | "heading" | "codeBlock" | "code_block" => {
            inside().for_each(|c| walk(c, out, mark));
            out.push('\n');
        }
        _ => inside().for_each(|c| walk(c, out, mark)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_project_of_the_candidate_becomes_one_board_with_its_lists_whole_again() {
        let doc = r#"{"type":"doc","content":[{"type":"paragraph","content":[{"type":"text","text":"Line 1"},{"type":"hardBreak"},{"type":"text","text":"Line 2"}]},{"type":"bulletList","content":[{"type":"listItem","content":[{"type":"paragraph","content":[{"type":"text","text":"One"}]}]}]}]}"#;
        let v = json!({"format": "taskcraft-project", "version": 1, "project": "K", "model": {"origin": "trello-board:B9", "projects": [{"id": "x", "name": "Yard", "description": {"body": "", "format": "plain"}}],
            "statuses": {"L:00": {"name": "01 · Work", "category": "todo"}, "L:01": {"name": "01 · Work · Complete", "category": "done"}, "L:10": {"name": "01 · Work · Archived", "category": "todo"}},
            "fields": {"z": {"name": "Zone [z]"}},
            "issues": [{"id": "c1", "number": 1, "status": "L:01", "title": "A", "description": {"body": doc, "format": "doc"}, "due": "2027-01-05", "labels": ["Priority"], "custom": [["z", "North"]],
                "comments": [{"id": "a", "body": {"body": "Trello comment by Sam:\nHello", "format": "plain"}, "created": "2026-12-01T01:00:00+00:00"}]}, {"id": "c2", "number": 2, "status": "L:10", "title": "B", "description": {"body": "", "format": "plain"}}]}});
        let b = board_in(&v).unwrap();
        assert!(import::looks_like_trello(&b));
        assert_eq!((b["id"].as_str(), b["lists"].as_array().unwrap().len(), b["lists"][0]["name"].as_str()), (Some("B9"), 1, Some("Work")));
        assert_eq!((&b["cards"][0]["dueComplete"], &b["cards"][0]["closed"], &b["cards"][1]["closed"]), (&json!(true), &json!(false), &json!(true)));
        assert_eq!(b["cards"][0]["desc"], "Line 1\nLine 2\n- One\nZone: North");
        assert_eq!((b["actions"][0]["memberCreator"]["fullName"].as_str(), b["actions"][0]["data"]["text"].as_str()), (Some("Sam"), Some("Hello")));
        assert_eq!((&b["cards"][0]["due"], day(&json!("2027-01-05T00:00:00Z")), day(&json!("雙語雙語")), day(&json!("soon"))), (&json!("2027-01-05"), json!("2027-01-05"), Value::Null, Value::Null));
        assert!(board_in(&json!({"a": 1})).is_err());
    }
}
