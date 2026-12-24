//! The window: the main copy's pages, shown with Microsoft Edge WebView2 (part of Windows 10 and
//! 11) in a window of their own.
//!
//! What it opens onto ([`Onto`]):
//! - on another computer, the office's main copy over https. Its certificate is checked against
//!   the authority kept when this computer was connected (crate::tls), so no other server can pass
//!   for it, and Windows needs nothing installed;
//! - on the server, the Windows service on this computer;
//! - without the service, records kept by this program itself: then closing the window leaves it
//!   beside the clock, so the other computers can go on;
//! - the first time, a page of its own that asks which of these this computer is.
//!
//! The pages may ask the window a few things about this computer (`StaffBoardWindow` in core.js): to
//! keep the key of the AI assistant, and which main copy is used. Nothing else of the computer.
//! WebView2 keeps its own data in %LOCALAPPDATA%\Staff Board\window; no records are kept there.

use std::borrow::Cow;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tao::dpi::LogicalSize;
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy};
use tao::platform::run_return::EventLoopExtRunReturn;
use tao::platform::windows::IconExtWindows;
use tao::window::{Icon, Window, WindowBuilder};
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use windows_core::Interface;
use windows_sys::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, LocalFree, WAIT_TIMEOUT};
use windows_sys::Win32::Security::Authorization::{ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1};
use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;
use windows_sys::Win32::System::Threading::{
    CreateEventW, EVENT_MODIFY_STATE, INFINITE, OpenEventW, OpenProcess, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE, SetEvent, TerminateProcess, WaitForMultipleObjects,
    WaitForSingleObject,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    ASFW_ANY, AllowSetForegroundWindow, IDYES, MB_ICONERROR, MB_ICONINFORMATION, MB_ICONQUESTION, MB_OK, MB_SETFOREGROUND, MB_YESNO, MessageBoxW,
};
use wry::http::Response;
use wry::{NewWindowResponse, WebContext, WebViewBuilder, WebViewBuilderExtWindows, WebViewExtWindows};

use crate::office::{self, Place};
use crate::server::{self, Ready, Serve};
use crate::tls::Office;
use crate::{APP_NAME, demo, tls, web};

/// WebView2's options: wry's own, and no proxy. The window shows only the main copy and this
/// computer, and looking for a proxy can stall it on some office networks.
const BROWSER_ARGS: &str = "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection --no-proxy-server";
/// What WebView2 answers while its folder is held by another browser (ERROR_BUSY).
const IN_USE: windows_core::HRESULT = windows_core::HRESULT(0x8007_00AA_u32.cast_signed());
/// The program's own pages (wry gives a protocol named board this address).
const OWN: &str = "http://board.localhost";

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// A Windows message box: this program has no console.
pub fn message(serious: bool, title: &str, text: &str) {
    let (title, text) = (wide(title), wide(text));
    let icon = if serious { MB_ICONERROR } else { MB_ICONINFORMATION };
    // SAFETY: NUL-terminated strings that outlive the call.
    unsafe { MessageBoxW(std::ptr::null_mut(), text.as_ptr(), title.as_ptr(), MB_OK | icon | MB_SETFOREGROUND) };
}

fn yes(title: &str, text: &str) -> bool {
    let (title, text) = (wide(title), wide(text));
    // SAFETY: as above.
    unsafe { MessageBoxW(std::ptr::null_mut(), text.as_ptr(), title.as_ptr(), MB_YESNO | MB_ICONQUESTION | MB_SETFOREGROUND) == IDYES }
}

// ----- one window for each Windows user ----------------------------------------------------------------------

/// The two signals of a running window, by name, within this Windows session: come to the front, and
/// close.
struct Signals {
    front: HANDLE,
    quit: HANDLE,
}

// SAFETY: handles to Windows events may be used from any thread.
unsafe impl Send for Signals {}

fn signal_name(demo: bool, what: &str) -> Vec<u16> {
    wide(&format!("Local\\StaffBoard window{} {what}", if demo { " demo" } else { "" }))
}

impl Signals {
    /// None: another window of this Windows user has them (it was brought to the front).
    fn take(demo: bool) -> Result<Option<Self>> {
        // Whoever is signed in here may only raise them; the installer runs as an administrator.
        let who = wide("D:(A;;0x100002;;;WD)(A;;GA;;;OW)(A;;GA;;;BA)");
        let mut sd = std::ptr::null_mut();
        // SAFETY: a NUL-terminated string in; the descriptor is freed below, after its last use.
        if unsafe { ConvertStringSecurityDescriptorToSecurityDescriptorW(who.as_ptr(), SDDL_REVISION_1, &mut sd, std::ptr::null_mut()) } == 0 {
            return Err(std::io::Error::last_os_error()).context("starting the window");
        }
        let how = SECURITY_ATTRIBUTES { nLength: size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: sd, bInheritHandle: 0 };
        let make = |what: &str| {
            let name = signal_name(demo, what);
            // SAFETY: valid pointers for the length of the call. The error is read at once.
            unsafe {
                let h = CreateEventW(&how, 0, 0, name.as_ptr());
                (h, h.is_null() || GetLastError() == ERROR_ALREADY_EXISTS)
            }
        };
        let (front, taken) = make("front");
        let (quit, _) = make("quit");
        // SAFETY: made by the call above.
        unsafe { LocalFree(sd as _) };
        if !taken && !quit.is_null() {
            return Ok(Some(Self { front, quit }));
        }
        // SAFETY: handles made above; closed once.
        unsafe {
            if !front.is_null() {
                // Windows lets only the program just started hand the front to another one.
                AllowSetForegroundWindow(ASFW_ANY);
                SetEvent(front);
                CloseHandle(front);
            }
            if !quit.is_null() {
                CloseHandle(quit);
            }
        }
        Ok(None)
    }

