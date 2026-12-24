//! A backup every night: the boards as they are then, in a folder named for the day, and beside them
//! every attached file once (`files`), so each night only what is new is copied. Two weeks are kept.
//!
//! What this computer keeps sealed (second sign-in steps, the server's own keys) opens only on this
//! computer: brought back on another one, those are made again.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use board_store::notices::{self, Notice};
use board_store::{DB_FILE, FILES, Store, set, setting};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::web::App;
use crate::{sealed, write_whole};

const FOLDER: &str = "backup_folder";
const LAST: &str = "backup_last";
const TROUBLE: &str = "backup_trouble";
/// Since when backups fail, and when the owners were last told.
const SINCE: &str = "backup_trouble_since";
const TOLD: &str = "backup_told";
/// Which Staff Board this is, so that two that use the same folder leave each other's backups alone.
const WHO: &str = "installation";
const INSIDE: &str = "Staff Board backup";
const NOTE: &str = "backup.json";
const KEPT_NIGHTS: usize = 14;
/// The hour (local time) from which tonight's backup is due.
const FROM_HOUR: u32 = 1;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Note {
    pub version: String,
    pub made: String,
    /// Whose it is (none: made by version 0.1.0).
    #[serde(default)]
    pub of: String,
    pub people: i64,
    pub boards: i64,
    pub cards: i64,
    pub files: Vec<String>,
}

fn installation(store: &Store) -> Result<String> {
    if let Some(id) = store.read(|c| setting(c, WHO))? {
        return Ok(id);
    }
    let id = crate::random_name();
    store.change(|tx| set(tx, WHO, Some(&id)))?;
    Ok(id)
}

/// Whether what is in a file is still what its name says: its fingerprint.
pub fn whole(file: &Path, hash: &str) -> bool {
    let read = || -> std::io::Result<String> {
        let (mut h, mut f) = (Sha256::new(), std::fs::File::open(file)?);
        std::io::copy(&mut f, &mut h)?;
        Ok(hex::encode(h.finalize()))
    };
    read().is_ok_and(|h| h == hash)
}

/// Copy a file so that there is never half of it under its name.
fn bring(from: &Path, to: &Path) -> std::io::Result<()> {
    if let Some(dir) = to.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let part = to.with_extension("part");
    std::fs::copy(from, &part)?;
    std::fs::rename(&part, to)
}

fn folder(store: &Store) -> Result<PathBuf> {
    let chosen = store.read(|c| setting(c, FOLDER))?;
    Ok(chosen.map_or_else(|| store.dir().join("backup"), PathBuf::from).join(INSIDE))
}

/// Choose where backups go. It is tried out at once.
pub fn choose(store: &Store, typed: &str) -> Result<()> {
    let typed = typed.trim();
    if typed.is_empty() {
        return Ok(store.change(|tx| set(tx, FOLDER, None))?);
    }
    let dir = PathBuf::from(typed);
    if !dir.is_absolute() {
        bail!("Type the whole path of the folder, for example D:\\Backup");
    }
    let inside = dir.join(INSIDE);
    let tried = std::fs::create_dir_all(&inside).and_then(|()| std::fs::write(inside.join("try"), "x")).and_then(|()| std::fs::remove_file(inside.join("try")));
    tried.with_context(|| format!("Staff Board can't write in {}", dir.display()))?;
    Ok(store.change(|tx| set(tx, FOLDER, Some(typed)))?)
}

/// The backups in a folder, newest first.
fn nights(inside: &Path) -> Vec<(String, Note)> {
    let mut all: Vec<(String, Note)> = std::fs::read_dir(inside)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| Some((e.file_name().to_string_lossy().to_string(), serde_json::from_str(&std::fs::read_to_string(e.path().join(NOTE)).ok()?).ok()?)))
        .collect();
    all.sort_by(|a, b| b.0.cmp(&a.0));
    all
}

pub fn words(app: &App) -> Value {
    let inside = folder(&app.store).unwrap_or_default();
    let nights: Vec<Value> = nights(&inside).into_iter().map(|(n, m)| json!({"name": n, "made": m.made, "cards": m.cards, "files": m.files.len()})).collect();
    json!({"folder": app.setting(FOLDER), "usual": app.data_dir.join("backup").display().to_string(), "last": app.setting(LAST), "trouble": app.setting(TROUBLE), "nights": nights})
}

