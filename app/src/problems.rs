//! What went wrong, for the administrator's Settings › Problems page:
//! - errors and warnings from the log;
//! - crashes (a panic anywhere in the program), with where they happened;
//! - the Windows service having stopped without closing properly (found when it starts again);
//! - errors in pages, which core.js sends in.
//!
//! They are kept in problems.jsonl in the data folder, next to staff-board.log, one JSON line each;
//! past 512 KB the list moves to problems-previous.jsonl. Errors in pages, which any device in the
//! office can send, have files of their own (problems-pages.jsonl, at most 128 KB) and at most 100
//! places in the list, so they never push out the program's own. Only what the log itself says
//! goes in: never a document's contents, a password or a key. A "Something went wrong" page shows
//! a reference that is kept with its problem, so the administrator can find it.

use std::cell::{Cell, RefCell};
use std::fs::OpenOptions;
use std::future::Future;
use std::io::Write;
use std::net::IpAddr;
use std::panic::AssertUnwindSafe;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Mutex;
use std::task::{Context, Poll};
use std::time::{Duration, Instant};

use chrono::{SecondsFormat, Utc};
use rand::RngCore;
use serde::{Deserialize, Serialize};
use tracing::field::{Field, Visit};
use tracing::{Event, Level, Subscriber};
use tracing_subscriber::layer::{self, Layer};

pub const FILE: &str = "problems.jsonl";
pub const PREVIOUS: &str = "problems-previous.jsonl";
/// The log targets of crashes, of the service having stopped, and of page errors.
pub const CRASH: &str = "staff_board::crash";
pub const STOPPED: &str = "staff_board::stopped";
pub const PAGE: &str = "staff_board::page";
const MOST_BYTES: u64 = 512 * 1024;
const PAGES_FILE: &str = "problems-pages.jsonl";
const PAGES_PREVIOUS: &str = "problems-pages-previous.jsonl";
const MOST_PAGES_BYTES: u64 = 128 * 1024;
/// The most errors in pages listed.
const PAGES_LISTED: usize = 100;
/// The longest text kept for one problem.
const MOST_CHARS: usize = 2000;
/// The Windows service's mark that it is running (see [`started`]).
const RUNNING: &str = "staff-board.running";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Problem {
    /// When, in UTC (RFC 3339).
    pub at: String,
    /// "crash", "stopped", "error", "warning" or "page".
    pub kind: String,
    /// The part of the program it came from, or the page.
    pub place: String,
    pub text: String,
    /// The reference a "Something went wrong" page showed, if any.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub reference: String,
}

impl Problem {
    pub fn new(kind: &str, place: &str, text: &str, reference: &str) -> Self {
        Self { at: now(), kind: kind.into(), place: place.into(), text: cut(text), reference: reference.into() }
    }

    /// Worth telling the administrator about: not a warning.
    pub fn serious(&self) -> bool {
        matches!(self.kind.as_str(), "crash" | "stopped" | "error")
    }
}

pub fn now() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true)
}

fn cut(text: &str) -> String {
    let text = text.trim();
    match text.char_indices().nth(MOST_CHARS) {
        Some((i, _)) => format!("{}…", &text[..i]),
        None => text.to_string(),
    }
}

static WRITING: Mutex<()> = Mutex::new(());

/// The log file: `staff-board.log` in the folder, and the problems from it beside it.
pub const LOG: &str = "staff-board.log";
const LOG_PREVIOUS: &str = "staff-board-previous.log";
const MOST_LOG_BYTES: u64 = 2 << 20;
static LOG_FILE: Mutex<Option<(PathBuf, std::fs::File)>> = Mutex::new(None);

/// Write the log in `dir` from now on (the window and the service).
pub fn log_in(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    // Added to, so what happened before a restart is still there; past 2 MB it moves aside.
    let log = dir.join(LOG);
    if std::fs::metadata(&log).is_ok_and(|m| m.len() > MOST_LOG_BYTES) {
        let _ = std::fs::rename(&log, dir.join(LOG_PREVIOUS));
    }
    let file = OpenOptions::new().create(true).append(true).open(&log)?;
    *LOG_FILE.lock().unwrap_or_else(|e| e.into_inner()) = Some((dir.to_path_buf(), file));
    Ok(())
}

/// The log goes with the records: a window that starts with a log of its own goes on in the data
/// folder once it keeps the records itself, where Settings › Problems looks.
pub fn follow(data_dir: &Path) {
    if folder().is_some_and(|f| f != data_dir) {
        if let Err(e) = log_in(data_dir) {
            tracing::warn!("the log stays where it was: {e}");
        }
    }
}

fn folder() -> Option<PathBuf> {
    LOG_FILE.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|(dir, _)| dir.clone())
}

