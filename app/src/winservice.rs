//! The main copy as a Windows service, for a server (Windows Server, or an office computer that is
//! always on): it starts with the computer, before anyone signs in, and serves the other computers
//! of the office. Nobody has to stay signed in on the server.
//!
//! - `staff-board-cli service install` (as administrator; the installer runs it when "This is the
//!   main copy" is chosen) registers the service "StaffBoard" (shown as "Staff Board"). It runs
//!   `staff-board-cli.exe service run` under its own Windows account, `NT SERVICE\StaffBoard`,
//!   which has no password and no rights beyond its data folder. It starts a little after Windows
//!   (once the network is up) and again if it ever stops unexpectedly. The data folder (normally
//!   C:\ProgramData\Staff Board) is opened only to that account and to administrators, and Windows
//!   Firewall lets in the office network (domain and private networks, office addresses only).
//! - `service remove` stops and removes the service (the data stays); `start`, `stop` and
//!   `status` do what they say.
//! - The window on the server opens onto the running service (crate::desktop).
//!
//! In the service, what is kept sealed (crate::sealed) is sealed for this computer rather than a
//! Windows user, as the service's account never signs in; the folder's permissions keep it
//! private.

use std::ffi::c_void;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU32, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail};
use windows_sys::Win32::Foundation::{
    ERROR_CALL_NOT_IMPLEMENTED, ERROR_FAILED_SERVICE_CONTROLLER_CONNECT, ERROR_INVALID_SERVICE_ACCOUNT, ERROR_SERVICE_ALREADY_RUNNING,
    ERROR_SERVICE_CANNOT_ACCEPT_CTRL, ERROR_SERVICE_DOES_NOT_EXIST, ERROR_SERVICE_MARKED_FOR_DELETE, ERROR_SERVICE_NOT_ACTIVE,
    ERROR_SERVICE_SPECIFIC_ERROR, NO_ERROR,
};
use windows_sys::Win32::System::Services::{
    ChangeServiceConfig2W, ChangeServiceConfigW, CloseServiceHandle, ControlService, CreateServiceW, DeleteService, OpenSCManagerW,
    OpenServiceW, QUERY_SERVICE_CONFIGW, QueryServiceConfigW, QueryServiceStatus, RegisterServiceCtrlHandlerExW, SC_ACTION,
    SC_ACTION_RESTART, SC_HANDLE, SC_MANAGER_CONNECT, SC_MANAGER_CREATE_SERVICE, SERVICE_ACCEPT_SHUTDOWN, SERVICE_ACCEPT_STOP,
    SERVICE_ALL_ACCESS, SERVICE_AUTO_START, SERVICE_CONFIG_DELAYED_AUTO_START_INFO, SERVICE_CONFIG_DESCRIPTION,
    SERVICE_CONFIG_FAILURE_ACTIONS, SERVICE_CONFIG_FAILURE_ACTIONS_FLAG, SERVICE_CONFIG_SERVICE_SID_INFO, SERVICE_CONTROL_INTERROGATE, SERVICE_CONTROL_SHUTDOWN,
    SERVICE_CONTROL_STOP, SERVICE_DELAYED_AUTO_START_INFO, SERVICE_DESCRIPTIONW, SERVICE_ERROR_NORMAL, SERVICE_FAILURE_ACTIONS_FLAG, SERVICE_FAILURE_ACTIONSW,
    SERVICE_QUERY_CONFIG, SERVICE_QUERY_STATUS, SERVICE_RUNNING, SERVICE_SID_INFO, SERVICE_SID_TYPE_UNRESTRICTED, SERVICE_START,
    SERVICE_START_PENDING, SERVICE_STATUS, SERVICE_STATUS_HANDLE, SERVICE_STOP, SERVICE_STOP_PENDING, SERVICE_STOPPED,
    SERVICE_TABLE_ENTRYW, SERVICE_WIN32_OWN_PROCESS, SetServiceStatus, StartServiceCtrlDispatcherW, StartServiceW,
};

use crate::server::{self, Ready, Serve};
use crate::tls;

/// The service's name (as in `sc query StaffBoard`).
pub const NAME: &str = "StaffBoard";
const DISPLAY_NAME: &str = "Staff Board";
const DESCRIPTION: &str = "Keeps the office's boards and serves them to its other computers, with nobody signed in. \
     Manage it as administrator with staff-board-cli service (install, remove, start, stop, status).";
/// Its own Windows account: no password, and no rights beyond what it is given.
const ACCOUNT: &str = r"NT SERVICE\StaffBoard";
/// Only where Windows has no accounts of that kind (it has them since Windows 7 and Server 2008 R2).
const FALLBACK_ACCOUNT: &str = r"NT AUTHORITY\LocalService";
const FIREWALL_RULE: &str = "Staff Board (office network)";
/// The addresses that can be an office network (web::network::is_private). Which of them may use
/// Staff Board is set in it (Settings, Networks).
const OFFICE_ADDRESSES: &str = "10.0.0.0/8,172.16.0.0/12,192.168.0.0/16,169.254.0.0/16,fc00::/7,fe80::/10";
/// The DELETE access right (winnt.h).
const DELETE: u32 = 0x0001_0000;

/// Why the service stopped by itself: its "service-specific error", shown by Windows.
const PORT_TAKEN: u32 = 1;
const FAILED: u32 = 2;

