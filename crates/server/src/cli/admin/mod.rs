//! `thingy-server admin`: sends commands to a running server's admin socket and shows its replies.
//!
//! `eval-models` shows the runs as they go on stderr and writes its Markdown report to `--out`,
//! or to stdout for `-`.

mod view;

use super::args::{AdminCommand, EvalArgs, MemoriesCommand};
use anyhow::{Context, Result, bail};
use std::{
    env, fs,
    io::{self, BufRead, BufReader, IsTerminal, Read, Write},
    os::unix::net::UnixStream,
    sync::mpsc::{self, RecvTimeoutError},
    thread,
    time::Duration,
};
use thingy_server::app::admin::{EVAL_MODELS, EvalEvent, EvalModels};
use view::{Mode, View};

const DEFAULT_SOCKET: &str = "/data/admin.sock";
/// How often the live view redraws while nothing comes, so its times move.
const TICK: Duration = Duration::from_millis(250);

pub fn run(command: AdminCommand) -> Result<()> {
    match command {
        AdminCommand::Memories(command) => ask(&line(&command)),
        AdminCommand::EvalModels(args) => eval(args),
    }
}

/// `command` as the admin socket reads it.
fn line(command: &MemoriesCommand) -> String {
    match command {
        MemoriesCommand::Rescan { user } => for_users("rescan", user.as_deref()),
        MemoriesCommand::Compact { user } => format!("compact-memories {user}"),
        MemoriesCommand::Undo {
            user,
            run: Some(run),
        } => format!("undo-memories {user} {run}"),
        MemoriesCommand::Undo { user, run: None } => format!("undo-memories {user}"),
        MemoriesCommand::Tidy { user } => format!("tidy-memories {user}"),
        MemoriesCommand::MergeLogs { user, apply: false } => format!("merge-logs {user}"),
        MemoriesCommand::MergeLogs { user, apply: true } => format!("merge-logs {user} apply"),
        MemoriesCommand::Sort { user, apply: false } => format!("sort-memories {user}"),
        MemoriesCommand::Sort { user, apply: true } => format!("sort-memories {user} apply"),
        MemoriesCommand::Reembed { user } => for_users("reembed-memories", user.as_deref()),
    }
}

/// `command` for `user`, or for every user without one.
fn for_users(command: &str, user: Option<&str>) -> String {
    match user {
        Some(user) => format!("{command} {user}"),
        None => command.to_owned(),
    }
}

/// Sends `line` and prints the whole reply.
fn ask(line: &str) -> Result<()> {
    let mut reply = String::new();
    send(line)?.read_to_string(&mut reply)?;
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
            "the server sent a line that is not an eval event; is it older than this command?",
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

/// Sends `line` to the admin socket and returns the connection to read the reply from.
fn send(line: &str) -> Result<UnixStream> {
    let socket = env::var("THINGY_ADMIN_SOCKET").unwrap_or_else(|_| DEFAULT_SOCKET.to_owned());
    let mut stream =
        UnixStream::connect(&socket).with_context(|| format!("connecting to {socket}"))?;
    writeln!(stream, "{line}")?;
    Ok(stream)
}
