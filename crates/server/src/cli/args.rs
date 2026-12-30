//! The clap definitions of every `thingy-server` command.

use clap::{
    Args, Parser, Subcommand, ValueEnum,
    builder::{PossibleValuesParser, TypedValueParser},
};
use flashmind::types::ReasoningLevel;
use std::path::PathBuf;

const DEFAULT_CONFIG: &str = "config.toml";
const THINKING_LEVELS: [&str; 7] = ["off", "minimal", "low", "medium", "high", "xhigh", "max"];

/// The server behind the Thingy apps. Without a command, it serves them.
#[derive(Parser)]
#[command(name = "thingy-server", args_conflicts_with_subcommands = true)]
pub struct Cli {
    /// The server's config file.
    #[arg(default_value = DEFAULT_CONFIG)]
    pub config: PathBuf,
    #[command(subcommand)]
    pub command: Option<Command>,
}

#[derive(Subcommand)]
pub enum Command {
    /// Print the code that connects a new app to this server
    Link {
        #[arg(default_value = DEFAULT_CONFIG)]
        config: PathBuf,
    },
    /// Sign in to a model provider in the browser
    Login {
        #[arg(ignore_case = true)]
        provider: LoginProvider,
        #[arg(default_value = DEFAULT_CONFIG)]
        config: PathBuf,
    },
    /// Maintain a running server, over its admin socket
    ///
    /// The socket is THINGY_ADMIN_SOCKET, or /data/admin.sock if unset.
    #[command(subcommand)]
    Admin(AdminCommand),
    /// List OpenRouter models that call tools, newest first
    Models {
        /// The highest price, in USD per million output tokens
        #[arg(default_value_t = 4.0)]
        max_price: f64,
        /// A part of the model's id
        filter: Option<String>,
    },
    /// Check a server as an app reaches it
    ///
    /// The key file is THINGY_IDENTITY, made if missing.
    Probe {
        /// The server's URL, or `iroh:<endpoint id>`
        server: String,
        #[command(subcommand)]
        command: ProbeCommand,
    },
}

#[derive(Clone, Copy, ValueEnum)]
pub enum LoginProvider {
    #[value(name = "chatgpt", alias = "openai")]
    ChatGpt,
    #[value(name = "openrouter")]
    OpenRouter,
}

#[derive(Subcommand)]
pub enum AdminCommand {
    /// Maintain users' memories
    #[command(subcommand)]
    Memories(MemoriesCommand),
    /// Compare models on one prompt in a user's chat, acting on nothing
    ///
    /// The models have the user's tools; a call that acts is refused and reported.
    EvalModels(EvalArgs),
}

#[derive(Subcommand)]
pub enum MemoriesCommand {
    /// Read mailboxes and calendars into memories again
    Rescan { user: Option<String> },
    /// Consolidate related memories, prune clutter, and link relations in one undoable run
    Compact { user: String },
    /// Undo a consolidation run (defaults to the latest undoable run)
    Undo {
        user: String,
        run: Option<uuid::Uuid>,
    },
    /// Merge duplicates and drop stale facts, then pick the profile again
    Tidy { user: String },
    /// Count the logs of finished tasks that can become one summary each
    MergeLogs {
        user: String,
        /// Merge them instead of counting them
        #[arg(long)]
        apply: bool,
    },
    /// List which older memories are events, plans or facts, and when each happened
    Sort {
        user: String,
        /// Change them instead of listing them
        #[arg(long)]
        apply: bool,
    },
    /// Move memories to the embedding model each user wants
    Reembed { user: Option<String> },
}

#[derive(Args)]
pub struct EvalArgs {
    #[arg(long)]
    pub user: String,
    #[arg(long)]
    pub chat: String,
    #[arg(long)]
    pub prompt: String,
    /// Comma-separated, such as openrouter:vendor/a,openrouter:vendor/b
    #[arg(long, value_delimiter = ',', required = true)]
    pub models: Vec<String>,
    /// Thinking level; the server's configured default when left out
    #[arg(long, value_parser = parse_thinking())]
    pub thinking: Option<ReasoningLevel>,
    /// Start with no history instead of the chat's
    #[arg(long, conflicts_with = "before_message")]
    pub fresh: bool,
    /// Start from the history before the first user message holding this text
    #[arg(long)]
    pub before_message: Option<String>,
    /// Most tool calls in one model's run; no limit when left out
    #[arg(long)]
    pub max_calls: Option<usize>,
    /// Run one model at a time instead of all at once
    #[arg(long)]
    pub sequential: bool,
    /// Where the report goes; `-` for stdout
    #[arg(long)]
    pub out: PathBuf,
}

#[derive(Subcommand)]
pub enum ProbeCommand {
    /// Show the server's health
    Health,
    /// List the chats
    Sessions,
    /// List the memories
    Memories,
    /// List the routines
    Crons,
    /// List the connected apps
    Apps,
    /// Print notices as they come
    Notifications,
    /// Print a run's events
    Events { run: String },
    /// Send one message in a new chat and print the reply and its tool calls
    Chat { message: String },
}

fn parse_thinking() -> impl TypedValueParser<Value = ReasoningLevel> {
    PossibleValuesParser::new(THINKING_LEVELS).try_map(|value| value.parse::<ReasoningLevel>())
}