    /// Pass them on to the window for as long as the program runs.
    fn watch(self, tell: Tell) {
        std::thread::spawn(move || {
            let all = self;
            let handles = [all.front, all.quit];
            loop {
                // SAFETY: two valid handles that live as long as this thread.
                match unsafe { WaitForMultipleObjects(2, handles.as_ptr(), 0, INFINITE) } {
                    0 => tell.send(What::Front),
                    1 => tell.send(What::Quit { ask: false }),
                    _ => return,
                }
            }
        });
    }
}

/// Close the windows of this Windows session (the installer does before an update), and wait until
/// they have: the program's own (`false`), the demonstration's (`true`) or both.
pub fn quit_running(which: &[bool]) -> bool {
    let mut any = false;
    for demo in which {
        let quit = signal_name(*demo, "quit");
        let there = || {
            // SAFETY: a NUL-terminated name; the handle is closed at once or below.
            let h = unsafe { OpenEventW(EVENT_MODIFY_STATE, 0, quit.as_ptr()) };
            (!h.is_null()).then_some(h)
        };
        let Some(h) = there() else { continue };
        any = true;
        // SAFETY: a valid handle, closed once. (Held, it would keep the name alive.)
        unsafe {
            SetEvent(h);
            CloseHandle(h);
        }
        for _ in 0..40 {
            std::thread::sleep(Duration::from_millis(500));
            match there() {
                // SAFETY: as above.
                Some(h) => unsafe { CloseHandle(h) },
                None => break,
            };
        }
    }
    any
}

// ----- what the window is on ----------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
enum Onto {
    /// Asking what this computer is.
    Choosing,
    /// The main copy on this computer: the Windows service, or this program itself.
    Here { port: u16 },
    /// The office's main copy, on another computer.
    Main(Office),
}

impl Onto {
    fn origin(&self) -> Option<String> {
        match self {
            Onto::Choosing => None,
            Onto::Here { port } => Some(format!("http://127.0.0.1:{port}")),
            Onto::Main(o) => Some(o.origin()),
        }
    }

    async fn answers(&self) -> bool {
        let wait = Duration::from_secs(4);
        match self {
            Onto::Choosing => false,
            Onto::Here { port } => server::already_running(*port).await,
            Onto::Main(o) => o.ask("GET", "/hello", &[], Vec::new(), wait).await.is_ok_and(|a| a.status == 200),
        }
    }
}