/// Where the log's lines go.
pub struct ToLog;

impl Write for ToLog {
    fn write(&mut self, line: &[u8]) -> std::io::Result<usize> {
        match LOG_FILE.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
            Some((_, f)) => f.write(line),
            None => Ok(line.len()),
        }
    }
    fn flush(&mut self) -> std::io::Result<()> {
        LOG_FILE.lock().unwrap_or_else(|e| e.into_inner()).as_mut().map_or(Ok(()), |(_, f)| f.flush())
    }
}

/// Add a problem to the list in `dir`.
pub fn write_to(dir: &Path, p: &Problem) {
    let _held = WRITING.lock().unwrap_or_else(|e| e.into_inner());
    let _ = std::fs::create_dir_all(dir);
    let (file, previous, most) = if p.kind == "page" { (PAGES_FILE, PAGES_PREVIOUS, MOST_PAGES_BYTES) } else { (FILE, PREVIOUS, MOST_BYTES) };
    let path = dir.join(file);
    if std::fs::metadata(&path).is_ok_and(|m| m.len() > most) {
        let _ = std::fs::rename(&path, dir.join(previous));
    }
    let Ok(line) = serde_json::to_string(p) else { return };
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(&path) {
        let _ = writeln!(f, "{line}");
    }
}

/// The problems kept in `dir`, newest first (at most `most`).
pub fn list(dir: &Path, most: usize) -> Vec<Problem> {
    let _held = WRITING.lock().unwrap_or_else(|e| e.into_inner());
    // Newest first, as written.
    let kept = |names: [&str; 2]| -> Vec<Problem> {
        let mut all = Vec::new();
        for name in names {
            if let Ok(text) = std::fs::read_to_string(dir.join(name)) {
                all.extend(text.lines().filter_map(|l| serde_json::from_str::<Problem>(l).ok()));
            }
        }
        all.reverse();
        all
    };
    let mut all = kept([PREVIOUS, FILE]);
    all.extend(kept([PAGES_PREVIOUS, PAGES_FILE]).into_iter().take(PAGES_LISTED));
    all.sort_by(|a, b| b.at.cmp(&a.at));
    all.truncate(most);
    all
}

/// Forget the problems kept in `dir` (the log itself is kept).
pub fn clear(dir: &Path) -> std::io::Result<()> {
    let _held = WRITING.lock().unwrap_or_else(|e| e.into_inner());
    for name in [FILE, PREVIOUS, PAGES_FILE, PAGES_PREVIOUS] {
        match std::fs::remove_file(dir.join(name)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
    }
    Ok(())
}

/// A short reference for a "Something went wrong" page, kept with its problem: six letters and
/// digits that can't be mistaken for each other.
pub fn new_reference() -> String {
    const LETTERS: &[u8; 32] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
    let mut bytes = [0u8; 6];
    rand::rngs::OsRng.fill_bytes(&mut bytes);
    bytes.iter().map(|b| LETTERS[usize::from(*b) % LETTERS.len()] as char).collect()
}

// ----- from the log ----------------------------------------------------------------------------

/// Warnings and errors from the log, as problems (page errors are kept by their own handler).
pub struct FromLog;

impl<S: Subscriber> Layer<S> for FromLog {
    fn on_event(&self, event: &Event<'_>, _: layer::Context<'_, S>) {
        let level = *event.metadata().level();
        let target = event.metadata().target();
        if !(level == Level::ERROR || level == Level::WARN) || target == PAGE {
            return;
        }
        let Some(dir) = folder() else { return };
        let mut f = Fields::default();
        event.record(&mut f);
        let kind = match target {
            CRASH => "crash",
            STOPPED => "stopped",
            _ if level == Level::ERROR => "error",
            _ => "warning",
        };
        let mut text = f.message;
        for x in f.extra {
            text.push_str("; ");
            text.push_str(&x);
        }
        let place = target.strip_prefix("staff_board::").unwrap_or(target);
        write_to(&dir, &Problem::new(kind, place, &text, &f.reference));
    }
}

#[derive(Default)]
struct Fields {
    message: String,
    reference: String,
    extra: Vec<String>,
}

impl Fields {
    fn put(&mut self, name: &str, value: String) {
        match name {
            "message" => self.message = value,
            "reference" => self.reference = value,
            _ => self.extra.push(format!("{name}: {value}")),
        }
    }
}

impl Visit for Fields {
    fn record_str(&mut self, field: &Field, value: &str) {
        self.put(field.name(), value.to_string());
    }

    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        self.put(field.name(), format!("{value:?}"));
    }
}

// ----- crashes ---------------------------------------------------------------------------------

