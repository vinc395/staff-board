//! What owners look after: people, access from outside and its tunnel, Apple's push key, backups and
//! what went wrong. All but people only inside the office.

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use board_store::{people as store, security as record, set};
use serde_json::json;

use super::{Answer, App, Ctx, Given, No, network, no, ok, session};
use crate::tunnel::{self as cloudflare, How};
use crate::{backup as backups, problems as kept, push, sealed, tls};

pub const TEAM: &str = "team";
pub const OUTSIDE_HOST: &str = "outside_host";
pub const OUTSIDE_ON: &str = "outside_on";
/// From outside only with a second sign-in step.
pub const NEEDS_SECOND: &str = "outside_needs_second_step";
pub const OUTSIDE_AI: &str = "outside_ai";

// ----- people ---------------------------------------------------------------------------------------------------

pub async fn people(State(app): State<App>) -> Answer {
    let all = app.store.read(store::all)?;
    Ok(Json(json!(all.iter().map(|p| json!({"id": p.id, "username": p.username, "name": p.name, "owner": p.owner, "active": p.active, "second_step": p.second_step.is_some(), "waiting": p.must_change})).collect::<Vec<_>>())))
}

pub async fn add_person(ctx: Ctx, f: Given) -> Answer {
    let app = &ctx.app;
    let first = session::first_password();
    let hash = session::hash_password(&first)?;
    let id = app.store.change(|tx| {
        let id = store::add(tx, f.text("username"), f.text("name"), &hash, f.yes("owner"), true)?;
        session::noted(&ctx, tx, "people", &format!("added {}{}", store::by_id(tx, id)?.name, if f.yes("owner") { " as an owner" } else { "" }))?;
        Ok(id)
    })?;
    Ok(Json(json!({"id": id, "password": first})))
}

pub async fn change_person(ctx: Ctx, Path(id): Path<i64>, f: Given) -> Answer {
    let app = &ctx.app;
    let p = app.store.read(|c| store::by_id(c, id))?;
    if id == ctx.me.id && (f.0["active"] == false || f.yes("reset") || f.yes("second_step_off")) {
        return no("Do that for yourself under Your account.");
    }
    app.store.change(|tx| {
        store::change(tx, id, f.0["name"].as_str(), f.0["owner"].as_bool(), f.0["active"].as_bool())?;
        let now = store::by_id(tx, id)?;
        for (was, is, yes, not) in [(p.owner, now.owner, "made {} an owner", "made {} a member, no longer an owner"), (p.active, now.active, "let {} sign in again", "ended the sign-in of {}")] {
            if was != is {
                session::noted(&ctx, tx, "people", &if is { yes } else { not }.replace("{}", &now.name))?;
            }
        }
        if f.yes("second_step_off") {
            session::noted(&ctx, tx, "second", &format!("turned the second sign-in step of {} off", now.name))?;
            store::set_second_step(tx, id, None, &[])?;
        }
        Ok(())
    })?;
    if f.yes("reset") {
        let first = session::first_password();
        let hash = session::hash_password(&first)?;
        app.store.change(|tx| {
            session::noted(&ctx, tx, "password", &format!("gave {} a new first password", p.name))?;
            store::set_password(tx, id, &hash, true, None)
        })?;
        app.throttle.forget(&p.username);
        return Ok(Json(json!({"password": first})));
    }
    ok()
}

// ----- the server -------------------------------------------------------------------------------------------------

pub async fn all(State(app): State<App>) -> Answer {
    let apple = push::apple_kept(&app.store);
    let https = app.https.as_ref().map(|(port, _)| *port);
    let code = match https {
        Some(_) => tls::Authority::of(&app.data_dir).and_then(|a| a.code()).ok(),
        None => None,
    };
    Ok(Json(json!({
        "team": app.setting(TEAM), "version": crate::VERSION, "data_dir": app.data_dir.display().to_string(), "service": app.service, "computer": tls::computer_name(), "hours_up": app.started.elapsed().as_secs() / 3600,
        "outside": {"host": app.setting(OUTSIDE_HOST), "on": app.is_on(OUTSIDE_ON), "needs_second_step": app.is_on(NEEDS_SECOND), "ai": app.is_on(OUTSIDE_AI), "service_url": format!("http://localhost:{}", app.port), "tunnel": app.tunnel.words(), "has_token": app.setting(cloudflare::TOKEN).is_some()},
        "computers": {"addresses": https.map(|p| tls::office_addresses().iter().map(|ip| format!("{ip}:{p}")).collect::<Vec<_>>()), "code": code},
        "phone": phone(&app, https, code.as_deref()),
        "apple": apple.map(|a| json!({"key_id": a.key_id, "team_id": a.team_id, "bundle_id": a.bundle_id, "sandbox": a.sandbox})),
        "backup": backups::words(&app),
        "problems": kept::list(&app.data_dir, 200).iter().filter(|p| p.serious()).count(),
    })))
}

