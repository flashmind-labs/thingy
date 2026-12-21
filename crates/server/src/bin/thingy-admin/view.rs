//! What `eval-models` shows while it runs: on a terminal, one block per model redrawn in
//! place, each kept as it ends; elsewhere, plain lines as calls and runs end.

use crossterm::{
    cursor::MoveToPreviousLine,
    queue,
    style::{Print, PrintStyledContent, Stylize},
    terminal::{self, Clear, ClearType},
};
use flashmind::types::ReasoningLevel;
use rust_decimal::Decimal;
use serde_json::Value;
use std::{
    io::{self, Write},
    time::{Duration, Instant},
};
use thingy_server::app::admin::{CallOutcome, EvalEvent, RunTotals};

/// The most lines of thinking or reply a running model shows.
const TAIL_LINES: usize = 4;
/// The most tool calls a running model shows, the latest ones.
const CALL_LINES: usize = 6;
/// The longest a call's arguments run on its line.
const SHORT_ARGS: usize = 120;
/// How much of the end of the thinking is wrapped to find its last lines.
const TAIL_CHARS: usize = 4_000;
/// The least time between two redraws.
const REDRAW: Duration = Duration::from_millis(80);
/// The size taken when the terminal does not say.
const FALLBACK_SIZE: (u16, u16) = (100, 30);

/// How a line is drawn on a terminal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tone {
    Plain,
    Dim,
    Bold,
    Good,
    Bad,
    Warn,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Line {
    pub(crate) tone: Tone,
    pub(crate) text: String,
}

impl Line {
    fn new(tone: Tone, text: impl Into<String>) -> Self {
        Self {
            tone,
            text: text.into(),
        }
    }
}

/// Redraws in place on a terminal, or prints plain lines.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mode {
    Live,
    Plain,
}

/// The view, writing to `out`.
pub(crate) struct View<W: Write> {
    out: W,
    mode: Mode,
    board: Board,
    /// Lines of the live region on screen now.
    drawn: u16,
    drawn_at: Option<Instant>,
}

impl<W: Write> View<W> {
    pub(crate) fn new(out: W, mode: Mode) -> Self {
        Self {
            out,
            mode,
            board: Board::default(),
            drawn: 0,
            drawn_at: None,
        }
    }

    /// Takes in one event from the server.
    pub(crate) fn event(&mut self, event: EvalEvent) -> io::Result<()> {
        let now = Instant::now();
        let ended = match &event {
            EvalEvent::Started {
                prompt,
                chat,
                history,
                thinking,
                models,
            } => Some(header(prompt, chat, history, *thinking, models)),
            EvalEvent::Result { model, id, .. } if self.mode == Mode::Plain => {
                self.board.apply(event.clone(), now);
                let line = self.board.run(model).and_then(|run| {
                    let call = run.calls.iter().find(|call| call.id == *id)?;
                    let mut line = call_line(call);
                    line.text = format!("[{model}] {}", line.text.trim_start());
                    Some(line)
                });
                return self.lasting(&line.into_iter().collect::<Vec<_>>());
            }
            _ => None,
        };
        let done = match &event {
            EvalEvent::Done { model, .. } => Some(model.clone()),
            _ => None,
        };
        self.board.apply(event, now);

        if let Some(lines) = ended {
            self.lasting(&lines)?;
        }

        if let Some(model) = done {
            let with_calls = self.mode == Mode::Live;
            let block = self.board.final_block(&model, with_calls);
            self.lasting(&block)?;
        }

        self.tick()
    }

    /// Redraws the live region when it is due.
    pub(crate) fn tick(&mut self) -> io::Result<()> {
        if self.mode == Mode::Plain {
            return Ok(());
        }

        if self.drawn_at.is_some_and(|at| at.elapsed() < REDRAW) {
            return Ok(());
        }

        self.redraw()
    }

