// The console program: commands, the Windows service and the AI assistant's connection.
fn main() -> std::process::ExitCode {
    staff_board::cli::run(staff_board::cli::Program::Console)
}