/// How a phone gets the app and connects: over the address from outside when there is one (it works
/// everywhere), otherwise in the office, with the code.
fn phone(app: &App, https: Option<u16>, code: Option<&str>) -> serde_json::Value {
    let outside = app.setting(OUTSIDE_HOST).filter(|_| app.is_on(OUTSIDE_ON));
    let office = || Some((tls::office_addresses().first()?.to_string() + &format!(":{}", https?), Some(code?)));
    let Some((address, code)) = outside.map(|h| (h, None)).or_else(office) else { return serde_json::Value::Null };
    let connect = format!("staffboard://connect?address={address}{}", code.map(|c| format!("&code={c}")).unwrap_or_default());
    let app_at = super::beside(super::ANDROID).map(|_| format!("https://{address}/app/android"));
    json!({"address": address, "code": code, "connect": picture(&connect), "app": app_at.as_deref().map(picture), "app_at": app_at})
}

/// A QR code as an SVG picture.
pub fn picture(text: &str) -> Option<String> {
    use qrcode::render::svg::Color;
    let qr = qrcode::QrCode::new(text.as_bytes()).ok()?;
    Some(qr.render::<Color>().min_dimensions(220, 220).dark_color(Color("#121110")).light_color(Color("#ffffff")).build())
}

#[derive(serde::Deserialize)]
pub struct Before {
    before: Option<i64>,
}

/// Sign-ins and refusals, first passwords, who may do what, and what was opened to the internet.
pub async fn security(State(app): State<App>, Query(q): Query<Before>) -> Answer {
    Ok(Json(json!(app.store.read(|c| record::list(c, q.before, 100))?)))
}

pub async fn change(ctx: Ctx, f: Given) -> Answer {
    let app = &ctx.app;
    if app.demo && !f.0["outside_on"].is_null() {
        return no("The demonstration stays on this computer.");
    }
    app.store.change(|tx| {
        if let Some(t) = f.0["team"].as_str() {
            set(tx, TEAM, Some(&board_store::line(t, "a name for your team or company", 80)?))?;
        }
        if let Some(h) = f.0["outside_host"].as_str() {
            let name = match h.trim() {
                "" => None,
                t => Some(network::normalise_host(t).ok_or_else(|| board_store::Error::No("Type the web address you chose in Cloudflare, for example board.example.com.".into()))?),
            };
            if name != board_store::setting(tx, OUTSIDE_HOST)? {
                session::noted(&ctx, tx, "outside", &name.as_ref().map_or("took the address on the internet away".to_string(), |n| format!("set the address on the internet to {n}")))?;
            }
            set(tx, OUTSIDE_HOST, name.as_deref())?;
            if name.is_none() {
                set(tx, OUTSIDE_ON, None)?;
            }
        }
        for key in [OUTSIDE_ON, NEEDS_SECOND, OUTSIDE_AI] {
            if let Some(on) = f.0[key].as_bool() {
                if key == OUTSIDE_ON && on && board_store::setting(tx, OUTSIDE_HOST)?.is_none() {
                    return board_store::no("Type the web address first.");
                }
                if on != (board_store::setting(tx, key)?.as_deref() == Some("1")) {
                    let what = match key {
                        OUTSIDE_ON => "access from outside",
                        NEEDS_SECOND => "“only with a second step” for access from outside",
                        _ => "AI assistants from outside",
                    };
                    session::noted(&ctx, tx, "outside", &format!("turned {what} {}", if on { "on" } else { "off" }))?;
                }
                set(tx, key, on.then_some("1"))?;
            }
        }
        Ok(())
    })?;
    ok()
}

