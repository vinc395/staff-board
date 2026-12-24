//! What this computer keeps for itself, in this Windows user's own folder: which main copy its
//! window works with, and the key of its AI assistant. Nothing of the office's records.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::tls::Office;
use crate::{sealed, server, tls, write_whole};

/// The start of every AI assistant's key.
pub const KEY_START: &str = "sb-ai-";
/// The demonstration's own port.
pub const DEMO_PORT: u16 = 8780;

/// This Windows user's folder of Staff Board. (`STAFF_BOARD_LOCAL` is another one, for tests.)
pub fn local_dir() -> Result<PathBuf> {
    if let Some(d) = std::env::var_os("STAFF_BOARD_LOCAL").filter(|d| !d.is_empty()) {
        return Ok(PathBuf::from(d));
    }
    Ok(dirs::data_local_dir().context("this Windows user has no folder for programs' data")?.join(crate::APP_NAME))
}

/// Where the records are that this computer works with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Place {
    /// On this computer: the main copy, or the demonstration.
    Here(u16),
    /// On the office's main copy.
    Main(Office),
}

impl Place {
    /// What a key belongs to: a key for one main copy is never sent to another.
    fn belongs_to(&self) -> String {
        match self {
            Place::Here(port) => format!("here:{port}"),
            Place::Main(o) => format!("main:{}", o.authority.trim()),
        }
    }

    pub fn origin(&self) -> String {
        match self {
            Place::Here(port) => format!("http://127.0.0.1:{port}"),
            Place::Main(o) => o.origin(),
        }
    }

    pub fn demo(&self) -> bool {
        *self == Place::Here(DEMO_PORT)
    }
}

const OFFICE: &str = "office.json";

/// What this Windows user chose: the boards on this computer, or those of a main copy.
#[derive(Deserialize)]
#[serde(untagged)]
enum Chosen {
    Here { here: bool },
    Main(Office),
}

/// The main copy this computer uses, when the records are not on it: this Windows user's choice,
/// or the one the installer was given for everyone.
pub fn main_copy(dir: &Path) -> Option<Office> {
    let own = dir.join(OFFICE);
    match std::fs::read_to_string(&own).ok().and_then(|t| serde_json::from_str(&t).ok()) {
        Some(Chosen::Here { here: true }) => None,
        Some(Chosen::Main(_)) if became_main_copy_since(&own) => None,
        Some(Chosen::Main(o)) => Some(o),
        _ => serde_json::from_str(&std::fs::read_to_string(for_everyone()?).ok()?).ok(),
    }
}

/// Staff Board was installed as the main copy on this very computer after another one was chosen.
fn became_main_copy_since(chosen: &Path) -> bool {
    #[cfg(windows)]
    if std::env::var_os("STAFF_BOARD_LOCAL").is_none() && !cfg!(test) {
        let made = |s: crate::winservice::Installed| std::fs::metadata(s.how.data_dir).ok()?.created().ok();
        let chosen = std::fs::metadata(chosen).and_then(|m| m.modified()).ok();
        return service().and_then(made).is_some_and(|m| chosen.is_some_and(|c| m > c));
    }
    let _ = chosen;
    false
}

/// Beside the program, where only an administrator can write. (Never when testing with another
/// folder.)
fn for_everyone() -> Option<PathBuf> {
    if std::env::var_os("STAFF_BOARD_LOCAL").is_some() || cfg!(test) {
        return None;
    }
    Some(std::env::current_exe().ok()?.with_file_name("main-copy.json"))
}

pub fn use_for_everyone(office: &Office) -> Result<()> {
    let file = std::env::current_exe()?.with_file_name("main-copy.json");
    write_whole(&file, &serde_json::to_vec_pretty(office)?).with_context(|| format!("writing {}", file.display()))
}

/// The main copy at a typed address, when its connection code fits.
pub async fn meet(address: &str, code: &str) -> Result<Office> {
    let (host, port) = tls::typed_address(address, server::HTTPS_PORT).context("Type the main copy's address, for example 192.168.1.20")?;
    tls::first_contact(&host, port, code).await
}

pub fn use_main_copy(dir: &Path, office: &Office) -> Result<()> {
    std::fs::create_dir_all(dir)?;
    write_whole(&dir.join(OFFICE), &serde_json::to_vec_pretty(office)?)
}