/// Where the service keeps its data unless told otherwise: C:\ProgramData\Staff Board.
pub fn default_data_dir() -> PathBuf {
    std::env::var_os("ProgramData").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(r"C:\ProgramData")).join(crate::APP_NAME)
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// A handle to the service manager or a service, closed when dropped.
struct Handle(SC_HANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: a handle from OpenSCManagerW, OpenServiceW or CreateServiceW, closed once.
        unsafe { CloseServiceHandle(self.0) };
    }
}

fn os_error() -> std::io::Error {
    std::io::Error::last_os_error()
}

fn is(e: &std::io::Error, code: u32) -> bool {
    e.raw_os_error() == Some(code as i32)
}

fn failed(what: &str, e: std::io::Error) -> anyhow::Error {
    if is(&e, 5) {
        anyhow!(
            "{what}: Windows refused (access denied). Run it in a Command Prompt opened as administrator: right-click Command Prompt and choose Run as administrator."
        )
    } else {
        anyhow!("{what}: {e}")
    }
}

fn manager(access: u32) -> Result<Handle> {
    // SAFETY: null names mean this computer's own list of services.
    let h = unsafe { OpenSCManagerW(null(), null(), access) };
    if h.is_null() {
        return Err(failed("opening Windows' list of services", os_error()));
    }
    Ok(Handle(h))
}

/// The service, or `None` when it isn't installed.
fn open(manager: &Handle, access: u32) -> Result<Option<Handle>> {
    let name = wide(NAME);
    // SAFETY: a valid manager handle and a NUL-terminated name.
    let h = unsafe { OpenServiceW(manager.0, name.as_ptr(), access) };
    if h.is_null() {
        let e = os_error();
        if is(&e, ERROR_SERVICE_DOES_NOT_EXIST) {
            return Ok(None);
        }
        return Err(failed("opening the service", e));
    }
    Ok(Some(Handle(h)))
}

fn status_of(service: &Handle) -> Result<SERVICE_STATUS> {
    // SAFETY: SERVICE_STATUS is plain numbers, filled in by Windows.
    let mut s: SERVICE_STATUS = unsafe { std::mem::zeroed() };
    if unsafe { QueryServiceStatus(service.0, &mut s) } == 0 {
        return Err(failed("asking how the service is", os_error()));
    }
    Ok(s)
}

/// The command line the service was registered with.
fn command_line_of(service: &Handle) -> Result<String> {
    let mut needed = 0u32;
    // SAFETY: the first call only asks for the size; the second fills a buffer of that size,
    // aligned for the structure, whose strings point into the same buffer.
    unsafe { QueryServiceConfigW(service.0, null_mut(), 0, &mut needed) };
    if needed == 0 {
        return Err(failed("reading the service's settings", os_error()));
    }
    let mut buf = vec![0u64; (needed as usize).div_ceil(8)];
    let config = buf.as_mut_ptr() as *mut QUERY_SERVICE_CONFIGW;
    if unsafe { QueryServiceConfigW(service.0, config, (buf.len() * 8) as u32, &mut needed) } == 0 {
        return Err(failed("reading the service's settings", os_error()));
    }
    let path = unsafe { (*config).lpBinaryPathName };
    if path.is_null() {
        return Ok(String::new());
    }
    let mut len = 0;
    // SAFETY: a NUL-terminated string inside `buf`.
    while unsafe { *path.add(len) } != 0 {
        len += 1;
    }
    Ok(String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(path, len) }))
}

/// The words of a command line: quotes group words (enough for the lines it registers).
fn words(line: &str) -> Vec<String> {
    let (mut out, mut word, mut quoted, mut any) = (Vec::new(), String::new(), false, false);
    for c in line.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                any = true;
            }
            c if c.is_whitespace() && !quoted => {
                if any {
                    out.push(std::mem::take(&mut word));
                    any = false;
                }
            }
            c => {
                word.push(c);
                any = true;
            }
        }
    }
    if any {
        out.push(word);
    }
    out
}

/// The value after `flag` in `words` (`--port 7878` or `--port=7878`).
fn value_of<'a>(words: &'a [String], flag: &str) -> Option<&'a str> {
    words.iter().enumerate().find_map(|(i, w)| {
        if w == flag { words.get(i + 1).map(String::as_str) } else { w.strip_prefix(flag).and_then(|r| r.strip_prefix('=')) }
    })
}

/// How the service was set up: its two ports and its data folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct How {
    pub port: u16,
    pub https_port: u16,
    pub data_dir: PathBuf,
}

impl How {
    /// From the service's command line.
    fn read(line: &str) -> Self {
        let w = words(line);
        let number = |flag: &str, usual: u16| value_of(&w, flag).and_then(|p| p.parse().ok()).unwrap_or(usual);
        Self {
            port: number("--port", server::PORT),
            https_port: number("--https-port", server::HTTPS_PORT),
            data_dir: value_of(&w, "--data-dir").map(PathBuf::from).unwrap_or_else(default_data_dir),
        }
    }

    /// The command line the service runs.
    fn line(&self, exe: &Path) -> String {
        format!("\"{}\" --data-dir \"{}\" service run --port {} --https-port {}", exe.display(), self.data_dir.display(), self.port, self.https_port)
    }
}

/// The service on this computer, as any user may see it.
pub struct Installed {
    /// Running, or starting.
    pub running: bool,
    pub how: How,
}

/// The service, when it is installed on this computer.
pub fn installed() -> Option<Installed> {
    let m = manager(SC_MANAGER_CONNECT).ok()?;
    let s = open(&m, SERVICE_QUERY_STATUS | SERVICE_QUERY_CONFIG).ok()??;
    let state = status_of(&s).ok()?.dwCurrentState;
    let how = How::read(&command_line_of(&s).unwrap_or_default());
    Some(Installed { running: matches!(state, SERVICE_RUNNING | SERVICE_START_PENDING), how })
}

