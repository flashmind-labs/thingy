use super::*;
use files::{ConfigSettings, config_text};
use iroh::SecretKey;
use std::fs;
use tempfile::TempDir;

#[test]
fn the_config_names_this_app_as_the_only_owner_and_keeps_http_on_this_mac() {
    let owner = SecretKey::generate().public();
    let password = SecretString::from("db-password");
    let keys = LocalKeys::new(SecretString::from("model-key"));
    let text = config_text(
        Path::new("/srv/project/server/iroh-key"),
        Path::new("/srv/project/server/logs"),
        &ConfigSettings {
            iroh_port: 4433,
            db_port: 5433,
            db_password: &password,
            keys: &keys,
            owner,
        },
    )
    .expect("a config");
    let config: toml::Table = text.parse().expect("the config reads as TOML");

    assert_eq!(config["port"].as_integer(), Some(4433));
    assert_eq!(config["http_listen"].as_str(), Some("127.0.0.1:0"));
    assert_eq!(
        config["database_url"].as_str(),
        Some("postgres://thingy:db-password@127.0.0.1:5433/postgres")
    );
    assert_eq!(config["provider_key"].as_str(), Some("model-key"));
    assert_eq!(
        config["secret_key"].as_str(),
        Some("/srv/project/server/iroh-key")
    );
    assert_eq!(
        config["instance"]["owner"].as_str(),
        Some(owner.to_string().as_str())
    );
}

fn config_with(keys: &LocalKeys) -> toml::Table {
    let password = SecretString::from("db-password");
    let text = config_text(
        Path::new("/srv/project/server/iroh-key"),
        Path::new("/srv/project/server/logs"),
        &ConfigSettings {
            iroh_port: 4433,
            db_port: 5433,
            db_password: &password,
            keys,
            owner: SecretKey::generate().public(),
        },
    )
    .expect("a config");
    text.parse().expect("the config reads as TOML")
}

#[test]
fn the_config_leaves_out_the_optional_keys_not_saved() {
    let config = config_with(&LocalKeys::new(SecretString::from("model-key")));

    assert_eq!(config["provider_key"].as_str(), Some("model-key"));
    assert!(config.get("composio_key").is_none());
    assert!(config.get("firecrawl_key").is_none());
    assert!(config.get("elevenlabs_key").is_none());
}

#[test]
fn the_config_hands_the_server_the_optional_keys_saved() {
    let config = config_with(&LocalKeys {
        composio: Some(SecretString::from("composio-key")),
        firecrawl: Some(SecretString::from(" firecrawl-key ")),
        elevenlabs: Some(SecretString::from("  ")),
        ..LocalKeys::new(SecretString::from("model-key"))
    });

    assert_eq!(config["composio_key"].as_str(), Some("composio-key"));
    assert_eq!(config["firecrawl_key"].as_str(), Some("firecrawl-key"));
    assert!(config.get("elevenlabs_key").is_none());
}

#[test]
fn each_key_has_its_own_keychain_account_and_only_the_model_key_is_required() {
    use keychain::LocalKey;

    let accounts: Vec<&str> = LocalKey::optional().map(Into::<&str>::into).collect();
    assert_eq!(accounts, ["composio", "firecrawl", "elevenlabs"]);
    assert_eq!(Into::<&str>::into(LocalKey::Openrouter), "openrouter");
    assert_eq!(
        serde_json::from_value::<LocalKey>(serde_json::json!("firecrawl")).expect("a key"),
        LocalKey::Firecrawl
    );
    assert_eq!(
        serde_json::to_value(LocalKey::Elevenlabs).expect("json"),
        serde_json::json!("elevenlabs")
    );
}

#[test]
fn the_address_stays_the_same_and_the_key_is_private() {
    let dir = TempDir::new().expect("a temp dir");
    let files = LocalFiles::new(dir.path());
    let address = files.address().expect("an address");
    let id = files.server_id().expect("the server's id");

    assert!(address.starts_with(&format!("iroh:{id}@127.0.0.1:")));
    assert_eq!(
        LocalFiles::new(dir.path()).address().expect("again"),
        address
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let key = dir.path().join("local-server/server/iroh-key");
        let mode = fs::metadata(key)
            .expect("the key file")
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }
}

#[test]
fn the_config_with_the_keys_is_private_and_removed() {
    let dir = TempDir::new().expect("a temp dir");
    let files = LocalFiles::new(dir.path());
    let password = SecretString::from("db-password");
    let keys = LocalKeys::new(SecretString::from("model-key"));
    let path = files
        .write_config(&ConfigSettings {
            iroh_port: 4433,
            db_port: 5433,
            db_password: &password,
            keys: &keys,
            owner: SecretKey::generate().public(),
        })
        .expect("the config is written");

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(&path)
            .expect("the config")
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }
    files.remove_config();
    assert!(!path.exists());
}

#[tokio::test]
async fn a_build_without_the_server_says_so() {
    let dir = TempDir::new().expect("a temp dir");
    let local = LocalServer::new(
        dir.path(),
        None,
        SecretKey::generate().public(),
        Events::new(),
    );

    assert!(!local.available());
    assert_eq!(local.status(), LocalStatus::Missing);
    assert_eq!(local.address(), None);
    let started = local
        .start(
            &LocalKeys::new(SecretString::from("model-key")),
            |_| async { Ok(()) },
        )
        .await;
    assert!(started.is_err());
    assert_eq!(local.status(), LocalStatus::Missing);
}

#[test]
fn settings_read_the_status_by_its_state() {
    let starting = serde_json::to_value(LocalStatus::Starting {
        step: StartStep::Database,
    })
    .expect("json");
    assert_eq!(
        starting,
        serde_json::json!({ "state": "starting", "step": "database" })
    );
    let failed = serde_json::to_value(LocalStatus::Failed {
        message: "no".into(),
        log: vec!["a line".into()],
    })
    .expect("json");
    assert_eq!(
        failed,
        serde_json::json!({ "state": "failed", "message": "no", "log": ["a line"] })
    );
}
