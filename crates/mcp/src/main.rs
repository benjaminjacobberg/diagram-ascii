//! Binary entry point; all logic lives in [`server::run`].

mod server;

/// Process entry point delegating to the MCP server.
fn main() -> std::process::ExitCode {
    server::run()
}
