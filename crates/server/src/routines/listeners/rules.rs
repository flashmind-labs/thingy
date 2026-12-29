//! Which messages of a listener become events, and which are one the server already had. All of
//! it runs before any model does.

use super::{Signal, Source, TractiveSource};
use crate::memory::memories::clip;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Number, Value, json};
use std::{collections::BTreeMap, fmt};

/// How much of a message the routine reads.
const DETAIL_CHARS: usize = 2000;
/// Values remembered for one listener, for a source that keeps naming new things.
const MAX_SEEN: usize = 500;
/// A battery at or under the first is low, until it is at or over the second.
const LOW_BATTERY: f64 = 20.0;
const CHARGED_BATTERY: f64 = 30.0;

/// A place in a message as a JSON pointer, such as `/hardware/battery_level`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Field(String);

#[derive(Debug, thiserror::Error)]
#[error("a field is a JSON pointer of at most 200 characters, such as /device/state")]
pub struct FieldError;

impl TryFrom<String> for Field {
    type Error = FieldError;

    fn try_from(pointer: String) -> Result<Self, Self::Error> {
        match pointer.starts_with('/') && pointer.len() <= 200 {
            true => Ok(Self(pointer)),
            false => Err(FieldError),
        }
    }
}

impl From<Field> for String {
    fn from(field: Field) -> Self {
        field.0
    }
}

impl Field {
    fn of<'a>(&self, message: &'a Value) -> Option<&'a Value> {
        message.pointer(&self.0)
    }
}

/// What a listener does with its messages. Without any rule, each new message is an event.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rules {
    /// All must hold.
    #[serde(default)]
    pub filter: Vec<Condition>,
    /// Only a change is an event.
    #[serde(default)]
    pub on_change: Option<OnChange>,
    /// What tells two messages apart; without it, the whole message does.
    #[serde(default)]
    pub id_field: Option<Field>,
    /// The only fields the routine gets; all of them when empty.
    #[serde(default)]
    pub include: Vec<Field>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OnChange {
    pub fields: Vec<Field>,
    /// Keeps things apart that share a stream, such as `/device_id`.
    #[serde(default)]
    pub per: Option<Field>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Condition {
    pub field: Field,
    pub op: Op,
    pub value: Scalar,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, strum::Display)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
pub enum Op {
    Equals,
    NotEquals,
    Contains,
    AtLeast,
    AtMost,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Scalar {
    Bool(bool),
    Number(Number),
    Text(String),
}

/// As JSON writes it, so text stands out from a number.
impl fmt::Display for Scalar {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Scalar::Bool(value) => value.fmt(f),
            Scalar::Number(value) => value.fmt(f),
            Scalar::Text(value) => write!(f, "{value:?}"),
        }
    }
}

/// What starts the routine of a listener, in words.
pub(crate) fn starts_for(source: &Source, rules: &Rules) -> String {
    match source {
        Source::Tractive(source) => {
            let signals: Vec<String> = source
                .signals
                .iter()
                .map(|signal| signal.to_string().replace('_', " "))
                .collect();
            format!("news of its {}", signals.join(", "))
        }
        Source::Http(_) | Source::Websocket(_) | Source::Mqtt(_) => rules.to_string(),
    }
}

/// The rules in one line.
impl fmt::Display for Rules {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let joined = |fields: &[Field]| {
            let fields: Vec<&str> = fields.iter().map(|field| field.0.as_str()).collect();
            fields.join(", ")
        };

        match &self.on_change {
            Some(change) => write!(f, "a change of {}", joined(&change.fields))?,
            None => f.write_str("each new message")?,
        }

        if let Some(per) = self
            .on_change
            .as_ref()
            .and_then(|change| change.per.as_ref())
        {
            write!(f, " for each {}", per.0)?;
        }

        for (index, Condition { field, op, value }) in self.filter.iter().enumerate() {
            let when = if index == 0 { " when" } else { " and" };
            write!(f, "{when} {} {op} {value}", field.0)?;
        }

        if let Some(id) = &self.id_field {
            write!(f, ", told apart by {}", id.0)?;
        }

        if !self.include.is_empty() {
            write!(f, ", reading only {}", joined(&self.include))?;
        }

        Ok(())
    }
}

impl Condition {
    /// Whether it can ever hold: numbers are compared in size, and text holds text.
    pub(super) fn makes_sense(&self) -> bool {
        match self.op {
            Op::Equals | Op::NotEquals => true,
            Op::Contains => matches!(self.value, Scalar::Text(_)),
            Op::AtLeast | Op::AtMost => matches!(self.value, Scalar::Number(_)),
        }
    }

    /// A message without the field never holds.
    fn holds(&self, message: &Value) -> bool {
        let Some(found) = self.field.of(message) else {
            return false;
        };
        let equal = match (&self.value, found) {
            (Scalar::Bool(value), Value::Bool(found)) => value == found,
            (Scalar::Number(value), Value::Number(found)) => value.as_f64() == found.as_f64(),
            (Scalar::Text(value), Value::String(found)) => value == found,
            _ => false,
        };
        let sized = |holds: fn(&f64, &f64) -> bool| match (&self.value, found.as_f64()) {
            (Scalar::Number(value), Some(found)) => {
                value.as_f64().is_some_and(|value| holds(&found, &value))
            }
            _ => false,
        };

        match self.op {
            Op::Equals => equal,
            Op::NotEquals => !equal,
            Op::Contains => match (&self.value, found) {
                (Scalar::Text(value), Value::String(found)) => found.contains(value.as_str()),
                _ => false,
            },
            Op::AtLeast => sized(f64::ge),
            Op::AtMost => sized(f64::le),
        }
    }
}