thread_local! {
    /// Set while a page's handler runs (see [`Caught`]): its crash is logged with the page.
    static CATCHING: Cell<bool> = const { Cell::new(false) };
    static CAUGHT: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// Crashes (a panic anywhere in the program) go in the log and the problems list, with where
/// they happened. A page's own crash is logged where it is caught, with the page and a reference.
pub fn catch_crashes() {
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let what = info
            .payload()
            .downcast_ref::<&str>()
            .map(|s| (*s).to_string())
            .or_else(|| info.payload().downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "no message".into());
        let at = info.location().map(|l| format!(" (at {}:{})", l.file(), l.line())).unwrap_or_default();
        let text = format!("{what}{at}");
        if CATCHING.with(Cell::get) {
            CAUGHT.with(|c| *c.borrow_mut() = Some(text));
        } else {
            let thread = std::thread::current().name().map(str::to_string).unwrap_or_else(|| "a background task".into());
            tracing::error!(target: CRASH, "{text}, in {thread}");
        }
        before(info);
    }));
}

/// A page's handler, with a crash in it caught: it then ends with `None`, and [`take_crash`]
/// says what happened. (After a crash the handler is dropped, never run again.)
pub struct Caught<F>(pub Pin<Box<F>>);

impl<F: Future> Future for Caught<F> {
    type Output = Option<F::Output>;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let inner = self.0.as_mut();
        CATCHING.with(|c| c.set(true));
        let polled = std::panic::catch_unwind(AssertUnwindSafe(move || inner.poll(cx)));
        CATCHING.with(|c| c.set(false));
        match polled {
            Ok(Poll::Ready(v)) => Poll::Ready(Some(v)),
            Ok(Poll::Pending) => Poll::Pending,
            Err(_) => Poll::Ready(None),
        }
    }
}

/// What the crash [`Caught`] just caught on this thread was.
pub fn take_crash() -> String {
    CAUGHT.with(|c| c.borrow_mut().take()).unwrap_or_else(|| "a crash".into())
}

// ----- the Windows service stopping without closing properly ------------------------------------

/// The Windows service started in `dir`: it leaves a mark there until [`closed`]. A mark found
/// at start means the last run ended without closing properly: a crash or Task Manager (Windows
/// then starts the service again), or the computer losing power.
pub fn started(dir: &Path) {
    let mark = dir.join(RUNNING);
    let since = std::fs::read_to_string(&mark)
        .ok()
        .and_then(|t| chrono::DateTime::parse_from_rfc3339(t.lines().next()?.trim()).ok())
        .map(|t| t.with_timezone(&Utc));
    if let Some(since) = since {
        let when = since.with_timezone(&chrono::Local).format("%d/%m/%Y %H:%M");
        if computer_restarted_since(since) {
            tracing::warn!(
                target: STOPPED,
                "The computer was switched off or restarted without Staff Board closing properly (a power cut?). It had been running since {when}."
            );
        } else {
            tracing::error!(
                target: STOPPED,
                "Staff Board stopped without closing properly: it may have crashed, or been ended in Task Manager. Windows started it again. It had been running since {when}."
            );
        }
    }
    let _ = std::fs::write(&mark, format!("{}\n", now()));
}

/// The Windows service closed properly (see [`started`]).
pub fn closed(dir: &Path) {
    let _ = std::fs::remove_file(dir.join(RUNNING));
}

/// Whether Windows itself has started since `t`.
#[cfg(windows)]
fn computer_restarted_since(t: chrono::DateTime<Utc>) -> bool {
    // SAFETY: a plain Win32 call without arguments.
    let up = unsafe { windows_sys::Win32::System::SystemInformation::GetTickCount64() };
    let up = chrono::Duration::milliseconds(i64::try_from(up).unwrap_or(i64::MAX / 4).min(100 * 365 * 86_400_000));
    t < Utc::now() - up
}

#[cfg(not(windows))]
fn computer_restarted_since(_: chrono::DateTime<Utc>) -> bool {
    false
}

// ----- errors in pages -------------------------------------------------------------------------

/// The errors in pages kept in the last ten minutes, so a page stuck in a loop, or a device that
/// sends them on purpose, can't fill the list: the same one once, at most 10 from one device and
/// 30 in all. (Nothing else is remembered of what is sent.)
#[derive(Default)]
pub struct PageErrors {
    kept: Mutex<Vec<(Instant, Option<IpAddr>, String)>>,
}