// ----- install and remove ------------------------------------------------------------------------

/// staff-board-cli.exe next to this program: the service runs the console program, which has no
/// window.
fn cli_exe() -> Result<PathBuf> {
    let me = std::env::current_exe().context("finding the program")?;
    let cli = me.with_file_name("staff-board-cli.exe");
    if !cli.exists() {
        bail!("staff-board-cli.exe isn't next to {}", me.display());
    }
    Ok(cli)
}

fn system32(program: &str) -> PathBuf {
    std::env::var_os("SystemRoot").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(r"C:\Windows")).join("System32").join(program)
}

/// The data folder as one tidy path (no trailing separator, which would end the quoted path in
/// the service's command line too early).
fn tidy_path(dir: &Path) -> PathBuf {
    dir.components().collect()
}

/// The data folder must be a folder of its own: new, empty, or Staff Board's records already (with
/// staff-board.db or files in it), outside anyone's user folder, and
/// not a link to somewhere else. Its permissions are then set afresh, all the way down, which
/// must never happen to a folder holding anything else (C:\ProgramData itself, say).
fn check_data_dir(dir: &Path) -> Result<()> {
    if !dir.is_absolute() || dir.parent().is_none() {
        bail!("use a full folder path for the data, such as {}, not a drive", default_data_dir().display());
    }
    let lower = |p: &Path| p.to_string_lossy().to_lowercase().trim_end_matches('\\').to_string();
    if let Some(users) = dirs::home_dir().and_then(|h| h.parent().map(Path::to_path_buf))
        && lower(dir).starts_with(&format!("{}\\", lower(&users)))
    {
        bail!(
            "{} is in a user's folder. The service keeps its data in a folder of its own, such as {} (the default): leave out --data-dir, and bring the records over with a backup.",
            dir.display(),
            default_data_dir().display()
        );
    }
    check_data_dir_contents(dir)
}

/// What [`check_data_dir`] asks of the folder itself: none yet, or a plain folder that is empty or
/// holds the records already.
fn check_data_dir_contents(dir: &Path) -> Result<()> {
    let Ok(meta) = std::fs::symlink_metadata(dir) else { return Ok(()) };
    use std::os::windows::fs::MetadataExt;
    const REPARSE_POINT: u32 = 0x400;
    if !meta.is_dir() || meta.file_attributes() & REPARSE_POINT != 0 {
        bail!("{} isn't a plain folder (it is a file, or a link to another place); choose another folder", dir.display());
    }
    let ours = dir.join(board_store::DB_FILE).exists() || dir.join("files").is_dir() || dir.join(crate::problems::LOG).exists();
    let empty = std::fs::read_dir(dir).map(|mut d| d.next().is_none()).unwrap_or(false);
    if !ours && !empty {
        bail!("{} already holds other things; choose a new folder for the records, such as {}", dir.display(), default_data_dir().display());
    }
    Ok(())
}

/// Run `attempt` (a Windows call that sets the service's account) with the service's own
/// account, or with LocalService where Windows has no accounts of that kind. Returns the account.
fn with_account(what: &str, mut attempt: impl FnMut(*const u16, *const u16) -> bool) -> Result<&'static str> {
    // Virtual accounts take no password (null); LocalService an empty one.
    let empty = wide("");
    for account in [ACCOUNT, FALLBACK_ACCOUNT] {
        let who = wide(account);
        let password = if account == ACCOUNT { null() } else { empty.as_ptr() };
        if attempt(who.as_ptr(), password) {
            return Ok(account);
        }
        let e = os_error();
        if !(is(&e, ERROR_INVALID_SERVICE_ACCOUNT) && account == ACCOUNT) {
            return Err(failed(what, e));
        }
    }
    unreachable!("the second account either works or returns its error")
}

/// Add the service, or update it (stopped first) when it is already there. Returns it and its
/// account.
fn create_or_update(m: &Handle, line: &str) -> Result<(Handle, &'static str)> {
    let (name, display, line) = (wide(NAME), wide(DISPLAY_NAME), wide(line));
    if let Some(s) = open(m, SERVICE_ALL_ACCESS)? {
        stop_and_wait(&s)?;
        let account = with_account("updating the service", |who, password| {
            // SAFETY: a valid handle and NUL-terminated strings that outlive the call.
            unsafe {
                ChangeServiceConfigW(
                    s.0,
                    SERVICE_WIN32_OWN_PROCESS,
                    SERVICE_AUTO_START,
                    SERVICE_ERROR_NORMAL,
                    line.as_ptr(),
                    null(),
                    null_mut(),
                    null(),
                    who,
                    password,
                    display.as_ptr(),
                ) != 0
            }
        })?;
        return Ok((s, account));
    }
    let mut created = None;
    let account = with_account("adding the service", |who, password| {
        // SAFETY: a valid handle and NUL-terminated strings that outlive the call.
        let h = unsafe {
            CreateServiceW(
                m.0,
                name.as_ptr(),
                display.as_ptr(),
                SERVICE_ALL_ACCESS,
                SERVICE_WIN32_OWN_PROCESS,
                SERVICE_AUTO_START,
                SERVICE_ERROR_NORMAL,
                line.as_ptr(),
                null(),
                null_mut(),
                null(),
                who,
                password,
            )
        };
        if h.is_null() {
            return false;
        }
        created = Some(Handle(h));
        true
    })?;
    Ok((created.context("the service wasn't added")?, account))
}

