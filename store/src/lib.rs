//! Staff Board's database and its rules: who may see and change which board, and who is told.
//! One SQLite file. It knows nothing of the web.
//!
//! Everything that changes goes through [`Store::change`]: one transaction, and afterwards the
//! program is told which boards changed and who has news ([`After`]), so open windows and phones
//! hear of it at once.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

pub use rusqlite::Connection;
use rusqlite::{OpenFlags, OptionalExtension, params};

pub mod ai;
pub mod boards;
pub mod cards;
pub mod import;
pub mod notices;
pub mod people;
pub mod reminders;
pub mod repeats;
pub mod security;

pub const DB_FILE: &str = "staff-board.db";
pub const FILES: &str = "files";

/// The tables, one step for each release that changed them.
const STEPS: &[&str] = &[include_str!("schema.sql"), include_str!("step2.sql")];

#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// Said to the person as it is.
    #[error("{0}")]
    No(String),
    #[error("{0}")]
    NotAllowed(String),
    #[error("That isn't here any more.")]
    Gone,
    /// Someone else changed it since this person read it.
    #[error("{0}")]
    Stale(String),
    #[error("the database: {0}")]
    Sql(#[from] rusqlite::Error),
    #[error("the database holds something unreadable: {0}")]
    Json(#[from] serde_json::Error),
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

pub fn no<T>(words: impl Into<String>) -> Result<T> {
    Err(Error::No(words.into()))
}

/// Now, in UTC, to the second.
pub fn now() -> String {
    chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string()
}

pub fn utc(t: chrono::DateTime<chrono::Utc>) -> String {
    t.format("%Y-%m-%dT%H:%M:%SZ").to_string()
}

/// How a change came in, kept with it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Via {
    Person,
    Assistant,
    Import,
}

impl Via {
    pub fn word(&self) -> &'static str {
        match self {
            Via::Person => "person",
            Via::Assistant => "assistant",
            Via::Import => "import",
        }
    }
}

/// Whoever asks.
#[derive(Debug, Clone)]
pub struct Me {
    pub id: i64,
    pub username: String,
    pub name: String,
    pub owner: bool,
    pub via: Via,
}

/// What a change touched, told after it is safely kept.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct After {
    pub boards: BTreeSet<i64>,
    pub people: BTreeSet<i64>,
}

/// A change under way.
pub struct Tx<'a> {
    c: &'a Connection,
    after: RefCell<After>,
}

impl Deref for Tx<'_> {
    type Target = Connection;
    fn deref(&self) -> &Connection {
        self.c
    }
}

impl Tx<'_> {
    pub fn touched(&self, board: i64) {
        self.after.borrow_mut().boards.insert(board);
    }
    pub fn news_for(&self, person: i64) {
        self.after.borrow_mut().people.insert(person);
    }
}

type Hook = Box<dyn Fn(After) + Send + Sync>;

pub struct Store {
    dir: PathBuf,
    writer: Mutex<Connection>,
    readers: Mutex<Vec<Connection>>,
    after: OnceLock<Hook>,
}

fn ready(c: &Connection) -> Result<()> {
    c.busy_timeout(Duration::from_secs(10))?;
    c.execute_batch("PRAGMA foreign_keys = ON; PRAGMA synchronous = NORMAL; PRAGMA temp_store = MEMORY;")?;
    c.set_prepared_statement_cache_capacity(200);
    Ok(())
}