impl PageErrors {
    /// Whether to keep the error `what` (its page and message) that the device at `from` sent.
    pub fn keep(&self, from: Option<IpAddr>, what: &str) -> bool {
        let mut kept = self.kept.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        kept.retain(|(at, ..)| now.duration_since(*at) < Duration::from_secs(600));
        if kept.len() >= 30 || kept.iter().filter(|(_, ip, _)| *ip == from).count() >= 10 || kept.iter().any(|(.., w)| w == what) {
            return false;
        }
        kept.push((now, from, what.to_string()));
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder() -> PathBuf {
        let dir = std::env::temp_dir().join("staff-board-tests").join(crate::random_name());
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn problems_are_listed_newest_first_and_cleared() {
        let dir = folder();
        assert!(list(&dir, 10).is_empty());
        write_to(&dir, &Problem::new("error", "web", "first", "ABC234"));
        write_to(&dir, &Problem::new("warning", "cloud", "second", ""));
        let l = list(&dir, 10);
        assert_eq!(l.iter().map(|p| p.text.as_str()).collect::<Vec<_>>(), ["second", "first"]);
        assert_eq!(l[1].reference, "ABC234");
        assert!(l[1].serious() && !l[0].serious());
        assert_eq!(list(&dir, 1).len(), 1);
        clear(&dir).unwrap();
        assert!(list(&dir, 10).is_empty());
        clear(&dir).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn errors_in_pages_never_push_out_the_programs_own() {
        let dir = folder();
        let at = |kind: &str, text: &str, at: &str| Problem { at: at.into(), ..Problem::new(kind, "x", text, "") };
        write_to(&dir, &at("crash", "the crash", "2026-12-02T08:00:00Z"));
        for n in 0..3000 {
            write_to(&dir, &at("page", &format!("{n} {}", "x".repeat(300)), "2026-12-03T08:00:00Z"));
        }
        write_to(&dir, &at("error", "the error", "2026-12-04T08:00:00Z"));
        let l = list(&dir, 500);
        assert_eq!(l.len(), 102, "100 errors in pages");
        assert_eq!((l[0].text.as_str(), l[101].text.as_str()), ("the error", "the crash"));
        assert!(l[1].text.starts_with("2999 ") && l[2].text.starts_with("2998 "), "newest first");
        let size: u64 = [PAGES_FILE, PAGES_PREVIOUS].iter().map(|f| std::fs::metadata(dir.join(f)).unwrap().len()).sum();
        assert!(size < 2 * MOST_PAGES_BYTES + 2000, "{size}");
        clear(&dir).unwrap();
        assert!(list(&dir, 500).is_empty() && std::fs::read_dir(&dir).unwrap().next().is_none());

        let errors = PageErrors::default();
        let device = |n: u8| Some(IpAddr::from([192, 168, 1, n]));
        assert!(errors.keep(device(9), "a"));
        assert!(!errors.keep(device(8), "a"), "the same one once");
        let kept = |n: u8| (0..1000).filter(|i| errors.keep(device(n), &format!("{n} {i}"))).count();
        assert_eq!((kept(9), kept(8), kept(7), kept(6)), (9, 10, 10, 0), "10 from one device, 30 in all");
        assert_eq!(errors.kept.lock().unwrap().len(), 30);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_long_text_is_cut_and_references_are_plain() {
        let p = Problem::new("error", "web", &"é".repeat(MOST_CHARS + 50), "");
        assert_eq!(p.text.chars().count(), MOST_CHARS + 1);
        let r = new_reference();
        assert_eq!(r.len(), 6);
        assert!(r.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit()) && !r.contains(['0', 'O', '1', 'I']));
    }

    #[test]
    fn a_crash_in_a_page_is_caught_with_what_happened() {
        catch_crashes();
        let rt = tokio::runtime::Builder::new_current_thread().build().unwrap();
        let fine = rt.block_on(Caught(Box::pin(async { 7 })));
        assert_eq!(fine, Some(7));
        let crashed = rt.block_on(Caught(Box::pin(async {
            if fine.is_some() {
                panic!("the test's crash");
            }
            7
        })));
        assert_eq!(crashed, None);
        assert!(take_crash().starts_with("the test's crash (at "));
        assert_eq!(take_crash(), "a crash", "taken once");
    }

    #[test]
    fn the_service_finds_its_mark_when_it_did_not_close_properly() {
        let dir = folder();
        started(&dir);
        assert!(dir.join(RUNNING).exists());
        closed(&dir);
        assert!(!dir.join(RUNNING).exists());
        // A mark from before the computer last started: switched off, not a crash.
        std::fs::write(dir.join(RUNNING), "2000-01-01T00:00:00Z\n").unwrap();
        assert!(computer_restarted_since(chrono::DateTime::parse_from_rfc3339("2000-01-01T00:00:00Z").unwrap().with_timezone(&Utc)));
        assert!(!computer_restarted_since(Utc::now()));
        started(&dir);
        let again = std::fs::read_to_string(dir.join(RUNNING)).unwrap();
        assert!(!again.starts_with("2000"), "a new mark for this run");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
