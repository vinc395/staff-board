//! Staff Board: boards, lists and cards for a team, on one computer of their own, worked on live from
//! every other computer, phone and tablet; with an AI assistant connection (MCP), push notifications
//! and a Cloudflare Tunnel.
//!
//! One library, two programs: `staff-board.exe` opens the window, `staff-board-cli.exe` is for a
//! Command Prompt, the Windows service and the AI assistant.

use std::io::Write;
use std::path::Path;

pub mod backup;
pub mod cli;
pub mod demo;
#[cfg(windows)]
pub mod desktop;
pub mod mcp;
pub mod office;
pub mod outgoing;
pub mod problems;
pub mod push;
pub mod sealed;
pub mod second_step;
pub mod server;
pub mod tls;
pub mod tunnel;
pub mod web;
#[cfg(windows)]
pub mod winservice;

pub const APP_NAME: &str = "Staff Board";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// 32 random letters and digits, for the name of a file or folder.
pub fn random_name() -> String {
    use rand::RngCore;
    let mut b = [0u8; 16];
    rand::rngs::OsRng.fill_bytes(&mut b);
    hex::encode(b)
}

/// Write a file whole or not at all: beside its place first, so a power cut never leaves half.
pub fn write_whole(path: &Path, bytes: &[u8]) -> anyhow::Result<()> {
    let beside = path.with_file_name(format!("{}.{}.part", path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(), random_name()));
    let written = (|| {
        let mut f = std::fs::File::create(&beside)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        drop(f);
        std::fs::rename(&beside, path)
    })();
    if written.is_err() {
        let _ = std::fs::remove_file(&beside);
    }
    Ok(written?)
}

/// Start another program without a console window flashing up.
pub fn quiet(command: &mut tokio::process::Command) {
    #[cfg(windows)]
    command.creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW);
    #[cfg(not(windows))]
    let _ = command;
}