/// The boards are kept on this computer from now on, whatever was chosen before.
pub fn stay_here(dir: &Path) -> Result<()> {
    std::fs::create_dir_all(dir)?;
    write_whole(&dir.join(OFFICE), b"{\"here\": true}")
}

/// Where the AI assistant on this computer asks.
pub fn place(dir: &Path, demo: bool) -> Place {
    match main_copy(dir) {
        _ if demo => Place::Here(DEMO_PORT),
        Some(o) => Place::Main(o),
        None => Place::Here(server_port()),
    }
}

/// In a trial (`STAFF_BOARD_LOCAL`): the port of its own server.
pub fn trial_port() -> Option<u16> {
    std::env::var_os("STAFF_BOARD_LOCAL")?;
    std::env::var("STAFF_BOARD_PORT").ok()?.parse().ok()
}

/// The Windows service with this computer's boards, if there is one. A program that was given another
/// folder (a trial) is apart from it, and never opens those boards.
#[cfg(windows)]
pub fn service() -> Option<crate::winservice::Installed> {
    if std::env::var_os("STAFF_BOARD_LOCAL").is_some_and(|d| !d.is_empty()) {
        return None;
    }
    crate::winservice::installed()
}

/// The main copy's port on this computer: its Windows service's, or the usual one.
pub fn server_port() -> u16 {
    if let Some(p) = trial_port() {
        return p;
    }
    #[cfg(windows)]
    if let Some(s) = service() {
        return s.how.port;
    }
    server::PORT
}

// ----- the AI assistant's key --------------------------------------------------------------------------

#[derive(Serialize, Deserialize)]
struct KeyKept {
    of: String,
    key: String,
    since: String,
}

fn key_file(dir: &Path, place: &Place) -> PathBuf {
    dir.join(if place.demo() { "ai-demo.json" } else { "ai.json" })
}

/// A new key: 256 random bits, as 43 letters, digits, dashes and underscores.
pub fn new_key() -> String {
    use base64::Engine;
    use rand::RngCore;
    let mut b = [0u8; 32];
    rand::rngs::OsRng.fill_bytes(&mut b);
    format!("{KEY_START}{}", base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(b))
}

/// Whether this can be a key at all: what [`new_key`] makes.
pub fn is_key(key: &str) -> bool {
    key.strip_prefix(KEY_START).is_some_and(|k| k.len() == 43 && k.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_')))
}

/// Keep the key for the AI assistant on this computer, sealed for this Windows user.
pub fn keep_key(dir: &Path, place: &Place, key: &str) -> Result<()> {
    if !is_key(key) {
        bail!("That isn't a key of Staff Board. Copy the whole line from the page Settings, AI assistant.");
    }
    std::fs::create_dir_all(dir)?;
    let kept = KeyKept { of: place.belongs_to(), key: sealed::seal_text(sealed::AI_KEY, key)?, since: board_store::now() };
    write_whole(&key_file(dir, place), &serde_json::to_vec_pretty(&kept)?)
}

/// This computer's key for `place`, if it has one.
pub fn key(dir: &Path, place: &Place) -> Option<String> {
    let kept: KeyKept = serde_json::from_str(&std::fs::read_to_string(key_file(dir, place)).ok()?).ok()?;
    if kept.of != place.belongs_to() {
        return None;
    }
    sealed::unseal_text(sealed::AI_KEY, &kept.key).ok()
}

// ----- the assistant app's own settings -----------------------------------------------------------------

/// What an AI app calls this server, and how it starts it.
pub fn server_name(place: &Place) -> &'static str {
    if place.demo() { "staff-board-demo" } else { "staff-board" }
}

/// The program an AI app starts: the one without a console window.
pub fn program() -> PathBuf {
    let me = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("staff-board.exe"));
    let window = me.with_file_name(if cfg!(windows) { "staff-board.exe" } else { "staff-board" });
    if window.is_file() { window } else { me }
}

fn arguments(place: &Place) -> Vec<&'static str> {
    if place.demo() { vec!["mcp", "--demo"] } else { vec!["mcp"] }
}

/// For Claude Desktop's settings file, by hand.
pub fn desktop_text(place: &Place) -> String {
    let entry = json!({"mcpServers": {server_name(place): {"command": program().display().to_string(), "args": arguments(place)}}});
    serde_json::to_string_pretty(&entry).unwrap_or_default()
}

