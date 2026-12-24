//! Signing in and out, the second step, one's own account, and the first set-up.

use std::sync::OnceLock;
use std::time::{Duration, Instant};

use argon2::Argon2;
use argon2::password_hash::rand_core::OsRng;
use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use axum::Json;
use axum::extract::State;
use axum::http::header::SET_COOKIE;
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use board_store::notices::Notice;
use board_store::people::{self, Person};
use board_store::{Tx, boards, notices, security as record, set};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::network::{self, Client, Throttle};
use super::settings::{OUTSIDE_HOST, TEAM};
use super::{Answer, App, Ctx, Given, No, no, ok, who};
use crate::second_step::{self, Typed};
use crate::{problems, sealed};

const WRONG: &str = "That name and password don't fit together.";
const PAUSED: &str = "Too many wrong tries. Wait 15 minutes, or ask an owner for a new password.";
const WRONG_CODE: &str = "That code isn't right. Look at the app again; each code lasts half a minute.";

/// The second step is owed for so long after the password was given.
const OWED_FOR: Duration = Duration::from_secs(5 * 60);

/// Someone who gave their password and still owes a code.
pub struct Owing {
    person: i64,
    until: Instant,
}

// ----- passwords and tokens -----------------------------------------------------------------------------

pub fn hash_password(password: &str) -> anyhow::Result<String> {
    let salt = SaltString::generate(&mut OsRng);
    Argon2::default().hash_password(password.as_bytes(), &salt).map(|h| h.to_string()).map_err(|e| anyhow::anyhow!("hashing a password: {e}"))
}

/// The same, without holding up anyone else: it takes a moment on purpose.
async fn hash(password: &str) -> Result<String, No> {
    let p = password.to_string();
    Ok(tokio::task::spawn_blocking(move || hash_password(&p)).await.map_err(No::ours)??)
}

/// Checked when there is no such person, so a wrong name takes as long as a wrong password.
fn nobodys_hash() -> &'static str {
    static HASH: OnceLock<String> = OnceLock::new();
    HASH.get_or_init(|| hash_password(&crate::random_name()).unwrap_or_default())
}

/// Whether `password` fits `hash`, or nobody's: in the same time either way, a few at a time (each
/// check takes 19 MB of memory for a moment).
async fn fits(password: &str, hash: Option<String>) -> bool {
    static FEW: OnceLock<tokio::sync::Semaphore> = OnceLock::new();
    let _turn = FEW.get_or_init(|| tokio::sync::Semaphore::new(4)).acquire().await;
    let (known, password) = (hash.is_some(), password.to_string());
    let check = move || {
        let hash = hash.unwrap_or_else(|| nobodys_hash().to_string());
        PasswordHash::new(&hash).is_ok_and(|h| Argon2::default().verify_password(password.as_bytes(), &h).is_ok())
    };
    tokio::task::spawn_blocking(check).await.unwrap_or(false) && known
}

pub fn fingerprint(token: &str) -> String {
    hex::encode(Sha256::digest(token.as_bytes()))
}

pub fn new_token() -> String {
    format!("{}{}", crate::random_name(), crate::random_name())
}

/// A first password to hand to someone: `KTMQ-7HXP-W2NR`, easy to read out, 60 random bits.
pub fn first_password() -> String {
    use rand::Rng;
    const PLAIN: &[u8; 32] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
    let l: String = (0..12).map(|_| PLAIN[rand::rngs::OsRng.gen_range(0..32)] as char).collect();
    format!("{}-{}-{}", &l[..4], &l[4..8], &l[8..])
}

