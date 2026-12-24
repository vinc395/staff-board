//! News as it happens, over server-sent events: to open pages (`/api/events`), and to the Android app
//! (`/push/stream`), which keeps one line open and says what it has got (`/push/ack`).
//!
//! Every line says something at least every 45 seconds: Cloudflare ends one that is quiet for 100.

use std::collections::HashSet;
use std::convert::Infallible;
use std::time::Duration;

use axum::extract::State;
use axum::http::header::AUTHORIZATION;
use axum::http::{HeaderMap, StatusCode};
use axum::response::sse::{Event, Sse};
use board_store::notices::{self, Device};
use board_store::{boards, people};
use serde_json::{Value, json};
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::{mpsc, watch};
use tokio_stream::wrappers::ReceiverStream;

use super::network::{Client, Throttle};
use super::{Answer, App, Ctx, Given, No, ok, session};

type Line = Sse<ReceiverStream<Result<Event, Infallible>>>;
type To = mpsc::Sender<Result<Event, Infallible>>;

const HEARTBEAT: Duration = Duration::from_secs(45);

/// False: the other end has gone.
async fn say(to: &To, event: &str, data: &Value) -> bool {
    to.send(Ok(Event::default().event(event).data(data.to_string()))).await.is_ok()
}

/// Done when the program closes.
async fn ends(closing: &mut watch::Receiver<bool>) {
    let _ = closing.wait_for(|c| *c).await;
}

/// (One clock for the whole line: news in between doesn't put off the next sign of life.)
fn beats() -> tokio::time::Interval {
    let mut every = tokio::time::interval_at(tokio::time::Instant::now() + HEARTBEAT, HEARTBEAT);
    every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    every
}

async fn still_here(to: &To) -> bool {
    to.send(Ok(Event::default().comment("here"))).await.is_ok()
}

pub async fn events(ctx: Ctx) -> Line {
    let (to, from) = mpsc::channel(32);
    tokio::spawn(async move {
        let mut news = ctx.app.news.subscribe();
        let mut closing = ctx.app.push.closing();
        let latest = |after: i64| ctx.app.store.read(|c| {
            let l = notices::list(c, ctx.me.id, None, 5)?;
            let new: Vec<Value> = l["notices"].as_array().into_iter().flatten().filter(|n| n["id"].as_i64() > Some(after) && n["read"] == false).cloned().collect();
            Ok((l["unread"].clone(), l["notices"][0]["id"].as_i64().unwrap_or(0), new))
        });
        let mut last = latest(i64::MAX).map(|l| l.1).unwrap_or(0);
        // Who is told of a board: whoever sees it, and once more whoever saw it until now, so their page
        // looks again and finds it gone.
        let mut could: HashSet<i64> = ctx.app.store.read(|c| Ok([boards::list(c, &ctx.me, false)?, boards::list(c, &ctx.me, true)?])).into_iter().flatten().flatten().filter_map(|b| b["id"].as_i64()).collect();
        if !say(&to, "hello", &json!({"version": crate::VERSION})).await {
            return;
        }
        // Signed out elsewhere, no longer working here, or outside where that isn't enough any more: the
        // line ends before anything more is said on it.
        let still = || matches!(ctx.app.store.read(|c| people::session(c, &ctx.session)), Ok(Some((p, _))) if super::may_be_here(&ctx.app, &ctx.client, &p));
        let mut beat = beats();
        loop {
            let going_on = tokio::select! {
                _ = ends(&mut closing) => return,
                _ = to.closed() => return,
                _ = beat.tick() => {
                    if !still() {
                        return;
                    }
                    still_here(&to).await
                }
                what = news.recv() => match what {
                    Err(RecvError::Closed) => return,
                    Err(RecvError::Lagged(_)) => say(&to, "all", &json!({})).await,
                    Ok(_) if !still() => return,
                    Ok(after) => {
                        let seen: Vec<i64> = ctx.app.store.read(|c| {
                            let me = people::by_id(c, ctx.me.id)?.me();
                            let mut out = Vec::new();
                            for b in &after.boards {
                                let sees = boards::role(c, &me, *b)?.is_some();
                                let had = if sees { !could.insert(*b) } else { could.remove(b) };
                                if sees || had {
                                    out.push(*b);
                                }
                            }
                            Ok(out)
                        }).unwrap_or_default();
                        let mut open = seen.is_empty() || say(&to, "boards", &json!(seen)).await;
                        if open && after.people.contains(&ctx.me.id) && let Ok((unread, newest, new)) = latest(last) {
                            last = last.max(newest);
                            open = say(&to, "news", &json!({"unread": unread, "new": new})).await;
                        }
                        open
                    }
                },
            };
            if !going_on {
                return;
            }
        }
    });
    Sse::new(ReceiverStream::new(from))
}

