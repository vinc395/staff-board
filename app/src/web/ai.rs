//! The AI assistant's door (POST /mcp), for assistants on this computer, on every other one and, when
//! an owner allows it, over the internet; and each person's own keys for it.
//!
//! A key acts as its person: it sees and changes what they may, and what it changes is marked as done
//! by their assistant. One made only for looking changes nothing.

use std::sync::LazyLock;
use std::time::Duration;

use axum::Json;
use axum::extract::{Path, Request, State};
use axum::http::header::{AUTHORIZATION, WWW_AUTHENTICATE};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use board_store::notices::{self, Notice};
use board_store::people::Person;
use board_store::{Me, Via, ai};
use serde_json::{Value, json};
use tokio::sync::Semaphore;

use super::network::{Client, Throttle};
use super::settings::{OUTSIDE_AI, OUTSIDE_HOST, OUTSIDE_ON};
use super::{Answer, App, Ctx, Given, assistant, ok, session};
use crate::mcp::{self, Asked, Reply};
use crate::office;

const LARGEST: usize = 4 << 20;

pub async fn page(ctx: Ctx) -> Answer {
    let keys = ctx.app.store.read(|c| ai::list(c, ctx.me.id))?;
    let place = office::Place::Here(if ctx.app.demo { office::DEMO_PORT } else { ctx.app.port });
    let outside = ctx.app.setting(OUTSIDE_HOST).filter(|_| ctx.app.is_on(OUTSIDE_ON) && ctx.app.is_on(OUTSIDE_AI));
    Ok(Json(json!({
        "keys": keys, "here": ctx.client.this_computer(), "demo": ctx.app.demo, "server": office::server_name(&place),
        "desktop": office::desktop_text(&place), "code": office::code_command(&place), "outside": outside.map(|h| format!("https://{h}/mcp")),
        "tools": assistant::tools().as_array().into_iter().flatten().map(|t| json!({"name": t["name"], "title": t["title"], "changes": t["annotations"]["readOnlyHint"] != true})).collect::<Vec<_>>(),
    })))
}

/// A key of one's own, shown once.
pub async fn connect(ctx: Ctx, f: Given) -> Answer {
    // (It goes on without signing in: whoever finds this page open mustn't be able to make one.)
    if !ctx.app.demo {
        session::own_password(&ctx, f.text("password")).await?;
    }
    let (key, name, may) = (office::new_key(), f.text("name").trim(), f.yes("may_change"));
    let id = ctx.app.store.change(|tx| {
        let id = ai::add(tx, ctx.me.id, name, &session::fingerprint(&key), may)?;
        let does = if may { "may look and change" } else { "may only look" };
        session::noted(&ctx, tx, "key", &format!("made a key for the AI assistant {name}: it {does}"))?;
        let body = format!("“{name}” {does}, in your name. If that wasn't you, end it under Settings, AI assistant, and change your password.");
        notices::tell(tx, ctx.me.id, &Notice { kind: "security", card: None, board: None, actor: None, title: "An AI assistant was connected", body: &body, link: "/settings/ai" })?;
        Ok(id)
    })?;
    Ok(Json(json!({"id": id, "key": key})))
}

pub async fn end(ctx: Ctx, Path(id): Path<i64>) -> Answer {
    ctx.app.store.change(|tx| ai::remove(tx, ctx.me.id, id))?;
    ok()
}

// ----- the door ---------------------------------------------------------------------------------------------

/// Whose assistant asks, and what it may do.
pub struct Asking {
    pub app: App,
    pub me: Me,
    pub person: Person,
    pub may_change: bool,
}

fn refused(status: StatusCode, why: &str) -> Response {
    let mut resp = (status, Json(json!({"error": why}))).into_response();
    if status == StatusCode::UNAUTHORIZED {
        resp.headers_mut().insert(WWW_AUTHENTICATE, HeaderValue::from_static("Bearer"));
    }
    resp
}

