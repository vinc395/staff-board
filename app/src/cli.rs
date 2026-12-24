//! The commands of the two programs: `staff-board.exe` (the window; no console) and
//! `staff-board-cli.exe` (a console program, for the server and for whoever looks after it).

use std::future::Future;
use std::io::{BufRead, Write};
use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand};
use board_store::{Store, no, people};

use crate::server::{self, Ready, Serve};
use crate::web::session;
use crate::{APP_NAME, backup, demo, mcp, office, problems, tls};

/// Which of the two programs is running.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Program {
    Window,
    Console,
}

#[derive(Parser)]
#[command(name = "staff-board", version, about = "Staff Board: boards, lists and cards for a team, on your own computer")]
struct Cli {
    /// Folder of the boards (default: the Windows service's, or this Windows user's).
    #[arg(long, global = true)]
    data_dir: Option<PathBuf>,
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Open the window (what staff-board.exe does by itself).
    #[command(hide = true)]
    Open {
        /// Start beside the clock, without the window (when Windows starts).
        #[arg(long)]
        tray: bool,
    },
    /// Run the main copy in this console window, until Ctrl+C.
    Serve {
        /// For this computer only.
        #[arg(long, default_value_t = server::PORT)]
        port: u16,
        /// For the other computers (https).
        #[arg(long, default_value_t = server::HTTPS_PORT)]
        https_port: u16,
        /// Open to the other computers on this one of the server's addresses only (default: all).
        #[arg(long, default_value_t = Ipv4Addr::UNSPECIFIED)]
        https_on: Ipv4Addr,
        /// Not for other computers.
        #[arg(long)]
        only_here: bool,
    },
    /// The AI assistant's connection (MCP): an AI app such as Claude starts this. It works on the
    /// main copy and on every other computer.
    Mcp {
        /// With the demonstration's boards.
        #[arg(long)]
        demo: bool,
    },
    /// Connect the AI assistant on this computer with a key made under Settings, AI assistant.
    ConnectAi {
        key: String,
        #[arg(long)]
        demo: bool,
    },
    /// Use the office's main copy on this computer.
    UseMainCopy {
        /// Its address, for example 192.168.1.20.
        address: String,
        /// Its connection code (Settings, Other computers).
        code: String,
        /// For everyone who uses this computer; the installer does this (as administrator).
        #[arg(long)]
        everyone: bool,
    },
    /// Make tonight's backup now.
    Backup,
    /// Bring a backup back: a night's folder, or the folder around it.
    Restore {
        from: PathBuf,
        /// Also when there are boards on this computer (they are moved aside, not deleted).
        #[arg(long)]
        replace: bool,
    },
    /// Give someone a new first password, for example an owner who forgot theirs.
    ResetPassword {
        username: String,
        /// Also turn off their second sign-in step (they lost their phone).
        #[arg(long)]
        no_second_step: bool,
    },
    /// Check the boards: the database and every file on the cards.
    Check,
    /// Open a demonstration with a made-up team, apart from the real boards.
    Demo {
        /// Run it without the window.
        #[arg(long)]
        no_window: bool,
    },
    /// Remove the demonstration, with everything in it.
    RemoveDemo,
    /// Close Staff Board on this computer (its window and what it runs beside the clock).
    Quit,
    /// The main copy as a Windows service, for a server. Run these as administrator.
    #[command(subcommand)]
    Service(ServiceCommand),
}

#[derive(Subcommand)]
enum ServiceCommand {
    /// Add the service (or update it) and start it.
    Install {
        /// For this computer only (default: what it uses now, or 8770).
        #[arg(long)]
        port: Option<u16>,
        /// For the other computers (default: what it uses now, or 8773).
        #[arg(long)]
        https_port: Option<u16>,
    },
    /// Stop and remove the service. The boards stay.
    Remove,
    /// Start the service.
    Start,
    /// Stop the service, for example to bring a backup back.
    Stop,
    /// Show whether the service is installed and running.
    Status,
    /// How Windows runs the service (not for typing).
    #[command(hide = true)]
    Run {
        #[arg(long, default_value_t = server::PORT)]
        port: u16,
        #[arg(long, default_value_t = server::HTTPS_PORT)]
        https_port: u16,
    },
}

/// The records of a main copy that runs without the Windows service: this Windows user's own.
pub fn own_data_dir() -> Result<PathBuf> {
    Ok(office::local_dir()?.join("data"))
}

/// The records on this computer: the service's when it is installed, or this Windows user's.
fn records_here() -> Result<PathBuf> {
    #[cfg(windows)]
    if let Some(s) = crate::office::service() {
        return Ok(s.how.data_dir);
    }
    own_data_dir()
}

