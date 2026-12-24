//! What leaves Staff Board to be used elsewhere: a board as a table (CSV, for Excel), and a person's
//! dated cards as a calendar another program looks up (iCalendar).

use axum::Json;
use axum::extract::{Path, State};
use axum::http::header::{CACHE_CONTROL, CONTENT_DISPOSITION, CONTENT_TYPE};
use axum::http::{HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use board_store::cards::{self, Find};
use board_store::{notices, people};
use chrono::{Duration, NaiveDate, NaiveDateTime};
use serde_json::{Value, json};

use super::network::{Client, Throttle};
use super::settings::{OUTSIDE_HOST, OUTSIDE_ON};
use super::{Answer, App, Ctx, Given, No, files, ok, session};

// ----- a board as a table ---------------------------------------------------------------------------------

/// One field. A text that a spreadsheet would take for a formula gets an apostrophe in front: cards
/// are written by many people, and opening the table must run nothing.
fn field(text: &str) -> String {
    let formula = text.trim_start().starts_with(['=', '+', '-', '@']) && text.trim().parse::<f64>().is_err() || text.starts_with(['\t', '\r']);
    format!("\"{}{}\"", if formula { "'" } else { "" }, text.replace('"', "\"\""))
}

fn table_of(cards: &[Value]) -> String {
    // (The mark at the start tells Excel that the letters are UTF-8.)
    let mut out = String::from("\u{feff}\"Number\",\"Title\",\"List\",\"Labels\",\"People\",\"Start\",\"Due\",\"Completed\",\"Archived\",\"Items done\",\"Items\",\"Repeats\",\"Description\",\"Created\"\r\n");
    for k in cards {
        let names = |key: &str| k[key].as_array().into_iter().flatten().filter_map(Value::as_str).collect::<Vec<_>>().join(", ");
        let text = |key: &str| k[key].as_str().unwrap_or("").to_string();
        let when = |key: &str| text(key).replace('T', " ").trim_end_matches('Z').to_string();
        let yes = |key: &str| if k[key] == true { "yes" } else { "" }.to_string();
        let row = [k["number"].to_string(), text("title"), text("list_name"), names("labels"), names("people"), when("start"), when("due"), yes("done"), yes("archived"), k["checked"].to_string(), k["checks"].to_string(), text("repeats"), text("description"), when("created")];
        out += &row.iter().map(|f| field(f)).collect::<Vec<_>>().join(",");
        out += "\r\n";
    }
    out
}

pub async fn table(ctx: Ctx, Path(id): Path<i64>) -> Result<Response, No> {
    let (name, all) = ctx.app.store.read(|c| cards::for_table(c, &ctx.me, id))?;
    let how = HeaderValue::from_str(&files::disposition(false, &format!("{name}.csv"))).unwrap_or(HeaderValue::from_static("attachment"));
    Ok(([(CONTENT_TYPE, HeaderValue::from_static("text/csv; charset=utf-8")), (CONTENT_DISPOSITION, how)], table_of(&all)).into_response())
}

// ----- one's own dates in another calendar -------------------------------------------------------------------

/// Whether there is an address, and where it works.
pub async fn feed(ctx: Ctx) -> Answer {
    let there = ctx.app.store.read(|c| people::feed(c, ctx.me.id))?;
    Ok(Json(json!({"feed": there, "outside": outside(&ctx.app).is_some()})))
}

fn outside(app: &App) -> Option<String> {
    app.setting(OUTSIDE_HOST).filter(|_| app.is_on(OUTSIDE_ON)).map(|h| format!("https://{h}"))
}

/// Make a new address (the one before ends), or end it. It is shown once: only its fingerprint is kept.
pub async fn new_feed(ctx: Ctx, f: Given) -> Answer {
    if f.yes("remove") {
        ctx.app.store.change(|tx| {
            session::noted(&ctx, tx, "key", "ended the address of their calendar")?;
            people::set_feed(tx, ctx.me.id, None)
        })?;
        return ok();
    }
    let token = session::new_token();
    ctx.app.store.change(|tx| {
        session::noted(&ctx, tx, "key", "made an address for their calendar")?;
        people::set_feed(tx, ctx.me.id, Some(&session::fingerprint(&token)))
    })?;
    let from = outside(&ctx.app).unwrap_or_else(|| format!("http://localhost:{}", ctx.app.port));
    Ok(Json(json!({"address": format!("{from}/calendar/{token}.ics")})))
}

/// The calendar itself. Its address is the key: calendars can't sign in.
pub async fn calendar(State(app): State<App>, client: Client, Path(name): Path<String>) -> Result<Response, No> {
    let keys = Throttle::for_a_key(&client);
    if !app.throttle.start(&keys) {
        return Err(No(StatusCode::TOO_MANY_REQUESTS, "Too many wrong addresses. Wait 15 minutes.".into()));
    }
    let gone = || No(StatusCode::NOT_FOUND, "This calendar isn't here any more. Make a new address under Settings, Calendar.".into());
    let token = name.strip_suffix(".ics").filter(|t| t.len() == 64).ok_or_else(gone)?;
    let p = app.store.read(|c| people::of_feed(c, &session::fingerprint(token)))?.ok_or_else(gone)?;
    app.throttle.right(&keys);
    let f = Find { person: Some(p.id), done: Some(false), due_from: Some("2000-01-01".into()), most: 2000, ..Default::default() };
    let all = app.store.read(|c| cards::find(c, &p.me(), &f))?;
    app.store.change(|tx| people::feed_seen(tx, p.id))?;
    let headers = [(CONTENT_TYPE, HeaderValue::from_static("text/calendar; charset=utf-8")), (CACHE_CONTROL, HeaderValue::from_static("private, max-age=600"))];
    Ok((headers, calendar_of(&all, outside(&app).as_deref(), &board_store::now())).into_response())
}

/// A line of a calendar: at most 75 bytes, the rest on lines that begin with a space.
fn folded(line: &str) -> String {
    let (mut out, mut length) = (String::new(), 0);
    for c in line.chars() {
        if length + c.len_utf8() > 74 {
            out += "\r\n ";
            length = 1;
        }
        out.push(c);
        length += c.len_utf8();
    }
    out + "\r\n"
}

fn said(text: &str) -> String {
    text.replace('\\', "\\\\").replace(';', "\\;").replace(',', "\\,").replace("\r\n", "\\n").replace(['\n', '\r'], "\\n").chars().filter(|c| !c.is_control()).collect()
}

fn calendar_of(cards: &[Value], outside: Option<&str>, now: &str) -> String {
    let plain = |t: &str| t.chars().filter(|c| !matches!(c, '-' | ':')).collect::<String>();
    let mut out: String = ["BEGIN:VCALENDAR", "VERSION:2.0", "PRODID:-//Staff Board//Staff Board//EN", "CALSCALE:GREGORIAN", "METHOD:PUBLISH", "X-WR-CALNAME:Staff Board", "REFRESH-INTERVAL;VALUE=DURATION:PT1H", "X-PUBLISHED-TTL:PT1H"].iter().map(|l| folded(l)).collect();
    for k in cards {
        let (Some(due), Some(id)) = (k["due"].as_str(), k["id"].as_i64()) else { continue };
        let when = if let Ok(t) = NaiveDateTime::parse_from_str(due, "%Y-%m-%dT%H:%M") {
            let utc = |t: NaiveDateTime| plain(&board_store::utc(notices::local_to_utc(t)));
            [format!("DTSTART:{}", utc(t)), format!("DTEND:{}", utc(t + Duration::minutes(30)))]
        } else if let Ok(d) = NaiveDate::parse_from_str(due, "%Y-%m-%d") {
            [format!("DTSTART;VALUE=DATE:{}", d.format("%Y%m%d")), format!("DTEND;VALUE=DATE:{}", (d + Duration::days(1)).format("%Y%m%d"))]
        } else {
            continue;
        };
        let text = |key: &str| said(k[key].as_str().unwrap_or(""));
        let mut lines = vec!["BEGIN:VEVENT".to_string(), format!("UID:card-{id}@staff-board"), format!("DTSTAMP:{}", plain(now))];
        lines.extend(when);
        lines.push(format!("SUMMARY:{}", text("title")));
        lines.push(format!("DESCRIPTION:{} / {}", text("board_name"), text("list_name")));
        lines.extend(outside.map(|o| format!("URL:{o}/card/{id}")));
        // (A due date doesn't take up anyone's time.)
        lines.extend(["TRANSP:TRANSPARENT".to_string(), "END:VEVENT".to_string()]);
        out.extend(lines.iter().map(|l| folded(l)));
    }
    out + "END:VCALENDAR\r\n"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_in_a_table_is_a_formula() {
        assert_eq!(field("=HYPERLINK(\"http://x\")"), "\"'=HYPERLINK(\"\"http://x\"\")\"");
        assert_eq!((field(" @SUM(A1)"), field("-3.5"), field("- a list")), ("\"' @SUM(A1)\"".into(), "\"-3.5\"".into(), "\"'- a list\"".into()));
        let t = table_of(&[json!({"number": 3, "title": "Cones, \"big\"\nones", "list_name": "To do", "labels": ["A", "B"], "people": [], "due": "2026-12-28T17:00", "done": true, "checks": 2, "checked": 1})]);
        assert!(t.starts_with('\u{feff}') && t.contains("\"3\",\"Cones, \"\"big\"\"\nones\",\"To do\",\"A, B\",\"\",\"\",\"2026-12-28 17:00\",\"yes\",\"\",\"1\",\"2\""), "{t}");
    }

    #[test]
    fn a_calendar_other_programs_can_read() {
        let long = "雙".repeat(60);
        let c = calendar_of(&[json!({"id": 7, "title": format!("Order; cones, {long}"), "due": "2026-12-28", "board_name": "Yard", "list_name": "To do"}), json!({"id": 8, "title": "Call", "due": "2026-12-28T17:00"}), json!({"id": 9, "title": "None", "due": null})], Some("https://board.example.com"), "2026-12-24T01:02:03Z");
        assert!(c.split("\r\n").all(|l| l.len() <= 75 && !l.contains('\n')), "{c}");
        let whole = c.replace("\r\n ", "");
        assert!(whole.contains(&format!("SUMMARY:Order\\; cones\\, {long}\r\n")) && whole.contains("DTSTART;VALUE=DATE:20261228\r\nDTEND;VALUE=DATE:20261229") && whole.contains("DTSTAMP:20261224T010203Z") && whole.contains("URL:https://board.example.com/card/7"));
        assert_eq!((whole.matches("BEGIN:VEVENT").count(), whole.matches("DTSTART:2026").count()), (2, 1));
    }
}