    /// Clears the live region, leaving what was kept.
    pub(crate) fn finish(&mut self) -> io::Result<()> {
        self.clear()?;
        self.out.flush()
    }

    /// Prints `lines` above the live region, to stay.
    fn lasting(&mut self, lines: &[Line]) -> io::Result<()> {
        self.clear()?;

        for line in lines {
            self.print(line)?;
        }

        match self.mode {
            Mode::Live => self.redraw(),
            Mode::Plain => self.out.flush(),
        }
    }

    fn redraw(&mut self) -> io::Result<()> {
        let (width, rows) = match terminal::size() {
            Ok((width, rows)) if width > 0 && rows > 0 => (width, rows),
            _ => FALLBACK_SIZE,
        };
        let lines = self.board.region(
            usize::from(width.max(20)),
            usize::from(rows.saturating_sub(1).max(1)),
            Instant::now(),
        );
        self.clear()?;

        for line in &lines {
            self.print(line)?;
        }

        self.drawn = u16::try_from(lines.len()).unwrap_or(u16::MAX);
        self.drawn_at = Some(Instant::now());
        self.out.flush()
    }

    fn clear(&mut self) -> io::Result<()> {
        if self.drawn > 0 {
            queue!(self.out, MoveToPreviousLine(self.drawn))?;
        }

        if self.mode == Mode::Live {
            queue!(self.out, Clear(ClearType::FromCursorDown))?;
        }

        self.drawn = 0;
        Ok(())
    }

    fn print(&mut self, line: &Line) -> io::Result<()> {
        let text = line.text.as_str();

        match (self.mode, line.tone) {
            (Mode::Plain, _) | (Mode::Live, Tone::Plain) => queue!(self.out, Print(text))?,
            (Mode::Live, Tone::Dim) => queue!(self.out, PrintStyledContent(text.dim()))?,
            (Mode::Live, Tone::Bold) => queue!(self.out, PrintStyledContent(text.bold()))?,
            (Mode::Live, Tone::Good) => queue!(self.out, PrintStyledContent(text.green()))?,
            (Mode::Live, Tone::Bad) => queue!(self.out, PrintStyledContent(text.red()))?,
            (Mode::Live, Tone::Warn) => queue!(self.out, PrintStyledContent(text.yellow()))?,
        }

        queue!(self.out, Print("\n"))
    }
}

/// What each model has done so far.
#[derive(Debug, Default)]
pub(crate) struct Board {
    runs: Vec<Run>,
}

#[derive(Debug)]
struct Run {
    model: String,
    /// When its first event came.
    started: Option<Instant>,
    thinking: String,
    reply: String,
    calls: Vec<CallLine>,
    totals: Option<RunTotals>,
}

#[derive(Debug)]
struct CallLine {
    id: String,
    name: String,
    args: Value,
    /// `None` while it runs.
    outcome: Option<CallOutcome>,
}

impl Board {
    pub(crate) fn apply(&mut self, event: EvalEvent, now: Instant) {
        match event {
            EvalEvent::Started { models, .. } => {
                self.runs = models
                    .into_iter()
                    .map(|model| Run {
                        model,
                        started: None,
                        thinking: String::new(),
                        reply: String::new(),
                        calls: Vec::new(),
                        totals: None,
                    })
                    .collect();
            }
            EvalEvent::Thinking { model, delta } => {
                self.touch(&model, now).thinking.push_str(&delta)
            }
            EvalEvent::Reply { model, delta } => self.touch(&model, now).reply.push_str(&delta),
            EvalEvent::Call {
                model,
                id,
                name,
                args,
            } => self.touch(&model, now).calls.push(CallLine {
                id,
                name,
                args,
                outcome: None,
            }),
            EvalEvent::Result {
                model,
                id,
                outcome,
                args,
            } => {
                let run = self.touch(&model, now);

                if let Some(call) = run.calls.iter_mut().rev().find(|call| call.id == id) {
                    call.outcome = Some(outcome);
                    call.args = args;
                }
            }
            EvalEvent::Done { model, totals } => self.touch(&model, now).totals = Some(totals),
            EvalEvent::Report { .. } | EvalEvent::Error { .. } => {}
        }
    }

