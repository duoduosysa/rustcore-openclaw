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

    // Start admin UI server on port + 10
    let gateway_port = cfg.gateway_port();
    let admin_port = gateway_port + 10;
    let admin_state = openclaw_gateway::admin::AdminState {
        gateway_port,
        admin_port,
    };
    let admin_router = openclaw_gateway::admin::create_admin_router(admin_state);
    tokio::spawn(async move {
        let admin_log = create_subsystem_logger("admin");
        let addr: std::net::SocketAddr = format!("0.0.0.0:{admin_port}").parse().unwrap();
        admin_log.info(&format!(
            "admin UI listening on http://127.0.0.1:{admin_port}"
        ));
        match tokio::net::TcpListener::bind(addr).await {
            Ok(listener) => {
                if let Err(e) = axum::serve(listener, admin_router.into_make_service()).await {
                    admin_log.error(&format!("admin server error: {e}"));
                }
            }
            Err(e) => {
                admin_log.warn(&format!(
                    "admin server failed to bind port {admin_port}: {e}"
                ));
            }
        }
    });

    if let Err(e) = server::http::start_http_server(cfg).await {
        log.error(&format!("server error: {e}"));
        std::process::exit(1);
    }
}
