//! Boards, lists, cards, notices and devices, as the page asks for them. The rules are in
//! `board_store`; here is only what is said over the wire.

use axum::Json;
use axum::extract::{Path, Query};
use axum::http::HeaderMap;
use board_store::cards::{self, Find};
use board_store::{boards, notices, people};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{Answer, Ctx, Given, No, files, network, no, ok, session};
use crate::push;

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Asked {
    archived: u8,
    closed: u8,
    before: Option<i64>,
    words: String,
    board: Option<i64>,
    mine: u8,
    from: String,
    to: String,
}

fn texts(v: &Value) -> Vec<String> {
    v.as_array().into_iter().flatten().filter_map(|t| t.as_str()).map(str::to_string).filter(|t| !t.trim().is_empty()).take(200).collect()
}

// ----- boards -----------------------------------------------------------------------------------------------

pub async fn boards(ctx: Ctx, Query(q): Query<Asked>) -> Answer {
    Ok(Json(json!(ctx.app.store.read(|c| boards::list(c, &ctx.me, q.closed == 1))?)))
}

pub async fn new_board(ctx: Ctx, f: Given) -> Answer {
    let lists = texts(&f.0["lists"]);
    let lists: Vec<&str> = if f.0["lists"].is_array() { lists.iter().map(String::as_str).collect() } else { vec!["To do", "In progress", "Done"] };
    let id = ctx.app.store.change(|tx| boards::create(tx, &ctx.me, f.text("name"), f.text("colour"), f.yes("open_to_all"), &lists))?;
    Ok(Json(json!({"id": id})))
}

pub async fn board(ctx: Ctx, Path(id): Path<i64>, Query(q): Query<Asked>) -> Answer {
    Ok(Json(ctx.app.store.read(|c| boards::full(c, &ctx.me, id, q.archived == 1))?))
}

pub async fn edit_board(ctx: Ctx, Path(id): Path<i64>, f: Given) -> Answer {
    ctx.app.store.change(|tx| boards::edit(tx, &ctx.me, id, &f.0))?;
    ok()
}

pub async fn copy_board(ctx: Ctx, Path(id): Path<i64>, f: Given) -> Answer {
    let id = ctx.app.store.change(|tx| boards::copy(tx, &ctx.me, id, f.text("name"), f.yes("cards")))?;
    Ok(Json(json!({"id": id})))
}

/// (The name is typed once more: this can't be undone.)
pub async fn delete_board(ctx: Ctx, Path(id): Path<i64>, f: Given) -> Answer {
    let left = ctx.app.store.change(|tx| {
        let name = boards::full(tx, &ctx.me, id, false)?["name"].as_str().unwrap_or("").to_string();
        if !name.trim().eq_ignore_ascii_case(f.text("name").trim()) {
            return board_store::no("Type the board's name as it is written there.");
        }
        boards::remove(tx, &ctx.me, id)
    })?;
    files::sweep(&ctx.app, left);
    ok()
}

pub async fn board_person(ctx: Ctx, Path(id): Path<i64>, f: Given) -> Answer {
    let person = f.0["person"].as_i64().unwrap_or(0);
    ctx.app.store.change(|tx| boards::set_person(tx, &ctx.me, id, person, f.0["role"].as_str()))?;
    ok()
}

pub async fn activity(ctx: Ctx, Path(id): Path<i64>, Query(q): Query<Asked>) -> Answer {
    Ok(Json(json!(ctx.app.store.read(|c| boards::activity(c, &ctx.me, id, q.before, 60))?)))
}

pub async fn new_list(ctx: Ctx, Path(id): Path<i64>, f: Given) -> Answer {
    let id = ctx.app.store.change(|tx| boards::add_list(tx, &ctx.me, id, f.text("name")))?;
    Ok(Json(json!({"id": id})))
}

pub async fn edit_list(ctx: Ctx, Path(id): Path<i64>, f: Given) -> Answer {
    ctx.app.store.change(|tx| boards::edit_list(tx, &ctx.me, id, &f.0))?;
    ok()
}

pub async fn new_label(ctx: Ctx, Path(id): Path<i64>, f: Given) -> Answer {
    let id = ctx.app.store.change(|tx| boards::add_label(tx, &ctx.me, id, f.text("name"), f.text("colour")))?;
    Ok(Json(json!({"id": id})))
}

pub async fn edit_label(ctx: Ctx, Path(id): Path<i64>, f: Given) -> Answer {
    ctx.app.store.change(|tx| boards::edit_label(tx, &ctx.me, id, &f.0))?;
    ok()
}

// ----- cards ------------------------------------------------------------------------------------------------