pub fn block_on<T>(what: impl Future<Output = Result<T>>) -> Result<T> {
    tokio::runtime::Builder::new_multi_thread().enable_all().build().context("starting")?.block_on(what)
}

/// The log: a file beside the records for the window and the service, the console for the rest.
fn start_log(dir: Option<&Path>) {
    use tracing_subscriber::layer::SubscriberExt;
    use tracing_subscriber::util::SubscriberInitExt;
    problems::catch_crashes();
    let filter = tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into());
    if dir.is_some_and(|d| problems::log_in(d).is_ok()) {
        let file = tracing_subscriber::fmt::layer().with_ansi(false).with_writer(|| problems::ToLog);
        tracing_subscriber::registry().with(filter).with(file).with(problems::FromLog).init();
        return;
    }
    let filter = if std::env::var_os("RUST_LOG").is_some() { filter } else { "warn".into() };
    tracing_subscriber::fmt().with_env_filter(filter).with_writer(std::io::stderr).init();
}

/// Say something to whoever started a program that has no console.
fn show(serious: bool, title: &str, text: &str) {
    #[cfg(windows)]
    crate::desktop::message(serious, title, text);
    #[cfg(not(windows))]
    {
        let _ = serious;
        eprintln!("{title}: {text}");
    }
}

pub fn run(program: Program) -> ExitCode {
    let cli = match Cli::try_parse() {
        Ok(c) => c,
        Err(e) if program == Program::Console => e.exit(),
        Err(e) => {
            show(e.use_stderr(), APP_NAME, &format!("{}\n\nFor commands, use staff-board-cli.exe in a Command Prompt.", e.render()));
            return ExitCode::from(2);
        }
    };
    match go(program, cli) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            if program == Program::Window {
                tracing::error!("{e:#}");
                show(true, APP_NAME, &format!("{e:#}."));
            } else {
                eprintln!("{e:#}{}", if format!("{e:#}").ends_with(['.', '!', '?']) { "" } else { "." });
                if is_refused(&e) {
                    eprintln!("Windows refused. Open the Command Prompt as administrator (right-click it, Run as administrator) and try again.");
                }
            }
            ExitCode::FAILURE
        }
    }
}

fn is_refused(e: &anyhow::Error) -> bool {
    e.chain().any(|c| c.downcast_ref::<std::io::Error>().is_some_and(|e| e.kind() == std::io::ErrorKind::PermissionDenied) || c.to_string().contains("unable to open database file"))
}

fn go(program: Program, cli: Cli) -> Result<()> {
    let records = || cli.data_dir.clone().map_or_else(records_here, Ok);
    match cli.command {
        None if program == Program::Window => window(cli.data_dir, false, false),
        Some(Command::Open { tray }) => window(cli.data_dir, tray, false),
        None => serve_here(&cli.data_dir.clone().map_or_else(own_data_dir, Ok)?, Serve::default()),
        Some(Command::Serve { port, https_port, https_on, only_here }) => {
            serve_here(&cli.data_dir.clone().map_or_else(own_data_dir, Ok)?, Serve { port, https_port: (!only_here).then_some(https_port), https_on, ..Default::default() })
        }
        Some(Command::Mcp { demo }) => {
            start_log(None);
            let relay = mcp::Relay::new(office::local_dir()?, demo);
            block_on(relay.run(tokio::io::stdin(), tokio::io::stdout()))?;
            // (A read of the closed input may still hold the last thread.)
            std::process::exit(0)
        }
        Some(Command::ConnectAi { key, demo }) => connect_ai(&key, demo),
        Some(Command::UseMainCopy { address, code, everyone }) => use_main_copy(&address, &code, everyone),
        Some(Command::Backup) => {
            start_log(None);
            let m = backup::nightly(&open(&records()?)?)?;
            println!("The backup worked: {} boards with {} cards, {} files and {} people.", m.boards, m.cards, m.files.len(), m.people);
            Ok(())
        }
        Some(Command::Restore { from, replace }) => restore(&records()?, &from, replace),
        Some(Command::ResetPassword { username, no_second_step }) => reset_password(&records()?, &username, no_second_step),
        Some(Command::Check) => check(&records()?),
        Some(Command::Demo { no_window }) => {
            if no_window || program == Program::Console {
                let dir = demo::prepare()?;
                return serve_here(&dir, demo::serve());
            }
            window(None, false, true)
        }
        Some(Command::RemoveDemo) => {
            let said = if demo::remove()? { "The demonstration is removed, with everything in it." } else { "There is no demonstration on this computer." };
            println!("{said}");
            #[cfg(windows)]
            if program == Program::Window {
                crate::desktop::message(false, APP_NAME, said);
            }
            Ok(())
        }
        Some(Command::Quit) => {
            let closed = close_what_runs();
            println!("{}", if closed { "Staff Board has closed." } else { "Staff Board wasn't open on this computer." });
            Ok(())
        }
        Some(Command::Service(what)) => service(cli.data_dir, what),
    }
}