/// What is wrong with a new password, if anything.
pub fn weak(password: &str, username: &str, name: &str) -> Option<&'static str> {
    let bare = |s: &str| s.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect::<String>();
    let (p, letters) = (bare(password), |s: &str| s.trim_matches(|c: char| c.is_ascii_digit()).to_string());
    if password.chars().count() < 10 {
        return Some("Choose a password of at least 10 characters: a few unrelated words are easy to remember.");
    }
    let mut kinds: Vec<char> = p.chars().collect();
    kinds.sort_unstable();
    kinds.dedup();
    let own = [bare(username), bare(name)].iter().any(|s| s.len() > 2 && letters(&p) == letters(s));
    let common = ["password", "staffboard", "qwertyuiop", "letmein", "welcome", "iloveyou", "administrator", "changeme"].contains(&letters(&p).as_str());
    let run = "01234567890123456789".contains(&p) || "98765432109876543210".contains(&p);
    (own || common || run || kinds.len() < 5).then_some("That password is too easy to guess. Choose a few unrelated words.")
}

/// Kept for the owners, under Settings, Security record.
pub fn noted(ctx: &Ctx, tx: &Tx, what: &str, words: &str) -> board_store::Result<()> {
    record::note(tx, Some(ctx.me.id), what, words, &ctx.client.place())
}

/// The person's own password, asked for again. Wrong ones count as wrong sign-ins do.
pub async fn own_password(ctx: &Ctx, typed: &str) -> Result<(), No> {
    let keys = Throttle::keys(&ctx.me.username, &ctx.client);
    if !ctx.app.throttle.start(&keys) {
        return Err(No(StatusCode::TOO_MANY_REQUESTS, PAUSED.into()));
    }
    if !fits(typed, Some(ctx.person.password.clone())).await {
        ctx.app.store.change(|tx| noted(ctx, tx, record::WRONG, "typed a wrong password for a setting of their account"))?;
        return no("Your current password isn't right.");
    }
    ctx.app.throttle.right(&keys);
    Ok(())
}

// ----- cookies --------------------------------------------------------------------------------------------

fn with_cookie(app: &App, client: &Client, value: &str, seconds: i64, body: Value) -> Response {
    // (Lax: a link to a card in a chat or an e-mail opens signed in. Changes need this program's own
    // page all the same: see super::came_from_here.)
    let secure = if client.https { "; Secure" } else { "" };
    let c = format!("{}={value}; Path=/; HttpOnly; SameSite=Lax; Max-Age={seconds}{secure}", app.cookie());
    let mut resp = Json(body).into_response();
    if let Ok(c) = HeaderValue::from_str(&c) {
        resp.headers_mut().append(SET_COOKIE, c);
    }
    resp
}

fn come_in(app: &App, client: &Client, headers: &HeaderMap, person: i64) -> Result<Response, No> {
    let (token, device, place) = (new_token(), network::device(headers), client.place());
    app.store.change(|tx| {
        let new = record::signed_in(tx, person, &device, &place)?;
        people::start_session(tx, person, &fingerprint(&token), &device, !client.in_office())?;
        if new {
            let body = format!("{device} ({place}). If that wasn't you, change your password under Your account, and tell an owner.");
            notices::tell(tx, person, &Notice { kind: "security", card: None, board: None, actor: None, title: "New sign-in with your name", body: &body, link: "/settings" })?;
        }
        Ok(())
    })?;
    Ok(with_cookie(app, client, &token, 400 * 86_400, json!({"ok": true})))
}

// ----- the first page ----------------------------------------------------------------------------------------

/// All the page needs to begin with.
pub async fn start(State(app): State<App>, client: Client, headers: HeaderMap) -> Answer {
    let team = app.setting(TEAM).unwrap_or_default();
    let mut out = json!({"app": crate::APP_NAME, "version": crate::VERSION, "team": team, "demo": app.demo, "office": client.in_office(), "here": client.this_computer(), "today": chrono::Local::now().format("%Y-%m-%d").to_string()});
    if !app.store.read(people::any)? {
        out["setup"] = json!(true);
        return Ok(Json(out));
    }
    let Some(ctx) = who(&app, &client, &headers)? else {
        if app.demo {
            out["demo_people"] = json!(crate::demo::PEOPLE.iter().map(|p| json!({"username": p.0, "name": p.1, "what": p.2})).collect::<Vec<_>>());
            out["demo_password"] = json!(crate::demo::PASSWORD);
        }
        return Ok(Json(out));
    };
    let p = &ctx.person;
    out["me"] = json!({"id": p.id, "username": p.username, "name": p.name, "owner": p.owner, "must_change": p.must_change, "second_step": p.second_step.is_some(), "prefs": p.prefs});
    if !p.must_change {
        out["kinds"] = json!(notices::KINDS.iter().map(|(k, w)| json!({"kind": k, "words": w})).collect::<Vec<_>>());
        out["vapid"] = json!(app.push.public_key());
        out["outside"] = json!(app.setting(OUTSIDE_HOST));
        out["phone_app"] = json!(super::beside(super::ANDROID).is_some());
        let (unread, all) = app.store.read(|c| Ok((notices::unread(c, p.id)?, boards::list(c, &ctx.me, false)?)))?;
        out["unread"] = json!(unread);
        out["boards"] = json!(all);
    }
    Ok(Json(out))
}

