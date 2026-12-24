//! The pages and what they ask: one page (assets/) that talks JSON with `/api`, live news over
//! server-sent events, the AI assistant's door (`/mcp`) and the Android app's (`/push`).
//!
//! Every request passes [`guard`] first: where it comes from, which name it asked for, and whether a
//! change was sent by this program's own page. What it takes to use a route is said where the routes
//! are ([`router`]): anyone, someone signed in, an owner, or an owner inside the office.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use axum::body::Body;
use axum::extract::rejection::JsonRejection;
use axum::extract::{ConnectInfo, DefaultBodyLimit, FromRequest, FromRequestParts, Path, Request, State};
use axum::http::header::{CACHE_CONTROL, CONTENT_DISPOSITION, CONTENT_TYPE, COOKIE, HOST, LOCATION, ORIGIN, REFERER};
use axum::http::request::Parts;
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use board_store::people::Person;
use board_store::{After, Me, Store, setting};
use serde_json::{Value, json};

use crate::{problems, push, tls, tunnel};

pub mod ai;
pub mod api;
pub mod assistant;
pub mod export;
pub mod files;
pub mod importing;
pub mod live;
pub mod network;
pub mod session;
pub mod settings;

use network::Client;

/// The user guide, beside the program.
pub const GUIDE: &str = "Staff Board user guide.pdf";
/// The app for Android phones and tablets, beside the program too: they fetch it from here.
pub const ANDROID: &str = "Staff Board.apk";