fn close_what_runs() -> bool {
    #[cfg(windows)]
    return crate::desktop::quit_running(&[false, true]);
    #[cfg(not(windows))]
    false
}

/// The window, on the main copy or on this computer's own records.
fn window(data_dir: Option<PathBuf>, tray: bool, demo: bool) -> Result<()> {
    let local = office::local_dir()?;
    start_log(Some(&local.join("window")));
    #[cfg(windows)]
    return crate::desktop::open(data_dir, tray, demo);
    #[cfg(not(windows))]
    {
        let _ = (data_dir, tray, demo);
        bail!("The window is for Windows. Run staff-board-cli serve, and open the address it shows")
    }
}

/// The main copy in a console window.
fn serve_here(dir: &Path, how: Serve) -> Result<()> {
    start_log(Some(dir));
    let https = how.https_port;
    let ready = move |r: Ready| match r {
        Ready::Listening { url } => {
            println!("{APP_NAME} {} is running. On this computer, open {url}", env!("CARGO_PKG_VERSION"));
            if let Some(port) = https {
                let all: Vec<String> = tls::office_addresses().iter().map(|ip| format!("{ip}:{port}")).collect();
                println!("For the other computers: {}", if all.is_empty() { "no office network address right now".into() } else { all.join(", ") });
            }
            println!("Close it with Ctrl+C.");
        }
        Ready::AlreadyRunning { url } => println!("{APP_NAME} runs on this computer already: {url}"),
    };
    block_on(server::serve(dir.to_path_buf(), how, ready, async {
        let _ = tokio::signal::ctrl_c().await;
    }))
}

fn open(dir: &Path) -> Result<Store> {
    if !dir.join(board_store::DB_FILE).is_file() {
        // (Also what an account without rights to the folder sees.)
        std::fs::read_dir(dir).with_context(|| format!("opening {}", dir.display()))?;
        bail!("There are no records in {}", dir.display());
    }
    Store::open(dir).with_context(|| format!("opening the records in {}", dir.display()))
}

fn connect_ai(key: &str, demo: bool) -> Result<()> {
    start_log(None);
    let dir = office::local_dir()?;
    let place = office::place(&dir, demo);
    office::keep_key(&dir, &place, key.trim())?;
    println!("The AI assistant on this computer is connected to {}.", if demo { "the demonstration".into() } else { place.origin() });
    match office::tell_claude(&place) {
        Ok(0) => println!("Claude Desktop isn't installed for this Windows user. For another AI app, use this command:\n  {}", office::code_command(&place)),
        Ok(_) => println!("Claude Desktop knows it now. Close Claude Desktop completely, then open it again."),
        Err(e) => println!("Claude Desktop couldn't be told ({e:#}). Add this to its settings file yourself:\n{}", office::desktop_text(&place)),
    }
    Ok(())
}

fn use_main_copy(address: &str, code: &str, everyone: bool) -> Result<()> {
    start_log(None);
    let office = block_on(office::meet(address, code))?;
    if everyone { office::use_for_everyone(&office)? } else { office::use_main_copy(&office::local_dir()?, &office)? }
    println!("This computer uses the main copy at {}:{}.", office.host, office.port);
    Ok(())
}

fn restore(dir: &Path, from: &Path, replace: bool) -> Result<()> {
    start_log(None);
    let found = backup::look(from)?;
    let (path, _) = match found.as_slice() {
        [one] => one,
        many => {
            println!("There are several backups:");
            for (n, (path, note)) in many.iter().enumerate() {
                println!("  {}. {} ({} boards, {} cards)", n + 1, path.file_name().unwrap_or_default().to_string_lossy(), note.boards, note.cards);
            }
            let n: usize = asked("Which one? Type its number: ")?.trim().parse().context("That isn't a number")?;
            many.get(n.wrapping_sub(1)).context("There is no backup with that number")?
        }
    };
    std::fs::create_dir_all(dir)?;
    let _held = server::hold(dir)?;
    println!("Bringing it back. This can take a while.");
    let done = backup::restore(dir, path, replace)?;
    println!("The boards are back: {} boards with {} cards, {} files and {} people.", done.note.boards, done.note.cards, done.note.files.len() - done.missing, done.note.people);
    if done.missing > 0 {
        println!("{} files on cards weren't in the backup.", done.missing);
    }
    if done.second_steps_lost > 0 {
        println!("{} people set up their second sign-in step again.", done.second_steps_lost);
    }
    if let Some(p) = done.aside {
        println!("The boards that were here before are kept in {}.", p.display());
    }
    Ok(())
}