    fn run(&self, model: &str) -> Option<&Run> {
        self.runs.iter().find(|run| run.model == model)
    }

    /// The run of `model`, started now if it had not; one the start did not name is added.
    fn touch(&mut self, model: &str, now: Instant) -> &mut Run {
        let at = match self.runs.iter().position(|run| run.model == model) {
            Some(at) => at,
            None => {
                self.runs.push(Run {
                    model: model.to_owned(),
                    started: None,
                    thinking: String::new(),
                    reply: String::new(),
                    calls: Vec::new(),
                    totals: None,
                });
                self.runs.len() - 1
            }
        };
        let run = &mut self.runs[at];
        run.started.get_or_insert(now);
        run
    }

    /// The blocks of the runs still going, fitted to `width` columns and `rows` lines.
    pub(crate) fn region(&self, width: usize, rows: usize, now: Instant) -> Vec<Line> {
        let going: Vec<&Run> = self
            .runs
            .iter()
            .filter(|run| run.totals.is_none())
            .collect();

        if going.is_empty() {
            return Vec::new();
        }

        // Every run gets its header; the rest is shared out.
        let per_run = rows.saturating_sub(going.len()) / going.len();
        let calls_room = per_run.min(CALL_LINES).min(per_run / 2 + 1);
        let mut lines = Vec::new();

        for run in going {
            let status = match run.started {
                None => "waiting".to_owned(),
                Some(started) => format!(
                    "{:.0} s, {} calls",
                    now.saturating_duration_since(started).as_secs_f64(),
                    run.calls.len()
                ),
            };
            lines.push(Line::new(
                Tone::Bold,
                fit(&format!("{}  {status}", run.model), width),
            ));

            let calls = &run.calls[run.calls.len().saturating_sub(calls_room)..];

            for call in calls {
                let mut line = call_line(call);
                line.text = fit(&line.text, width);
                lines.push(line);
            }

            let tail_room = per_run.saturating_sub(calls.len()).min(TAIL_LINES);
            let (text, tone) = match run.reply.trim().is_empty() {
                true => (run.thinking.as_str(), Tone::Dim),
                false => (run.reply.as_str(), Tone::Plain),
            };

            for text in tail(text, width.saturating_sub(4), tail_room) {
                lines.push(Line::new(tone, format!("    {text}")));
            }
        }

        lines.truncate(rows);
        lines
    }

    /// What stays of a finished run: its calls, those not done in full, the reply and
    /// what it used. Plain lines leave the calls out, printed as they ended.
    pub(crate) fn final_block(&self, model: &str, with_calls: bool) -> Vec<Line> {
        let Some(run) = self.run(model) else {
            return Vec::new();
        };
        let blocked: Vec<&CallLine> = run
            .calls
            .iter()
            .filter(|call| call.outcome == Some(CallOutcome::Blocked))
            .collect();
        let end = run
            .totals
            .as_ref()
            .map_or("unfinished", |totals| totals.end.as_str());
        let mut lines = vec![Line::new(
            Tone::Bold,
            format!(
                "== {model}: {end}, {} calls, {} not done",
                run.calls.len(),
                blocked.len()
            ),
        )];

        if with_calls {
            lines.extend(run.calls.iter().map(call_line));
        }

        if let Some(error) = run.totals.as_ref().and_then(|totals| totals.error.as_ref()) {
            lines.push(Line::new(Tone::Bad, format!("  Error: {error}")));
        }

        if !blocked.is_empty() {
            lines.push(Line::new(Tone::Warn, "  Would have sent:"));

            for call in blocked {
                lines.push(Line::new(Tone::Warn, format!("    {}", call.name)));
                let args = serde_json::to_string_pretty(&call.args).unwrap_or_default();
                lines.extend(
                    args.lines()
                        .map(|line| Line::new(Tone::Plain, format!("      {line}"))),
                );
            }
        }

        lines.push(Line::new(Tone::Bold, "  Reply:"));
        let reply = run.reply.trim();
        let reply = if reply.is_empty() { "(none)" } else { reply };
        lines.extend(reply.lines().map(|line| Line::new(Tone::Plain, line)));

        if let Some(totals) = &run.totals {
            lines.push(Line::new(Tone::Dim, footer(totals)));
        }

        lines.push(Line::new(Tone::Plain, ""));
        lines
    }
}