/// The description, a delayed start (the network is up by then), restarts after a crash, and the
/// service's own security identity (which its account needs).
fn configure(service: &Handle) {
    let mut description = wide(DESCRIPTION);
    let description = SERVICE_DESCRIPTIONW { lpDescription: description.as_mut_ptr() };
    let delayed = SERVICE_DELAYED_AUTO_START_INFO { fDelayedAutostart: 1 };
    let mut restarts = [
        SC_ACTION { Type: SC_ACTION_RESTART, Delay: 10_000 },
        SC_ACTION { Type: SC_ACTION_RESTART, Delay: 60_000 },
        SC_ACTION { Type: SC_ACTION_RESTART, Delay: 300_000 },
    ];
    let failure = SERVICE_FAILURE_ACTIONSW {
        dwResetPeriod: 24 * 60 * 60,
        lpRebootMsg: null_mut(),
        lpCommand: null_mut(),
        cActions: restarts.len() as u32,
        lpsaActions: restarts.as_mut_ptr(),
    };
    // Also when it stops by itself with an error (say its port was taken), not only on a crash.
    let on_errors = SERVICE_FAILURE_ACTIONS_FLAG { fFailureActionsOnNonCrashFailures: 1 };
    let sid = SERVICE_SID_INFO { dwServiceSidType: SERVICE_SID_TYPE_UNRESTRICTED };
    let settings: [(u32, *const c_void, &str); 5] = [
        (SERVICE_CONFIG_DESCRIPTION, &description as *const _ as *const c_void, "its description"),
        (SERVICE_CONFIG_DELAYED_AUTO_START_INFO, &delayed as *const _ as *const c_void, "a delayed start"),
        (SERVICE_CONFIG_FAILURE_ACTIONS, &failure as *const _ as *const c_void, "restarts after a crash"),
        (SERVICE_CONFIG_FAILURE_ACTIONS_FLAG, &on_errors as *const _ as *const c_void, "restarts after an error"),
        (SERVICE_CONFIG_SERVICE_SID_INFO, &sid as *const _ as *const c_void, "its security identity"),
    ];
    for (level, info, what) in settings {
        // SAFETY: each structure matches its level and outlives the call.
        if unsafe { ChangeServiceConfig2W(service.0, level, info) } == 0 {
            eprintln!("Note: couldn't set {what} for the service: {}", os_error());
        }
    }
}

/// Only administrators, Windows itself and the service may open the data folder.
fn secure_data_dir(dir: &Path, account: &str) -> Result<()> {
    std::fs::create_dir_all(dir.join("files")).with_context(|| format!("creating {}", dir.display()))?;
    // The folder: owned by the administrators, with exactly these entries (protected from what
    // C:\ProgramData lets every user do, and from anything a folder made beforehand carried).
    let service_sid = if account == ACCOUNT { service_sid()? } else { "LS".to_string() };
    set_folder_security(dir, &format!("O:BAD:PAI(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;0x1301bf;;;{service_sid})"))?;
    // Everything in it: owned by the administrators, and only inheriting those entries.
    let inside = dir.join("*");
    for args in [&["/setowner", "*S-1-5-32-544", "/T", "/C", "/Q"][..], &["/reset", "/T", "/C", "/Q"][..]] {
        let out = Command::new(system32("icacls.exe")).arg(&inside).args(args).output().context("running icacls")?;
        if !out.status.success() {
            bail!("couldn't set who may open the files in {}: {}", dir.display(), String::from_utf8_lossy(&out.stdout).trim());
        }
    }
    Ok(())
}

/// Anyone signed in on this computer may start the service (not stop or change it), so the window
/// can start it when it finds it stopped: Windows' usual rights for a service, with
/// "start" added for interactive users.
fn let_users_start() {
    let sddl = "D:(A;;CCLCSWRPWPDTLOCRRC;;;SY)(A;;CCDCLCSWRPWPDTLOCRSDRCWDWO;;;BA)(A;;CCLCSWRPLOCRRC;;;IU)(A;;CCLCSWLOCRRC;;;SU)";
    match Command::new(system32("sc.exe")).args(["sdset", NAME, sddl]).output() {
        Ok(out) if out.status.success() => {}
        _ => eprintln!("Note: couldn't let signed-in users start the service; an administrator starts it if it stops."),
    }
}

/// Whether a network this computer is on is set to Public (Windows Firewall then lets nothing in
/// from it, whatever the rule says).
fn on_public_network() -> bool {
    let powershell = system32("WindowsPowerShell").join("v1.0").join("powershell.exe");
    Command::new(powershell)
        .args(["-NoProfile", "-NonInteractive", "-Command", "(Get-NetConnectionProfile).NetworkCategory"])
        .output()
        .is_ok_and(|out| String::from_utf8_lossy(&out.stdout).lines().any(|l| l.trim() == "Public"))
}

/// Start the service, as anyone signed in may (see [`let_users_start`]); false when Windows
/// refused or it isn't installed.
pub fn start_quietly() -> bool {
    let Ok(m) = manager(SC_MANAGER_CONNECT) else { return false };
    let Ok(Some(s)) = open(&m, SERVICE_START | SERVICE_QUERY_STATUS) else { return false };
    // SAFETY: a valid handle; no arguments.
    let started = unsafe { StartServiceW(s.0, 0, null()) } != 0;
    started || is(&os_error(), ERROR_SERVICE_ALREADY_RUNNING)
}

