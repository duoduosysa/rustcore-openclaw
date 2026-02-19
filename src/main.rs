use openclaw_gateway::config;
use openclaw_gateway::hooks;
use openclaw_gateway::logging;
use openclaw_gateway::plugins;
use openclaw_gateway::server;
use openclaw_gateway::version;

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

    // Initialize hooks and plugins (Phase 3 frameworks, now wired in)
    let hook_registry = hooks::loader::HookRegistry::from_config(None);
    let hook_count = hook_registry.count();
    if hook_count > 0 {
        log.info(&format!("loaded {hook_count} hooks"));
    }
    let plugin_registry = plugins::registry::PluginRegistry::default();
    log.debug(&format!("plugin registry initialized"));

    if let Err(e) = server::http::start_http_server(cfg).await {
        log.error(&format!("server error: {e}"));
        std::process::exit(1);
    }
}
