// The window. No console: what goes wrong is shown in a box and kept in the log.
#![cfg_attr(windows, windows_subsystem = "windows")]

fn main() -> std::process::ExitCode {
    staff_board::cli::run(staff_board::cli::Program::Window)
}