fn whole(ctx: &Ctx, id: i64) -> Answer {
    Ok(Json(ctx.app.store.read(|c| cards::full(c, &ctx.me, id))?))
}

pub async fn new_card(ctx: Ctx, Path(id): Path<i64>, f: Given) -> Answer {
    let id = ctx.app.store.change(|tx| cards::add(tx, &ctx.me, id, f.text("title"), &f.0))?;
    Ok(Json(json!({"id": id})))
}

pub async fn card(ctx: Ctx, Path(id): Path<i64>) -> Answer {
    whole(&ctx, id)
}

pub async fn edit_card(ctx: Ctx, Path(id): Path<i64>, f: Given) -> Answer {
    ctx.app.store.change(|tx| cards::edit(tx, &ctx.me, id, &f.0))?;
    whole(&ctx, id)
}

pub async fn copy_card(ctx: Ctx, Path(id): Path<i64>, f: Given) -> Answer {
    let Some(list) = f.0["list"].as_i64() else { return no("Choose a list for the copy.") };
    let id = ctx.app.store.change(|tx| cards::copy(tx, &ctx.me, id, list, f.0["title"].as_str()))?;
    Ok(Json(json!({"id": id})))
}

pub async fn delete_card(ctx: Ctx, Path(id): Path<i64>) -> Answer {
    let left = ctx.app.store.change(|tx| cards::remove(tx, &ctx.me, id))?;
    files::sweep(&ctx.app, left);
    ok()
}

pub async fn new_comment(ctx: Ctx, Path(id): Path<i64>, f: Given) -> Answer {
    ctx.app.store.change(|tx| cards::comment(tx, &ctx.me, id, f.text("text")))?;
    whole(&ctx, id)
}

pub async fn edit_comment(ctx: Ctx, Path(id): Path<i64>, f: Given) -> Answer {
    ctx.app.store.change(|tx| cards::edit_comment(tx, &ctx.me, id, f.0["text"].as_str().filter(|_| !f.yes("remove"))))?;
    ok()
}

pub async fn new_checklist(ctx: Ctx, Path(id): Path<i64>, f: Given) -> Answer {
    ctx.app.store.change(|tx| cards::add_checklist(tx, &ctx.me, id, f.text("name"), &texts(&f.0["items"])))?;
    whole(&ctx, id)
}

pub async fn edit_checklist(ctx: Ctx, Path(id): Path<i64>, f: Given) -> Answer {
    ctx.app.store.change(|tx| cards::edit_checklist(tx, &ctx.me, id, f.0["name"].as_str().filter(|_| !f.yes("remove"))))?;
    ok()
}

pub async fn new_item(ctx: Ctx, Path(id): Path<i64>, f: Given) -> Answer {
    // (Several lines pasted at once are several items.)
    let id = ctx.app.store.change(|tx| {
        let mut last = 0;
        for l in f.text("text").lines().filter(|l| !l.trim().is_empty()).take(200) {
            last = cards::add_item(tx, &ctx.me, id, l)?;
        }
        if last == 0 { board_store::no("Type what is to be done.") } else { Ok(last) }
    })?;
    Ok(Json(json!({"id": id})))
}

pub async fn edit_item(ctx: Ctx, Path(id): Path<i64>, f: Given) -> Answer {
    ctx.app.store.change(|tx| cards::edit_item(tx, &ctx.me, id, &f.0))?;
    ok()
}

pub async fn item_to_card(ctx: Ctx, Path(id): Path<i64>) -> Answer {
    let id = ctx.app.store.change(|tx| cards::item_to_card(tx, &ctx.me, id))?;
    Ok(Json(json!({"id": id})))
}

pub async fn remind(ctx: Ctx, Path(id): Path<i64>, f: Given) -> Answer {
    let told = ctx.app.store.change(|tx| cards::nudge(tx, &ctx.me, id, f.0["person"].as_i64(), f.text("words")))?;
    Ok(Json(json!({"told": told})))
}

pub async fn find(ctx: Ctx, Query(q): Query<Asked>) -> Answer {
    if q.words.trim().is_empty() {
        return Ok(Json(json!([])));
    }
    let f = Find { words: q.words, board: q.board, archived: q.archived == 1, most: 60, ..Default::default() };
    Ok(Json(json!(ctx.app.store.read(|c| cards::find(c, &ctx.me, &f))?)))
}