enum What {
    Front,
    /// Close the program: from the menu beside the clock (`ask` first), or the installer.
    Quit { ask: bool },
    /// The page and its browser have closed: the program can end.
    Closed,
    Title(String),
    /// One of the program's own pages.
    Own(&'static str),
    /// The first page of the records.
    Records,
    /// An answer to something a page asked.
    Script(String),
    /// Records are kept by this program from now on: it stays beside the clock when closed.
    Keeps,
    Fail(String),
}

#[derive(Clone)]
struct Tell(Arc<Mutex<EventLoopProxy<What>>>);

impl Tell {
    fn send(&self, what: What) {
        let _ = self.0.lock().unwrap_or_else(|e| e.into_inner()).send_event(what);
    }
}

/// What the window's parts share.
struct Now {
    onto: Mutex<Onto>,
    /// This Windows user's folder of the program.
    local: PathBuf,
    /// Where this program keeps records itself, when it does.
    records: PathBuf,
    demo: bool,
    rt: tokio::runtime::Handle,
    tell: Tell,
    /// Ends the server that runs in this program.
    stop: Mutex<Option<tokio::sync::oneshot::Sender<()>>>,
    /// Told when that server has ended.
    ended: Mutex<Option<std::sync::mpsc::Receiver<()>>>,
}

impl Now {
    fn onto(&self) -> Onto {
        self.onto.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn turn_to(&self, onto: Onto) {
        *self.onto.lock().unwrap_or_else(|e| e.into_inner()) = onto;
    }

    fn place(&self) -> Place {
        match self.onto() {
            Onto::Main(o) => Place::Main(o),
            Onto::Here { port } => Place::Here(port),
            Onto::Choosing => office::place(&self.local, self.demo),
        }
    }

    /// Show the records as soon as they answer, and a page that waits until then.
    fn go(self: &Arc<Self>) {
        let me = self.clone();
        self.rt.spawn(async move {
            let onto = me.onto();
            let mut waiting = false;
            loop {
                if onto.answers().await {
                    me.tell.send(What::Records);
                    return;
                }
                if !waiting {
                    waiting = true;
                    if matches!(onto, Onto::Here { .. }) && office::service().is_some_and(|s| !s.running) {
                        crate::winservice::start_quietly();
                    }
                    me.tell.send(What::Own("waiting"));
                }
                tokio::time::sleep(Duration::from_secs(2)).await;
                if me.onto() != onto {
                    return;
                }
            }
        });
    }

    /// Keep the records in this program, and show them.
    fn serve(self: &Arc<Self>, how: Serve) {
        let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
        let (end, ended) = std::sync::mpsc::channel();
        *self.stop.lock().unwrap_or_else(|e| e.into_inner()) = Some(stop);
        *self.ended.lock().unwrap_or_else(|e| e.into_inner()) = Some(ended);
        self.turn_to(Onto::Here { port: how.port });
        let me = self.clone();
        self.rt.spawn(async move {
            let tell = me.tell.clone();
            let ready = move |r: Ready| {
                if let Ready::Listening { .. } = r {
                    tell.send(What::Keeps);
                }
                tell.send(What::Records);
            };
            let done = server::serve(me.records.clone(), how, ready, async {
                let _ = stopped.await;
            });
            if let Err(e) = done.await {
                me.tell.send(What::Fail(format!("{e:#}")));
            }
            let _ = end.send(());
        });
    }

    /// Close the records properly before the program ends.
    fn close(&self) {
        if let Some(stop) = self.stop.lock().unwrap_or_else(|e| e.into_inner()).take() {
            let _ = stop.send(());
            if let Some(ended) = self.ended.lock().unwrap_or_else(|e| e.into_inner()).take() {
                let _ = ended.recv_timeout(Duration::from_secs(10));
            }
        }
    }

    // ----- what pages ask -----

    fn asked(self: &Arc<Self>, page: &str, body: &str) {
        let Ok(asked) = serde_json::from_str::<Value>(body) else { return };
        let Some(id) = asked["id"].as_u64() else { return };
        let cmd = asked["cmd"].as_str().unwrap_or("").to_string();
        // Only from the program's own pages, and the ones of the records it is on.
        let own = is_under(page, OWN);
        let records = self.onto().origin().is_some_and(|o| is_under(page, &o));
        let tell = self.tell.clone();
        let answer = move |v: Value| tell.send(What::Script(format!("window.StaffBoardWindow && window.StaffBoardWindow.answer({id}, {v})")));
        match cmd.as_str() {
            "where" if own || records => answer(self.where_words()),
            "choose" if own || records => self.tell.send(What::Own("choose")),
            // Someone pressed a notification this window showed.
            "front" if records => self.tell.send(What::Front),
            "ai-status" if records => answer(office::ai_status(&self.local, &self.place())),
            "ai-connect" if records => {
                let me = self.clone();
                let key = asked["key"].as_str().unwrap_or("").to_string();
                self.rt.spawn_blocking(move || answer(office::connect(&me.local, &me.place(), &key)));
            }
            "main-here" if own => {
                // (Kept, so that the next start finds them here too.)
                if let Err(e) = office::stay_here(&self.local) {
                    tracing::error!("remembering that the boards are on this computer: {e:#}");
                }
                self.serve(own_server());
                answer(json!({"ok": true}));
            }
            "demo" if own => {
                let started = std::env::current_exe().and_then(|exe| std::process::Command::new(exe).arg("demo").spawn());
                answer(json!({"ok": started.is_ok()}));
            }
            // A program of its own does it: this one has to close for that.
            "remove-demo" if self.demo && records => {
                let started = std::env::current_exe().and_then(|exe| std::process::Command::new(exe).arg("remove-demo").spawn());
                answer(json!({"ok": started.is_ok()}));
            }
            "back" if own => {
                if let Some(o) = office::main_copy(&self.local) {
                    self.turn_to(Onto::Main(o));
                    self.go();
                }
            }
            "connect" if own => {
                let me = self.clone();
                let text = |k: &str| asked[k].as_str().unwrap_or("").trim().to_string();
                let (address, code) = (text("address"), text("code"));
                self.rt.spawn(async move {
                    match me.connect(&address, &code).await {
                        Ok(()) => {
                            answer(json!({"ok": true}));
                            me.go();
                        }
                        Err(e) => answer(json!({"ok": false, "error": format!("{e:#}")})),
                    }
                });
            }
            other => tracing::warn!("a page at {page} asked the window for “{other}”, which it can't do"),
        }
    }

    fn where_words(&self) -> Value {
        let (onto, address) = match self.onto() {
            Onto::Choosing => ("nothing", String::new()),
            Onto::Here { port } => ("here", format!("127.0.0.1:{port}")),
            Onto::Main(o) if o.port == server::HTTPS_PORT => ("main", o.host),
            Onto::Main(o) => ("main", format!("{}:{}", o.host, o.port)),
        };
        json!({"onto": onto, "address": address, "computer": tls::computer_name(), "demo": self.demo})
    }

    /// Use the main copy at `address`. Without a code: the one used now has moved there.
    async fn connect(&self, address: &str, code: &str) -> Result<()> {
        let found = if code.is_empty() {
            let Some(had) = office::main_copy(&self.local) else { bail!("Type the connection code too. It is on the main copy, under Settings, Other computers.") };
            let (host, port) = tls::typed_address(address, server::HTTPS_PORT).context("Type the main copy's address, for example 192.168.1.20.")?;
            let there = Office { host, port, ..had };
            if !Onto::Main(there.clone()).answers().await {
                bail!("The office's main copy doesn't answer at {}. Check the address and that the server is on. If it is another main copy, choose “Use another main copy”.", there.host);
            }
            there
        } else {
            office::meet(address, code).await?
        };
        office::use_main_copy(&self.local, &found)?;
        tracing::info!("this computer uses the main copy at {}:{}", found.host, found.port);
        self.turn_to(Onto::Main(found));
        Ok(())
    }

    /// One of the program's own pages, or a file they use.
    fn page(&self, path: &str) -> Response<Cow<'static, [u8]>> {
        let (status, kind, body): (u16, &str, Cow<'static, [u8]>) = match path.trim_start_matches('/') {
            name @ ("choose" | "waiting") => {
                let had = office::main_copy(&self.local).is_some();
                let html = web::own_page(&json!({"mode": name, "where": self.where_words(), "had": had, "demo": self.demo}));
                (200, "text/html; charset=utf-8", Cow::Owned(html.into_bytes()))
            }
            other => match other.strip_prefix("static/").and_then(web::own_file) {
                Some((kind, bytes)) => (200, kind, bytes),
                None => (404, "text/plain", Cow::Borrowed(&b"not here"[..])),
            },
        };
        let answer = Response::builder().status(status).header("Content-Type", kind).header("Content-Security-Policy", web::POLICY).header("Cache-Control", "no-store");
        answer.body(body).unwrap_or_default()
    }
}

fn is_under(page: &str, origin: &str) -> bool {
    page == origin || page.strip_prefix(origin).is_some_and(|rest| rest.starts_with('/'))
}

/// What pages can ask the window. (Frozen: a page can't put something else in its place.)
const ASK_JS: &str = r#"(function () {
  if (window.top !== window || window.StaffBoardWindow) return;
  const waiting = new Map(); let n = 0;
  Object.defineProperty(window, "StaffBoardWindow", { value: Object.freeze({
    ask(cmd, data) { return new Promise((done) => { const id = ++n; waiting.set(id, done); window.ipc.postMessage(JSON.stringify(Object.assign({}, data, { cmd, id }))); }); },
    answer(id, what) { const done = waiting.get(id); if (done) { waiting.delete(id); done(what); } },
  }) });
})();"#;

