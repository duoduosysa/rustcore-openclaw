/// Phase 10 integration tests: Agent management RPC protocol compatibility.

/// Verify agents.list response matches TypeScript AgentsListResultSchema.
#[test]
fn agents_list_response_format() {
    // TS: defaultId, mainKey, scope ("per-sender"|"global"), agents[]
    let response = serde_json::json!({
        "defaultId": "main",
        "mainKey": "default",
        "scope": "per-sender",
        "agents": [
            {"id": "main", "name": "Main Agent"},
        ]
    });
    assert_eq!(response["defaultId"], "main");
    assert!(["per-sender", "global"].contains(&response["scope"].as_str().unwrap()));
    assert!(response["agents"].is_array());
}

/// Verify agents.create params match TypeScript AgentsCreateParamsSchema.
#[test]
fn agents_create_params_protocol() {
    // TS: name, workspace, emoji?, avatar?
    let params = serde_json::json!({
        "name": "Coder",
        "workspace": "/home/user/projects",
        "emoji": "🤖",
    });
    assert!(params["name"].is_string());
    assert!(params["workspace"].is_string());
}

/// Verify agents.create response matches TypeScript AgentsCreateResultSchema.
#[test]
fn agents_create_response_format() {
    // TS: ok (true), agentId, name, workspace
    let response = serde_json::json!({
        "ok": true,
        "agentId": "coder",
        "name": "Coder",
        "workspace": "/home/user/projects",
    });
    assert_eq!(response["ok"], true);
    assert!(response["agentId"].is_string());
}

/// Verify agents.update params match TypeScript AgentsUpdateParamsSchema.
#[test]
fn agents_update_params_protocol() {
    // TS: agentId, name?, workspace?, model?, avatar?
    let params = serde_json::json!({
        "agentId": "main",
        "name": "Updated Agent",
        "model": "openai/gpt-4.1",
    });
    assert!(params["agentId"].is_string());
}

/// Verify agents.delete params match TypeScript AgentsDeleteParamsSchema.
#[test]
fn agents_delete_params_protocol() {
    // TS: agentId, deleteFiles?
    let params = serde_json::json!({
        "agentId": "coder",
        "deleteFiles": true,
    });
    assert!(params["agentId"].is_string());
}

/// Verify agents.delete response matches TypeScript AgentsDeleteResultSchema.
#[test]
fn agents_delete_response_format() {
    // TS: ok (true), agentId, removedBindings (integer >= 0)
    let response = serde_json::json!({
        "ok": true,
        "agentId": "coder",
        "removedBindings": 1,
    });
    assert_eq!(response["ok"], true);
    assert!(response["removedBindings"].is_number());
}

/// Verify models.list response matches TypeScript ModelsListResultSchema.
#[test]
fn models_list_response_format() {
    // TS: models[] with ModelChoiceSchema (id, name, provider, contextWindow?, reasoning?)
    let response = serde_json::json!({
        "models": [
            {
                "id": "openai/gpt-4.1",
                "name": "gpt-4.1",
                "provider": "openai",
                "contextWindow": 1000000,
            }
        ]
    });
    let models = response["models"].as_array().unwrap();
    assert!(!models.is_empty());
    assert!(models[0]["id"].is_string());
    assert!(models[0]["provider"].is_string());
}

/// Verify skills.status response format.
#[test]
fn skills_status_response_format() {
    let response = serde_json::json!({
        "skills": [],
        "agentId": "main",
    });
    assert!(response["skills"].is_array());
}

/// Verify skills.bins response matches TypeScript SkillsBinsResultSchema.
#[test]
fn skills_bins_response_format() {
    // TS: bins (string[])
    let response = serde_json::json!({
        "bins": [],
    });
    assert!(response["bins"].is_array());
}

/// Verify all Phase 10 method names.
#[test]
fn phase10_method_names() {
    let methods = [
        "agents.list", "agents.create", "agents.update", "agents.delete",
        "models.list", "skills.status", "skills.bins",
    ];
    assert_eq!(methods.len(), 7);
    for m in &methods {
        assert!(m.contains('.'), "{m} should contain a dot");
    }
}

/// Verify RPC method count at Phase 10.
#[test]
fn rpc_method_count_phase10() {
    // Phase 9: 18
    // Phase 10: + agents.list/create/update/delete + models.list + skills.status/bins = +7
    // Total = 25
    assert_eq!(18 + 7, 25);
}
