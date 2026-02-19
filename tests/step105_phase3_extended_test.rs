//! Phase 3 Extended Subsystems — unified integration test.
//!
//! Validates: TTS (6 RPC), Wizard (4 RPC), Node (11 RPC), Device (5 RPC),
//! Talk (2 RPC), Browser (1 RPC), Voicewake (2 RPC), Update (1 RPC),
//! Plugin registry (ws + http + services), Channel stubs (Discord/Slack/Signal),
//! OpenResponses API, and GATEWAY_METHODS count.

use openclaw_gateway::server::protocol::GATEWAY_METHODS;

// ── GATEWAY_METHODS completeness ──

#[test]
fn gateway_methods_count_phase3() {
    // 77 total: Phase 1-2 base (44) + TTS (6) + Wizard (4) + Node (11) + Device (5)
    //          + Talk (2) + Browser (1) + Voicewake (2) + Update (1) = 77 (includes earlier phases)
    assert_eq!(GATEWAY_METHODS.len(), 77);
}

#[test]
fn gateway_methods_tts_present() {
    assert!(GATEWAY_METHODS.contains(&"tts.status"));
    assert!(GATEWAY_METHODS.contains(&"tts.enable"));
    assert!(GATEWAY_METHODS.contains(&"tts.disable"));
    assert!(GATEWAY_METHODS.contains(&"tts.convert"));
    assert!(GATEWAY_METHODS.contains(&"tts.setProvider"));
    assert!(GATEWAY_METHODS.contains(&"tts.providers"));
}

#[test]
fn gateway_methods_wizard_present() {
    assert!(GATEWAY_METHODS.contains(&"wizard.start"));
    assert!(GATEWAY_METHODS.contains(&"wizard.next"));
    assert!(GATEWAY_METHODS.contains(&"wizard.cancel"));
    assert!(GATEWAY_METHODS.contains(&"wizard.status"));
}

#[test]
fn gateway_methods_node_present() {
    assert!(GATEWAY_METHODS.contains(&"node.pair.request"));
    assert!(GATEWAY_METHODS.contains(&"node.pair.list"));
    assert!(GATEWAY_METHODS.contains(&"node.pair.approve"));
    assert!(GATEWAY_METHODS.contains(&"node.pair.reject"));
    assert!(GATEWAY_METHODS.contains(&"node.pair.verify"));
    assert!(GATEWAY_METHODS.contains(&"node.rename"));
    assert!(GATEWAY_METHODS.contains(&"node.list"));
    assert!(GATEWAY_METHODS.contains(&"node.describe"));
    assert!(GATEWAY_METHODS.contains(&"node.invoke"));
    assert!(GATEWAY_METHODS.contains(&"node.invoke.result"));
    assert!(GATEWAY_METHODS.contains(&"node.event"));
}

#[test]
fn gateway_methods_device_present() {
    assert!(GATEWAY_METHODS.contains(&"device.pair.list"));
    assert!(GATEWAY_METHODS.contains(&"device.pair.approve"));
    assert!(GATEWAY_METHODS.contains(&"device.pair.reject"));
    assert!(GATEWAY_METHODS.contains(&"device.token.rotate"));
    assert!(GATEWAY_METHODS.contains(&"device.token.revoke"));
}

#[test]
fn gateway_methods_talk_browser_voicewake_update_present() {
    assert!(GATEWAY_METHODS.contains(&"talk.config"));
    assert!(GATEWAY_METHODS.contains(&"talk.mode"));
    assert!(GATEWAY_METHODS.contains(&"browser.request"));
    assert!(GATEWAY_METHODS.contains(&"voicewake.get"));
    assert!(GATEWAY_METHODS.contains(&"voicewake.set"));
    assert!(GATEWAY_METHODS.contains(&"update.run"));
}

// ── Node registry ──

