use super::*;
use std::os::unix::fs::PermissionsExt;

#[test]
fn writes_a_new_secret_key_for_the_owner_only() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let path = dir.path().join("keys/server.key");
    let key = load_secret_key(Some(&path)).expect("a new key");
    let mode = fs::metadata(&path)
        .expect("the key file")
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600);
    let again = load_secret_key(Some(&path)).expect("the same key");
    assert_eq!(again.public(), key.public());
}

#[test]
fn provider_order_keeps_the_rest_of_the_routing() {
    let config: Config = toml::from_str(
        r#"
            model = "openrouter:z-ai/glm-5.3-flash"
            [provider_order]
            "openrouter:openai/gpt-6-luna" = ["openai/flex"]
            "#,
    )
    .expect("the config is valid");
    let luna: Model = "openrouter:openai/gpt-6-luna"
        .parse()
        .expect("a valid model");
    let routing = &config.model_routing()[&luna];
    assert_eq!(routing.order, ["openai/flex"]);
    assert_eq!(routing.data_collection.as_deref(), Some("deny"));
    assert_eq!(routing.zdr, Some(true));
    assert!(matches!(routing.sort, Some(ProviderSort::Throughput)));
}

fn env_of<'a>(vars: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
    move |name| {
        vars.iter()
            .find(|(key, _)| *key == name)
            .map(|(_, value)| (*value).to_owned())
    }
}

#[test]
fn the_environment_sets_the_key_path_over_the_file() {
    let model = r#"model = "openrouter:z-ai/glm-5.3-flash""#;
    let shared: Config = toml::from_str(model).expect("a shared config loads");
    let config = shared
        .with_env(env_of(&[
            ("THINGY_SECRET_KEY", "/data/iroh-key"),
            ("THINGY_INSTANCE", "true"),
        ]))
        .expect("the environment applies");
    assert_eq!(config.secret_key, Some(PathBuf::from("/data/iroh-key")));
    assert_eq!(config.instance.owner, None);
    assert_eq!(config.instance.name, "Thingy");

    let file: Config = toml::from_str(&format!(
        "secret_key = \"/elsewhere\"\n{model}\n[instance]\nname = \"Mine\""
    ))
    .expect("a full config loads");
    let config = file
        .with_env(env_of(&[
            ("THINGY_SECRET_KEY", "/data/iroh-key"),
            ("THINGY_INSTANCE", "true"),
        ]))
        .expect("the environment applies");
    assert_eq!(config.secret_key, Some(PathBuf::from("/data/iroh-key")));
    assert_eq!(config.instance.name, "Mine");
}

#[test]
fn an_old_login_table_still_loads() {
    let config: Config = toml::from_str(
        "model = \"openrouter:z-ai/glm-5.3-flash\"\n[login]\nwebsite = \"https://example.com\"\n\
         website_key = \"00\"",
    )
    .expect("a config with [login] loads");
    assert!(config.has_login());
    assert_eq!(config.instance.owner, None);
}

#[test]
fn a_config_naming_the_removed_improvement_watcher_still_loads() {
    let watchers: WatchersConfig = toml::from_str(
        "[improvement]\nenabled = true\nmodel = \"openrouter:z-ai/glm-5.3-flash\"\ntimeout_secs = 60",
    )
    .unwrap();

    assert!(watchers.memory.enabled);
}
