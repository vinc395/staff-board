//! The Cloudflare Tunnel: `cloudflared`, Cloudflare's own program, run by this one, so that phones
//! reach the boards from anywhere without a port opened on the router.
//!
//! With the team's own address, the owner makes a tunnel in Cloudflare's dashboard and puts its token
//! in here. It is kept sealed for this computer and given to cloudflared in its environment, never on
//! a command line others can read. A trial needs no account: Cloudflare lends an address until the
//! tunnel stops.
//!
//! cloudflared isn't part of Staff Board: the owner installs it from Cloudflare. It ends with this
//! program, whatever happens.

use std::path::PathBuf;
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::watch;

use crate::sealed;
use crate::web::App;

pub const MODE: &str = "tunnel";
pub const TOKEN: &str = "tunnel_token";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum How {
    Off,
    /// With the token of a tunnel of the team's own.
    Own(String),
    /// An address lent for a trial.
    Trial,
}

#[derive(Debug, Clone, Default)]
struct State {
    /// "off", "starting", "on" or "trouble".
    is: &'static str,
    trial: Option<String>,
    trouble: String,
}

pub struct Tunnel {
    how: watch::Sender<How>,
    state: Arc<Mutex<State>>,
}

impl Default for Tunnel {
    fn default() -> Self {
        Self { how: watch::channel(How::Off).0, state: Arc::new(Mutex::new(State { is: "off", ..Default::default() })) }
    }
}

/// Where cloudflared is on this computer.
pub fn program() -> Option<PathBuf> {
    let name = if cfg!(windows) { "cloudflared.exe" } else { "cloudflared" };
    let mut places: Vec<PathBuf> = Vec::new();
    for v in ["ProgramFiles(x86)", "ProgramFiles"] {
        places.extend(std::env::var_os(v).map(|d| PathBuf::from(d).join("cloudflared")));
    }
    places.extend(std::env::current_exe().ok().and_then(|e| e.parent().map(PathBuf::from)));
    // (The search path last: it may name folders others can write in.)
    places.extend(std::env::var_os("PATH").iter().flat_map(std::env::split_paths).filter(|p| p.is_absolute()));
    places.into_iter().map(|p| p.join(name)).find(|p| p.is_file())
}

/// A tunnel's token out of what was pasted: the token alone, or the whole command from Cloudflare's
/// page.
pub fn token_in(pasted: &str) -> Option<String> {
    use base64::Engine;
    pasted.split_whitespace().map(|w| w.trim_matches(['"', '\''])).find(|w| {
        let inside = base64::engine::general_purpose::STANDARD_NO_PAD.decode(w.trim_end_matches('=')).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok());
        inside.is_some_and(|v| v["t"].is_string() && v["s"].is_string())
    }).map(str::to_string)
}

impl Tunnel {
    pub fn trial_name(&self) -> Option<String> {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).trial.clone()
    }

    pub fn words(&self) -> Value {
        let s = self.state.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let mode = match &*self.how.borrow() {
            How::Off => "off",
            How::Own(_) => "own",
            How::Trial => "trial",
        };
        json!({"mode": mode, "state": s.is, "trial": s.trial, "trouble": s.trouble, "program": program().map(|p| p.display().to_string())})
    }

    pub fn turn(&self, how: How) {
        self.say(if how == How::Off { "off" } else { "starting" }, "");
        // (Also when it is the same: it starts again.)
        self.how.send_replace(how);
    }

    fn say(&self, is: &'static str, trouble: &str) {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        *s = State { is, trial: None, trouble: trouble.into() };
    }

    /// From what was chosen before. A trial doesn't come back by itself: its address would be another.
    pub fn as_before(&self, app: &App) {
        if app.setting(MODE).as_deref() != Some("own") {
            return;
        }
        match app.setting(TOKEN).and_then(|t| sealed::unseal_text(sealed::TUNNEL, &t).ok()) {
            Some(t) => self.turn(How::Own(t)),
            None => self.say("trouble", "The tunnel's token was kept on another computer. Put it in again."),
        }
    }
}

/// cloudflared ends when this program does, even when this one is ended in Task Manager.
#[cfg(windows)]
struct Together(windows_sys::Win32::Foundation::HANDLE);
// SAFETY: a handle to a job may be used and closed from any thread.
#[cfg(windows)]
unsafe impl Send for Together {}

#[cfg(windows)]
impl Together {
    fn with(child: &Child) -> Option<Self> {
        use windows_sys::Win32::System::JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation, SetInformationJobObject,
        };
        // SAFETY: a new job of this program's own, a structure of the size that is said, and the
        // handle of a child that is alive as long as `child` is borrowed.
        unsafe {
            let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if job.is_null() {
                return None;
            }
            let me = Self(job);
            let mut limit: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            limit.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let set = SetInformationJobObject(job, JobObjectExtendedLimitInformation, (&raw const limit).cast(), size_of_val(&limit) as u32);
            (set != 0 && AssignProcessToJobObject(job, child.raw_handle()? as _) != 0).then_some(me)
        }
    }
}

#[cfg(windows)]
impl Drop for Together {
    fn drop(&mut self) {
        // SAFETY: made in `with`, closed once.
        unsafe { windows_sys::Win32::Foundation::CloseHandle(self.0) };
    }
}