fn reset_password(dir: &Path, username: &str, no_second_step: bool) -> Result<()> {
    start_log(None);
    let store = open(dir)?;
    let first = session::first_password();
    let hash = session::hash_password(&first)?;
    let name = store.change(|tx| {
        let Some(p) = people::by_username(tx, username)? else { return no(format!("Nobody has the username {username}.")) };
        people::set_password(tx, p.id, &hash, true, None)?;
        if no_second_step {
            people::set_second_step(tx, p.id, None, &[])?;
        }
        Ok(p.name)
    })?;
    println!("{name} signs in with the username {username} and this first password, then chooses their own:\n\n  {first}\n");
    println!("It isn't shown again.");
    Ok(())
}

fn check(dir: &Path) -> Result<()> {
    use sha2::{Digest, Sha256};
    start_log(None);
    let store = open(dir)?;
    let (said, files) = store.read(|c| {
        let said: String = c.query_row("PRAGMA integrity_check", [], |r| r.get(0))?;
        let files = c.prepare("SELECT DISTINCT hash FROM attachments WHERE hash IS NOT NULL")?.query_map([], |r| r.get(0))?.collect::<Result<Vec<String>, _>>()?;
        Ok((said, files))
    })?;
    let bad = files
        .iter()
        .filter(|h| {
            let mut sum = Sha256::new();
            let read = std::fs::File::open(store.file(h)).and_then(|mut f| std::io::copy(&mut f, &mut sum));
            read.is_err() || hex::encode(sum.finalize()) != **h
        })
        .count();
    println!("{}", if said == "ok" { "ok       The database is whole.".into() } else { format!("PROBLEM  The database is damaged: {said}") });
    println!("{}", if bad == 0 { format!("ok       All {} files are as they were put on the cards.", files.len()) } else { format!("PROBLEM  {bad} of {} files are missing or changed.", files.len()) });
    if said != "ok" || bad > 0 { bail!("Something is wrong. Bring last night's backup back") } else { Ok(()) }
}

#[cfg(windows)]
fn service(data_dir: Option<PathBuf>, what: ServiceCommand) -> Result<()> {
    use crate::winservice;
    let dir = data_dir.unwrap_or_else(|| winservice::installed().map(|s| s.how.data_dir).unwrap_or_else(winservice::default_data_dir));
    match what {
        ServiceCommand::Install { port, https_port } => {
            // (An update keeps the ports the other computers know.)
            let now = winservice::installed().map(|s| s.how);
            let port = port.or(now.as_ref().map(|h| h.port)).unwrap_or(server::PORT);
            let https_port = https_port.or(now.as_ref().map(|h| h.https_port)).unwrap_or(server::HTTPS_PORT);
            winservice::install(&dir, port, https_port)
        }
        ServiceCommand::Remove => winservice::remove(),
        ServiceCommand::Start => winservice::start(),
        ServiceCommand::Stop => winservice::stop(),
        ServiceCommand::Status => winservice::status(),
        ServiceCommand::Run { port, https_port } => {
            // (The folder is made by `service install`: typed by hand, this makes nothing.)
            start_log(dir.is_dir().then_some(dir.as_path()));
            winservice::run(winservice::How { port, https_port, data_dir: dir })
        }
    }
}

#[cfg(not(windows))]
fn service(_: Option<PathBuf>, _: ServiceCommand) -> Result<()> {
    bail!("The service is for Windows. Run staff-board-cli serve instead")
}

// ----- asking at the console -----------------------------------------------------------------------------

fn asked(what: &str) -> Result<String> {
    print!("{what}");
    std::io::stdout().flush()?;
    let mut line = String::new();
    std::io::stdin().lock().read_line(&mut line)?;
    Ok(line.trim_end_matches(['\r', '\n']).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_commands_are_sound() {
        use clap::CommandFactory;
        Cli::command().debug_assert();
        for line in ["staff-board-cli mcp --demo", "staff-board-cli service install --port 8950", "staff-board-cli restore D:\\Backup --replace", "staff-board-cli --data-dir D:\\x reset-password ada", "staff-board-cli use-main-copy 192.168.1.20 ABCD --everyone", "staff-board"] {
            assert!(Cli::try_parse_from(line.split(' ')).is_ok(), "{line}");
        }
    }
}
