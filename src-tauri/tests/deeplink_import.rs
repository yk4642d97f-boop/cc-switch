use std::sync::Arc;

use cc_switch_lib::{
    import_provider_from_deeplink, parse_deeplink_url, AppState, AppType, Database, ProviderService,
};

#[path = "support.rs"]
mod support;
use support::{ensure_test_home, reset_test_fs, test_mutex};

fn seed_codex_live_config(contents: &str) -> std::path::PathBuf {
    let path = ensure_test_home().join(".codex").join("config.toml");
    std::fs::create_dir_all(path.parent().expect("Codex config parent"))
        .expect("create Codex config directory");
    std::fs::write(&path, contents).expect("seed Codex live config");
    path
}

#[test]
fn deeplink_import_claude_provider_persists_to_db() {
    let _guard = test_mutex().lock().expect("acquire test mutex");
    reset_test_fs();
    let _home = ensure_test_home();

    let url = "ccswitch://v1/import?resource=provider&app=claude&name=DeepLink%20Claude&homepage=https%3A%2F%2Fexample.com&endpoint=https%3A%2F%2Fapi.example.com%2Fv1&apiKey=sk-test-claude-key&model=claude-sonnet-4&icon=claude";
    let request = parse_deeplink_url(url).expect("parse deeplink url");

    let db = Arc::new(Database::memory().expect("create memory db"));
    let state = AppState::new(db.clone());

    let provider_id = import_provider_from_deeplink(&state, request.clone())
        .expect("import provider from deeplink");

    // Verify DB state
    let providers = db.get_all_providers("claude").expect("get providers");
    let provider = providers
        .get(&provider_id)
        .expect("provider created via deeplink");

    assert_eq!(provider.name, request.name.clone().unwrap());
    assert_eq!(provider.website_url.as_deref(), request.homepage.as_deref());
    assert_eq!(provider.icon.as_deref(), Some("claude"));
    let auth_token = provider
        .settings_config
        .pointer("/env/ANTHROPIC_AUTH_TOKEN")
        .and_then(|v| v.as_str());
    let base_url = provider
        .settings_config
        .pointer("/env/ANTHROPIC_BASE_URL")
        .and_then(|v| v.as_str());
    assert_eq!(auth_token, request.api_key.as_deref());
    assert_eq!(base_url, request.endpoint.as_deref());
}

#[test]
fn deeplink_import_codex_provider_builds_auth_and_config() {
    let _guard = test_mutex().lock().expect("acquire test mutex");
    reset_test_fs();
    let _home = ensure_test_home();

    let url = "ccswitch://v1/import?resource=provider&app=codex&name=DeepLink%20Codex&homepage=https%3A%2F%2Fopenai.example&endpoint=https%3A%2F%2Fapi.openai.example%2Fv1&apiKey=sk-test-codex-key&model=gpt-4o&icon=openai";
    let request = parse_deeplink_url(url).expect("parse deeplink url");

    let db = Arc::new(Database::memory().expect("create memory db"));
    let state = AppState::new(db.clone());

    let provider_id = import_provider_from_deeplink(&state, request.clone())
        .expect("import provider from deeplink");

    let providers = db.get_all_providers("codex").expect("get providers");
    let provider = providers
        .get(&provider_id)
        .expect("provider created via deeplink");

    assert_eq!(provider.name, request.name.clone().unwrap());
    assert_eq!(provider.website_url.as_deref(), request.homepage.as_deref());
    assert_eq!(provider.icon.as_deref(), Some("openai"));
    let auth_value = provider
        .settings_config
        .pointer("/auth/OPENAI_API_KEY")
        .and_then(|v| v.as_str());
    let config_text = provider
        .settings_config
        .get("config")
        .and_then(|v| v.as_str())
        .unwrap_or_default();
    assert_eq!(auth_value, request.api_key.as_deref());
    assert!(
        config_text.contains(request.endpoint.as_deref().unwrap()),
        "config.toml content should contain endpoint"
    );
    assert!(
        config_text.contains("model = \"gpt-4o\""),
        "config.toml content should contain model setting"
    );
}

#[test]
fn deeplink_import_codex_enabled_false_preserves_live_config_and_current_provider() {
    let _guard = test_mutex().lock().expect("acquire test mutex");
    for enabled_suffix in ["", "&enabled=false"] {
        reset_test_fs();
        let live_path = seed_codex_live_config(
            "model = \"existing-model\"\nmodel_provider = \"existing-provider\"\n",
        );
        let auth_path = ensure_test_home().join(".codex").join("auth.json");
        std::fs::write(&auth_path, br#"{"OPENAI_API_KEY":"sk-existing"}"#)
            .expect("seed Codex live auth");
        let live_before = std::fs::read(&live_path).expect("read seeded Codex live config");
        let auth_before = std::fs::read(&auth_path).expect("read seeded Codex live auth");

        let url = format!(
            "ccswitch://v1/import?resource=provider&app=codex&name=Import%20Only&homepage=https%3A%2F%2Frelay.example&endpoint=https%3A%2F%2Frelay.example%2Fv1&apiKey=sk-import-only&model=gpt-5.6-sol{enabled_suffix}"
        );
        let request = parse_deeplink_url(&url).expect("parse import-only deeplink");
        let db = Arc::new(Database::memory().expect("create memory db"));
        let state = AppState::new(db.clone());

        let provider_id = import_provider_from_deeplink(&state, request)
            .expect("import provider without switching");

        assert!(db
            .get_provider_by_id(&provider_id, "codex")
            .expect("query imported provider")
            .is_some());
        assert_eq!(
            db.get_current_provider("codex")
                .expect("query database current provider"),
            None,
            "an import-only deep link must not choose a database current provider"
        );
        assert_eq!(
            ProviderService::current(&state, AppType::Codex)
                .expect("query effective current provider"),
            "",
            "an import-only deep link must not choose a device current provider"
        );
        assert_eq!(
            std::fs::read(&live_path).expect("read Codex live config after import"),
            live_before,
            "an import-only deep link must leave Codex config.toml byte-for-byte unchanged"
        );
        assert_eq!(
            std::fs::read(&auth_path).expect("read Codex live auth after import"),
            auth_before,
            "an import-only deep link must leave Codex auth.json byte-for-byte unchanged"
        );
    }
}

#[test]
fn deeplink_import_codex_enabled_true_switches_and_writes_live_config() {
    let _guard = test_mutex().lock().expect("acquire test mutex");
    reset_test_fs();
    let live_path = seed_codex_live_config(
        "model = \"existing-model\"\nmodel_provider = \"existing-provider\"\n",
    );

    let url = "ccswitch://v1/import?resource=provider&app=codex&name=Import%20And%20Switch&homepage=https%3A%2F%2Frelay.example&endpoint=https%3A%2F%2Frelay.example%2Fv1&apiKey=sk-import-switch&model=gpt-5.6-sol&enabled=true";
    let request = parse_deeplink_url(url).expect("parse enabled deeplink");
    let db = Arc::new(Database::memory().expect("create memory db"));
    let state = AppState::new(db.clone());

    let provider_id =
        import_provider_from_deeplink(&state, request).expect("import and switch provider");

    assert_eq!(
        db.get_current_provider("codex")
            .expect("query current provider")
            .as_deref(),
        Some(provider_id.as_str()),
        "enabled=true must choose the imported provider"
    );
    let live_after = std::fs::read_to_string(&live_path).expect("read switched Codex live config");
    assert!(live_after.contains("https://relay.example/v1"));
    assert!(live_after.contains("gpt-5.6-sol"));
    assert!(!live_after.contains("existing-provider"));
}