impl Store {
    pub fn open(dir: &Path) -> Result<Self> {
        std::fs::create_dir_all(dir.join(FILES)).map_err(|e| Error::No(format!("{} can't be used: {e}", dir.display())))?;
        let c = Connection::open(dir.join(DB_FILE))?;
        ready(&c)?;
        c.pragma_update(None, "journal_mode", "WAL")?;
        let had = c.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))? as usize;
        if had > STEPS.len() {
            return no("These boards were made by a newer Staff Board. Update the program on this computer.");
        }
        for (n, step) in STEPS.iter().enumerate().skip(had) {
            // (What was here before a new version changes it stays beside it, once.)
            let before = dir.join(format!("before version {}.db", n + 1));
            if n > 0 && !before.exists() {
                c.execute("VACUUM INTO ?1", [before.to_string_lossy()])?;
            }
            c.execute_batch(&format!("BEGIN IMMEDIATE;\n{step}\nPRAGMA user_version = {};\nCOMMIT;", n + 1))?;
        }
        Ok(Self { dir: dir.to_path_buf(), writer: Mutex::new(c), readers: Mutex::default(), after: OnceLock::new() })
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Where the content of attachments is kept, each under the fingerprint of what is in it.
    pub fn file(&self, hash: &str) -> PathBuf {
        self.dir.join(FILES).join(&hash[..2.min(hash.len())]).join(hash)
    }

    /// What to do after each change. Set once, by the program.
    pub fn when_changed(&self, f: impl Fn(After) + Send + Sync + 'static) {
        let _ = self.after.set(Box::new(f));
    }

    pub fn read<T>(&self, f: impl FnOnce(&Connection) -> Result<T>) -> Result<T> {
        let kept = self.readers.lock().unwrap_or_else(|e| e.into_inner()).pop();
        let c = match kept {
            Some(c) => c,
            None => {
                let c = Connection::open_with_flags(self.dir.join(DB_FILE), OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX)?;
                ready(&c)?;
                c
            }
        };
        // (One picture of the boards, also when several questions are asked.)
        c.execute_batch("BEGIN")?;
        let out = f(&c);
        c.execute_batch("COMMIT")?;
        let mut pool = self.readers.lock().unwrap_or_else(|e| e.into_inner());
        if pool.len() < 8 {
            pool.push(c);
        }
        out
    }

    pub fn change<T>(&self, f: impl FnOnce(&Tx) -> Result<T>) -> Result<T> {
        let (out, after) = {
            let mut c = self.writer.lock().unwrap_or_else(|e| e.into_inner());
            let t = c.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            let tx = Tx { c: &t, after: RefCell::default() };
            let out = f(&tx)?;
            let after = tx.after.take();
            t.commit()?;
            (out, after)
        };
        if after != After::default()
            && let Some(hook) = self.after.get()
        {
            hook(after);
        }
        Ok(out)
    }

    /// A whole copy of the database while it is in use.
    pub fn copy_to(&self, file: &Path) -> Result<()> {
        let c = self.writer.lock().unwrap_or_else(|e| e.into_inner());
        c.execute("VACUUM INTO ?1", [file.to_string_lossy()])?;
        Ok(())
    }
}

// ----- settings ----------------------------------------------------------------------------------------

pub fn setting(c: &Connection, key: &str) -> Result<Option<String>> {
    Ok(c.prepare_cached("SELECT value FROM settings WHERE key = ?1")?.query_row([key], |r| r.get(0)).optional()?)
}

pub fn set(tx: &Tx, key: &str, value: Option<&str>) -> Result<()> {
    match value {
        Some(v) => tx.execute("INSERT INTO settings (key, value) VALUES (?1, ?2) ON CONFLICT (key) DO UPDATE SET value = ?2", params![key, v])?,
        None => tx.execute("DELETE FROM settings WHERE key = ?1", [key])?,
    };
    Ok(())
}

/// What someone typed: trimmed, on one line, not empty and not endless.
pub fn line(typed: &str, what: &str, most: usize) -> Result<String> {
    let t = typed.split_whitespace().collect::<Vec<_>>().join(" ");
    match t.chars().count() {
        0 => no(format!("Type {what}.")),
        n if n > most => no(format!("{what} is too long: {most} characters at most.").replacen("a ", "A ", 1)),
        _ => Ok(t),
    }
}

/// A position between two neighbours. `None` when they are so close that the row must be spread out.
pub(crate) fn between(before: Option<f64>, after: Option<f64>) -> Option<f64> {
    match (before, after) {
        (None, None) => Some(1024.0),
        (Some(b), None) => Some(b + 1024.0),
        (None, Some(a)) => Some(a - 1024.0),
        (Some(b), Some(a)) if a - b > 0.000_1 => Some((a + b) / 2.0),
        _ => None,
    }
}

pub(crate) fn log(tx: &Tx, me: &Me, board: Option<i64>, card: Option<i64>, what: &str, words: &str) -> Result<()> {
    tx.prepare_cached("INSERT INTO activity (board, card, person, via, what, words, at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)")?.execute(params![
        board,
        card,
        (me.id > 0).then_some(me.id),
        me.via.word(),
        what,
        words,
        now()
    ])?;
    if let Some(b) = board {
        tx.touched(b);
    }
    Ok(())
}
