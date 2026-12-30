//! `thingy-server probe`: asks a server what an app asks, to check it.

use super::args::ProbeCommand;
use anyhow::{Context, Result};
use std::{env, fmt::Debug, path::Path, time::Duration};
use thingy_server::{
    config::load_secret_key,
    protocol::{
        AppEvent, Chat, GetEvents, Health, ListApps, ListCrons, ListMemories, ListSessions,
        RunEvent, client::Client,
    },
};
use uuid::Uuid;

pub async fn run(server: &str, command: ProbeCommand) -> Result<()> {
    let identity = env::var_os("THINGY_IDENTITY").context("set THINGY_IDENTITY")?;
    let identity = load_secret_key(Some(Path::new(&identity)))?;
    let c = Client::new(server, identity)?;

    match command {
        ProbeCommand::Health => show(c.call(&Health {}).await?),
        ProbeCommand::Sessions => show(c.call(&ListSessions {}).await?),
        ProbeCommand::Memories => show(c.call(&ListMemories {}).await?),
        ProbeCommand::Crons => show(c.call(&ListCrons {}).await?),
        ProbeCommand::Apps => show(c.call(&ListApps { telegram: true }).await?),
        ProbeCommand::Notifications => {
            let mut events = c.events(None).await?;

            while let Some(event) = events.next().await? {
                if let AppEvent::Notice { notice, .. } = event {
                    show(notice);
                }
            }
        }
        ProbeCommand::Events { run } => {
            let request = GetEvents {
                run_id: run,
                after: 0,
                progress: false,
                secrets: false,
                choices: false,
                agents: false,
                read_shared: false,
                tool_arguments: false,
            };
            let mut events = c.stream(&request).await?;
            let wait = Duration::from_secs(45);

            while let Some(event) = tokio::time::timeout(wait, events.next()).await?? {
                println!("{} {:?}", event.seq, event.event);
            }
        }
        ProbeCommand::Chat { message } => chat(&c, message).await?,
    }

    Ok(())
}

/// Sends `message` as the first turn of a new chat and prints what comes back.
async fn chat(c: &Client, message: String) -> Result<()> {
    let request = Chat {
        mentions: Vec::new(),
        browser: false,
        trips: false,
        openui: false,
        session_id: Uuid::new_v4(),
        request_id: Uuid::new_v4(),
        message,
        images: Vec::new(),
        model: None,
        thinking: None,
        platform: None,
        files: Vec::new(),
        research: false,
        voice: None,
        spoken: false,
        screen: None,
        progress: false,
        secrets: false,
        choices: false,
        agents: false,
        read_shared: false,
        tool_arguments: false,
        thinking_pick: None,
        model_pick: None,
        bot_id: None,
    };
    let mut events = c.stream(&request).await?;
    let wait = Duration::from_secs(120);

    while let Some(event) = tokio::time::timeout(wait, events.next()).await?? {
        match event.event {
            RunEvent::TextDelta { delta } => print!("{delta}"),
            RunEvent::ToolStarted { name, .. } => println!("\n[tool] {name}"),
            RunEvent::Error { message } => println!("\n[error] {message}"),
            RunEvent::DeviceQuery { query, .. } => println!("\n[asks] {query:?}"),
            RunEvent::RunFinished { status, .. } => println!("\n[{status}]"),
            _ => {}
        }
    }

    Ok(())
}

fn show(reply: impl Debug) {
    println!("{reply:#?}");
}