/// The security identity of the service's own account, NT SERVICE\StaffBoard (S-1-5-80-...).
fn service_sid() -> Result<String> {
    let out = Command::new(system32("sc.exe")).args(["showsid", NAME]).output().context("running sc")?;
    String::from_utf8_lossy(&out.stdout)
        .split_whitespace()
        .find(|w| w.starts_with("S-1-5-80-"))
        .map(str::to_string)
        .context("Windows didn't give the service's security identity")
}

/// Set a folder's owner and permissions exactly as `sddl` says (Windows' text form of them).
fn set_folder_security(dir: &Path, sddl: &str) -> Result<()> {
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Authorization::{
        ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1, SE_FILE_OBJECT, SetNamedSecurityInfoW,
    };
    use windows_sys::Win32::Security::{
        ACL, DACL_SECURITY_INFORMATION, GetSecurityDescriptorDacl, GetSecurityDescriptorOwner, OWNER_SECURITY_INFORMATION,
        PROTECTED_DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID,
    };
    let text = wide(sddl);
    let mut sd: PSECURITY_DESCRIPTOR = null_mut();
    // SAFETY: a NUL-terminated string in; Windows allocates the descriptor, freed below.
    if unsafe { ConvertStringSecurityDescriptorToSecurityDescriptorW(text.as_ptr(), SDDL_REVISION_1, &mut sd, null_mut()) } == 0 {
        return Err(failed("preparing the data folder's permissions", os_error()));
    }
    let result = (|| {
        let (mut present, mut defaulted) = (0, 0);
        let mut dacl: *mut ACL = null_mut();
        let mut owner: PSID = null_mut();
        // SAFETY: `sd` is the descriptor made above; the pointers point into it.
        let ok = unsafe { GetSecurityDescriptorDacl(sd, &mut present, &mut dacl, &mut defaulted) != 0 && GetSecurityDescriptorOwner(sd, &mut owner, &mut defaulted) != 0 };
        if !ok || present == 0 {
            return Err(failed("preparing the data folder's permissions", os_error()));
        }
        let path: Vec<u16> = dir.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
        let what = OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION;
        // SAFETY: a NUL-terminated path, and the owner and permissions from `sd`.
        let err = unsafe { SetNamedSecurityInfoW(path.as_ptr(), SE_FILE_OBJECT, what, owner, null_mut(), dacl, null()) };
        if err != 0 {
            return Err(failed(&format!("setting who may open {}", dir.display()), std::io::Error::from_raw_os_error(err as i32)));
        }
        Ok(())
    })();
    // SAFETY: allocated by ConvertStringSecurityDescriptorToSecurityDescriptorW.
    unsafe { LocalFree(sd as _) };
    result
}

fn netsh() -> Command {
    let mut c = Command::new(system32("netsh.exe"));
    c.args(["advfirewall", "firewall"]);
    c
}

fn remove_firewall_rule() {
    let _ = netsh().args(["delete", "rule"]).arg(format!("name={FIREWALL_RULE}")).output();
}

/// Let the office network in through Windows Firewall, to the https port only (a service can't ask,
/// as a window does).
fn allow_office_network(exe: &Path, port: u16) -> Result<()> {
    remove_firewall_rule();
    let out = netsh()
        .args(["add", "rule"])
        .arg(format!("name={FIREWALL_RULE}"))
        .args(["dir=in", "action=allow", "protocol=TCP", "profile=domain,private", "enable=yes"])
        .arg(format!("localport={port}"))
        .arg(format!("remoteip={OFFICE_ADDRESSES}"))
        .arg(format!("program={}", exe.display()))
        .arg("description=The office's other computers (Staff Board's Windows service).")
        .output()
        .context("running netsh")?;
    if !out.status.success() {
        bail!("{}", String::from_utf8_lossy(&out.stdout).trim());
    }
    Ok(())
}

/// The last error in the service's log, to say why it stopped.
fn last_error_in_log(data_dir: &Path) -> Option<String> {
    let log = std::fs::read_to_string(data_dir.join(crate::problems::LOG)).ok()?;
    let line = log.lines().rev().take(200).find(|l| l.contains(" ERROR "))?;
    Some(line.split_once(": ").map_or(line, |(_, msg)| msg).trim().to_string())
}

fn why_stopped(status: &SERVICE_STATUS, data_dir: &Path) -> String {
    let log = data_dir.join(crate::problems::LOG).display().to_string();
    let detail = last_error_in_log(data_dir).map(|e| format!(": {e}")).unwrap_or_default();
    match (status.dwWin32ExitCode, status.dwServiceSpecificExitCode) {
        (ERROR_SERVICE_SPECIFIC_ERROR, PORT_TAKEN) => format!(
            "the service stopped: its port is already in use, perhaps by Staff Board started by someone signed in on this computer. Close that one (Quit in its menu beside the clock), then run: staff-board-cli service start{detail}"
        ),
        _ => format!("the service stopped{detail}. Its log is {log}."),
    }
}

fn start_and_wait(service: &Handle, data_dir: &Path) -> Result<()> {
    // SAFETY: a valid handle; no arguments.
    if unsafe { StartServiceW(service.0, 0, null()) } == 0 {
        let e = os_error();
        if !is(&e, ERROR_SERVICE_ALREADY_RUNNING) {
            return Err(failed("starting the service", e));
        }
    }
    // It waits up to a minute for the office network before it starts listening.
    let deadline = Instant::now() + Duration::from_secs(100);
    loop {
        let status = status_of(service)?;
        match status.dwCurrentState {
            SERVICE_RUNNING => return Ok(()),
            SERVICE_STOPPED => bail!(why_stopped(&status, data_dir)),
            _ if Instant::now() > deadline => bail!("the service is taking a long time to start; check again with: staff-board-cli service status"),
            _ => std::thread::sleep(Duration::from_millis(400)),
        }
    }
}

