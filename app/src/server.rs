//! The main copy at work: two doors (plain http for this computer only, https for the office), the
//! records behind them, and what happens by itself (the nightly backup, fresh certificates).

use std::net::{Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use anyhow::{Context, Result, bail};
use board_store::Store;

use crate::web::{self, App, Shared};
use crate::{backup, problems, push, tls, tunnel};

/// Plain http, for this computer only.
pub const PORT: u16 = 8770;
/// https, for the office network.
pub const HTTPS_PORT: u16 = 8773;

#[derive(Debug, Clone)]
pub struct Serve {
    pub port: u16,
    /// The https door for the other computers; none for the demonstration.
    pub https_port: Option<u16>,
    /// The address of this computer that door is on: all of them, unless one is named.
    pub https_on: Ipv4Addr,
    pub service: bool,
    pub demo: bool,
}

impl Default for Serve {
    fn default() -> Self {
        // A trial copy (see crate::office::local_dir) opens nothing to the office network.
        let https_on = if std::env::var_os("STAFF_BOARD_LOCAL").is_some() { Ipv4Addr::LOCALHOST } else { Ipv4Addr::UNSPECIFIED };
        Self { port: PORT, https_port: Some(HTTPS_PORT), https_on, service: false, demo: false }
    }
}

/// What was found when it started.
#[derive(Debug)]
pub enum Ready {
    Listening { url: String },
    AlreadyRunning { url: String },
}

/// Held while a program works on the records in a folder, so no second one does (another copy of
/// the server on another port, or a restore).
pub struct Held(#[allow(dead_code)] std::fs::File);

pub fn hold(data_dir: &Path) -> Result<Held> {
    std::fs::create_dir_all(data_dir).with_context(|| format!("creating {}", data_dir.display()))?;
    let mut open = std::fs::OpenOptions::new();
    open.create(true).truncate(false).write(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        open.share_mode(0);
    }
    let file = open.open(data_dir.join("in-use")).with_context(|| format!("Another Staff Board is using the records in {}. Close it first", data_dir.display()))?;
    Ok(Held(file))
}

/// Everything the pages need, on the records in `data_dir`.
pub fn shared(data_dir: &Path, how: &Serve) -> Result<App> {
    let store = Store::open(data_dir).with_context(|| format!("opening the records in {}", data_dir.display()))?;
    let https = match how.https_port {
        Some(port) => Some((port, tls::Certificates::new(data_dir)?)),
        None => None,
    };
    let push = push::Post::new(&store)?;
    let app = Arc::new(Shared {
        store: web::Boards(store),
        data_dir: data_dir.to_path_buf(),
        port: how.port,
        https,
        service: how.service,
        demo: how.demo,
        throttle: Default::default(),
        owing: Mutex::default(),
        setting_up: Mutex::default(),
        page_errors: Default::default(),
        started: Instant::now(),
        news: tokio::sync::broadcast::channel(256).0,
        push,
        tunnel: Default::default(),
        imports: Default::default(),
    });
    // (Weakly: the store is part of what it tells.)
    let to = Arc::downgrade(&app);
    app.store.when_changed(move |after| {
        if let Some(app) = to.upgrade() {
            if !after.people.is_empty() {
                app.push.ring();
            }
            let _ = app.news.send(after);
        }
    });
    Ok(app)
}

/// Whether Staff Board answers on this port already.
pub async fn already_running(port: u16) -> bool {
    let wait = std::time::Duration::from_secs(3);
    match tls::ask_here(port, "GET", "/hello", &[], Vec::new(), wait).await {
        Ok(a) if a.status == 200 => String::from_utf8_lossy(&a.body).contains("\"staff-board-main-copy\""),
        _ => false,
    }
}

/// Serve until `shutdown` completes.
pub async fn serve(data_dir: PathBuf, how: Serve, ready: impl FnOnce(Ready) + Send, shutdown: impl Future<Output = ()> + Send + 'static) -> Result<()> {
    let url = format!("http://127.0.0.1:{}/", how.port);
    let listener = match tokio::net::TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], how.port))).await {
        Ok(l) => l,
        Err(e) if matches!(e.kind(), std::io::ErrorKind::AddrInUse | std::io::ErrorKind::PermissionDenied) => {
            if already_running(how.port).await {
                ready(Ready::AlreadyRunning { url });
                return Ok(());
            }
            bail!("Port {} is used by another program, or kept by Windows. Close that program, or choose another port with --port.", how.port);
        }
        Err(e) => return Err(e).with_context(|| format!("listening on port {}", how.port)),
    };
    let _held = hold(&data_dir)?;
    problems::follow(&data_dir);
    backup::tidy(&data_dir);
    let app = shared(&data_dir, &how)?;
    let router = web::router(app.clone());
    let (close, closed) = tokio::sync::watch::channel(false);
    let mut https_door = None;
    // (What runs beside the pages ends with them.)
    let mut beside = tokio::task::JoinSet::new();
    if let Some((port, certificates)) = &app.https {
        // The other computers can't connect without it, but this one can still work.
        match tokio::net::TcpListener::bind((how.https_on, *port)).await {
            Ok(l) => {
                let config = certificates.config()?;
                let mut closed = closed.clone();
                https_door = Some(tokio::spawn(tls::serve(router.clone(), l, config, async move {
                    let _ = closed.wait_for(|c| *c).await;
                })));
                let certificates = certificates.clone();
                beside.spawn(async move {
                    loop {
                        tokio::time::sleep(std::time::Duration::from_secs(15 * 60)).await;
                        certificates.renew();
                    }
                });
            }
            Err(e) => tracing::error!("The other computers can't connect: port {port} can't be opened ({e})."),
        }
        keep_awake();
    }
    tracing::info!("{} {} started on port {}, records in {}", crate::APP_NAME, env!("CARGO_PKG_VERSION"), how.port, data_dir.display());
    if how.service {
        problems::started(&data_dir);
    }
    if !how.demo {
        beside.spawn(backups(app.clone()));
    }
    beside.spawn(push::run(app.clone()));
    beside.spawn(push::clock(app.clone()));
    beside.spawn(tunnel::run(app.clone()));
    ready(Ready::Listening { url });
    let lines = app.clone();
    let served = axum::serve(listener, router.into_make_service_with_connect_info::<SocketAddr>()).with_graceful_shutdown(async move {
        shutdown.await;
        // (Open lines to pages and phones end first: they would keep it waiting.)
        lines.push.close();
        let _ = close.send(true);
    });
    let served = served.await;
    if let Some(door) = https_door {
        let _ = door.await;
    }
    served?;
    if how.service {
        problems::closed(&data_dir);
    }
    tracing::info!("stopped");
    Ok(())
}