/// The first owner, on the main copy itself.
pub async fn setup(State(app): State<App>, client: Client, headers: HeaderMap, f: Given) -> Result<Response, No> {
    if !client.this_computer() {
        return Err(No(StatusCode::FORBIDDEN, "Set Staff Board up on the computer it runs on.".into()));
    }
    if let Some(why) = weak(f.text("password"), f.text("username"), f.text("name")) {
        return no(why);
    }
    let team = board_store::line(f.text("team"), "a name for your team or company", 80)?;
    let hash = hash(f.text("password")).await?;
    let id = app.store.change(|tx| {
        if people::any(tx)? {
            return board_store::no("Staff Board is set up already. Sign in.");
        }
        let id = people::add(tx, f.text("username"), f.text("name"), &hash, true, false)?;
        set(tx, TEAM, Some(&team))?;
        let me = people::by_id(tx, id)?.me();
        boards::create(tx, &me, "First board", "rust", true, &["To do", "In progress", "Done"])?;
        Ok(id)
    })?;
    come_in(&app, &client, &headers, id)
}

pub async fn login(State(app): State<App>, client: Client, headers: HeaderMap, f: Given) -> Result<Response, No> {
    let username = f.text("username");
    let keys = Throttle::keys(username, &client);
    if !app.throttle.start(&keys) {
        return Err(No(StatusCode::TOO_MANY_REQUESTS, PAUSED.into()));
    }
    let p = app.store.read(|c| people::by_username(c, username))?.filter(|p| p.active);
    let right = fits(f.text("password"), p.as_ref().map(|p| p.password.clone())).await;
    if let Some(p) = p.as_ref().filter(|_| !right) {
        app.store.change(|tx| record::note(tx, Some(p.id), record::WRONG, "a wrong password was typed for this name", &client.place()))?;
    }
    let Some(p) = p.filter(|_| right) else {
        return Err(No(StatusCode::UNAUTHORIZED, WRONG.into()));
    };
    app.throttle.right(&keys);
    if p.second_step.is_some() {
        // (Wrong codes have a count of their own.)
        let ticket = new_token();
        let mut owing = app.owing.lock().unwrap_or_else(|e| e.into_inner());
        owing.retain(|_, o| o.until > Instant::now());
        owing.insert(fingerprint(&ticket), Owing { person: p.id, until: Instant::now() + OWED_FOR });
        return Ok(Json(json!({"code": true, "ticket": ticket})).into_response());
    }
    outside_too(&app, &client, &p)?;
    come_in(&app, &client, &headers, p.id)
}

/// Only told once the password is right.
fn outside_too(app: &App, client: &Client, p: &Person) -> Result<(), No> {
    if !client.in_office() && p.must_change {
        return Err(No(StatusCode::FORBIDDEN, "Sign in inside the office the first time, and choose your own password there.".into()));
    }
    if !super::may_be_here(app, client, p) {
        return Err(No(StatusCode::FORBIDDEN, "From outside the office you need the second sign-in step. Turn it on inside the office first, under Settings, Your account.".into()));
    }
    Ok(())
}