/// Make a backup now. What stands in its way is kept, for the page Settings.
pub fn nightly(store: &Store) -> Result<Note> {
    let made = make(store);
    let words = made.as_ref().err().map(|e| format!("{e:#}"));
    store.change(|tx| {
        if words.is_none() {
            set(tx, LAST, Some(&board_store::now()))?;
            set(tx, SINCE, None)?;
            set(tx, TOLD, None)?;
        } else if setting(tx, SINCE)?.is_none() {
            set(tx, SINCE, Some(&board_store::now()))?;
        }
        set(tx, TROUBLE, words.as_deref())
    })?;
    made
}

/// Tell the owners when backups have failed for more than a day and a half, and every third day after
/// that: a disk that was taken away is otherwise noticed when it is needed.
pub fn warn_owners(store: &Store) -> Result<()> {
    let hours = |key: &str| -> Result<Option<i64>> {
        let at = store.read(|c| setting(c, key))?.and_then(|t| chrono::DateTime::parse_from_rfc3339(&t).ok());
        Ok(at.map(|t| (chrono::Utc::now() - t.to_utc()).num_hours()))
    };
    if hours(SINCE)?.is_none_or(|h| h < 36) || hours(TOLD)?.is_some_and(|h| (0..72).contains(&h)) {
        return Ok(());
    }
    store.change(|tx| {
        set(tx, TOLD, Some(&board_store::now()))?;
        let why = setting(tx, TROUBLE)?.unwrap_or_default();
        for p in board_store::people::all(tx)?.iter().filter(|p| p.owner && p.active) {
            notices::tell(tx, p.id, &Notice { kind: "backup", card: None, board: None, actor: None, title: "The boards aren't being backed up", body: &format!("The last nights' backups failed: {why}."), link: "/settings/backup" })?;
        }
        Ok(())
    })?;
    Ok(())
}

fn make(store: &Store) -> Result<Note> {
    let (inside, of) = (folder(store)?, installation(store)?);
    let files_to = inside.join(FILES);
    std::fs::create_dir_all(&files_to).with_context(|| format!("the folder {} can't be used", inside.display()))?;
    let coming = inside.join(format!("coming {}", crate::random_name()));
    std::fs::create_dir_all(&coming)?;
    let made = (|| {
        store.copy_to(&coming.join(DB_FILE))?;
        // (Which files belong to it is read from the copy: what is added meanwhile is the next night's.)
        let copy = Store::open(&coming)?;
        let note = copy.read(|c| {
            let one = |sql: &str| c.query_row(sql, [], |r| r.get::<_, i64>(0));
            let files = c.prepare("SELECT DISTINCT hash FROM attachments WHERE hash IS NOT NULL ORDER BY 1")?.query_map([], |r| r.get(0))?.collect::<Result<Vec<String>, _>>()?;
            Ok(Note { version: crate::VERSION.into(), made: board_store::now(), of: of.clone(), people: one("SELECT COUNT(*) FROM people")?, boards: one("SELECT COUNT(*) FROM boards")?, cards: one("SELECT COUNT(*) FROM cards")?, files })
        })?;
        drop(copy);
        for end in ["-wal", "-shm"] {
            let _ = std::fs::remove_file(coming.join(format!("{DB_FILE}{end}")));
        }
        let _ = std::fs::remove_dir(coming.join(FILES));
        for h in &note.files {
            let (from, to) = (store.file(h), files_to.join(&h[..2]).join(h));
            let size = |p: &Path| std::fs::metadata(p).map(|m| m.len()).ok();
            if size(&to).is_some() && size(&to) == size(&from) {
                continue;
            }
            // (What is damaged on the server never takes the place of the good one in the backup: it
            // is mended from there.)
            if whole(&from, h) {
                bring(&from, &to)?;
            } else if whole(&to, h) {
                match bring(&to, &from) {
                    Ok(()) => tracing::warn!("a file on a card was missing or damaged on the server. It was brought back from the backup: {h}"),
                    Err(e) => tracing::error!("a file on a card is missing or damaged on the server, and can't be brought back from the backup ({e}): {h}"),
                }
            } else {
                tracing::warn!("a file on a card is missing or damaged on the server, so it isn't in the backup: {h}");
            }
        }
        let authority = store.dir().join("https").join("authority.json");
        if authority.is_file() {
            std::fs::copy(&authority, coming.join("authority.json"))?;
        }
        write_whole(&coming.join(NOTE), &serde_json::to_vec_pretty(&note)?)?;
        // (Two within one second: the later one is named a second later.)
        let at = chrono::Local::now();
        let free = (0..60).map(|s| inside.join((at + chrono::Duration::seconds(s)).format("%Y-%m-%d %H%M%S").to_string())).find(|p| !p.exists());
        std::fs::rename(&coming, free.context("there are too many backups of this minute")?)?;
        anyhow::Ok(note)
    })();
    if made.is_err() {
        let _ = std::fs::remove_dir_all(&coming);
        return made;
    }
    let usual = store.dir().join("backup").join(INSIDE);
    prune(&inside, &of, inside == usual)?;
    made
}