// ----- the window -----------------------------------------------------------------------------------------------

#[derive(Serialize, Deserialize)]
struct WindowState {
    width: f64,
    height: f64,
    maximized: bool,
    /// The note that it keeps running beside the clock was shown.
    #[serde(default)]
    noted: bool,
}

impl Default for WindowState {
    fn default() -> Self {
        Self { width: 1340.0, height: 880.0, maximized: false, noted: false }
    }
}

impl WindowState {
    fn read(file: &Path) -> Self {
        std::fs::read_to_string(file).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
    }

    fn keep(&self, file: &Path) {
        if let Ok(text) = serde_json::to_string(self) {
            let _ = std::fs::write(file, text);
        }
    }
}

fn keep_size(window: &Window, file: &Path) {
    let mut state = WindowState::read(file);
    state.maximized = window.is_maximized();
    if !state.maximized && !window.is_minimized() {
        let size: LogicalSize<f64> = window.inner_size().to_logical(window.scale_factor());
        (state.width, state.height) = (size.width, size.height);
    }
    state.keep(file);
}

/// The icon beside the clock: a click opens the window, its menu closes the program. None when
/// there is no such place (then closing the window closes the program).
fn beside_the_clock(tell: &Tell) -> Option<TrayIcon> {
    let open = MenuItem::with_id("open", "Open Staff Board", true, None);
    let quit = MenuItem::with_id("quit", "Close Staff Board completely", true, None);
    let menu = Menu::with_items(&[&open, &PredefinedMenuItem::separator(), &quit]).ok()?;
    let tray = TrayIconBuilder::new()
        .with_icon(tray_icon::Icon::from_resource(1, None).ok()?)
        .with_tooltip("Staff Board: the main copy is running")
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(false)
        .build()
        .inspect_err(|e| tracing::warn!("no icon beside the clock, so closing the window closes the program: {e}"))
        .ok()?;
    let clicks = tell.clone();
    TrayIconEvent::set_event_handler(Some(move |e: TrayIconEvent| {
        if matches!(e, TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } | TrayIconEvent::DoubleClick { button: MouseButton::Left, .. }) {
            clicks.send(What::Front);
        }
    }));
    let choices = tell.clone();
    MenuEvent::set_event_handler(Some(move |e: MenuEvent| choices.send(if e.id == "quit" { What::Quit { ask: true } } else { What::Front })));
    Some(tray)
}

