use anyhow::Result;
use handler_core::{GlobalConfig, Workspace};
use handler_runtime::HandlerRuntime;
use handler_server::AppServer;
use std::path::PathBuf;

#[tokio::main]
async fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let cfg = GlobalConfig::load_or_default(std::path::Path::new("handler.toml"));
    let ws_root = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let ws = Workspace::open(&ws_root)
        .or_else(|_| Workspace::init(&ws_root, "handler_server"))?;
    let runtime = HandlerRuntime::open(cfg, ws, None, None)?;
    let server = AppServer::new(runtime);

    if args.iter().any(|a| a == "--stdio") {
        return server.serve_stdio().await;
    }

    let listen = args
        .windows(2)
        .find(|w| w[0] == "--listen")
        .map(|w| w[1].clone())
        .unwrap_or_else(|| "127.0.0.1:6525".to_string());
    let (addr, cancel) = server.start_tcp(&listen).await?;
    eprintln!("handler-server JSON-RPC 2.0 listening on http://{addr} (ws://{addr}/ws/rpc)");
    tokio::signal::ctrl_c().await?;
    cancel.cancel();
    Ok(())
}
