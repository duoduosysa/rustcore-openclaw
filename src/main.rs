mod agent;
mod auto_reply;
mod channels;
mod config;
mod cron;
mod error;
mod hooks;
mod llm;
mod logging;
mod memory;
mod plugins;
mod server;
mod telegram;
mod version;

use config::loader::load_config;
use logging::create_subsystem_logger;

#[tokio::main]
async fn main() {
    logging::init_logging();

    let log = create_subsystem_logger("gateway");

    log.info(&format!(
        "openclaw-gateway v{} starting (protocol=v{}, port={})",
        version::VERSION,
        version::PROTOCOL_VERSION,
        version::DEFAULT_PORT,
    ));

    let cfg = match load_config() {
        Ok(cfg) => cfg,
        Err(e) => {
            log.error(&format!("failed to load config: {e}"));
            std::process::exit(1);
        }
    };

    if let Err(e) = server::http::start_http_server(cfg).await {
        log.error(&format!("server error: {e}"));
        std::process::exit(1);
    }
}