fn whose(app: &App, client: &Client, headers: &HeaderMap) -> Result<Asking, Box<Response>> {
    let not = |status, why: &str| Box::new(refused(status, why));
    if !client.in_office() && !app.is_on(OUTSIDE_AI) {
        return Err(not(StatusCode::FORBIDDEN, "AI assistants can only connect inside the office. An owner can allow it from outside under Settings, Outside access."));
    }
    let keys = Throttle::for_a_key(client);
    if !app.throttle.start(&keys) {
        return Err(not(StatusCode::TOO_MANY_REQUESTS, "Too many wrong keys came from this address. Wait 15 minutes, then connect it again."));
    }
    let key = headers.get(AUTHORIZATION).and_then(|v| v.to_str().ok()).and_then(|v| v.strip_prefix("Bearer ")).map(str::trim).filter(|k| office::is_key(k));
    let found = key.map(|k| app.store.read(|c| ai::whose(c, &session::fingerprint(k)))).transpose().map_err(|e| {
        tracing::error!("reading an AI assistant's key: {e}");
        not(StatusCode::INTERNAL_SERVER_ERROR, "The boards can't be read just now. Try again in a minute.")
    })?;
    let Some((person, may_change, id)) = found.flatten() else {
        return Err(not(StatusCode::UNAUTHORIZED, "This connection isn't known here, or it has ended."));
    };
    app.throttle.right(&keys);
    let _ = app.store.change(|tx| ai::used(tx, id));
    let me = Me { via: Via::Assistant, ..person.me() };
    Ok(Asking { app: app.clone(), me, person, may_change })
}

/// Requests answered at once; more wait their turn, so pages stay quick for people.
static TURNS: LazyLock<Semaphore> = LazyLock::new(|| Semaphore::new(4));

pub async fn door(State(app): State<App>, client: Client, req: Request) -> Response {
    let (parts, body) = req.into_parts();
    let asking = match whose(&app, &client, &parts.headers) {
        Ok(a) => a,
        Err(resp) => return *resp,
    };
    let Ok(Ok(_turn)) = tokio::time::timeout(Duration::from_secs(60), TURNS.acquire()).await else {
        return refused(StatusCode::SERVICE_UNAVAILABLE, "Staff Board is busy with other assistants. Try again in a minute.");
    };
    // Read only now, from someone known here.
    let body = match tokio::time::timeout(Duration::from_secs(60), axum::body::to_bytes(body, LARGEST)).await {
        Ok(Ok(b)) => b,
        Ok(Err(_)) => return refused(StatusCode::PAYLOAD_TOO_LARGE, "That is too large for one message."),
        Err(_) => return refused(StatusCode::REQUEST_TIMEOUT, "The message took too long to arrive. Try again."),
    };
    let msg: Value = match serde_json::from_slice(&body) {
        Ok(v) => v,
        Err(e) => return (StatusCode::BAD_REQUEST, Json(mcp::unreadable(&e))).into_response(),
    };
    if let Err(why) = mcp::headers_agree(&parts.headers, &msg) {
        return sent(mcp::error(&msg, 400, mcp::HEADERS, &why, None));
    }
    if let Value::Array(all) = &msg {
        let answers: Vec<Value> = all.iter().take(50).filter_map(|m| one(&asking, m).body).collect();
        return if answers.is_empty() { StatusCode::ACCEPTED.into_response() } else { Json(answers).into_response() };
    }
    sent(one(&asking, &msg))
}

fn sent(r: Reply) -> Response {
    let status = StatusCode::from_u16(r.status).unwrap_or(StatusCode::OK);
    match r.body {
        Some(b) => (status, Json(b)).into_response(),
        None => status.into_response(),
    }
}

fn one(asking: &Asking, msg: &Value) -> Reply {
    match mcp::look(msg) {
        Asked::Answered(mut r) => {
            // A key only for looking isn't offered what it may not do.
            if !asking.may_change && let Some(tools) = r.body.as_mut().and_then(|b| b.pointer_mut("/result/tools")).and_then(Value::as_array_mut) {
                tools.retain(|t| t["annotations"]["readOnlyHint"] == true);
            }
            r
        }
        Asked::Tool(name, given) => mcp::told(msg, assistant::call(asking, &name, &given)),
    }
}