/// (Windows Security may still be looking at a file just written: a moment later it goes. What stays
/// all the same goes the next night.)
fn remove(night: &Path) {
    for wait in [50, 200, 500, 0] {
        match std::fs::remove_dir_all(night) {
            Ok(()) => return,
            Err(e) if wait == 0 => tracing::warn!("an old backup can't be removed yet: {e}"),
            Err(_) => std::thread::sleep(std::time::Duration::from_millis(wait)),
        }
    }
}

/// This Staff Board's own: one a day for two weeks (the day's last), and the files that no backup here
/// needs. Those of another Staff Board stay. `usual`: nobody else's are in this folder, so the ones
/// of version 0.1.0, which don't say whose they are, are its own.
fn prune(inside: &Path, of: &str, usual: bool) -> Result<()> {
    let old = |p: &Path| std::fs::metadata(p).and_then(|m| m.created()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|t| t > std::time::Duration::from_secs(86_400));
    let all = nights(inside);
    // (What a power cut left of one that was being made.)
    let mut unread = false;
    for e in std::fs::read_dir(inside)?.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        if name.starts_with("coming ") && old(&e.path()) {
            remove(&e.path());
        }
        unread |= name.starts_with(|c: char| c.is_ascii_digit()) && !all.iter().any(|(n, _)| *n == name);
    }
    let mut days = BTreeSet::new();
    let mut needed = BTreeSet::new();
    for (name, note) in all {
        let day = name.get(..10).unwrap_or(&name).to_string();
        if note.of != of && !(usual && note.of.is_empty()) {
            needed.extend(note.files);
        } else if days.contains(&day) || days.len() >= KEPT_NIGHTS {
            remove(&inside.join(&name));
        } else {
            days.insert(day);
            needed.extend(note.files);
        }
    }
    if unread {
        // A backup whose note can't be read may need any of them.
        return Ok(());
    }
    for part in std::fs::read_dir(inside.join(FILES))?.flatten() {
        for f in std::fs::read_dir(part.path()).into_iter().flatten().flatten() {
            // (Not one that was just put there, perhaps for a backup that another one is making.)
            if !needed.contains(f.file_name().to_string_lossy().as_ref()) && old(&f.path()) {
                let _ = std::fs::remove_file(f.path());
            }
        }
    }
    Ok(())
}

/// Tonight's backup when there is none yet; what failed is tried again after an hour.
pub fn when_due(store: &Store) -> Result<()> {
    use chrono::{DateTime, Duration, Local, Timelike};
    let now = Local::now();
    let last = store.read(|c| setting(c, LAST))?.and_then(|t| DateTime::parse_from_rfc3339(&t).ok());
    let done = last.is_some_and(|t| t.with_timezone(&Local).date_naive() == now.date_naive() || (Duration::zero()..Duration::hours(1)).contains(&now.signed_duration_since(t)));
    let failed_lately = {
        static TRIED: std::sync::Mutex<Option<std::time::Instant>> = std::sync::Mutex::new(None);
        let mut t = TRIED.lock().unwrap_or_else(|e| e.into_inner());
        let lately = t.is_some_and(|t| t.elapsed() < std::time::Duration::from_secs(3600));
        if !done && !lately && now.hour() >= FROM_HOUR {
            *t = Some(std::time::Instant::now());
        }
        lately
    };
    if done || failed_lately || now.hour() < FROM_HOUR {
        return Ok(());
    }
    let note = nightly(store)?;
    tracing::info!("tonight's backup is made: {} cards, {} files", note.cards, note.files.len());
    Ok(())
}

