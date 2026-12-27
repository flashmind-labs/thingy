use anyhow::{Context, Result, bail, ensure};
use std::{fmt::Debug, path::Path, time::Duration};
use thingy_server::{
    config::load_secret_key,
    protocol::{
        AppEvent, Chat, GetEvents, Health, ListApps, ListCrons, ListMemories, ListSessions,
        RunEvent, client::Client,
    },
};
use uuid::Uuid;

const USAGE: &str =
    "usage: thingy-probe SERVER_URL COMMAND [ARGS]; key file from THINGY_IDENTITY, made if missing

commands:
  health | sessions | memories | crons | apps | notifications
  events RUN_ID
  chat MESSAGE                      one turn in a new chat; prints the reply and its tool calls";

#[tokio::main]
async fn main() -> Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    ensure!(args.len() >= 2, USAGE);
    let identity = std::env::var_os("THINGY_IDENTITY").context("set THINGY_IDENTITY")?;
    let identity = load_secret_key(Some(Path::new(&identity)))?;
    let c = Client::new(&args[0], identity)?;
    let rest: Vec<&str> = args[2..].iter().map(String::as_str).collect();

    match (args[1].as_str(), rest.as_slice()) {
        ("health", []) => show(c.call(&Health {}).await?),
        ("sessions", []) => show(c.call(&ListSessions {}).await?),
        ("memories", []) => show(c.call(&ListMemories {}).await?),
        ("crons", []) => show(c.call(&ListCrons {}).await?),
        ("apps", []) => show(c.call(&ListApps { telegram: true }).await?),
        ("notifications", []) => {
            let mut events = c.events(None).await?;

            while let Some(event) = events.next().await? {
                if let AppEvent::Notice { notice, .. } = event {
                    show(notice);
                }
            }
        }
        ("events", [run_id]) => {
            let request = GetEvents {
                run_id: (*run_id).to_owned(),
                after: 0,
                progress: false,
                secrets: false,
                choices: false,
                agents: false,
            };
            let mut events = c.stream(&request).await?;
            let wait = Duration::from_secs(45);

            while let Some(event) = tokio::time::timeout(wait, events.next()).await?? {
                println!("{} {:?}", event.seq, event.event);
            }
        }
        ("chat", [message]) => chat(&c, message).await?,
        _ => bail!(USAGE),
    }

    Ok(())
}

/// Sends `message` as the first turn of a new chat and prints what comes back.
async fn chat(c: &Client, message: &str) -> Result<()> {
    let request = Chat {
        browser: false,
        session_id: Uuid::new_v4(),
        request_id: Uuid::new_v4(),
        message: message.to_owned(),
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
