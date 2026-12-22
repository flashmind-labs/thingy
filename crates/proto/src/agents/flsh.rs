//! flsh's own settings, which Thingy sets for the user on every machine:
//! OpenRouter provider routing (zero data retention, allowed quantizations,
//! provider sort, fallbacks) and when flsh compacts a conversation, for all
//! models and per model.
//!
//! Each field is one key of flsh's `config.toml`. Unset (`None`, or empty
//! for a list) means Thingy leaves that key to flsh's own default.

use serde::{Deserialize, Serialize};

/// A model as flsh names it, `provider:name` such as
/// `openrouter:moonshotai/kimi-k2`: flsh's own type, so a model Thingy writes
/// is one flsh reads.
pub use flashmind_types::Model as FlshModel;

wire_structs! {
    /// flsh's settings as the user set them in Thingy.
    #[derive(Default)]
    #[serde(default)]
    pub struct FlshSettings {
        /// `openrouter.routing.zdr`: only endpoints that keep no data. `None`
        /// leaves it to the OpenRouter account's setting.
        pub zdr: Option<bool>,
        /// `openrouter.routing.quantizations`: the weight precisions allowed.
        /// Empty means any.
        pub quantizations: Vec<FlshQuantization>,
        /// `openrouter.routing.sort`. `None` is OpenRouter's default, which
        /// balances price and uptime.
        pub sort: Option<FlshSort>,
        /// `openrouter.routing.allow_fallbacks`: try other providers when the
        /// first ones fail. `None` is OpenRouter's default, which does.
        pub allow_fallbacks: Option<bool>,
        /// `[autocompact]`: when flsh compacts with no model rule. `None` is
        /// flsh's default, on at the model's own trigger.
        pub autocompact: Option<FlshAutoCompact>,
        /// `[auto_compact_models."<model>"]`: rules that replace the one above
        /// for their model only.
        pub models: Vec<FlshModelRule>,
    }

    /// When flsh compacts a conversation.
    #[derive(Copy, Eq)]
    pub struct FlshAutoCompact {
        /// Off: flsh waits for the context window to overflow.
        pub enabled: bool,
        /// Compact once the prompt passes this many tokens, if that comes
        /// before the model's own trigger. `None` is the model's trigger.
        pub tokens: Option<u32>,
    }

    /// The compaction rule for one model.
    pub struct FlshModelRule {
        pub model: FlshModel,
        pub autocompact: FlshAutoCompact,
    }
}

/// How OpenRouter ranks the providers of a model. Its text (`price`,
/// `throughput`, `latency`) is what flsh's config takes.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Serialize,
    Deserialize,
    strum::IntoStaticStr,
    strum::EnumString,
    strum::VariantArray,
)]
#[serde(rename_all = "lowercase")]
#[strum(serialize_all = "lowercase")]
pub enum FlshSort {
    Price,
    Throughput,
    Latency,
}

/// A weight precision OpenRouter can filter providers by. Its text, such as
/// `fp8`, is what flsh's config takes.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Hash,
    Serialize,
    Deserialize,
    strum::IntoStaticStr,
    strum::EnumString,
    strum::VariantArray,
)]
#[serde(rename_all = "lowercase")]
#[strum(serialize_all = "lowercase")]
pub enum FlshQuantization {
    Int4,
    Int8,
    Fp4,
    Fp6,
    Fp8,
    Fp16,
    Bf16,
    Fp32,
    /// Providers that do not say.
    Unknown,
}