/// A file that is installed beside the program (while developing: where it is built).
pub fn beside(name: &str) -> Option<std::path::PathBuf> {
    let exe = std::env::current_exe().ok().map(|e| e.with_file_name(name)).filter(|p| p.is_file());
    if cfg!(debug_assertions) { exe.or_else(|| Some(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../dist").join(name)).filter(|p| p.is_file())) } else { exe }
}

pub const POLICY: &str = "default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self' data: blob:; font-src 'self'; connect-src 'self'; manifest-src 'self'; worker-src 'self'; form-action 'self'; frame-ancestors 'none'; base-uri 'none'";

/// The boards, for the program at work. Reading and writing may have to wait for someone else's
/// change: whatever else this thread was to do goes on meanwhile on another one.
pub struct Boards(pub Store);

fn aside<T>(f: impl FnOnce() -> T) -> T {
    use tokio::runtime::{Handle, RuntimeFlavor};
    match Handle::try_current() {
        Ok(h) if h.runtime_flavor() == RuntimeFlavor::MultiThread => tokio::task::block_in_place(f),
        _ => f(),
    }
}

impl Boards {
    pub fn read<T>(&self, f: impl FnOnce(&board_store::Connection) -> board_store::Result<T>) -> board_store::Result<T> {
        aside(|| self.0.read(f))
    }
    pub fn change<T>(&self, f: impl FnOnce(&board_store::Tx) -> board_store::Result<T>) -> board_store::Result<T> {
        aside(|| self.0.change(f))
    }
}

impl std::ops::Deref for Boards {
    type Target = Store;
    fn deref(&self) -> &Store {
        &self.0
    }
}

/// What every request needs.
pub struct Shared {
    pub store: Boards,
    pub data_dir: PathBuf,
    pub port: u16,
    pub https: Option<(u16, Arc<tls::Certificates>)>,
    pub service: bool,
    pub demo: bool,
    pub throttle: network::Throttle,
    /// Who gave their password and still owes a code.
    pub owing: Mutex<HashMap<String, session::Owing>>,
    /// Second steps being set up: whose, and the key their app was shown.
    pub setting_up: Mutex<HashMap<i64, crate::second_step::Secret>>,
    pub page_errors: problems::PageErrors,
    pub started: Instant,
    /// What changed, for open pages and phones.
    pub news: tokio::sync::broadcast::Sender<After>,
    pub push: push::Post,
    pub tunnel: tunnel::Tunnel,
    pub imports: importing::Waiting,
}

pub type App = Arc<Shared>;

impl Shared {
    /// (Browsers don't tell ports apart when they keep cookies.)
    pub fn cookie(&self) -> &'static str {
        if self.demo { "staff_board_demo" } else { "staff_board" }
    }

    pub fn setting(&self, key: &str) -> Option<String> {
        self.store.read(|c| setting(c, key)).unwrap_or_else(|e| {
            tracing::error!("reading the setting {key}: {e}");
            None
        })
    }

    pub fn is_on(&self, key: &str) -> bool {
        self.setting(key).as_deref() == Some("1")
    }

    /// The names this answers to on the internet: the team's own, and a trial tunnel's.
    pub fn outside_names(&self) -> Vec<String> {
        let own = self.setting(settings::OUTSIDE_HOST).filter(|_| self.is_on(settings::OUTSIDE_ON));
        own.into_iter().chain(self.tunnel.trial_name()).collect()
    }
}

// ----- errors ------------------------------------------------------------------------------------------

/// Why something wasn't done, as the page is told.
#[derive(Debug)]
pub struct No(pub StatusCode, pub String);

pub type Answer = Result<Json<Value>, No>;

impl IntoResponse for No {
    fn into_response(self) -> Response {
        (self.0, Json(json!({"error": self.1}))).into_response()
    }
}

impl From<board_store::Error> for No {
    fn from(e: board_store::Error) -> Self {
        use board_store::Error as E;
        match e {
            E::No(w) => No(StatusCode::BAD_REQUEST, w),
            E::NotAllowed(w) => No(StatusCode::FORBIDDEN, w),
            E::Gone => No(StatusCode::NOT_FOUND, E::Gone.to_string()),
            E::Stale(w) => No(StatusCode::CONFLICT, w),
            e => No::ours(e),
        }
    }
}

impl From<anyhow::Error> for No {
    fn from(e: anyhow::Error) -> Self {
        No::ours(format!("{e:#}"))
    }
}

impl No {
    /// Something wrong with the program or the computer: kept for the owner, with a reference.
    pub fn ours(e: impl std::fmt::Display) -> Self {
        let r = problems::new_reference();
        tracing::error!(reference = %r, "{e}");
        No(StatusCode::INTERNAL_SERVER_ERROR, format!("Something went wrong here. Try again; if it stays, tell an owner this reference: {r}."))
    }
}

pub fn no<T>(words: impl Into<String>) -> Result<T, No> {
    Err(No(StatusCode::BAD_REQUEST, words.into()))
}

pub fn ok() -> Answer {
    Ok(Json(json!({"ok": true})))
}

/// What a page sent, as JSON.
pub struct Given(pub Value);

impl Given {
    pub fn text(&self, key: &str) -> &str {
        self.0[key].as_str().unwrap_or("")
    }
    pub fn yes(&self, key: &str) -> bool {
        self.0[key] == true
    }
}

impl<S: Send + Sync> FromRequest<S> for Given {
    type Rejection = No;
    async fn from_request(req: Request, state: &S) -> Result<Self, No> {
        match Json::<Value>::from_request(req, state).await {
            Ok(Json(v)) if v.is_object() => Ok(Given(v)),
            Err(JsonRejection::BytesRejection(_)) => Err(No(StatusCode::PAYLOAD_TOO_LARGE, "That is too large to send at once.".into())),
            _ => no("This request can't be read."),
        }
    }
}

// ----- who is asking ------------------------------------------------------------------------------------

/// Someone signed in, on one device.
#[derive(Clone)]
pub struct Ctx {
    pub app: App,
    pub me: Me,
    pub person: Person,
    pub client: Client,
    /// The fingerprint of their session.
    pub session: String,
}

impl<S: Send + Sync> FromRequestParts<S> for Ctx {
    type Rejection = No;
    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self, No> {
        parts.extensions.get::<Ctx>().cloned().ok_or_else(sign_in_first)
    }
}

fn sign_in_first() -> No {
    No(StatusCode::UNAUTHORIZED, "Sign in first.".into())
}

pub fn cookie<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers.get_all(COOKIE).iter().filter_map(|v| v.to_str().ok()).flat_map(|v| v.split(';')).find_map(|c| c.trim().strip_prefix(name)?.strip_prefix('='))
}

/// Someone who signed in at the office without the second step, and is now outside where it is needed:
/// here they aren't signed in.
pub fn may_be_here(app: &App, client: &Client, p: &Person) -> bool {
    client.in_office() || p.second_step.is_some() || !app.is_on(settings::NEEDS_SECOND)
}

/// Whoever this request's cookie belongs to.
pub fn who(app: &App, client: &Client, headers: &HeaderMap) -> Result<Option<Ctx>, No> {
    let Some(token) = cookie(headers, app.cookie()) else { return Ok(None) };
    let hash = session::fingerprint(token);
    let Some((person, seen)) = app.store.read(|c| board_store::people::session(c, &hash))? else { return Ok(None) };
    if !may_be_here(app, client, &person) {
        return Ok(None);
    }
    // Noted at most once an hour, so that looking costs no writing.
    if seen < board_store::utc(chrono::Utc::now() - chrono::Duration::hours(1)) {
        app.store.change(|tx| board_store::people::session_used(tx, &hash))?;
    }
    Ok(Some(Ctx { app: app.clone(), me: person.me(), person, client: client.clone(), session: hash }))
}

async fn signed_in(State(app): State<App>, client: Client, mut req: Request, next: Next) -> Response {
    match who(&app, &client, req.headers()) {
        Ok(Some(ctx)) => {
            // Someone with a first password chooses their own before anything else.
            if ctx.person.must_change && !matches!(req.uri().path(), "/api/me/password" | "/api/logout") {
                return No(StatusCode::FORBIDDEN, "Choose your own password first.".into()).into_response();
            }
            req.extensions_mut().insert(ctx);
            next.run(req).await
        }
        Ok(None) => sign_in_first().into_response(),
        Err(e) => e.into_response(),
    }
}

/// (Runs after [`signed_in`].)
async fn owners(ctx: Ctx, req: Request, next: Next) -> Response {
    if ctx.me.owner { next.run(req).await } else { No(StatusCode::FORBIDDEN, "Only an owner can do that.".into()).into_response() }
}

async fn in_the_office(client: Client, req: Request, next: Next) -> Response {
    if client.in_office() {
        next.run(req).await
    } else {
        No(StatusCode::FORBIDDEN, "This can only be changed inside the office, not over the internet.".into()).into_response()
    }
}

// ----- the guard ------------------------------------------------------------------------------------------

fn same_origin(origin: &str, host: &str) -> bool {
    let rest = origin.strip_prefix("https://").or_else(|| origin.strip_prefix("http://"));
    rest.is_some_and(|r| !host.is_empty() && r.split('/').next().is_some_and(|o| o.eq_ignore_ascii_case(host)))
}

async fn guard(State(app): State<App>, ConnectInfo(peer): ConnectInfo<SocketAddr>, mut req: Request, next: Next) -> Response {
    let own_https = req.extensions().get::<network::Https>().is_some();
    let client = network::classify(peer, own_https, req.headers());
    let host = req.headers().get(HOST).and_then(|h| h.to_str().ok()).or(req.uri().authority().map(|a| a.as_str())).unwrap_or("").to_string();
    let known = if client.in_office() { network::office_host(&host) } else { app.outside_names().iter().any(|n| n.eq_ignore_ascii_case(network::host_name(&host))) };
    // (Only when Cloudflare says so: then https works there, and this goes round once.)
    let plain = !client.in_office() && !own_https && req.headers().get("x-forwarded-proto").and_then(|v| v.to_str().ok()).is_some_and(|p| p.trim().eq_ignore_ascii_case("http"));
    let resp = if !known {
        (StatusCode::FORBIDDEN, "Staff Board doesn't answer at this address.").into_response()
    } else if plain {
        let there = format!("https://{}{}", network::host_name(&host), req.uri().path_and_query().map_or("/", |p| p.as_str()));
        match HeaderValue::from_str(&there) {
            Ok(to) if matches!(*req.method(), Method::GET | Method::HEAD) => (StatusCode::PERMANENT_REDIRECT, [(LOCATION, to)]).into_response(),
            _ => No(StatusCode::FORBIDDEN, "Over the internet this only works with https:// at the start of the address.".into()).into_response(),
        }
    } else if !came_from_here(&req, &host) {
        No(StatusCode::FORBIDDEN, "This was sent from another site, so it was stopped. Reload the page and try again.".into()).into_response()
    } else {
        req.extensions_mut().insert(client.clone());
        let (method, path) = (req.method().clone(), req.uri().path().to_string());
        match problems::Caught(Box::pin(next.run(req))).await {
            Some(resp) => resp,
            None => {
                let what = problems::take_crash();
                let r = problems::new_reference();
                tracing::error!(target: problems::CRASH, reference = %r, "{method} {path}: {what}");
                No(StatusCode::INTERNAL_SERVER_ERROR, format!("Something went wrong here. Try again; if it stays, tell an owner this reference: {r}.")).into_response()
            }
        }
    };
    finished(resp, &client)
}

/// A change can only come from this program's own page. Programs with a key of their own (the AI
/// assistant, the Android app) send no origin; a web page always does.
fn came_from_here(req: &Request, host: &str) -> bool {
    let from = req.headers().get(ORIGIN).or_else(|| req.headers().get(REFERER)).and_then(|h| h.to_str().ok());
    let by_key = matches!(req.uri().path(), "/mcp" | "/push/ack" | "/push/stream");
    match (*req.method() == Method::GET || *req.method() == Method::HEAD, from) {
        (true, _) if !by_key => true,
        (_, Some(o)) => same_origin(o, host),
        (_, None) => by_key,
    }
}

fn finished(mut resp: Response, client: &Client) -> Response {
    let h = resp.headers_mut();
    for (k, v) in [
        ("x-frame-options", "DENY"),
        ("x-content-type-options", "nosniff"),
        ("referrer-policy", "same-origin"),
        ("cross-origin-opener-policy", "same-origin"),
        ("cross-origin-resource-policy", "same-origin"),
        ("permissions-policy", "camera=(), microphone=(), geolocation=()"),
    ] {
        h.insert(k, HeaderValue::from_static(v));
    }
    if !client.in_office() && client.https {
        h.insert("strict-transport-security", HeaderValue::from_static("max-age=31536000"));
    }
    h.entry(CACHE_CONTROL).or_insert(HeaderValue::from_static("no-store"));
    h.entry("content-security-policy").or_insert(HeaderValue::from_static(POLICY));
    resp
}

// ----- files of the program itself ------------------------------------------------------------------------

macro_rules! assets {
    ($($path:literal => $kind:literal;)*) => {
        /// The program's own files: all inside it, so it needs no internet.
        const ASSETS: &[(&str, &str, &[u8])] = &[$(($path, $kind, include_bytes!(concat!("../../assets/", $path)))),*];
    };
}

assets! {
    "app.css" => "text/css; charset=utf-8";
    "core.js" => "text/javascript; charset=utf-8";
    "board.js" => "text/javascript; charset=utf-8";
    "card.js" => "text/javascript; charset=utf-8";
    "settings.js" => "text/javascript; charset=utf-8";
    "pages.js" => "text/javascript; charset=utf-8";
    "theme.js" => "text/javascript; charset=utf-8";
    "window.js" => "text/javascript; charset=utf-8";
    "logo.svg" => "image/svg+xml";
    "icon-192.png" => "image/png";
    "icon-512.png" => "image/png";
    "icon-maskable.png" => "image/png";
    "apple-touch-icon.png" => "image/png";
    "badge.png" => "image/png";
}

const INDEX: &str = include_str!("../../assets/index.html");
const WINDOW: &str = include_str!("../../assets/window.html");
const WORKER: &str = include_str!("../../assets/sw.js");

/// While working on the program (a debug build), its pages come from the source folder, so a change
/// shows without building again.
fn fresh(name: &str) -> Option<Vec<u8>> {
    if !cfg!(debug_assertions) {
        return None;
    }
    std::fs::read(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets").join(name)).ok()
}

pub fn own_file(name: &str) -> Option<(&'static str, std::borrow::Cow<'static, [u8]>)> {
    let (path, kind, bytes) = ASSETS.iter().find(|a| a.0 == name)?;
    Some((kind, fresh(path).map_or(std::borrow::Cow::Borrowed(*bytes), Into::into)))
}

fn page(name: &str, inside: &'static str) -> String {
    let text = fresh(name).and_then(|b| String::from_utf8(b).ok()).unwrap_or_else(|| inside.to_string());
    text.replace("{{v}}", crate::VERSION)
}

/// The page the window shows by itself, before there are boards to show.
pub fn own_page(data: &Value) -> String {
    // (In an attribute: quotes and angle brackets can't end it.)
    let text = data.to_string().replace('&', "&amp;").replace('"', "&quot;").replace('<', "&lt;");
    page("window.html", WINDOW).replace("{{data}}", &text)
}

async fn asset(Path(name): Path<String>) -> Response {
    match own_file(&name) {
        Some((kind, bytes)) => {
            let keep = if cfg!(debug_assertions) { "no-cache" } else { "public, max-age=86400" };
            ([(CONTENT_TYPE, HeaderValue::from_static(kind)), (CACHE_CONTROL, HeaderValue::from_static(keep))], Body::from(bytes.into_owned())).into_response()
        }
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

fn html(text: String) -> Response {
    ([(CONTENT_TYPE, HeaderValue::from_static("text/html; charset=utf-8"))], text).into_response()
}

/// The page itself; it works out what to show from the address.
async fn index(req: Request) -> Response {
    let p = req.uri().path();
    if *req.method() != Method::GET || p.starts_with("/api/") || p.starts_with("/static/") || p.starts_with("/push/") {
        return No(StatusCode::NOT_FOUND, "There is nothing here.".into()).into_response();
    }
    html(page("index.html", INDEX))
}

/// A file from beside the program. Not secret: a new phone gets the app before anyone signs in on it.
async fn handed(name: &str, kind: &'static str, how: &'static str) -> Response {
    let Some(at) = beside(name) else { return No(StatusCode::NOT_FOUND, "It isn't on this copy.".into()).into_response() };
    match tokio::fs::read(at).await {
        Ok(bytes) => ([(CONTENT_TYPE, HeaderValue::from_static(kind)), (CONTENT_DISPOSITION, HeaderValue::from_static(how))], bytes).into_response(),
        Err(e) => No::ours(e).into_response(),
    }
}

async fn guide() -> Response {
    handed(GUIDE, "application/pdf", "inline; filename=\"Staff Board user guide.pdf\"").await
}

async fn android_app() -> Response {
    handed(ANDROID, "application/vnd.android.package-archive", "attachment; filename=\"Staff Board.apk\"").await
}

async fn worker() -> Response {
    ([(CONTENT_TYPE, HeaderValue::from_static("text/javascript; charset=utf-8")), (CACHE_CONTROL, HeaderValue::from_static("no-cache"))], page("sw.js", WORKER)).into_response()
}

async fn manifest(State(app): State<App>) -> Response {
    let team = app.setting(settings::TEAM).filter(|t| !t.is_empty());
    let icon = |file: &str, size: &str, purpose: &str| json!({"src": format!("/static/{file}"), "sizes": size, "type": "image/png", "purpose": purpose});
    let m = json!({
        "id": "/", "name": team.map_or(crate::APP_NAME.to_string(), |t| format!("{} - {t}", crate::APP_NAME)), "short_name": crate::APP_NAME, "start_url": "/", "scope": "/", "display": "standalone",
        "background_color": "#f6f5f2", "theme_color": "#f6f5f2", "description": "Boards, lists and cards for your team.",
        "icons": [icon("icon-192.png", "192x192", "any"), icon("icon-512.png", "512x512", "any"), icon("icon-maskable.png", "512x512", "maskable")],
        "shortcuts": [{"name": "My work", "url": "/mine"}, {"name": "Notifications", "url": "/news"}],
    });
    ([(CONTENT_TYPE, HeaderValue::from_static("application/manifest+json"))], m.to_string()).into_response()
}

/// Says this is Staff Board: asked by another computer or a phone about to use it, and by a second
/// start of the program.
async fn hello(State(app): State<App>) -> Json<Value> {
    Json(json!({"app": "staff-board-main-copy", "version": crate::VERSION, "demo": app.demo}))
}

// ----- all routes --------------------------------------------------------------------------------------------

pub fn router(app: App) -> Router {
    let with = |r: Router<App>| r.route_layer(middleware::from_fn_with_state(app.clone(), signed_in));
    let open = Router::new()
        .route("/hello", get(hello))
        .route("/help", get(guide))
        .route("/app/android", get(android_app))
        .route("/sw.js", get(worker))
        .route("/manifest.webmanifest", get(manifest))
        .route("/static/{name}", get(asset))
        .route("/api/start", get(session::start))
        .route("/api/setup", post(session::setup))
        .route("/api/login", post(session::login))
        .route("/api/login/code", post(session::code))
        .route("/api/problem", post(session::problem))
        // With a key of their own.
        .route("/mcp", post(ai::door).layer(DefaultBodyLimit::max(4 << 20)))
        .route("/calendar/{name}", get(export::calendar))
        .route("/push/stream", get(live::phone))
        .route("/push/ack", post(live::phone_has));
    let signed = Router::new()
        .route("/api/logout", post(session::logout))
        .route("/api/events", get(live::events))
        .route("/api/me", post(session::change_me))
        .route("/api/me/password", post(session::password))
        .route("/api/me/security", get(session::security))
        .route("/api/me/second-step/start", post(session::second_start))
        .route("/api/me/second-step/on", post(session::second_on))
        .route("/api/me/second-step/off", post(session::second_off))
        .route("/api/me/end-others", post(session::end_others))
        .route("/api/boards", get(api::boards).post(api::new_board))
        .route("/api/boards/{id}", get(api::board).post(api::edit_board))
        .route("/api/boards/{id}/copy", post(api::copy_board))
        .route("/api/boards/{id}/delete", post(api::delete_board))
        .route("/api/boards/{id}/table", get(export::table))
        .route("/api/boards/{id}/people", post(api::board_person))
        .route("/api/boards/{id}/lists", post(api::new_list))
        .route("/api/boards/{id}/labels", post(api::new_label))
        .route("/api/boards/{id}/activity", get(api::activity))
        .route("/api/lists/{id}", post(api::edit_list))
        .route("/api/lists/{id}/cards", post(api::new_card))
        .route("/api/labels/{id}", post(api::edit_label))
        .route("/api/cards/{id}", get(api::card).post(api::edit_card))
        .route("/api/cards/{id}/copy", post(api::copy_card))
        .route("/api/cards/{id}/delete", post(api::delete_card))
        .route("/api/cards/{id}/comments", post(api::new_comment))
        .route("/api/cards/{id}/checklists", post(api::new_checklist))
        .route("/api/cards/{id}/remind", post(api::remind))
        .route("/api/cards/{id}/links", post(files::link))
        .route("/api/cards/{id}/files", post(files::upload).layer(DefaultBodyLimit::max(files::LARGEST + (1 << 20))))
        .route("/api/checklists/{id}", post(api::edit_checklist))
        .route("/api/checklists/{id}/items", post(api::new_item))
        .route("/api/items/{id}", post(api::edit_item))
        .route("/api/items/{id}/card", post(api::item_to_card))
        .route("/api/comments/{id}", post(api::edit_comment))
        .route("/api/files/{id}/remove", post(files::remove))
        .route("/files/{id}", get(files::download))
        .route("/api/find", get(api::find))
        .route("/api/mine", get(api::mine))
        .route("/api/calendar", get(api::calendar))
        .route("/api/everyone", get(api::everyone))
        .route("/api/me/calendar", get(export::feed).post(export::new_feed))
        .route("/api/notices", get(api::notices))
        .route("/api/notices/read", post(api::read_notices))
        .route("/api/devices", get(api::devices).post(api::add_device))
        .route("/api/devices/test", post(api::test_devices))
        .route("/api/devices/{id}/remove", post(api::remove_device))
        .route("/api/ai", get(ai::page).post(ai::connect))
        .route("/api/ai/{id}/remove", post(ai::end));
    let owner = Router::new()
        .route("/api/people", get(settings::people).post(settings::add_person))
        .route("/api/people/{id}", post(settings::change_person))
        .route("/api/import/look", post(importing::look).layer(DefaultBodyLimit::max(importing::LARGEST)))
        .route("/api/import/go", post(importing::go))
        .route_layer(middleware::from_fn(owners));
    let office = Router::new()
        .route("/api/settings", get(settings::all).post(settings::change))
        .route("/api/settings/security", get(settings::security))
        .route("/api/settings/tunnel", post(settings::tunnel))
        .route("/api/settings/apple", post(settings::apple))
        .route("/api/settings/backup", post(settings::backup))
        .route("/api/settings/problems", get(settings::problems).post(settings::clear_problems))
        .route_layer(middleware::from_fn(in_the_office))
        .route_layer(middleware::from_fn(owners));
    open.merge(with(signed)).merge(with(owner)).merge(with(office)).fallback(index).layer(middleware::from_fn_with_state(app.clone(), guard)).with_state(app)
}