#[tokio::test]
async fn node_registry_pairing_flow() {
    use openclaw_gateway::server::node_registry::{NodeRegistry, PairingRequest};

    let reg = NodeRegistry::default();

    let req = PairingRequest {
        request_id: "nr-1".into(),
        node_id: "n1".into(),
        display_name: Some("Test Node".into()),
        platform: Some("macos".into()),
        version: Some("1.0".into()),
        core_version: None,
        ui_version: None,
        device_family: None,
        model_identifier: None,
        caps: Some(vec!["tts".into()]),
        commands: Some(vec!["browser.proxy".into()]),
        remote_ip: None,
        silent: None,
        is_repair: false,
        ts: 1000,
    };
    let (result, created) = reg.request_pairing(req).await;
    assert!(created);
    assert_eq!(result.node_id, "n1");

    // Approve
    let approved = reg.approve_pairing("nr-1").await;
    assert!(approved.is_some());

    // Verify token
    let paired = reg.get_paired("n1").await;
    assert!(paired.is_some());
    let node = paired.unwrap();
    assert_eq!(node.display_name, Some("Test Node".into()));

    // List
    let paired_list = reg.list_paired().await;
    assert!(!paired_list.is_empty());

    // Rename
    let renamed = reg.rename_node("n1", "Renamed Node").await;
    assert!(renamed.is_some());
    assert_eq!(renamed.unwrap().display_name, Some("Renamed Node".into()));
}

#[tokio::test]
async fn node_registry_reject() {
    use openclaw_gateway::server::node_registry::{NodeRegistry, PairingRequest};

    let reg = NodeRegistry::default();
    let req = PairingRequest {
        request_id: "nr-2".into(),
        node_id: "n2".into(),
        display_name: None,
        platform: None,
        version: None,
        core_version: None,
        ui_version: None,
        device_family: None,
        model_identifier: None,
        caps: None,
        commands: None,
        remote_ip: None,
        silent: None,
        is_repair: false,
        ts: 0,
    };
    reg.request_pairing(req).await;
    let rejected = reg.reject_pairing("nr-2").await;
    assert!(rejected.is_some());
    let (_, pending) = reg.list_pairing().await;
    assert!(pending.is_empty());
}

// ── Device registry ──

#[tokio::test]
async fn device_registry_full_flow() {
    use openclaw_gateway::server::device_registry::{DevicePairingRequest, DeviceRegistry};

    let reg = DeviceRegistry::default();

    let req = DevicePairingRequest {
        request_id: "dr-1".into(),
        device_id: "dev-1".into(),
        public_key: "pk-1".into(),
        display_name: Some("My Phone".into()),
        platform: Some("ios".into()),
        client_id: None,
        client_mode: None,
        role: Some("operator".into()),
        roles: None,
        scopes: Some(vec!["operator.admin".into()]),
        remote_ip: None,
        silent: None,
        is_repair: None,
        ts: 1000,
    };
    let (_, created) = reg.request_pairing(req).await;
    assert!(created);

    // Approve
    let approved = reg.approve("dr-1").await;
    assert!(approved.is_some());
    let (rid, device) = approved.unwrap();
    assert_eq!(rid, "dr-1");
    assert_eq!(device.device_id, "dev-1");
    assert!(!device.tokens.is_empty());

    // Rotate token
    let rotated = reg.rotate_token("dev-1", "operator", None).await;
    assert!(rotated.is_some());
    assert!(rotated.unwrap().rotated_at_ms.is_some());

    // Revoke token
    let revoked = reg.revoke_token("dev-1", "operator").await;
    assert!(revoked.is_some());
    assert!(revoked.unwrap().revoked_at_ms.is_some());

    // List
    let (pending, paired) = reg.list().await;
    assert!(pending.is_empty());
    assert_eq!(paired.len(), 1);
}

#[tokio::test]
async fn device_registry_reject() {
    use openclaw_gateway::server::device_registry::{DevicePairingRequest, DeviceRegistry};

    let reg = DeviceRegistry::default();
    let req = DevicePairingRequest {
        request_id: "dr-2".into(),
        device_id: "dev-2".into(),
        public_key: "pk".into(),
        display_name: None,
        platform: None,
        client_id: None,
        client_mode: None,
        role: None,
        roles: None,
        scopes: None,
        remote_ip: None,
        silent: None,
        is_repair: None,
        ts: 0,
    };
    reg.request_pairing(req).await;
    let rejected = reg.reject("dr-2").await;
    assert!(rejected.is_some());
}

// ── Plugin registry ──