fn stop_and_wait(service: &Handle) -> Result<()> {
    let deadline = Instant::now() + Duration::from_secs(90);
    let mut asked = false;
    loop {
        let status = status_of(service)?;
        if status.dwCurrentState == SERVICE_STOPPED {
            return Ok(());
        }
        if status.dwCurrentState == SERVICE_RUNNING && !asked {
            // SAFETY: SERVICE_STATUS is plain numbers, filled in by Windows.
            let mut out: SERVICE_STATUS = unsafe { std::mem::zeroed() };
            if unsafe { ControlService(service.0, SERVICE_CONTROL_STOP, &mut out) } == 0 {
                let e = os_error();
                if !is(&e, ERROR_SERVICE_NOT_ACTIVE) && !is(&e, ERROR_SERVICE_CANNOT_ACCEPT_CTRL) {
                    return Err(failed("stopping the service", e));
                }
            }
            asked = true;
        }
        if Instant::now() > deadline {
            bail!("the service didn't stop within 90 seconds");
        }
        std::thread::sleep(Duration::from_millis(400));
    }
}

/// `service install`: add (or update) the service and start it.
pub fn install(data_dir: &Path, port: u16, https_port: u16) -> Result<()> {
    let how = How { port, https_port, data_dir: tidy_path(data_dir) };
    let data_dir = how.data_dir.as_path();
    check_data_dir(data_dir)?;
    let exe = cli_exe()?;
    let m = manager(SC_MANAGER_CONNECT | SC_MANAGER_CREATE_SERVICE)?;
    let (service, account) = create_or_update(&m, &how.line(&exe))?;
    configure(&service);
    let_users_start();
    // (The office works with it: whatever else goes wrong, the service is started, and it is said.)
    let secured = secure_data_dir(data_dir, account);
    let firewall = allow_office_network(&exe, https_port);
    start_and_wait(&service, data_dir)?;
    println!("The service {DISPLAY_NAME} is running, and starts with Windows.");
    match &secured {
        Ok(()) => println!("The records are in {} (administrators and the service only).", data_dir.display()),
        Err(e) => println!("Note: Staff Board is running, but its records in {} could not be closed to the other users of this computer ({e:#}). Run the installer again as administrator.", data_dir.display()),
    }
    println!("On this computer, open Staff Board from the Start menu.");
    match tls::office_addresses().first() {
        Some(ip) if https_port == server::HTTPS_PORT => println!("The other computers use the address {ip}, or {}. Their connection code is in Settings, Other computers.", tls::computer_name()),
        Some(ip) => println!("The other computers use the address {ip}:{https_port}. Their connection code is in Settings, Other computers."),
        None => println!("This computer has no office network address right now."),
    }
    if on_public_network() {
        println!(
            "Note: this computer's network is set to Public, so Windows Firewall lets nothing in from it. Set it to Private (Settings, Network & internet, the network's properties), or ask your IT company, so the other computers can connect."
        );
    }
    if let Err(e) = firewall {
        println!("Windows Firewall wasn't changed ({e:#}). Allow {} in on TCP port {https_port} for the office network.", exe.display());
    }
    Ok(())
}

const NOT_INSTALLED: &str = "The service isn't installed on this computer.";

/// `service remove`: stop the service and remove it. The records stay.
pub fn remove() -> Result<()> {
    let m = manager(SC_MANAGER_CONNECT)?;
    let Some(service) = open(&m, SERVICE_STOP | SERVICE_QUERY_STATUS | SERVICE_QUERY_CONFIG | DELETE)? else {
        remove_firewall_rule();
        println!("{NOT_INSTALLED}");
        return Ok(());
    };
    let how = How::read(&command_line_of(&service).unwrap_or_default());
    stop_and_wait(&service)?;
    // SAFETY: a valid handle opened with DELETE access.
    if unsafe { DeleteService(service.0) } == 0 {
        let e = os_error();
        if !is(&e, ERROR_SERVICE_MARKED_FOR_DELETE) {
            return Err(failed("removing the service", e));
        }
    }
    remove_firewall_rule();
    println!("The service {DISPLAY_NAME} has been removed.");
    println!("The records are still in {}.", how.data_dir.display());
    Ok(())
}

/// `service start`.
pub fn start() -> Result<()> {
    let m = manager(SC_MANAGER_CONNECT)?;
    let Some(service) = open(&m, SERVICE_START | SERVICE_QUERY_STATUS | SERVICE_QUERY_CONFIG)? else {
        println!("{NOT_INSTALLED}");
        return Ok(());
    };
    start_and_wait(&service, &How::read(&command_line_of(&service).unwrap_or_default()).data_dir)?;
    println!("The service {DISPLAY_NAME} is running.");
    Ok(())
}

/// `service stop`.
pub fn stop() -> Result<()> {
    let m = manager(SC_MANAGER_CONNECT)?;
    let Some(service) = open(&m, SERVICE_STOP | SERVICE_QUERY_STATUS)? else {
        println!("{NOT_INSTALLED}");
        return Ok(());
    };
    stop_and_wait(&service)?;
    println!("The service {DISPLAY_NAME} has stopped. Nobody can open the records until it is started again.");
    Ok(())
}