/// Uploads that were cut off when the program last stopped.
pub fn tidy(data_dir: &Path) {
    let _ = std::fs::remove_dir_all(data_dir.join("coming-in"));
}

// ----- bringing one back ---------------------------------------------------------------------------------------

/// The backups at a path someone typed: one night, or the folder around it.
pub fn look(from: &Path) -> Result<Vec<(PathBuf, Note)>> {
    if let Ok(text) = std::fs::read_to_string(from.join(NOTE)) {
        return Ok(vec![(from.to_path_buf(), serde_json::from_str(&text)?)]);
    }
    for inside in [from.to_path_buf(), from.join(INSIDE)] {
        let found = nights(&inside);
        if !found.is_empty() {
            return Ok(found.into_iter().map(|(n, m)| (inside.join(n), m)).collect());
        }
    }
    bail!("There is no backup of Staff Board in {}", from.display())
}

pub struct Restored {
    pub note: Note,
    /// Files the backup should have had.
    pub missing: usize,
    /// People whose second step was sealed on another computer.
    pub second_steps_lost: usize,
    pub aside: Option<PathBuf>,
}

/// Bring a night's backup back into `dir`. What is there now is moved aside, never deleted, and only
/// once the backup was copied, opened and found whole: when anything goes wrong before, nothing here
/// has changed.
pub fn restore(dir: &Path, night: &Path, replace: bool) -> Result<Restored> {
    let note: Note = serde_json::from_str(&std::fs::read_to_string(night.join(NOTE))?)?;
    let there = dir.join(DB_FILE).exists();
    if there && !replace {
        bail!("There are boards on this computer already. To bring the backup back in their place, add --replace: the boards that are here now are moved aside, not deleted");
    }
    std::fs::create_dir_all(dir)?;
    let coming = dir.join("coming-back");
    let _ = std::fs::remove_dir_all(&coming);
    std::fs::create_dir_all(&coming)?;
    let done = restore_by(dir, night, &coming, note);
    let _ = std::fs::remove_dir_all(&coming);
    done
}

/// Move these from one folder to another; when one can't be moved, the others go back.
fn move_all(names: &[String], from: &Path, to: &Path) -> Result<()> {
    let mut moved: Vec<&String> = Vec::new();
    for name in names.iter().filter(|n| from.join(n).exists()) {
        if let Err(e) = std::fs::rename(from.join(name), to.join(name)) {
            for back in moved {
                std::fs::rename(to.join(back), from.join(back)).with_context(|| format!("the boards that were here are now in {}", to.display()))?;
            }
            return Err(e).with_context(|| format!("{} can't be moved. Nothing was changed", from.join(name).display()));
        }
        moved.push(name);
    }
    Ok(())
}