pub async fn code(State(app): State<App>, client: Client, headers: HeaderMap, f: Given) -> Result<Response, No> {
    let ticket = fingerprint(f.text("ticket"));
    let person = {
        let owing = app.owing.lock().unwrap_or_else(|e| e.into_inner());
        owing.get(&ticket).filter(|o| o.until > Instant::now()).map(|o| o.person)
    };
    let Some(person) = person else { return Err(No(StatusCode::GONE, "That took too long. Type your name and password again.".into())) };
    let p = app.store.read(|c| people::by_id(c, person))?;
    if !p.active {
        return Err(No(StatusCode::UNAUTHORIZED, WRONG.into()));
    }
    let keys = Throttle::codes(&p.username, &client);
    if !app.throttle.start(&keys) {
        return Err(No(StatusCode::TOO_MANY_REQUESTS, PAUSED.into()));
    }
    let right = match second_step::typed(f.text("code")) {
        Typed::Code(code) => {
            let secret = secret_of(&p)?;
            match second_step::step_for(&secret, &code, chrono::Utc::now().timestamp()) {
                // (Each code works once: one read over someone's shoulder is worth nothing.)
                Some(step) => app.store.change(|tx| people::use_step(tx, p.id, step))?,
                None => false,
            }
        }
        Typed::Recovery(code) => app.store.change(|tx| people::use_recovery(tx, p.id, &second_step::recovery_hash(p.id, &code)))?,
        Typed::Neither => false,
    };
    if !right {
        app.store.change(|tx| record::note(tx, Some(p.id), record::WRONG, "a wrong code was typed for this name, after the right password", &client.place()))?;
        return Err(No(StatusCode::UNAUTHORIZED, WRONG_CODE.into()));
    }
    app.throttle.right(&keys);
    app.owing.lock().unwrap_or_else(|e| e.into_inner()).remove(&ticket);
    outside_too(&app, &client, &p)?;
    come_in(&app, &client, &headers, p.id)
}

fn secret_of(p: &Person) -> Result<Vec<u8>, No> {
    let sealed = p.second_step.as_deref().unwrap_or("");
    let opened = sealed::unseal_text(sealed::SECOND_STEP, sealed).ok().and_then(|t| hex::decode(t).ok());
    opened.ok_or_else(|| No(StatusCode::BAD_REQUEST, "The codes of your app don't work on this computer any more (it was moved). Use one of your recovery codes, or ask an owner to turn the second step off for you.".into()))
}

pub async fn logout(ctx: Ctx, f: Given) -> Result<Response, No> {
    ctx.app.store.change(|tx| {
        // This device hears nothing more, unless someone signs in on it again.
        if let Some(address) = f.0["device"].as_str() {
            for a in [address.to_string(), fingerprint(address)] {
                if let Some(d) = notices::device_at(tx, &a)?.filter(|d| d.person == ctx.me.id) {
                    notices::device_gone(tx, d.id)?;
                }
            }
        }
        people::end_session(tx, &ctx.session)
    })?;
    Ok(with_cookie(&ctx.app, &ctx.client, "", 0, json!({"ok": true})))
}

// ----- one's own account --------------------------------------------------------------------------------------

pub async fn change_me(ctx: Ctx, f: Given) -> Answer {
    let p = ctx.app.store.change(|tx| {
        if let Some(n) = f.0["name"].as_str() {
            people::change(tx, ctx.me.id, Some(n), None, None)?;
        }
        if f.0["prefs"].is_object() {
            people::set_prefs(tx, ctx.me.id, &f.0["prefs"])?;
        }
        people::by_id(tx, ctx.me.id)
    })?;
    Ok(Json(json!({"name": p.name, "prefs": p.prefs})))
}

pub async fn password(ctx: Ctx, f: Given) -> Answer {
    own_password(&ctx, f.text("old")).await?;
    let new = f.text("new");
    if let Some(why) = weak(new, &ctx.me.username, &ctx.me.name) {
        return no(why);
    }
    if new == f.text("old") {
        return no("Choose another password than the one you have.");
    }
    let hash = hash(new).await?;
    ctx.app.store.change(|tx| {
        noted(&ctx, tx, "password", "chose a new password")?;
        people::set_password(tx, ctx.me.id, &hash, false, Some(&ctx.session))
    })?;
    ok()
}