/// `service status`.
pub fn status() -> Result<()> {
    let m = manager(SC_MANAGER_CONNECT)?;
    let Some(service) = open(&m, SERVICE_QUERY_STATUS | SERVICE_QUERY_CONFIG)? else {
        println!("{NOT_INSTALLED}");
        return Ok(());
    };
    let status = status_of(&service)?;
    let how = How::read(&command_line_of(&service).unwrap_or_default());
    let state = match status.dwCurrentState {
        SERVICE_RUNNING => "running".to_string(),
        SERVICE_START_PENDING => "starting".to_string(),
        SERVICE_STOP_PENDING => "stopping".to_string(),
        SERVICE_STOPPED if status.dwWin32ExitCode != NO_ERROR => format!("stopped ({})", why_stopped(&status, &how.data_dir)),
        SERVICE_STOPPED => "stopped".to_string(),
        other => format!("in state {other}"),
    };
    println!("The service {DISPLAY_NAME} is {state}.");
    println!("Records: {}", how.data_dir.display());
    println!("On this computer: http://127.0.0.1:{}", how.port);
    let all: Vec<String> = tls::office_addresses().iter().map(|ip| format!("{ip}:{}", how.https_port)).collect();
    println!("For the other computers: {}", if all.is_empty() { "no office network address right now".into() } else { all.join(", ") });
    Ok(())
}

// ----- running as the service ------------------------------------------------------------------

static CONFIG: OnceLock<How> = OnceLock::new();
static STATUS_HANDLE: AtomicPtr<c_void> = AtomicPtr::new(null_mut());
static CHECKPOINT: AtomicU32 = AtomicU32::new(0);
static STOPPING: AtomicBool = AtomicBool::new(false);
static STOP: Mutex<Option<tokio::sync::oneshot::Sender<()>>> = Mutex::new(None);

/// `service run`, which Windows starts: serve until Windows says stop.
pub fn run(how: How) -> Result<()> {
    let _ = CONFIG.set(how);
    let mut name = wide(NAME);
    let table = [
        SERVICE_TABLE_ENTRYW { lpServiceName: name.as_mut_ptr(), lpServiceProc: Some(service_main) },
        SERVICE_TABLE_ENTRYW { lpServiceName: null_mut(), lpServiceProc: None },
    ];
    // SAFETY: the table ends with an empty entry and outlives the call, which returns once the
    // service has stopped.
    if unsafe { StartServiceCtrlDispatcherW(table.as_ptr()) } == 0 {
        let e = os_error();
        if is(&e, ERROR_FAILED_SERVICE_CONTROLLER_CONNECT) {
            bail!("this is how Windows runs the service. To run the main copy in this window instead: staff-board-cli serve");
        }
        bail!("couldn't run as a Windows service: {e}");
    }
    Ok(())
}

fn set_status(state: u32, exit: u32, specific: u32, wait_hint: u32) {
    let handle: SERVICE_STATUS_HANDLE = STATUS_HANDLE.load(Ordering::SeqCst);
    if handle.is_null() {
        return;
    }
    let pending = matches!(state, SERVICE_START_PENDING | SERVICE_STOP_PENDING);
    let status = SERVICE_STATUS {
        dwServiceType: SERVICE_WIN32_OWN_PROCESS,
        dwCurrentState: state,
        dwControlsAccepted: if state == SERVICE_RUNNING { SERVICE_ACCEPT_STOP | SERVICE_ACCEPT_SHUTDOWN } else { 0 },
        dwWin32ExitCode: exit,
        dwServiceSpecificExitCode: specific,
        dwCheckPoint: if pending { CHECKPOINT.fetch_add(1, Ordering::SeqCst) + 1 } else { 0 },
        dwWaitHint: wait_hint,
    };
    // SAFETY: the handle from RegisterServiceCtrlHandlerExW and a filled-in status.
    unsafe { SetServiceStatus(handle, &status) };
}

fn report(state: u32, wait_hint: u32) {
    set_status(state, NO_ERROR, 0, wait_hint);
}

fn report_stopped(code: u32) {
    if code == 0 { set_status(SERVICE_STOPPED, NO_ERROR, 0, 0) } else { set_status(SERVICE_STOPPED, ERROR_SERVICE_SPECIFIC_ERROR, code, 0) }
}

/// Tell the server to finish (Windows asked the service to stop, or is shutting down).
fn ask_to_stop() {
    if let Some(tx) = STOP.lock().unwrap_or_else(|e| e.into_inner()).take() {
        let _ = tx.send(());
    }
}

unsafe extern "system" fn control(code: u32, _event: u32, _data: *mut c_void, _context: *mut c_void) -> u32 {
    match code {
        SERVICE_CONTROL_STOP | SERVICE_CONTROL_SHUTDOWN => {
            STOPPING.store(true, Ordering::SeqCst);
            report(SERVICE_STOP_PENDING, 20_000);
            ask_to_stop();
            // Requests still going after 15 seconds don't hold the service up.
            std::thread::spawn(|| {
                std::thread::sleep(Duration::from_secs(15));
                tracing::warn!("stopping without waiting any longer for open requests");
                // Stopping as asked is closing properly (crate::problems).
                if let Some(how) = CONFIG.get() {
                    crate::problems::closed(&how.data_dir);
                }
                report_stopped(0);
                std::process::exit(0);
            });
            NO_ERROR
        }
        SERVICE_CONTROL_INTERROGATE => NO_ERROR,
        _ => ERROR_CALL_NOT_IMPLEMENTED,
    }
}