#[cfg(not(windows))]
struct Together;
#[cfg(not(windows))]
impl Together {
    fn with(_: &Child) -> Option<Self> {
        Some(Self)
    }
}

fn begin(how: &How, port: u16) -> std::io::Result<Child> {
    let program = program().ok_or_else(|| std::io::Error::other("cloudflared isn't installed on this computer"))?;
    let mut c = Command::new(program);
    // (Neither the owner's own cloudflared settings nor updates of its own come into it.)
    c.args(["tunnel", "--no-autoupdate"]);
    match how {
        How::Own(token) => {
            c.arg("run").env("TUNNEL_TOKEN", token);
        }
        _ => {
            c.args(["--url", &format!("http://127.0.0.1:{port}")]);
        }
    }
    c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped()).kill_on_drop(true);
    crate::quiet(&mut c);
    c.spawn()
}

/// What a line of cloudflared's log says about the tunnel.
#[derive(Debug, PartialEq)]
enum Heard {
    Trial(String),
    Connected,
    Trouble(String),
    Nothing,
}

fn hear(line: &str) -> Heard {
    if let Some(at) = line.find("https://")
        && let Some(name) = line[at + 8..].split(|c: char| !c.is_ascii_alphanumeric() && !matches!(c, '-' | '.')).next()
        && name.ends_with(".trycloudflare.com")
        && name != "api.trycloudflare.com"
    {
        return Heard::Trial(name.to_string());
    }
    if line.contains("Registered tunnel connection") {
        return Heard::Connected;
    }
    if line.contains(" ERR ") || line.contains("rovided Tunnel token is not valid") {
        let what = line.split(" ERR ").last().unwrap_or(line).trim();
        return Heard::Trouble(what.chars().take(200).collect());
    }
    Heard::Nothing
}

/// Keep the tunnel as the owner wants it, and start it again when it stops by itself.
pub async fn run(app: App) {
    let mut how = app.tunnel.how.subscribe();
    app.tunnel.as_before(&app);
    let mut wait = 2;
    loop {
        let now = how.borrow_and_update().clone();
        if now == How::Off {
            if how.changed().await.is_err() {
                return;
            }
            wait = 2;
            continue;
        }
        app.tunnel.say("starting", "");
        let began = Instant::now();
        let mut child = match begin(&now, app.port) {
            Ok(c) => c,
            Err(e) => {
                app.tunnel.say("trouble", &format!("{e}."));
                tokio::select! {
                    _ = how.changed() => {}
                    _ = tokio::time::sleep(Duration::from_secs(60)) => {}
                }
                continue;
            }
        };
        let _together = Together::with(&child);
        let mut lines = child.stderr.take().map(|e| BufReader::new(e).lines());
        let mut last = String::new();
        loop {
            let line = async {
                match lines.as_mut() {
                    Some(l) => l.next_line().await.ok().flatten(),
                    None => None,
                }
            };
            tokio::select! {
                _ = how.changed() => break,
                l = line => {
                    let Some(l) = l else { break };
                    let mut s = app.tunnel.state.lock().unwrap_or_else(|e| e.into_inner());
                    match hear(&l) {
                        Heard::Trial(name) => s.trial = Some(name),
                        Heard::Connected => {
                            s.is = "on";
                            s.trouble.clear();
                        }
                        Heard::Trouble(t) => {
                            last = t.clone();
                            s.trouble = t;
                        }
                        Heard::Nothing => {}
                    }
                }
            }
        }
        let _ = child.kill().await;
        if how.has_changed().unwrap_or(true) || *how.borrow() != now {
            wait = 2;
            continue;
        }
        // It stopped by itself.
        tracing::warn!("the Cloudflare Tunnel stopped: {last}");
        app.tunnel.say("trouble", if last.is_empty() { "cloudflared stopped. It is started again." } else { &last });
        wait = if began.elapsed() > Duration::from_secs(300) { 2 } else { (wait * 2).min(120) };
        tokio::select! {
            _ = how.changed() => {}
            _ = tokio::time::sleep(Duration::from_secs(wait)) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::Engine;

    #[test]
    fn what_cloudflared_says() {
        assert_eq!(hear("2026-12-24T01:00:00Z INF |  https://quiet-river-maple.trycloudflare.com   |"), Heard::Trial("quiet-river-maple.trycloudflare.com".into()));
        assert_eq!(hear("ERR failed to request quick Tunnel: Post \"https://api.trycloudflare.com/tunnel\": dial"), Heard::Nothing);
        assert_eq!(hear("2026-12-24T01:00:00Z INF Registered tunnel connection connIndex=0"), Heard::Connected);
        assert_eq!(hear("2026-12-24T01:00:00Z ERR Unable to reach the origin service"), Heard::Trouble("Unable to reach the origin service".into()));
    }

    #[test]
    fn the_token_is_found_in_what_cloudflare_shows() {
        let t = base64::engine::general_purpose::STANDARD.encode(r#"{"a":"acc","t":"tun","s":"secret"}"#);
        assert_eq!(token_in(&format!("cloudflared.exe service install {t}")), Some(t.clone()));
        assert_eq!(token_in(&format!("  {t}\n")), Some(t));
        assert_eq!(token_in("cloudflared service install"), None);
    }
}