fn restore_by(dir: &Path, night: &Path, coming: &Path, note: Note) -> Result<Restored> {
    std::fs::copy(night.join(DB_FILE), coming.join(DB_FILE)).context("the boards in this backup can't be copied. Nothing was changed")?;
    // (Opened first where nobody uses it: one that is damaged, or of a newer version, stops here.)
    let store = Store::open(coming).context("this backup can't be used. Nothing was changed")?;
    let whole_db: String = store.read(|c| Ok(c.query_row("PRAGMA integrity_check", [], |r| r.get(0))?)).context("this backup is damaged. Nothing was changed")?;
    if whole_db != "ok" {
        bail!("this backup is damaged ({whole_db}). Nothing was changed: try the one of another night");
    }
    let lost = store.change(|tx| {
        let all: Vec<(i64, String)> = tx.prepare("SELECT id, second_step FROM people WHERE second_step IS NOT NULL")?.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?;
        let lost: Vec<i64> = all.into_iter().filter(|(_, s)| sealed::unseal_text(sealed::SECOND_STEP, s).is_err()).map(|(id, _)| id).collect();
        for id in &lost {
            board_store::people::set_second_step(tx, *id, None, &[])?;
        }
        // Everyone signs in again, and nothing from back then is rung out now.
        tx.execute("DELETE FROM sessions", [])?;
        tx.execute("DELETE FROM deliveries", [])?;
        // It isn't the Staff Board that made this backup any more, which may still be at work: it makes
        // its own backups, in the usual place until another one is chosen.
        for key in [WHO, FOLDER, LAST, TROUBLE, SINCE, TOLD] {
            set(tx, key, None)?;
        }
        Ok(lost.len())
    })?;
    drop(store);
    let (files, mut missing) = (night.parent().unwrap_or(night).join(FILES), 0);
    for h in &note.files {
        let place = |d: &Path| d.join(&h[..2.min(h.len())]).join(h);
        let (from, to) = (place(&files), place(&dir.join(FILES)));
        if whole(&to, h) {
            continue;
        }
        match bring(&from, &to) {
            Ok(()) if whole(&to, h) => {}
            Err(e) if e.kind() == std::io::ErrorKind::StorageFull => return Err(e).context("this computer's disk is full. The boards here weren't changed"),
            _ => missing += 1,
        }
    }
    // Everything is here. Now it takes the place of what there was.
    let database: Vec<String> = ["", "-wal", "-shm"].iter().map(|end| format!("{DB_FILE}{end}")).collect();
    let mut aside = None;
    if dir.join(DB_FILE).exists() {
        // (A folder of its own each time, or the second one within a second would replace what the first kept.)
        let at = format!("before {}", chrono::Local::now().format("%Y-%m-%d %H%M%S"));
        let to = (1..).map(|n| dir.join(if n == 1 { at.clone() } else { format!("{at} {n}") })).find(|p| !p.exists()).context("a free name")?;
        std::fs::create_dir_all(&to)?;
        let names: Vec<String> = database.iter().cloned().chain(["https".to_string()]).collect();
        move_all(&names, dir, &to)?;
        if let Err(e) = move_all(&database, coming, dir) {
            move_all(&names, &to, dir)?;
            return Err(e);
        }
        aside = Some(to);
    } else {
        move_all(&database, coming, dir)?;
    }
    // The certificate the other computers trust, when it was made on this computer.
    let kept = std::fs::read_to_string(night.join("authority.json")).ok();
    if let Some(a) = kept.filter(|a| sealed::unseal_text(sealed::AUTHORITY, a.trim()).is_ok()) {
        std::fs::create_dir_all(dir.join("https"))?;
        write_whole(&dir.join("https").join("authority.json"), a.as_bytes())?;
    }
    Ok(Restored { note, missing, second_steps_lost: lost, aside })
}

#[cfg(test)]
mod tests {
    use super::*;
    use board_store::{boards, cards, people};

    #[test]
    fn a_backup_comes_back_whole_and_what_was_there_is_kept_aside() {
        let (data, out, new) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let s = Store::open(data.path()).unwrap();
        let hash = hex::encode(Sha256::digest("a plan"));
        std::fs::create_dir_all(s.file(&hash).parent().unwrap()).unwrap();
        std::fs::write(s.file(&hash), "a plan").unwrap();
        s.change(|tx| {
            let me = people::by_id(tx, people::add(tx, "aina", "Aina", "x", true, false)?)?.me();
            people::set_second_step(tx, me.id, Some("sealed elsewhere"), &[])?;
            let b = boards::create(tx, &me, "Yard", "rust", false, &["Now"])?;
            let l = boards::lists(tx, b, false)?[0]["id"].as_i64().unwrap();
            let k = cards::add(tx, &me, l, "Order cones", &json!({}))?;
            cards::attach(tx, &me, k, "plan.pdf", "application/pdf", 6, Some(&hash), None)
        })
        .unwrap();
        choose(&s, &out.path().display().to_string()).unwrap();
        assert!(choose(&s, "backup").is_err(), "a whole path");
        let note = nightly(&s).unwrap();
        assert_eq!((note.cards, note.files.len()), (1, 1));
        nightly(&s).unwrap();
        let found = look(out.path()).unwrap();
        assert_eq!(found.len(), 1, "one a day");
        let back = restore(new.path(), &found[0].0, false).unwrap();
        assert_eq!((back.missing, back.second_steps_lost, back.aside.is_none()), (0, 1, true));
        let r = Store::open(new.path()).unwrap();
        assert_eq!(std::fs::read_to_string(r.file(&hash)).unwrap(), "a plan");
        drop(r);
        assert!(restore(new.path(), &found[0].0, false).is_err(), "never over boards without being told");
        let again = restore(new.path(), &found[0].0, true).unwrap();
        assert!(again.aside.unwrap().join(DB_FILE).is_file());
        assert!(look(new.path()).is_err());

        // A copy that was brought back leaves the backups of the one that is still at work alone.
        let r = Store::open(new.path()).unwrap();
        assert!(r.read(|c| setting(c, FOLDER)).unwrap().is_none(), "it doesn't go on writing in the other one's folder");
        choose(&r, &out.path().display().to_string()).unwrap();
        nightly(&r).unwrap();
        nightly(&r).unwrap();
        assert_eq!(look(out.path()).unwrap().len(), 2, "one each");

        // A file that was damaged on the server is mended from the backup, and never the other way.
        let kept = out.path().join(INSIDE).join(FILES).join(&hash[..2]).join(&hash);
        std::fs::write(s.file(&hash), "").unwrap();
        nightly(&s).unwrap();
        assert_eq!((std::fs::read_to_string(&kept).unwrap(), std::fs::read_to_string(s.file(&hash)).unwrap()), ("a plan".into(), "a plan".into()));
        std::fs::write(r.file(&hash), "a flan").unwrap();
        drop(r);
        let night = look(out.path()).unwrap().remove(0).0;
        restore(new.path(), &night, true).unwrap();
        assert_eq!(std::fs::read_to_string(new.path().join(FILES).join(&hash[..2]).join(&hash)).unwrap(), "a plan");
    }

