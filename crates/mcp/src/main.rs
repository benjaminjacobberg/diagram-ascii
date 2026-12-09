//! Serve diagram rendering over stdio or Streamable HTTP.

mod http;
mod server;

use std::process::ExitCode;

#[tokio::main]
async fn main() -> ExitCode {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    match args.as_slice() {
        [] => server::run().await,
        [mode] if mode == "--http" => match http::run().await {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("error: MCP HTTP server: {error}");
                ExitCode::from(2)
            }
        },
        [flag] if flag == "--help" || flag == "-h" => {
            println!("Usage: diagram-ascii-mcp [--http]");
            ExitCode::SUCCESS
        }
        _ => {
            eprintln!("Usage: diagram-ascii-mcp [--http]");
            ExitCode::from(2)
        }
    }
}