/// What is mine: open cards, those due first, and what I completed lately.
pub async fn mine(ctx: Ctx) -> Answer {
    let f = |done| Find { person: Some(ctx.me.id), done: Some(done), most: if done { 20 } else { 400 }, ..Default::default() };
    let (open, done) = ctx.app.store.read(|c| Ok((cards::find(c, &ctx.me, &f(false))?, cards::find(c, &ctx.me, &f(true))?)))?;
    Ok(Json(json!({"open": open, "done": done})))
}

pub async fn calendar(ctx: Ctx, Query(q): Query<Asked>) -> Answer {
    let (from, to) = (cards::date(&q.from)?, cards::date(&q.to)?);
    let f = Find { person: (q.mine == 1).then_some(ctx.me.id), board: q.board, due_from: Some(from), due_before: Some(to), most: 500, ..Default::default() };
    Ok(Json(json!(ctx.app.store.read(|c| cards::find(c, &ctx.me, &f))?)))
}

/// Everyone who works here, to put them on a board.
pub async fn everyone(ctx: Ctx) -> Answer {
    let all = ctx.app.store.read(people::all)?;
    Ok(Json(json!(all.iter().filter(|p| p.active).map(|p| json!({"id": p.id, "name": p.name, "username": p.username})).collect::<Vec<_>>())))
}

// ----- notices and devices ------------------------------------------------------------------------------------

pub async fn notices(ctx: Ctx, Query(q): Query<Asked>) -> Answer {
    Ok(Json(ctx.app.store.read(|c| notices::list(c, ctx.me.id, q.before, 40))?))
}

pub async fn read_notices(ctx: Ctx, f: Given) -> Answer {
    let left = ctx.app.store.change(|tx| {
        notices::read(tx, ctx.me.id, f.0["id"].as_i64(), f.0["up_to"].as_i64())?;
        notices::unread(tx, ctx.me.id)
    })?;
    Ok(Json(json!({"unread": left})))
}

pub async fn devices(ctx: Ctx) -> Answer {
    let list = ctx.app.store.read(|c| notices::devices(c, ctx.me.id))?;
    Ok(Json(json!({"devices": list, "apple": ctx.app.push.apple_ready()})))
}

/// Tell this device from now on. A browser gives the address its maker's push service gave it; an
/// iPhone its token from Apple. An Android phone gets a key of its own, shown to it once, with which
/// its app keeps a line open to this server: no other company is needed for that.
pub async fn add_device(ctx: Ctx, headers: HeaderMap, f: Given) -> Answer {
    let kind = f.text("kind").to_string();
    let name = if f.text("name").trim().is_empty() { network::device(&headers) } else { f.text("name").to_string() };
    let mut key = None;
    let (address, keys) = match kind.as_str() {
        "android" => {
            let k = session::new_token();
            let fingerprint = session::fingerprint(&k);
            key = Some(k);
            (fingerprint, None)
        }
        "browser" => {
            push::check_browser(f.text("address"), f.text("p256dh"), f.text("auth")).map_err(|w| No(axum::http::StatusCode::BAD_REQUEST, w))?;
            (f.text("address").to_string(), Some((f.text("p256dh"), f.text("auth"))))
        }
        "ios" => {
            let t = f.text("address").to_ascii_lowercase();
            if !(32..=200).contains(&t.len()) || !t.bytes().all(|b| b.is_ascii_hexdigit()) {
                return no("This iPhone's token can't be read.");
            }
            (t, None)
        }
        _ => return no("This device can't be registered."),
    };
    let id = ctx.app.store.change(|tx| {
        // The same phone again, after it was reset or updated: its old key ends.
        if let Some(old) = f.0["old"].as_str()
            && let Some(d) = notices::device_at(tx, &session::fingerprint(old))?.filter(|d| d.kind == "android")
        {
            notices::device_gone(tx, d.id)?;
        }
        notices::add_device(tx, ctx.me.id, &kind, &name, &address, keys)
    })?;
    Ok(Json(json!({"id": id, "key": key})))
}

pub async fn remove_device(ctx: Ctx, Path(id): Path<i64>) -> Answer {
    ctx.app.store.change(|tx| {
        tx.news_for(ctx.me.id);
        notices::remove_device(tx, ctx.me.id, id)
    })?;
    ok()
}

/// A trial notification to all of one's own devices.
pub async fn test_devices(ctx: Ctx) -> Answer {
    let devices = ctx.app.store.change(|tx| {
        let n = notices::Notice { kind: "test", card: None, board: None, actor: None, title: "Notifications work", body: "This is what a message from Staff Board looks like on this device.", link: "/news" };
        notices::tell(tx, ctx.me.id, &n)?;
        Ok(notices::devices(tx, ctx.me.id)?.len())
    })?;
    Ok(Json(json!({"devices": devices})))
}