/// What a listener remembers of its messages, saved with it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Seen {
    /// Hashes of the last values, by what they are about.
    #[serde(default)]
    values: BTreeMap<String, String>,
    /// Changes told so far, which tells a value that came back from a repeat.
    #[serde(default)]
    changes: u64,
}

/// What [`Seen`] makes of a value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Look {
    First,
    Same,
    Changed,
}

impl Seen {
    fn look(&mut self, about: &str, value: &Value) -> Look {
        let hash = hash(value);
        // A thing's own name may be private too, and any length.
        let about = self::hash(&Value::from(about));

        match self.values.get(&about) {
            Some(last) if *last == hash => return Look::Same,
            Some(_) => {
                self.values.insert(about, hash);
                return Look::Changed;
            }
            None => {}
        }

        if self.values.len() >= MAX_SEEN {
            self.values.pop_first();
        }

        self.values.insert(about, hash);
        Look::First
    }

    /// The key of the next change, the same again if the server stops before it is saved.
    fn next_change(&mut self, message: &Value) -> String {
        self.changes += 1;
        format!("{}:{}", self.changes, hash(message))
    }
}

fn hash(value: &Value) -> String {
    blake3::hash(value.to_string().as_bytes()).to_hex()[..32].to_owned()
}

/// A message that is an event.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Picked {
    /// What makes it the same event as another of its listener.
    pub(super) key: String,
    /// What happened, for the routine and its chat's title.
    pub(super) summary: String,
    /// The fields passed on.
    pub(super) data: Value,
}

impl Picked {
    pub(super) fn detail(&self) -> Option<String> {
        (!self.data.is_null()).then(|| clip(&self.data.to_string(), DETAIL_CHARS))
    }
}

/// The event `message` is under a listener's rules, noting in `seen` what it said.
pub(super) fn pick(
    source: &Source,
    rules: &Rules,
    message: &Value,
    seen: &mut Seen,
) -> Option<Picked> {
    match source {
        Source::Tractive(source) => pick_tractive(source, message, seen),
        Source::Http(_) | Source::Websocket(_) | Source::Mqtt(_) => {
            pick_by_rules(rules, message, seen)
        }
    }
}

fn pick_by_rules(rules: &Rules, message: &Value, seen: &mut Seen) -> Option<Picked> {
    if !rules
        .filter
        .iter()
        .all(|condition| condition.holds(message))
    {
        return None;
    }

    let key = match &rules.on_change {
        Some(on_change) => {
            let per = on_change.per.as_ref().and_then(|per| per.of(message));
            let mut changed = false;

            for field in &on_change.fields {
                // A message that leaves a field out says nothing about it.
                if let Some(value) = field.of(message) {
                    let about = json!([per, field]).to_string();
                    changed |= seen.look(&about, value) == Look::Changed;
                }
            }

            if !changed {
                return None;
            }

            seen.next_change(message)
        }
        None => {
            let id = rules.id_field.as_ref().and_then(|field| field.of(message));
            hash(id.unwrap_or(message))
        }
    };
    let data = match rules.include.is_empty() {
        true => message.clone(),
        false => rules
            .include
            .iter()
            .filter_map(|field| Some((field.0.clone(), field.of(message)?.clone())))
            .collect::<Map<_, _>>()
            .into(),
    };

    Some(Picked {
        key,
        summary: "a new event".to_owned(),
        data,
    })
}

/// What changed about a tracker. Its position is left out: it changes all the time, and it is
/// where someone is.
fn pick_tractive(source: &TractiveSource, message: &Value, seen: &mut Seen) -> Option<Picked> {
    let tracker = message["tracker_id"].as_str()?;
    let mut told = Vec::new();

    for signal in &source.signals {
        let Some((value, says)) = reading(*signal, message) else {
            continue;
        };
        let look = seen.look(&format!("{tracker} {signal}"), &value);
        // A battery is told when it gets low, and also when it is low from the start.
        let tells = match signal {
            Signal::LowBattery => look != Look::Same && value == json!(true),
            Signal::Charging | Signal::TrackerState | Signal::PowerSavingZone => {
                look == Look::Changed
            }
        };

        if tells {
            told.push(says);
        }
    }

    if told.is_empty() {
        return None;
    }

    Some(Picked {
        key: seen.next_change(message),
        summary: format!("Tracker {}: {}", clip(tracker, 40), told.join(", ")),
        data: Value::Null,
    })
}

/// What `message` says about `signal`, to compare and to tell; `None` when it says nothing.
fn reading(signal: Signal, message: &Value) -> Option<(Value, String)> {
    let hardware = &message["hardware"];

    match signal {
        Signal::LowBattery => {
            let level = hardware["battery_level"].as_f64()?;
            let low = match level {
                level if level <= LOW_BATTERY => true,
                level if level >= CHARGED_BATTERY => false,
                // Between the two it may go up and down without news.
                _ => return None,
            };
            Some((json!(low), format!("the battery is low, at {level}%")))
        }
        Signal::Charging => {
            let state = message["charging_state"].as_str()?;
            let charging = state == "CHARGING";
            let says = match charging {
                true => "it is charging",
                false => "it is not charging any more",
            };
            Some((json!(charging), says.to_owned()))
        }
        Signal::TrackerState => {
            let state = message["tracker_state"].as_str()?;
            let shown = clip(&state.to_lowercase().replace('_', " "), 60);
            Some((json!(state), format!("its state is now {shown}")))
        }
        Signal::PowerSavingZone => {
            let inside = !hardware.as_object()?.get("power_saving_zone_id")?.is_null();
            let says = match inside {
                true => "it entered a power saving zone",
                false => "it left its power saving zone",
            };
            Some((json!(inside), says.to_owned()))
        }
    }
}