pub async fn tunnel(ctx: Ctx, f: Given) -> Answer {
    let app = &ctx.app;
    if app.demo {
        return no("The demonstration stays on this computer.");
    }
    let how = match f.text("mode") {
        "off" => How::Off,
        _ if cloudflare::program().is_none() => return no("cloudflared isn't installed on this computer yet. Install it from Cloudflare first (step 1), then try again."),
        "trial" => How::Trial,
        "own" => {
            let pasted = f.text("token").trim();
            let token = if pasted.is_empty() {
                app.setting(cloudflare::TOKEN).and_then(|t| sealed::unseal_text(sealed::TUNNEL, &t).ok())
            } else {
                cloudflare::token_in(pasted)
            };
            let Some(token) = token else { return no("That isn't a tunnel's token. Copy the whole command from Cloudflare's page: it ends with a long row of letters.") };
            if !pasted.is_empty() {
                let sealed = sealed::seal_text_here(sealed::TUNNEL, &token)?;
                app.store.change(|tx| set(tx, cloudflare::TOKEN, Some(&sealed)))?;
            }
            How::Own(token)
        }
        _ => return no("Choose how the tunnel runs."),
    };
    app.store.change(|tx| {
        let words = match how {
            How::Off => "stopped the tunnel",
            How::Trial => "started a trial tunnel to the internet",
            How::Own(_) => "started the team's own tunnel to the internet",
        };
        session::noted(&ctx, tx, "outside", words)?;
        set(tx, cloudflare::MODE, matches!(how, How::Own(_)).then_some("own"))
    })?;
    if f.yes("forget") {
        app.store.change(|tx| set(tx, cloudflare::TOKEN, None))?;
    }
    app.tunnel.turn(how);
    ok()
}

/// Apple's key for the iOS app's notifications.
pub async fn apple(State(app): State<App>, f: Given) -> Answer {
    if f.yes("remove") {
        app.store.change(|tx| set(tx, push::APPLE, None))?;
        app.push.look_at_apple(&app.store);
        return ok();
    }
    let ten = |key: &str, what: &str| -> Result<String, No> {
        let t = f.text(key).trim().to_ascii_uppercase();
        if t.len() == 10 && t.bytes().all(|b| b.is_ascii_alphanumeric()) { Ok(t) } else { Err(No(StatusCode::BAD_REQUEST, format!("{what} has 10 letters and digits."))) }
    };
    let bundle = f.text("bundle_id").trim().to_string();
    if !bundle.contains('.') || !bundle.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-')) {
        return no("Type the app's bundle ID, for example com.example.staffboard.");
    }
    let key = match f.text("key").trim() {
        "" => push::apple_kept(&app.store).map(|a| a.key).unwrap_or_default(),
        k => k.to_string(),
    };
    let apple = push::Apple { key, key_id: ten("key_id", "The key ID")?, team_id: ten("team_id", "The team ID")?, bundle_id: bundle, sandbox: f.yes("sandbox") };
    apple.check().map_err(|e| No(StatusCode::BAD_REQUEST, format!("{e:#}.")))?;
    let sealed = sealed::seal_text_here(sealed::PUSH_KEY, &serde_json::to_string(&apple).map_err(No::ours)?)?;
    app.store.change(|tx| set(tx, push::APPLE, Some(&sealed)))?;
    app.push.look_at_apple(&app.store);
    app.push.ring();
    ok()
}

pub async fn backup(State(app): State<App>, f: Given) -> Answer {
    if let Some(folder) = f.0["folder"].as_str() {
        backups::choose(&app.store, folder).map_err(|e| No(StatusCode::BAD_REQUEST, format!("{e:#}.")))?;
    }
    if f.yes("now") {
        let a = app.clone();
        let made = tokio::task::spawn_blocking(move || backups::nightly(&a.store)).await.map_err(No::ours)?;
        made.map_err(|e| No(StatusCode::BAD_REQUEST, format!("The backup didn't work: {e:#}.")))?;
    }
    Ok(Json(backups::words(&app)))
}

pub async fn problems(State(app): State<App>) -> Answer {
    Ok(Json(json!(kept::list(&app.data_dir, 200))))
}

pub async fn clear_problems(State(app): State<App>) -> Answer {
    kept::clear(&app.data_dir).map_err(No::ours)?;
    ok()
}
