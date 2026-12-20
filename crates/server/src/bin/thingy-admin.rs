//! Sends one admin command to the local server's admin socket and prints the reply.
//!
//! `eval-models` takes flags and writes its Markdown report to `--out`, or to stdout
//! for `-`; every other command goes to the socket as it is.

use anyhow::{Context, Result, ensure};
use clap::Parser;
use std::{
    env, fs,
    io::{Read, Write},
    os::unix::net::UnixStream,
    path::PathBuf,
};
use thingy_server::app::admin::{EVAL_MODELS, EvalModels};

const USAGE: &str = "usage: thingy-admin rescan [USER_ID] | split-memories USER_ID | tidy-memories USER_ID | merge-logs USER_ID [apply] | reembed-memories [USER_ID] | eval-models --help; socket from THINGY_ADMIN_SOCKET, /data/admin.sock if unset";
const DEFAULT_SOCKET: &str = "/data/admin.sock";

/// Runs one prompt on several models in a user's chat, with their tools, without
/// sending or changing anything: calls that act are refused and reported.
#[derive(Parser)]
#[command(name = "thingy-admin eval-models")]
struct EvalArgs {
    #[arg(long)]
    user: String,
    #[arg(long)]
    chat: String,
    #[arg(long)]
    prompt: String,
    /// Comma-separated, such as openrouter:vendor/a,openrouter:vendor/b.
    #[arg(long, value_delimiter = ',', required = true)]
    models: Vec<String>,
    /// Start with no history instead of the chat's.
    #[arg(long, conflicts_with = "before_message")]
    fresh: bool,
    /// Start from the history before the first user message holding this text.
    #[arg(long)]
    before_message: Option<String>,
    /// Most tool calls in one model's run.
    #[arg(long, default_value_t = 25)]
    max_calls: usize,
    /// Where the report goes; `-` for stdout.
    #[arg(long)]
    out: PathBuf,
}

fn main() -> Result<()> {
    let args: Vec<String> = env::args().skip(1).collect();
    ensure!(!args.is_empty(), USAGE);

    if args[0] == EVAL_MODELS {
        let eval = EvalArgs::parse_from(env::args().skip(1));
        let request = EvalModels {
            user: eval.user,
            chat: eval.chat,
            prompt: eval.prompt,
            models: eval.models,
            fresh: eval.fresh,
            before_message: eval.before_message,
            max_calls: eval.max_calls,
        };
        let reply = send(&format!(
            "{EVAL_MODELS} {}",
            serde_json::to_string(&request)?
        ))?;
        ensure!(!reply.starts_with("error:"), "{}", reply.trim_end());

        if eval.out.as_os_str() == "-" {
            print!("{reply}");
        } else {
            fs::write(&eval.out, reply)
                .with_context(|| format!("writing {}", eval.out.display()))?;
            eprintln!("report written to {}", eval.out.display());
        }

        return Ok(());
    }

    print!("{}", send(&args.join(" "))?);
    Ok(())
}

/// Sends `line` to the admin socket and returns the reply.
fn send(line: &str) -> Result<String> {
    let socket = env::var("THINGY_ADMIN_SOCKET").unwrap_or_else(|_| DEFAULT_SOCKET.to_owned());
    let mut stream =
        UnixStream::connect(&socket).with_context(|| format!("connecting to {socket}"))?;
    writeln!(stream, "{line}")?;
    let mut reply = String::new();
    stream.read_to_string(&mut reply)?;
    Ok(reply)
}