/// The main copy this window runs itself. (A trial's is only for this computer, so Windows' firewall
/// needn't ask about it.)
fn own_server() -> Serve {
    office::trial_port().map(|port| Serve { port, https_port: None, ..Default::default() }).unwrap_or_default()
}

/// What to open onto, from what is on this computer.
fn find(local: &Path, records: &Path, given: bool, demo: bool) -> (Onto, Option<Serve>) {
    if demo {
        return (Onto::Here { port: office::DEMO_PORT }, Some(demo::serve()));
    }
    if !given {
        if let Some(o) = office::main_copy(local) {
            return (Onto::Main(o), None);
        }
        if let Some(s) = office::service() {
            return (Onto::Here { port: s.how.port }, None);
        }
    }
    if given || records.join(board_store::DB_FILE).is_file() {
        let how = own_server();
        return (Onto::Here { port: how.port }, Some(how));
    }
    (Onto::Choosing, None)
}

/// Open the window, and return when the program closes. `hidden`: start beside the clock.
pub fn open(data_dir: Option<PathBuf>, hidden: bool, demo: bool) -> Result<()> {
    let Some(signals) = Signals::take(demo)? else { return Ok(()) };
    let local = office::local_dir()?;
    let given = data_dir.is_some();
    let records = if demo { demo::prepare()? } else { data_dir.map_or_else(crate::cli::own_data_dir, Ok)? };
    let (onto, serve) = find(&local, &records, given, demo);
    let version = match wry::webview_version() {
        Ok(v) => v,
        Err(e) => return without_a_window(&onto, &e.to_string()),
    };
    let dir = local.join(if demo { "window-demo" } else { "window" });
    std::fs::create_dir_all(&dir)?;
    let state_file = dir.join("window.json");
    let saved = WindowState::read(&state_file);

    let runtime = tokio::runtime::Builder::new_multi_thread().enable_all().build().context("starting")?;
    let mut event_loop = EventLoopBuilder::<What>::with_user_event().build();
    let tell = Tell(Arc::new(Mutex::new(event_loop.create_proxy())));
    signals.watch(tell.clone());
    let now = Arc::new(Now {
        onto: Mutex::new(onto.clone()),
        local,
        records,
        demo,
        rt: runtime.handle().clone(),
        tell: tell.clone(),
        stop: Mutex::default(),
        ended: Mutex::default(),
    });

    let name = if demo { "Staff Board, demonstration" } else { APP_NAME };
    let window = WindowBuilder::new()
        .with_title(name)
        .with_inner_size(LogicalSize::new(saved.width.max(900.0), saved.height.max(600.0)))
        .with_min_inner_size(LogicalSize::new(720.0, 520.0))
        .with_maximized(saved.maximized)
        // Resource 1 is the icon build.rs puts into the program.
        .with_window_icon(Icon::from_resource(1, None).ok())
        .with_visible(false)
        .build(&event_loop)
        .context("opening the window")?;

    let guide = web::beside(web::GUIDE);
    let major = version.split('.').next().unwrap_or("140");
    let agent = format!(
        "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/{major}.0.0.0 Safari/537.36 Edg/{major}.0.0.0 StaffBoard/{} ({})",
        env!("CARGO_PKG_VERSION"),
        tls::computer_name()
    );
    let mut context = WebContext::new(Some(dir.join("WebView2")));
    let mut tries = 0;
    let webview = loop {
        let (pages, asks, goes, opens) = (now.clone(), now.clone(), now.clone(), now.clone());
        let (titles, guide) = (tell.clone(), guide.clone());
        let made = WebViewBuilder::new_with_web_context(&mut context)
            .with_additional_browser_args(BROWSER_ARGS)
            .with_devtools(cfg!(debug_assertions))
            .with_background_color((246, 245, 242, 255))
            .with_user_agent(agent.clone())
            .with_initialization_script(ASK_JS)
            .with_custom_protocol("board".into(), move |_, req| pages.page(req.uri().path()))
            .with_ipc_handler(move |req| asks.asked(&req.uri().to_string(), req.body()))
            // Other websites open in the normal browser, not in here.
            .with_navigation_handler(move |to| {
                let ours = is_under(&to, OWN) || goes.onto().origin().is_some_and(|o| is_under(&to, &o)) || ["about:", "blob:", "data:"].iter().any(|s| to.starts_with(s));
                if !ours {
                    open_outside(&to);
                }
                ours
            })
            // The user guide opens as a PDF; the program's other pages stay in this window.
            .with_new_window_req_handler(move |to, _| {
                let Some(origin) = opens.onto().origin().filter(|o| is_under(&to, o)) else {
                    open_outside(&to);
                    return NewWindowResponse::Deny;
                };
                match &guide {
                    Some(pdf) if to.trim_start_matches(&origin).trim_end_matches('/') == "/help" => {
                        if let Err(e) = open::that_detached(pdf) {
                            tracing::warn!("opening the user guide: {e}");
                        }
                        NewWindowResponse::Deny
                    }
                    _ => NewWindowResponse::Allow,
                }
            })
            .with_document_title_changed_handler(move |t| titles.send(What::Title(t)))
            .with_html("<!doctype html><title>Staff Board</title>")
            .build(&window);
        match made {
            Ok(w) => break w,
            // The window before this one has only just closed.
            Err(wry::Error::WebView2Error(webview2_com::Error::WindowsError(e))) if e.code() == IN_USE && tries < 20 => {
                tries += 1;
                std::thread::sleep(Duration::from_millis(500));
            }
            Err(e) => return Err(e).context("showing the pages (Microsoft Edge WebView2)"),
        }
    };
    keep_nothing_typed(&webview);
    check_certificates(&webview, now.clone());
    allow_notifications(&webview, now.clone());
    watch_for_the_server_going(&webview, now.clone());
    let mut browser = Browser::of(&webview);
    let mut webview = Some(webview);

    match (&onto, serve) {
        (Onto::Choosing, _) => tell.send(What::Own("choose")),
        (_, Some(how)) => now.serve(how),
        _ => now.go(),
    }
    let mut tray = None;
    if !hidden {
        window.set_visible(true);
    }
    let shared = now.clone();
    event_loop.run_return(move |event, _, flow| {
        *flow = ControlFlow::Wait;
        // The page closes first, while this loop still runs: WebView2 needs it to end its browser.
        let mut leave = |webview: &mut Option<wry::WebView>| {
            window.set_visible(false);
            if webview.take().is_some() {
                let (browser, tell) = (browser.take(), shared.tell.clone());
                std::thread::spawn(move || {
                    if let Some(b) = browser {
                        b.ended();
                    }
                    tell.send(What::Closed);
                });
            }
        };
        match event {
            Event::WindowEvent { event: WindowEvent::CloseRequested, .. } => {
                keep_size(&window, &state_file);
                if tray.is_none() {
                    leave(&mut webview);
                    return;
                }
                window.set_visible(false);
                let mut state = WindowState::read(&state_file);
                if !state.noted {
                    state.noted = true;
                    state.keep(&state_file);
                    message(
                        false,
                        "Staff Board is still running",
                        "This computer is the main copy, so Staff Board keeps running beside the clock: the other computers and phones go on working, reminders go out, and the backup is made at night.\n\nClick its icon there to open it again (it may be under the ^ arrow). To close it completely, right-click the icon.",
                    );
                }
            }
            Event::UserEvent(what) => match what {
                What::Front if webview.is_none() => {}
                What::Front => {
                    window.set_minimized(false);
                    window.set_visible(true);
                    window.set_focus();
                }
                What::Quit { ask } => {
                    let sure = !ask || yes("Close Staff Board", "Close Staff Board completely?\n\nThis computer is the main copy: until it is opened again, nobody can use the boards, phones hear nothing, and no backup is made.");
                    if sure {
                        if window.is_visible() {
                            keep_size(&window, &state_file);
                        }
                        leave(&mut webview);
                    }
                }
                What::Title(t) => {
                    let t = t.trim();
                    window.set_title(if t.is_empty() || t.starts_with("http") { name } else { t });
                }
                What::Own(page) => {
                    if page == "choose" {
                        shared.turn_to(Onto::Choosing);
                    }
                    if let Some(w) = &webview {
                        let _ = w.load_url(&format!("{OWN}/{page}"));
                    }
                }
                What::Records => {
                    if let (Some(origin), Some(w)) = (shared.onto().origin(), &webview) {
                        let _ = w.load_url(&format!("{origin}/"));
                    }
                }
                What::Script(js) => {
                    if let Some(w) = &webview {
                        let _ = w.evaluate_script(&js);
                    }
                }
                // (The demonstration closes with its window.)
                What::Keeps if !shared.demo && tray.is_none() => tray = beside_the_clock(&shared.tell),
                What::Keeps => {}
                What::Fail(why) => {
                    tracing::error!("{why}");
                    message(true, "Staff Board could not start", &format!("{why}."));
                    leave(&mut webview);
                }
                What::Closed => *flow = ControlFlow::Exit,
            },
            _ => {}
        }
    });
    now.close();
    runtime.shutdown_timeout(Duration::from_secs(3));
    Ok(())
}