/// Makes the backups when they are due, and looks every five minutes.
async fn backups(app: App) {
    loop {
        tokio::time::sleep(std::time::Duration::from_secs(5 * 60)).await;
        let app = app.clone();
        // (What went wrong is in the records and in the log.)
        let work = move || {
            let made = backup::when_due(&app.store);
            if let Err(e) = backup::warn_owners(&app.store) {
                tracing::error!("telling the owners about backups: {e:#}");
            }
            made
        };
        match tokio::task::spawn_blocking(work).await {
            Ok(Err(e)) => tracing::warn!("backups: {e:#}"),
            Err(e) => tracing::error!("backups stopped: {e}"),
            Ok(Ok(())) => {}
        }
    }
}

/// While others work on this computer's records, Windows doesn't put it to sleep because nobody
/// touches it. The screen can still turn off.
#[cfg(windows)]
fn keep_awake() {
    use windows_sys::Win32::System::Power::{ES_CONTINUOUS, ES_SYSTEM_REQUIRED, SetThreadExecutionState};
    let started = std::thread::Builder::new().name("keep-awake".into()).spawn(|| {
        // SAFETY: a plain Win32 call with constant flags. It holds while this thread lives, and the
        // thread never ends.
        unsafe { SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED) };
        loop {
            std::thread::park();
        }
    });
    if let Err(e) = started {
        tracing::warn!("the computer may go to sleep: {e}");
    }
}

#[cfg(not(windows))]
fn keep_awake() {}
