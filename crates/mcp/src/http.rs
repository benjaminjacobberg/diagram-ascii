use std::{env, io};

use axum::{Router, http::StatusCode, routing::get};
use rmcp::transport::streamable_http_server::{
    StreamableHttpServerConfig, StreamableHttpService, session::never::NeverSessionManager,
};
use tokio::net::TcpListener;

use crate::server::DiagramServer;

pub async fn run() -> io::Result<()> {
    let bind = env::var("MCP_BIND").unwrap_or_else(|_| "127.0.0.1:8080".into());
    let mut config = StreamableHttpServerConfig::default()
        .with_legacy_session_mode(false)
        .with_json_response(true)
        .enforce_origin_validation();
    let additional_hosts = env::var("MCP_ALLOWED_HOSTS").unwrap_or_default();
    config.allowed_hosts.extend(
        additional_hosts
            .split(',')
            .map(str::trim)
            .filter(|host| !host.is_empty())
            .map(str::to_owned),
    );

    let mcp = StreamableHttpService::new(
        || Ok(DiagramServer::new()),
        NeverSessionManager::default().into(),
        config,
    );
    let app = Router::new()
        .route_service("/mcp", mcp)
        .route("/health", get(|| async { StatusCode::OK }));
    let listener = TcpListener::bind(bind).await?;
    eprintln!(
        "MCP HTTP server listening on {}/mcp",
        listener.local_addr()?
    );
    axum::serve(listener, app).await
}