/// WebView2's browser, a process of its own that only this window uses. It ends when its page has
/// closed; should it stay, it would keep its memory and its hold on the window's folder.
struct Browser(HANDLE);

// SAFETY: a handle to a process may be used from any thread.
unsafe impl Send for Browser {}

impl Browser {
    fn of(webview: &wry::WebView) -> Option<Self> {
        let mut id = 0;
        // SAFETY: a COM call on the window's own thread; the handle is closed by drop.
        let process = unsafe {
            webview.webview().BrowserProcessId(&mut id).ok()?;
            OpenProcess(PROCESS_SYNCHRONIZE | PROCESS_TERMINATE, 0, id)
        };
        (!process.is_null()).then_some(Self(process))
    }

    /// Give it time to end by itself; what it keeps is written by then.
    fn ended(self) {
        // SAFETY: the handle is this window's own browser, held open since it started.
        unsafe {
            if WaitForSingleObject(self.0, 5000) == WAIT_TIMEOUT {
                tracing::info!("WebView2 was still there after the window closed, and was ended");
                TerminateProcess(self.0, 0);
                WaitForSingleObject(self.0, 2000);
            }
        }
    }
}

impl Drop for Browser {
    fn drop(&mut self) {
        // SAFETY: opened in `of`, closed once.
        unsafe { CloseHandle(self.0) };
    }
}