/// For Claude Code, or another app that takes a command.
pub fn code_command(place: &Place) -> String {
    format!("claude mcp add --scope user {} -- \"{}\" {}", server_name(place), program().display(), arguments(place).join(" "))
}

const CLAUDE_FILE: &str = "claude_desktop_config.json";

/// Where Claude Desktop keeps its settings on this computer: the usual folder, and the one of the
/// version from Microsoft's installer packages. Only folders that exist: where there is none, the
/// app isn't installed. (When testing with another folder: only a `Claude` in there, so a trial
/// never touches the real one.)
fn claude_folders() -> Vec<PathBuf> {
    if let Some(d) = std::env::var_os("STAFF_BOARD_LOCAL") {
        return Some(PathBuf::from(d).join("Claude")).into_iter().filter(|d| d.is_dir()).collect();
    }
    let mut all = Vec::new();
    if let Some(local) = dirs::data_local_dir() {
        for e in std::fs::read_dir(local.join("Packages")).into_iter().flatten().flatten() {
            if e.file_name().to_string_lossy().to_lowercase().starts_with("claude_") {
                all.push(e.path().join(r"LocalCache\Roaming\Claude"));
            }
        }
    }
    all.extend(dirs::config_dir().map(|d| d.join("Claude")));
    all.retain(|d| d.is_dir());
    all
}

/// Add this server to one settings file, and leave everything else in it as it is. The file as it
/// was is kept beside it.
fn add_to(file: &Path, place: &Place) -> Result<()> {
    let text = match std::fs::read_to_string(file) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e).with_context(|| format!("reading {}", file.display())),
    };
    let mut all: Value = match text.trim_start_matches('\u{feff}').trim() {
        "" => json!({}),
        t => serde_json::from_str(t).with_context(|| format!("{} isn't written as it should be, so it wasn't touched", file.display()))?,
    };
    let entry = json!({"command": program().display().to_string(), "args": arguments(place)});
    let Some(settings) = all.as_object_mut() else { bail!("{} isn't written as it should be, so it wasn't touched", file.display()) };
    let servers = settings.entry("mcpServers").or_insert_with(|| json!({}));
    let Some(servers) = servers.as_object_mut() else { bail!("{} isn't written as it should be, so it wasn't touched", file.display()) };
    if servers.get(server_name(place)) == Some(&entry) {
        return Ok(());
    }
    servers.insert(server_name(place).into(), entry);
    if !text.is_empty() {
        write_whole(&file.with_file_name("claude_desktop_config before Staff Board.json"), text.as_bytes())?;
    }
    write_whole(file, serde_json::to_string_pretty(&all)?.as_bytes())
}

/// The demonstration goes: its key, and its line in Claude Desktop's settings.
pub fn forget_demo(dir: &Path) -> Result<()> {
    let place = Place::Here(DEMO_PORT);
    match std::fs::remove_file(key_file(dir, &place)) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
        _ => {}
    }
    for f in claude_folders() {
        take_out(&f.join(CLAUDE_FILE), &place)?;
    }
    Ok(())
}

fn take_out(file: &Path, place: &Place) -> Result<()> {
    let Ok(text) = std::fs::read_to_string(file) else { return Ok(()) };
    let Ok(mut all) = serde_json::from_str::<Value>(text.trim_start_matches('\u{feff}')) else { return Ok(()) };
    let was_in = all.get_mut("mcpServers").and_then(Value::as_object_mut).and_then(|s| s.remove(server_name(place)));
    if was_in.is_some() { write_whole(file, serde_json::to_string_pretty(&all)?.as_bytes()) } else { Ok(()) }
}

/// Tell Claude Desktop on this computer about Staff Board: how many copies of it were told (none:
/// it isn't installed here), or what stood in the way.
pub fn tell_claude(place: &Place) -> Result<usize> {
    let folders = claude_folders();
    for f in &folders {
        add_to(&f.join(CLAUDE_FILE), place)?;
    }
    Ok(folders.len())
}

/// For the window's page: this computer's name and whether its assistant is connected.
pub fn ai_status(dir: &Path, place: &Place) -> Value {
    json!({"ok": true, "computer": tls::computer_name(), "connected": key(dir, place).is_some(), "desktop": desktop_text(place), "code": code_command(place)})
}