    #[test]
    fn a_backup_that_cannot_be_used_changes_nothing() {
        let (data, out) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let s = Store::open(data.path()).unwrap();
        s.change(|tx| people::add(tx, "aina", "Aina", "x", true, false)).unwrap();
        choose(&s, &out.path().display().to_string()).unwrap();
        nightly(&s).unwrap();
        drop(s);
        let night = look(out.path()).unwrap().remove(0).0;
        let good = std::fs::read(night.join(DB_FILE)).unwrap();
        let still = |why: &str| {
            assert!(restore(data.path(), &night, true).is_err(), "{why}");
            let s = Store::open(data.path()).unwrap();
            assert_eq!(s.read(people::all).unwrap().len(), 1, "{why}: the boards are still here");
            assert!(!data.path().join("coming-back").exists());
        };
        std::fs::remove_file(night.join(DB_FILE)).unwrap();
        still("without its boards");
        std::fs::write(night.join(DB_FILE), &good[..good.len() / 2]).unwrap();
        still("half of them");
        // (A version this program doesn't know: bytes 60 to 63 of the file.)
        let mut newer = good.clone();
        newer[60..64].copy_from_slice(&99u32.to_be_bytes());
        std::fs::write(night.join(DB_FILE), newer).unwrap();
        still("of a newer version");
        std::fs::write(night.join(DB_FILE), &good).unwrap();
        assert!(restore(data.path(), &night, true).unwrap().aside.is_some());
    }

    #[test]
    fn a_clock_that_was_wrong_stops_no_backup_and_owners_hear_when_they_fail() {
        let data = tempfile::tempdir().unwrap();
        let s = Store::open(data.path()).unwrap();
        let id = s.change(|tx| people::add(tx, "aina", "Aina", "x", true, false)).unwrap();
        let heard = || s.read(|c| notices::unread(c, id)).unwrap();
        let hours_ago = |key: &str, h: i64| s.change(|tx| set(tx, key, Some(&board_store::utc(chrono::Utc::now() - chrono::Duration::hours(h))))).unwrap();
        hours_ago(SINCE, 20);
        warn_owners(&s).unwrap();
        assert_eq!(heard(), 0, "one bad night isn't worth a message");
        hours_ago(SINCE, 40);
        warn_owners(&s).unwrap();
        warn_owners(&s).unwrap();
        assert_eq!(heard(), 1, "said once");
        hours_ago(TOLD, 80);
        warn_owners(&s).unwrap();
        assert_eq!(heard(), 2);
        nightly(&s).unwrap();
        assert!(s.read(|c| setting(c, SINCE)).unwrap().is_none());
    }
}
