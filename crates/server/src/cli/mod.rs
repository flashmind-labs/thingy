//! The commands of `thingy-server`, one module per command or group; [`args`] defines them.

mod admin;
pub mod args;
mod link;
mod login;
mod models;
mod probe;
mod serve;

use anyhow::Result;
use args::{Cli, Command};

/// Runs the command `cli` names, or serves the apps without one.
pub async fn run(cli: Cli) -> Result<()> {
    match cli.command {
        None => serve::run(&cli.config).await,
        Some(Command::Link { config }) => link::run(&config),
        Some(Command::Login { provider, config }) => login::run(provider, &config).await,
        Some(Command::Admin(command)) => admin::run(command),
        Some(Command::Models { max_price, filter }) => {
            models::run(max_price, filter.as_deref()).await
        }
        Some(Command::Probe { server, command }) => probe::run(&server, command).await,
    }
}