/// Without WebView2 (some servers): the pages in the normal browser.
fn without_a_window(onto: &Onto, why: &str) -> Result<()> {
    tracing::warn!("no WebView2: {why}");
    let Some(origin) = onto.origin() else {
        bail!("Staff Board's window needs the Microsoft Edge WebView2 Runtime, which this computer doesn't have. Install it from Microsoft's website (search for “WebView2 Runtime”), then open Staff Board again");
    };
    let more = match onto {
        Onto::Main(_) => "\n\nThe browser shows a warning first, because it doesn't know the main copy's certificate. In the window there is no such warning.",
        _ => "",
    };
    message(
        false,
        APP_NAME,
        &format!("Staff Board's window needs the Microsoft Edge WebView2 Runtime, which this computer doesn't have. The pages open in the web browser instead.{more}\n\nTo get the window, install the WebView2 Runtime from Microsoft's website (search for “WebView2 Runtime”)."),
    );
    open::that_detached(format!("{origin}/")).context("opening the web browser")
}

/// A web page or an e-mail link, in the normal browser or mail program. Anything else (a file, a
/// link to another program) is never handed to Windows to open.
fn open_outside(to: &str) {
    if !opens_outside(to) {
        tracing::warn!("not opened: {to}");
    } else if let Err(e) = open::that_detached(to) {
        tracing::warn!("opening {to}: {e}");
    }
}

fn opens_outside(to: &str) -> bool {
    let to = to.trim_start().to_ascii_lowercase();
    ["http://", "https://", "mailto:"].iter().any(|s| to.starts_with(s))
}

/// WebView2 keeps what is typed into forms to suggest it again, unless told not to: names and
/// passwords, on every computer. (Half-typed forms are kept by the pages themselves, for the person
/// who typed them, and cleared when they sign out.)
fn keep_nothing_typed(webview: &wry::WebView) {
    use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Settings4;
    // SAFETY: COM calls on the window's own thread, on the WebView2 wry just made.
    let off = unsafe {
        webview.webview().Settings().and_then(|s| s.cast::<ICoreWebView2Settings4>()).and_then(|s| {
            s.SetIsGeneralAutofillEnabled(false)?;
            s.SetIsPasswordAutosaveEnabled(false)
        })
    };
    if let Err(e) = off {
        tracing::warn!("WebView2 may keep what is typed into forms: {e}");
    }
}

/// The boards may show notifications without the window asking first, and copy a link; nothing else is
/// answered here.
fn allow_notifications(webview: &wry::WebView, now: Arc<Now>) {
    use webview2_com::Microsoft::Web::WebView2::Win32::{COREWEBVIEW2_PERMISSION_KIND, COREWEBVIEW2_PERMISSION_KIND_NOTIFICATIONS, COREWEBVIEW2_PERMISSION_STATE_ALLOW};
    use webview2_com::{PermissionRequestedEventHandler, take_pwstr};
    use windows_core::PWSTR;
    let handler = PermissionRequestedEventHandler::create(Box::new(move |_, args| {
        let Some(args) = args else { return Ok(()) };
        // SAFETY: COM calls on the window's own thread; the string is freed by take_pwstr.
        unsafe {
            let (mut kind, mut text) = (COREWEBVIEW2_PERMISSION_KIND::default(), PWSTR::null());
            args.PermissionKind(&mut kind)?;
            args.Uri(&mut text)?;
            let asked = take_pwstr(text);
            if kind == COREWEBVIEW2_PERMISSION_KIND_NOTIFICATIONS && now.onto().origin().is_some_and(|o| is_under(&asked, &o)) {
                args.SetState(COREWEBVIEW2_PERMISSION_STATE_ALLOW)?;
            }
        }
        Ok(())
    }));
    let mut token = 0;
    // SAFETY: as above; the handler lives as long as WebView2 keeps it.
    if let Err(e) = unsafe { webview.webview().add_PermissionRequested(&handler, &mut token) } {
        tracing::warn!("letting the window show notifications: {e}");
    }
}