#[tokio::test]
async fn plugin_registry_gateway_method() {
    use openclaw_gateway::server::plugin_registry::{
        PluginMethodHandler, PluginMethodResult, PluginRegistry,
    };
    use std::sync::Arc;

    let reg = PluginRegistry::default();
    reg.set_core_methods(vec!["health".into()]).await;

    let handler: PluginMethodHandler = Arc::new(|_| {
        Box::pin(async {
            PluginMethodResult {
                ok: true,
                payload: Some(serde_json::json!({"custom": true})),
                error: None,
            }
        })
    });

    reg.register_gateway_method("test-plugin", "custom.rpc", handler)
        .await
        .unwrap();

    let h = reg.get_handler("custom.rpc").await;
    assert!(h.is_some());
    let result = h.unwrap()(serde_json::json!({})).await;
    assert!(result.ok);

    // Core methods cannot be overridden
    let handler2: PluginMethodHandler = Arc::new(|_| {
        Box::pin(async {
            PluginMethodResult {
                ok: true,
                payload: None,
                error: None,
            }
        })
    });
    assert!(
        reg.register_gateway_method("bad-plugin", "health", handler2)
            .await
            .is_err()
    );

    let methods = reg.list_methods().await;
    assert!(methods.contains(&"custom.rpc".to_string()));
}

#[tokio::test]
async fn plugin_registry_http_routes() {
    use openclaw_gateway::server::plugin_registry::{PluginMethodHandler, PluginRegistry};
    use std::sync::Arc;

    let reg = PluginRegistry::default();
    let handler: PluginMethodHandler = Arc::new(|_| {
        Box::pin(async {
            openclaw_gateway::server::plugin_registry::PluginMethodResult {
                ok: true,
                payload: None,
                error: None,
            }
        })
    });

    reg.register_http_route("my-plugin", "/api/custom", handler)
        .await;

    assert!(reg.find_http_route("/api/custom/foo").await.is_some());
    assert!(reg.find_http_route("/other").await.is_none());

    let routes = reg.list_http_routes().await;
    assert_eq!(routes.len(), 1);
    assert_eq!(routes[0].0, "my-plugin");
    assert_eq!(routes[0].1, "/api/custom");
}

// ── Channel stubs ──

#[tokio::test]
async fn discord_channel_stub() {
    use openclaw_gateway::channels::discord::DiscordChannel;
    use openclaw_gateway::channels::plugin::{ChannelPlugin, ChannelStatus};

    let ch = DiscordChannel::new(Some("test-token".into()));
    assert_eq!(ch.id(), "discord");
    assert_eq!(ch.label(), "Discord");
    assert_eq!(ch.status(), ChannelStatus::Disconnected);

    ch.start().await.unwrap();
    assert_eq!(ch.status(), ChannelStatus::Connected);

    ch.stop().await.unwrap();
    assert_eq!(ch.status(), ChannelStatus::Disconnected);
}

#[tokio::test]
async fn slack_channel_stub() {
    use openclaw_gateway::channels::plugin::{ChannelPlugin, ChannelStatus};
    use openclaw_gateway::channels::slack::SlackChannel;

    let ch = SlackChannel::new(Some("xoxb-test".into()));
    assert_eq!(ch.id(), "slack");
    ch.start().await.unwrap();
    assert_eq!(ch.status(), ChannelStatus::Connected);
    ch.stop().await.unwrap();
    assert_eq!(ch.status(), ChannelStatus::Disconnected);
}

#[tokio::test]
async fn signal_channel_stub() {
    use openclaw_gateway::channels::plugin::{ChannelPlugin, ChannelStatus};
    use openclaw_gateway::channels::signal::SignalChannel;

    let ch = SignalChannel::new(Some("+15551234567".into()));
    assert_eq!(ch.id(), "signal");
    ch.start().await.unwrap();
    assert_eq!(ch.status(), ChannelStatus::Connected);
    ch.stop().await.unwrap();
    assert_eq!(ch.status(), ChannelStatus::Disconnected);
}

#[tokio::test]
async fn channel_no_credentials() {
    use openclaw_gateway::channels::discord::DiscordChannel;
    use openclaw_gateway::channels::plugin::{ChannelPlugin, ChannelStatus};
    use openclaw_gateway::channels::signal::SignalChannel;
    use openclaw_gateway::channels::slack::SlackChannel;

    let d = DiscordChannel::new(None);
    assert!(d.start().await.is_err());
    assert_eq!(d.status(), ChannelStatus::Error);

    let s = SlackChannel::new(None);
    assert!(s.start().await.is_err());
    assert_eq!(s.status(), ChannelStatus::Error);

    let sig = SignalChannel::new(None);
    assert!(sig.start().await.is_err());
    assert_eq!(sig.status(), ChannelStatus::Error);
}