/// The input, shown once at the top.
fn header(
    prompt: &str,
    chat: &str,
    history: &str,
    thinking: Option<ReasoningLevel>,
    models: &[String],
) -> Vec<Line> {
    let mut lines = vec![
        Line::new(Tone::Bold, format!("Prompt: {prompt}")),
        Line::new(Tone::Plain, format!("Chat:   {chat}, from {history}")),
        Line::new(Tone::Plain, format!("Models: {}", models.join(", "))),
    ];

    if let Some(thinking) = thinking {
        lines.push(Line::new(Tone::Plain, format!("Thinking: {thinking}")));
    }

    lines.push(Line::new(Tone::Plain, ""));
    lines
}

/// One call: how it went, its name and short arguments.
fn call_line(call: &CallLine) -> Line {
    let (tone, outcome) = match call.outcome {
        None => (Tone::Dim, "..."),
        Some(CallOutcome::Ran) => (Tone::Good, "ran"),
        Some(CallOutcome::Failed) => (Tone::Bad, "failed"),
        Some(CallOutcome::Blocked) => (Tone::Warn, "NOT DONE"),
    };
    Line::new(
        tone,
        format!(
            "  {outcome:<8} {} {}",
            call.name,
            short(&call.args.to_string(), SHORT_ARGS)
        ),
    )
}

fn footer(totals: &RunTotals) -> String {
    let cost = totals.cost.map_or_else(
        || "cost n/a".to_owned(),
        |cost: Decimal| format!("${cost:.4}"),
    );
    format!(
        "  {} in ({} cached), {} out, {} requests, {cost}, {:.1} s",
        totals.tokens_in, totals.cached, totals.tokens_out, totals.requests, totals.seconds
    )
}

/// The last `count` lines of `text` wrapped to `width`.
fn tail(text: &str, width: usize, count: usize) -> Vec<String> {
    if count == 0 || width == 0 {
        return Vec::new();
    }

    let start = text
        .char_indices()
        .rev()
        .nth(TAIL_CHARS)
        .map_or(0, |(at, _)| at);
    let lines: Vec<String> = text[start..]
        .lines()
        .filter(|line| !line.trim().is_empty())
        .flat_map(|line| textwrap::wrap(line, width))
        .map(|line| line.into_owned())
        .collect();
    lines[lines.len().saturating_sub(count)..].to_vec()
}

/// `text` on one line of at most `width` columns.
fn fit(text: &str, width: usize) -> String {
    let flat = text.replace(['\n', '\r'], " ");

    if textwrap::core::display_width(&flat) <= width {
        return flat;
    }

    let options = textwrap::Options::new(width.saturating_sub(3).max(1)).break_words(true);
    let first = textwrap::wrap(&flat, options)
        .into_iter()
        .next()
        .unwrap_or_default();
    format!("{first}...")
}

/// `text` cut to `max` characters.
fn short(text: &str, max: usize) -> String {
    match text.char_indices().nth(max) {
        Some((at, _)) => format!("{}...", &text[..at]),
        None => text.to_owned(),
    }
}

#[cfg(test)]
#[path = "../../tests/bin_admin_view.rs"]
mod tests;
