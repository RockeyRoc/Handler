use anyhow::Result;
use handler_execd::{ExecdDaemon, ExecdRequest, ExecdResponse, ExecdServerHandle};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

#[tokio::main]
async fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--stdio") {
        let daemon = ExecdDaemon::new();
        daemon.warmup().await?;
        let stdin = tokio::io::stdin();
        let mut stdout = tokio::io::stdout();
        let mut reader = BufReader::new(stdin);
        let mut line = String::new();
        loop {
            line.clear();
            if reader.read_line(&mut line).await? == 0 {
                break;
            }
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let resp = match serde_json::from_str::<ExecdRequest>(trimmed) {
                Ok(req) => daemon.execute(req).await.unwrap_or_else(|e| ExecdResponse {
                    id: "err".into(),
                    exit_code: Some(-1),
                    timed_out: false,
                    output: e.to_string(),
                    dispatch_latency_us: 0,
                    total_duration_us: 0,
                    reused_worker: false,
                    worker_pid: None,
                }),
                Err(e) => ExecdResponse {
                    id: "parse_err".into(),
                    exit_code: Some(-1),
                    timed_out: false,
                    output: e.to_string(),
                    dispatch_latency_us: 0,
                    total_duration_us: 0,
                    reused_worker: false,
                    worker_pid: None,
                },
            };
            let mut out = serde_json::to_string(&resp)?;
            out.push('\n');
            stdout.write_all(out.as_bytes()).await?;
            stdout.flush().await?;
        }
        daemon.shutdown().await;
        return Ok(());
    }

    let handle = ExecdServerHandle::start_loopback().await?;
    eprintln!("handler-execd listening on {}", handle.addr);
    tokio::signal::ctrl_c().await?;
    handle.shutdown().await;
    Ok(())
}