// ----- the Android app ------------------------------------------------------------------------------------------

fn phone_of(app: &App, client: &Client, headers: &HeaderMap) -> Result<Device, No> {
    let refused = || No(StatusCode::UNAUTHORIZED, "This phone isn't registered here any more.".into());
    let keys = Throttle::for_a_key(client);
    if !app.throttle.start(&keys) {
        return Err(No(StatusCode::TOO_MANY_REQUESTS, "Too many wrong keys. Wait 15 minutes.".into()));
    }
    let key = headers.get(AUTHORIZATION).and_then(|v| v.to_str().ok()).and_then(|v| v.strip_prefix("Bearer ")).filter(|k| k.len() == 64).ok_or_else(refused)?;
    let d = app.store.read(|c| notices::device_at(c, &session::fingerprint(key)))?.filter(|d| d.kind == "android").ok_or_else(refused)?;
    app.throttle.right(&keys);
    Ok(d)
}

pub async fn phone(State(app): State<App>, client: Client, headers: HeaderMap) -> Result<Line, No> {
    let device = phone_of(&app, &client, &headers)?;
    app.store.change(|tx| notices::device_seen(tx, device.id))?;
    let (to, from) = mpsc::channel(16);
    tokio::spawn(async move {
        let mut news = app.news.subscribe();
        let mut closing = app.push.closing();
        let mut sent: HashSet<i64> = HashSet::new();
        let (mut beat, mut count) = (beats(), 0u32);
        // Whether it is still this person's phone. (None: that can't be read just now.)
        let mine = || match app.store.read(|c| notices::device_at(c, &device.address)) {
            Ok(d) => Some(d.is_some_and(|d| d.person == device.person)),
            Err(_) => None,
        };
        if !say(&to, "hello", &json!({"version": crate::VERSION, "every": HEARTBEAT.as_secs()})).await {
            return;
        }
        loop {
            // What it hasn't said it has. (Sent once on each line: what gets lost with a line is sent
            // again on the next one, and the app shows each number once.)
            let waiting = app.store.read(|c| notices::waiting_for(c, device.id)).unwrap_or_default();
            for d in waiting.into_iter().filter(|d| !sent.contains(&d.notice)).collect::<Vec<_>>() {
                if !say(&to, "notice", &d.message).await {
                    return;
                }
                sent.insert(d.notice);
            }
            tokio::select! {
                _ = ends(&mut closing) => return,
                _ = to.closed() => return,
                _ = beat.tick() => {
                    match mine() {
                        Some(true) => {}
                        Some(false) => {
                            let _ = say(&to, "gone", &json!({})).await;
                            return;
                        }
                        // (The phone keeps its key and calls again.)
                        None => return,
                    }
                    count += 1;
                    if count % 20 == 0 {
                        let _ = app.store.change(|tx| notices::device_seen(tx, device.id));
                    }
                    if !still_here(&to).await {
                        return;
                    }
                }
                what = news.recv() => {
                    if let Ok(after) = &what && !after.people.contains(&device.person) {
                        continue;
                    }
                    if matches!(what, Err(RecvError::Closed)) {
                        return;
                    }
                    match mine() {
                        Some(true) => {
                            // What was read elsewhere goes from its screen too.
                            let left = app.store.read(|c| notices::still_unread(c, device.person));
                            let told = match &left {
                                Ok(ids) if ids.is_empty() => say(&to, "read", &json!({})).await,
                                Ok(ids) => say(&to, "unread", &json!({"ids": ids})).await,
                                Err(_) => true,
                            };
                            if !told {
                                return;
                            }
                        }
                        Some(false) => {
                            let _ = say(&to, "gone", &json!({})).await;
                            return;
                        }
                        None => return,
                    }
                }
            }
        }
    });
    Ok(Sse::new(ReceiverStream::new(from)))
}

/// The phone has shown these.
pub async fn phone_has(State(app): State<App>, client: Client, headers: HeaderMap, f: Given) -> Answer {
    let device = phone_of(&app, &client, &headers)?;
    let ids: Vec<i64> = f.0["ids"].as_array().into_iter().flatten().filter_map(Value::as_i64).take(200).collect();
    app.store.change(|tx| notices::delivered(tx, device.id, &ids))?;
    ok()
}
