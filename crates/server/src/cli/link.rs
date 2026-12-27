//! `thingy-server link`: the code that connects a new app.

use anyhow::{Context, Result};
use std::{path::Path, time::SystemTime};
use thingy_server::{
    account::instance,
    config::{self, Config},
};

/// Prints the link code for the server's key, making the key if missing.
pub fn run(config: &Path) -> Result<()> {
    let config = Config::read(config)?;
    let path = config
        .secret_key
        .as_deref()
        .context("set secret_key in the config, or the server's key changes on every start")?;
    let key = config::load_secret_key(Some(path))?;
    println!(
        "{}",
        instance::link_code(&key, &config.instance.name, SystemTime::now())?
    );
    Ok(())
}