#[tokio::test]
async fn channel_manager_with_stubs() {
    use openclaw_gateway::channels::discord::DiscordChannel;
    use openclaw_gateway::channels::manager::ChannelManager;
    use openclaw_gateway::channels::plugin::{ChannelPlugin, ChannelStatus};
    use openclaw_gateway::channels::slack::SlackChannel;
    use std::sync::Arc;

    let mgr = ChannelManager::default();
    mgr.register(Arc::new(DiscordChannel::new(Some("tok".into()))))
        .await;
    mgr.register(Arc::new(SlackChannel::new(Some("xoxb".into()))))
        .await;

    assert_eq!(mgr.count().await, 2);
    mgr.start_all().await;

    let statuses = mgr.status().await;
    assert_eq!(statuses.len(), 2);
    assert!(
        statuses
            .iter()
            .all(|s| s.status == ChannelStatus::Connected)
    );

    mgr.stop_all().await;
    let statuses = mgr.status().await;
    assert!(
        statuses
            .iter()
            .all(|s| s.status == ChannelStatus::Disconnected)
    );
}

// ── OpenResponses API types ──

#[test]
fn open_responses_body_deserializes() {
    use openclaw_gateway::server::open_responses::CreateResponseBody;

    let body: CreateResponseBody =
        serde_json::from_str(r#"{"model":"openclaw","input":"hello"}"#).unwrap();
    assert_eq!(body.model, "openclaw");
    assert!(body.stream.is_none());

    let body2: CreateResponseBody = serde_json::from_str(
        r#"{"model":"openclaw:beta","input":[{"type":"message","role":"user","content":"hi"}],"stream":true,"max_output_tokens":100}"#,
    )
    .unwrap();
    assert_eq!(body2.model, "openclaw:beta");
    assert_eq!(body2.stream, Some(true));
    assert_eq!(body2.max_output_tokens, Some(100));
}

#[test]
fn open_responses_resource_serializes() {
    use openclaw_gateway::server::open_responses::{ResponseResource, Usage};

    let r = ResponseResource {
        id: "resp_1".into(),
        object: "response".into(),
        created_at: 1234567890,
        status: "completed".into(),
        model: "openclaw".into(),
        output: vec![serde_json::json!({
            "type": "message",
            "id": "msg_1",
            "role": "assistant",
            "content": [{"type": "output_text", "text": "hello"}],
            "status": "completed",
        })],
        usage: Usage {
            input_tokens: 10,
            output_tokens: 20,
            total_tokens: 30,
        },
        error: None,
    };
    let v = serde_json::to_value(&r).unwrap();
    assert_eq!(v["object"], "response");
    assert_eq!(v["status"], "completed");
    assert_eq!(v["usage"]["total_tokens"], 30);
    assert!(v.get("error").is_none() || v["error"].is_null());
}

// ── Wizard tracker ──

#[tokio::test]
async fn wizard_tracker_lifecycle() {
    use openclaw_gateway::server::wizard::WizardSessionTracker;

    let tracker = WizardSessionTracker::default();

    assert!(tracker.find_running().await.is_none());

    let (session_id, first_step) = tracker.start("full").await;
    assert!(!session_id.is_empty());
    // first_step is a WizardNextResult
    let _ = first_step;

    let running: Option<String> = tracker.find_running().await;
    assert!(running.is_some());
    assert_eq!(running.unwrap(), session_id);

    // Status
    let status = tracker.status(&session_id).await;
    assert!(status.is_ok());

    // Cancel
    let cancel_result = tracker.cancel(&session_id).await;
    assert!(cancel_result.is_ok());
    assert!(tracker.find_running().await.is_none());
}

// ── TalkConfig in config ──

#[test]
fn talk_config_deserializes() {
    use openclaw_gateway::config::types::TalkConfig;

    let json =
        r#"{"voiceId":"alloy","modelId":"tts-1","outputFormat":"mp3","interruptOnSpeech":true}"#;
    let talk: TalkConfig = serde_json::from_str(json).unwrap();
    assert_eq!(talk.voice_id.as_deref(), Some("alloy"));
    assert_eq!(talk.model_id.as_deref(), Some("tts-1"));
    assert_eq!(talk.output_format.as_deref(), Some("mp3"));
    assert_eq!(talk.interrupt_on_speech, Some(true));
}

#[test]
fn openclaw_config_with_talk() {
    use openclaw_gateway::config::types::OpenClawConfig;

    let json = r#"{"talk":{"voiceId":"nova"}}"#;
    let cfg: OpenClawConfig = serde_json::from_str(json).unwrap();
    assert!(cfg.talk.is_some());
    assert_eq!(cfg.talk.unwrap().voice_id.as_deref(), Some("nova"));
}