/// The window was given a key: keep it, and tell Claude Desktop.
pub fn connect(dir: &Path, place: &Place, key: &str) -> Value {
    if let Err(e) = keep_key(dir, place, key) {
        tracing::warn!("keeping the AI assistant's key: {e:#}");
        return json!({"ok": false, "error": format!("The key couldn't be kept on this computer: {e:#}.")});
    }
    let mut status = ai_status(dir, place);
    match tell_claude(place) {
        Ok(n) => status["told"] = json!(n),
        Err(e) => {
            tracing::warn!("Claude Desktop's settings: {e:#}");
            status["told"] = json!(0);
            status["told_problem"] = json!(format!("{e:#}."));
        }
    }
    status
}

#[cfg(test)]
mod tests {
    use super::*;

    fn a_dir() -> PathBuf {
        let d = std::env::temp_dir().join("staff-board-tests").join(crate::random_name());
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn office(authority: &str) -> Place {
        Place::Main(Office { host: "192.168.1.20".into(), port: 8773, authority: authority.into() })
    }

    #[test]
    fn a_key_is_sealed_and_only_for_its_own_main_copy() {
        let d = a_dir();
        let key_ = new_key();
        assert!(is_key(&key_) && !is_key("sb-ai-short") && !is_key(&key_.replace("sb-ai-", "")) && !is_key(&format!("{key_}x")));
        assert_ne!(key_, new_key());
        let main = office("AAAA");
        assert_eq!(key(&d, &main), None);
        keep_key(&d, &main, &key_).unwrap();
        assert_eq!(key(&d, &main).as_deref(), Some(key_.as_str()));
        assert!(!std::fs::read_to_string(d.join("ai.json")).unwrap().contains(&key_), "never as it is");
        assert_eq!(key(&d, &office("BBBB")), None, "another office's server never gets it");
        assert_eq!(key(&d, &Place::Here(8770)), None);
        // The demonstration's is another one.
        assert_eq!(key(&d, &Place::Here(DEMO_PORT)), None);
        keep_key(&d, &Place::Here(DEMO_PORT), &new_key()).unwrap();
        assert_eq!(key(&d, &main).as_deref(), Some(key_.as_str()));
        assert!(keep_key(&d, &main, "nonsense").is_err());
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn the_other_settings_of_the_ai_app_stay() {
        let d = a_dir();
        let f = d.join(CLAUDE_FILE);
        add_to(&f, &Place::Here(8770)).unwrap();
        let read = || serde_json::from_str::<Value>(&std::fs::read_to_string(&f).unwrap()).unwrap();
        assert_eq!(read()["mcpServers"]["staff-board"]["args"], json!(["mcp"]));
        std::fs::write(&f, r#"{"theme":"dark","mcpServers":{"another-app":{"command":"C:\\Another\\app.exe","args":["mcp"]}}}"#).unwrap();
        add_to(&f, &Place::Here(8770)).unwrap();
        add_to(&f, &Place::Here(DEMO_PORT)).unwrap();
        let v = read();
        assert_eq!((v["theme"].as_str(), v["mcpServers"]["another-app"]["args"][0].as_str()), (Some("dark"), Some("mcp")));
        assert_eq!(v["mcpServers"]["staff-board-demo"]["args"], json!(["mcp", "--demo"]));
        assert!(d.join("claude_desktop_config before Staff Board.json").is_file());
        take_out(&f, &Place::Here(DEMO_PORT)).unwrap();
        let v = read();
        assert!(v["mcpServers"]["staff-board-demo"].is_null() && !v["mcpServers"]["staff-board"].is_null() && !v["mcpServers"]["another-app"].is_null());
        // A file that can't be read is left alone.
        std::fs::write(&f, "{ this isn't it").unwrap();
        assert!(add_to(&f, &Place::Here(8770)).is_err());
        assert_eq!(std::fs::read_to_string(&f).unwrap(), "{ this isn't it");
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn this_computer_remembers_its_main_copy() {
        let d = a_dir();
        assert_eq!(main_copy(&d), None);
        assert_eq!(place(&d, true), Place::Here(DEMO_PORT));
        let Place::Main(o) = office("AAAA") else { unreachable!() };
        use_main_copy(&d, &o).unwrap();
        assert_eq!(place(&d, false), Place::Main(o));
        stay_here(&d).unwrap();
        assert_eq!(main_copy(&d), None);
        std::fs::remove_dir_all(d).unwrap();
    }
}
