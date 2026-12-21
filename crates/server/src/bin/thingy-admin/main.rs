//! Sends one admin command to the local server's admin socket and prints the reply.
//!
//! `eval-models` takes flags, shows the runs as they go on stderr and writes its Markdown
//! report to `--out`, or to stdout for `-`; every other command goes to the socket as it is.

mod view;

use anyhow::{Context, Result, bail, ensure};
use clap::{
    Parser,
    builder::{PossibleValuesParser, TypedValueParser},
};
use flashmind::types::ReasoningLevel;
use std::{
    env, fs,
    io::{self, BufRead, BufReader, IsTerminal, Read, Write},
    os::unix::net::UnixStream,
    path::PathBuf,
    sync::mpsc::{self, RecvTimeoutError},
    thread,
    time::Duration,
};
use thingy_server::app::admin::{EVAL_MODELS, EvalEvent, EvalModels};
use view::{Mode, View};

const USAGE: &str = "usage: thingy-admin rescan [USER_ID] | split-memories USER_ID | tidy-memories USER_ID | merge-logs USER_ID [apply] | reembed-memories [USER_ID] | eval-models --help; socket from THINGY_ADMIN_SOCKET, /data/admin.sock if unset";
const DEFAULT_SOCKET: &str = "/data/admin.sock";
/// How often the live view redraws while nothing comes, so its times move.
const TICK: Duration = Duration::from_millis(250);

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
    /// Thinking level; uses the server's configured default when left out.
    #[arg(long, value_parser = parse_thinking())]
    thinking: Option<ReasoningLevel>,
    /// Start with no history instead of the chat's.
    #[arg(long, conflicts_with = "before_message")]
    fresh: bool,
    /// Start from the history before the first user message holding this text.
    #[arg(long)]
    before_message: Option<String>,
    /// Most tool calls in one model's run; no limit when left out.
    #[arg(long)]
    max_calls: Option<usize>,
    /// Run one model at a time instead of all at once.
    #[arg(long)]
    sequential: bool,
    /// Where the report goes; `-` for stdout.
    #[arg(long)]
    out: PathBuf,
}

fn main() -> Result<()> {
    let args: Vec<String> = env::args().skip(1).collect();
    ensure!(!args.is_empty(), USAGE);

    if args[0] == EVAL_MODELS {
        return eval(EvalArgs::parse_from(env::args().skip(1)));
    }

    let mut stream = send(&args.join(" "))?;
    let mut reply = String::new();
    stream.read_to_string(&mut reply)?;
    print!("{reply}");
    Ok(())
}

/// Runs an eval, showing it as it goes, and writes its report.
fn eval(eval: EvalArgs) -> Result<()> {
    let request = EvalModels {
        user: eval.user,
        chat: eval.chat,
        prompt: eval.prompt,
        models: eval.models,
        thinking: eval.thinking,
        fresh: eval.fresh,
        before_message: eval.before_message,
        max_calls: eval.max_calls,
        sequential: eval.sequential,
    };
    let to_stdout = eval.out.as_os_str() == "-";
    // Redraw only where someone watches; a piped report gets plain lines beside it.
    let mode = match io::stderr().is_terminal() && (!to_stdout || io::stdout().is_terminal()) {
        true => Mode::Live,
        false => Mode::Plain,
    };
    let mut view = View::new(io::stderr(), mode);
    let stream = send(&format!(
        "{EVAL_MODELS} {}",
        serde_json::to_string(&request)?
    ))?;
    let lines = read_lines(stream);
    let report = loop {
        let line = match lines.recv_timeout(TICK) {
            Ok(line) => line.context("reading from the server")?,
            Err(RecvTimeoutError::Timeout) => {
                view.tick()?;
                continue;
            }
            Err(RecvTimeoutError::Disconnected) => {
                view.finish()?;
                bail!("the server closed the connection before the report");
            }
        };

        if line.starts_with("error:") {
            view.finish()?;
            bail!("{line}");
        }

        let event: EvalEvent = serde_json::from_str(&line).context(
            "the server sent a line that is not an eval event; is it older than thingy-admin?",
        )?;

        match event {
            EvalEvent::Report { markdown } => break markdown,
            EvalEvent::Error { message } => {
                view.finish()?;
                bail!("{message}");
            }
            event => view.event(event)?,
        }
    };
    view.finish()?;

    if to_stdout {
        print!("{report}");
    } else {
        fs::write(&eval.out, report).with_context(|| format!("writing {}", eval.out.display()))?;
        eprintln!("report written to {}", eval.out.display());
    }

    Ok(())
}

/// The lines `stream` sends, read on their own thread so the view can redraw meanwhile.
fn read_lines(stream: UnixStream) -> mpsc::Receiver<io::Result<String>> {
    let (send, lines) = mpsc::channel();
    thread::spawn(move || {
        for line in BufReader::new(stream).lines() {
            if send.send(line).is_err() {
                break;
            }
        }
    });
    lines
}

const THINKING_LEVELS: [&str; 7] = ["off", "minimal", "low", "medium", "high", "xhigh", "max"];

fn parse_thinking() -> impl TypedValueParser<Value = ReasoningLevel> {
    PossibleValuesParser::new(THINKING_LEVELS).try_map(|value| value.parse::<ReasoningLevel>())
}

/// Sends `line` to the admin socket and returns the connection to read the reply from.
fn send(line: &str) -> Result<UnixStream> {
    let socket = env::var("THINGY_ADMIN_SOCKET").unwrap_or_else(|_| DEFAULT_SOCKET.to_owned());
    let mut stream =
        UnixStream::connect(&socket).with_context(|| format!("connecting to {socket}"))?;
    writeln!(stream, "{line}")?;
    Ok(stream)
}

#[cfg(test)]
#[path = "../../tests/bin_admin_main.rs"]
mod tests;