unsafe extern "system" fn service_main(_argc: u32, _argv: *mut windows_sys::core::PWSTR) {
    let name = wide(NAME);
    // SAFETY: a NUL-terminated name and a handler that lives as long as the program.
    let handle = unsafe { RegisterServiceCtrlHandlerExW(name.as_ptr(), Some(control), null()) };
    if handle.is_null() {
        tracing::error!("couldn't register with Windows as a service: {}", os_error());
        return;
    }
    STATUS_HANDLE.store(handle, Ordering::SeqCst);
    report(SERVICE_START_PENDING, 30_000);
    let code = match CONFIG.get() {
        Some(how) => serve(how.clone()),
        None => FAILED,
    };
    report_stopped(code);
}

/// The server, as the service. Returns the service's exit code (0 when stopped as asked).
fn serve(how: How) -> u32 {
    tracing::info!("starting as the Windows service \"{NAME}\"");
    crate::sealed::seal_for_this_computer();
    // At start-up the network may not be ready: wait up to a minute for an office address.
    let since = Instant::now();
    while tls::office_addresses().is_empty() && since.elapsed() < Duration::from_secs(60) && !STOPPING.load(Ordering::SeqCst) {
        report(SERVICE_START_PENDING, 10_000);
        std::thread::sleep(Duration::from_secs(2));
    }
    if tls::office_addresses().is_empty() {
        tracing::warn!("no office network address yet; the other computers need one");
    }
    let (stop_tx, stop_rx) = tokio::sync::oneshot::channel::<()>();
    *STOP.lock().unwrap_or_else(|e| e.into_inner()) = Some(stop_tx);
    if STOPPING.load(Ordering::SeqCst) {
        ask_to_stop();
    }
    let listened = std::sync::Arc::new(AtomicBool::new(false));
    let heard = listened.clone();
    let ready = move |r: Ready| {
        if let Ready::Listening { .. } = r {
            heard.store(true, Ordering::SeqCst);
            report(SERVICE_RUNNING, 0);
        }
    };
    let args = Serve { port: how.port, https_port: Some(how.https_port), service: true, ..Default::default() };
    let served = crate::cli::block_on(server::serve(how.data_dir, args, ready, async {
        let _ = stop_rx.await;
    }));
    match served {
        Ok(()) if listened.load(Ordering::SeqCst) => 0,
        Ok(()) => {
            tracing::error!("Staff Board runs on port {} of this computer already (perhaps started by someone signed in). Close it, then start the service again.", how.port);
            PORT_TAKEN
        }
        Err(e) => {
            tracing::error!("{e:#}");
            if format!("{e:#}").contains("used by another program") { PORT_TAKEN } else { FAILED }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_registered_command_line_gives_back_its_ports_and_data_folder() {
        let how = How { port: 8950, https_port: 8953, data_dir: PathBuf::from(r"C:\ProgramData\Staff Board") };
        let line = how.line(Path::new(r"C:\Program Files\Staff Board\staff-board-cli.exe"));
        assert_eq!(line, r#""C:\Program Files\Staff Board\staff-board-cli.exe" --data-dir "C:\ProgramData\Staff Board" service run --port 8950 --https-port 8953"#);
        assert_eq!(How::read(&line), how);
        assert_eq!(words(&line)[0], r"C:\Program Files\Staff Board\staff-board-cli.exe");
        // Written by hand (sc config), or without ports: the usual ones.
        assert_eq!(How::read(r"C:\Board\staff-board-cli.exe --data-dir=D:\Records service run"), How { port: server::PORT, https_port: server::HTTPS_PORT, data_dir: PathBuf::from(r"D:\Records") });
    }

    #[test]
    fn the_data_folder_is_a_folder_of_its_own() {
        // What is in it (in a temporary folder, which is in this user's folder: the contents rule alone).
        let base = std::env::temp_dir().join("staff-board-tests").join(crate::random_name());
        assert!(check_data_dir_contents(&base.join("new")).is_ok(), "a new folder");
        std::fs::create_dir_all(base.join("empty")).unwrap();
        assert!(check_data_dir_contents(&base.join("empty")).is_ok(), "an empty one");
        std::fs::create_dir_all(base.join("ours").join("files")).unwrap();
        assert!(check_data_dir_contents(&base.join("ours")).is_ok(), "the records already");
        std::fs::create_dir_all(base.join("busy")).unwrap();
        std::fs::write(base.join("busy").join("other.txt"), "x").unwrap();
        let err = check_data_dir_contents(&base.join("busy")).unwrap_err().to_string();
        assert!(err.contains("holds other things"), "{err}");
        std::fs::write(base.join("file"), "x").unwrap();
        assert!(check_data_dir_contents(&base.join("file")).is_err(), "not a file");
        let _ = std::fs::remove_dir_all(&base);
        assert_eq!(tidy_path(Path::new(r"D:\Records\")), PathBuf::from(r"D:\Records"), "no trailing backslash to end the quoted path early");
        assert!(check_data_dir(Path::new(r"C:\")).is_err(), "not a whole drive");
        assert!(check_data_dir(Path::new("Records")).is_err(), "a full path");
        if let Some(home) = dirs::home_dir() {
            let err = check_data_dir(&home.join("Documents").join("Records")).unwrap_err().to_string();
            assert!(err.contains("in a user's folder"), "{err}");
        }
    }

    #[test]
    fn run_outside_windows_service_manager_explains_itself() {
        let how = How { port: 8950, https_port: 8953, data_dir: std::env::temp_dir().join("staff-board-service-test") };
        let err = run(how).unwrap_err().to_string();
        assert!(err.contains("staff-board-cli serve"), "{err}");
    }
}