pub async fn security(ctx: Ctx) -> Answer {
    let sessions = ctx.app.store.read(|c| people::sessions(c, ctx.me.id, &ctx.session))?;
    Ok(Json(json!({"sessions": sessions, "second_step": ctx.person.second_step.is_some()})))
}

pub async fn end_others(ctx: Ctx) -> Answer {
    let ended = ctx.app.store.change(|tx| {
        noted(&ctx, tx, "password", "signed out everywhere else")?;
        people::end_others(tx, ctx.me.id, &ctx.session)
    })?;
    Ok(Json(json!({"ended": ended})))
}

pub async fn second_start(ctx: Ctx, f: Given) -> Answer {
    own_password(&ctx, f.text("password")).await?;
    let secret = second_step::new_secret();
    let uri = second_step::setup_uri(&secret, &ctx.me.username, &ctx.app.setting(TEAM).unwrap_or_default());
    let svg = super::settings::picture(&uri).ok_or_else(|| No::ours("the QR code"))?;
    let typed = second_step::typed_key(&secret);
    ctx.app.setting_up.lock().unwrap_or_else(|e| e.into_inner()).insert(ctx.me.id, secret);
    Ok(Json(json!({"svg": svg, "key": typed})))
}

pub async fn second_on(ctx: Ctx, f: Given) -> Answer {
    let secret = ctx.app.setting_up.lock().unwrap_or_else(|e| e.into_inner()).get(&ctx.me.id).copied();
    let Some(secret) = secret else { return no("Start again: show the QR code once more.") };
    let now = chrono::Utc::now().timestamp();
    let Typed::Code(code) = second_step::typed(f.text("code")) else { return no("Type the six digits your app shows.") };
    let Some(step) = second_step::step_for(&secret, &code, now) else {
        return no(match second_step::minutes_apart(&secret, &code, now) {
            Some(m) => format!("The clocks of your phone and this server are {} minutes apart. Let both set their time by themselves, then try again.", m.abs()),
            None => WRONG_CODE.into(),
        });
    };
    let codes = second_step::new_recovery_codes();
    let hashes: Vec<String> = codes.iter().map(|c| second_step::recovery_hash(ctx.me.id, c)).collect();
    let kept = sealed::seal_text_here(sealed::SECOND_STEP, &hex::encode(secret))?;
    ctx.app.store.change(|tx| {
        noted(&ctx, tx, "second", "turned the second sign-in step on")?;
        people::set_second_step(tx, ctx.me.id, Some(&kept), &hashes)?;
        people::use_step(tx, ctx.me.id, step)?;
        people::end_others(tx, ctx.me.id, &ctx.session)
    })?;
    ctx.app.setting_up.lock().unwrap_or_else(|e| e.into_inner()).remove(&ctx.me.id);
    Ok(Json(json!({"codes": codes})))
}

pub async fn second_off(ctx: Ctx, f: Given) -> Answer {
    own_password(&ctx, f.text("password")).await?;
    ctx.app.store.change(|tx| {
        noted(&ctx, tx, "second", "turned their second sign-in step off")?;
        people::set_second_step(tx, ctx.me.id, None, &[])
    })?;
    ok()
}

/// An error in a page, sent in by the page: for the owner's list of problems.
pub async fn problem(State(app): State<App>, client: Client, f: Given) -> Answer {
    let what: String = f.text("what").chars().take(1000).collect();
    if app.page_errors.keep(client.ip, &what) {
        let place: String = f.text("place").chars().take(100).collect();
        problems::write_to(&app.data_dir, &problems::Problem::new("page", &place, &what, ""));
    }
    ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn easy_passwords_are_refused() {
        for bad in ["short", "aina123456", "Password123", "1234567890", "aaaaaaaaaaaa", "staff board 1"] {
            assert!(weak(bad, "aina", "Aina Zulkifli").is_some(), "{bad}");
        }
        assert_eq!(weak("lantern river maple", "aina", "Aina Zulkifli"), None);
        let first = first_password();
        assert!(first.len() == 14 && weak(&first, "aina", "Aina").is_none());
    }
}