/// The main copy's certificate is signed by the office's own authority, which Windows doesn't
/// know: WebView2 asks here, and only a certificate signed by the authority this computer was
/// connected to is let through (at the address it was connected to).
fn check_certificates(webview: &wry::WebView, now: Arc<Now>) {
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        COREWEBVIEW2_SERVER_CERTIFICATE_ERROR_ACTION_ALWAYS_ALLOW, COREWEBVIEW2_SERVER_CERTIFICATE_ERROR_ACTION_CANCEL, ICoreWebView2_14, ICoreWebView2ServerCertificateErrorDetectedEventArgs,
    };
    use webview2_com::{ServerCertificateErrorDetectedEventHandler, take_pwstr};
    use windows_core::PWSTR;
    let good = move |args: &ICoreWebView2ServerCertificateErrorDetectedEventArgs| -> windows_core::Result<bool> {
        // SAFETY: COM calls on the window's own thread; every string is freed by take_pwstr.
        unsafe {
            let mut text = PWSTR::null();
            args.RequestUri(&mut text)?;
            let asked = take_pwstr(text);
            let Onto::Main(office) = now.onto() else { return Ok(false) };
            if !is_under(&asked, &office.origin()) {
                return Ok(false);
            }
            let certificate = args.ServerCertificate()?;
            let mut text = PWSTR::null();
            certificate.ToPemEncoding(&mut text)?;
            let pem = take_pwstr(text);
            let chain = certificate.PemEncodedIssuerCertificateChain()?;
            let mut count = 0;
            chain.Count(&mut count)?;
            let mut others = Vec::new();
            for i in 0..count.min(8) {
                let mut text = PWSTR::null();
                chain.GetValueAtIndex(i, &mut text)?;
                others.push(take_pwstr(text));
            }
            Ok(office.vouches_for(&pem, &others))
        }
    };
    let handler = ServerCertificateErrorDetectedEventHandler::create(Box::new(move |_, args| {
        let Some(args) = args else { return Ok(()) };
        let good = good(&args).unwrap_or_else(|e| {
            tracing::warn!("looking at the main copy's certificate: {e}");
            false
        });
        if !good {
            tracing::error!("The server at the main copy's address showed a certificate that isn't the office's. The window didn't open it.");
        }
        // SAFETY: as above.
        unsafe { args.SetAction(if good { COREWEBVIEW2_SERVER_CERTIFICATE_ERROR_ACTION_ALWAYS_ALLOW } else { COREWEBVIEW2_SERVER_CERTIFICATE_ERROR_ACTION_CANCEL }) }
    }));
    let mut token = 0;
    // SAFETY: as above; the handler lives as long as WebView2 keeps it.
    let added = unsafe { webview.webview().cast::<ICoreWebView2_14>().and_then(|w| w.add_ServerCertificateErrorDetected(&handler, &mut token)) };
    if let Err(e) = added {
        tracing::error!("this WebView2 is too old to check the main copy's certificate: {e}. Update the WebView2 Runtime.");
    }
}

/// A page that couldn't be loaded because the main copy went off: say so, and come back by itself.
fn watch_for_the_server_going(webview: &wry::WebView, now: Arc<Now>) {
    use webview2_com::NavigationCompletedEventHandler;
    let handler = NavigationCompletedEventHandler::create(Box::new(move |_, args| {
        let mut worked = windows_core::BOOL(1);
        if let Some(a) = args {
            // SAFETY: a COM call on the window's own thread.
            unsafe { a.IsSuccess(&mut worked)? };
        }
        if !worked.as_bool() {
            // (A download ends like this as well: so ask the main copy itself.)
            let me = now.clone();
            now.rt.spawn(async move {
                let onto = me.onto();
                if onto != Onto::Choosing && !onto.answers().await {
                    me.go();
                }
            });
        }
        Ok(())
    }));
    let mut token = 0;
    // SAFETY: as above.
    if let Err(e) = unsafe { webview.webview().add_NavigationCompleted(&handler, &mut token) } {
        tracing::warn!("the window can't tell when the server goes off: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_web_pages_and_email_links_open_outside() {
        for ok in ["https://www.example.com/", "http://example.com", "mailto:lab@example.com", " HTTPS://X.Y"] {
            assert!(opens_outside(ok), "{ok}");
        }
        for not in ["file:///C:/Windows/System32/calc.exe", "C:\\Windows\\notepad.exe", "ms-msdt:/id", "search-ms:query=x", "javascript:alert(1)", ""] {
            assert!(!opens_outside(not), "{not}");
        }
    }

    #[test]
    fn only_the_pages_of_the_records_speak_to_the_window() {
        let o = "https://192.168.1.20:8773";
        for yes in ["https://192.168.1.20:8773", "https://192.168.1.20:8773/", "https://192.168.1.20:8773/ai?x=1"] {
            assert!(is_under(yes, o), "{yes}");
        }
        for no in ["https://192.168.1.20:87733/", "https://192.168.1.20:8773.evil.example/", "https://192.168.1.20/", "http://192.168.1.20:8773/", "https://192.168.1.20:8773@evil.example/", ""] {
            assert!(!is_under(no, o), "{no}");
        }
    }
}
