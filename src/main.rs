use moviebox_render_api::{api::{router, AppState}, providers::moviebox::client::MovieBoxClient};
use std::sync::Arc;

struct SafeLogger;
static LOGGER: SafeLogger = SafeLogger;

impl log::Log for SafeLogger {
    fn enabled(&self, metadata: &log::Metadata) -> bool {
        metadata.target().starts_with("moviebox_render_api")
            && metadata.level() <= log::Level::Warn
    }
    fn log(&self, record: &log::Record) {
        if !self.enabled(record.metadata()) { return; }
        let message = record.args().to_string();
        // Report categories/status only. Never print URLs, headers, tokens or bodies.
        for status in [401, 403, 404, 406, 407, 429, 500, 502, 503, 504] {
            if message.contains(&format!("status {status}")) {
                eprintln!("MovieBox upstream HTTP {status}");
                return;
            }
        }
        let category = if message.contains("all hosts exhausted") {
            "all upstream hosts failed"
        } else if message.contains("request failed") {
            "upstream network/TLS/timeout failure"
        } else if message.contains("parse failed") {
            "upstream response could not be parsed"
        } else {
            "provider operation failed"
        };
        eprintln!("MovieBox: {category}");
    }
    fn flush(&self) {}
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    log::set_logger(&LOGGER).map_err(|_| "Could not initialize diagnostic logger")?;
    log::set_max_level(log::LevelFilter::Warn);
    let key = std::env::var("MOVIEBOX_API_KEY")
        .map_err(|_| "Set MOVIEBOX_API_KEY to a random secret of at least 32 characters")?;
    if key.len() < 32 { return Err("MOVIEBOX_API_KEY must have at least 32 characters".into()); }
    let port: u16 = std::env::var("PORT").unwrap_or_else(|_| "10000".into()).parse()?;
    let state = AppState {
        client: MovieBoxClient::new(), key,
        slots: Arc::new(tokio::sync::Semaphore::new(4)),
    };
    let listener = tokio::net::TcpListener::bind((std::net::Ipv4Addr::UNSPECIFIED, port)).await?;
    println!("MovieBox API listening on port {port}; safe error logging enabled");
    axum::serve(listener, router(state)).await?;
    Ok(())
}
