pub(super) mod location;
pub(super) mod maps;
pub(super) mod route;
pub(super) mod trip;

use super::args::text;
use crate::{
    account::user::User,
    routines::places::{self, PlaceEvent, PlaceRepeat, PlaceTrigger, Point},
    store::{Location, NewPlace, NewPlaceRoutine, SavedPlace},
};
use async_trait::async_trait;
use chrono::{TimeDelta, Utc};
use flashmind::types::tool::{Tool, ToolContext, ToolResult};
use serde_json::{Value, json};
use std::sync::Arc;

/// How old the phone's location may be for "I'm here" to mean it.
const FRESH_MINUTES: i64 = 15;

#[derive(Debug, Clone, Copy, PartialEq, Eq, strum::IntoStaticStr)]
pub(crate) enum PlaceToolKind {
    #[strum(serialize = "place_save")]
    Save,
    #[strum(serialize = "place_list")]
    List,
    #[strum(serialize = "place_delete")]
    Delete,
    #[strum(serialize = "place_routine")]
    Routine,
}

impl PlaceToolKind {
    pub(crate) const ALL: [Self; 4] = [Self::Save, Self::List, Self::Delete, Self::Routine];
}

pub(crate) struct PlaceTool {
    pub user: Arc<User>,
    pub kind: PlaceToolKind,
}

fn format_place(place: &SavedPlace, here: Option<&Location>) -> String {
    let mut parts = vec![
        format!("{:.6}, {:.6}", place.latitude, place.longitude),
        format!("radius: {}m", place.radius),
        format!("here_now: {}", place.inside),
        format!("routines: {}", place.routines),
    ];

    if let Some(address) = place.address.as_deref().filter(|a| !a.is_empty()) {
        parts.insert(0, address.to_owned());
    }

    if let Some(fix) = here {
        parts.push(format!(
            "distance: {}m",
            places::distance_to(place, fix).round() as i64
        ));
    }

    if let Some(last) = &place.last_here_at {
        parts.push(format!("last_here: {last}"));
    }

    format!("- {} (`{}`): {}", place.name, place.id, parts.join(" | "))
}

#[async_trait]
impl Tool for PlaceTool {
    fn name(&self) -> &str {
        Into::<&'static str>::into(self.kind)
    }

    fn description(&self) -> &str {
        match self.kind {
            PlaceToolKind::Save => {
                "Save a place by name, such as Home or Gym, so routines can start when the user arrives there or leaves. Without coordinates it saves where the phone is now, as when the user says \"I'm at the gym, remember this place\". Saving a name that exists moves that place. If another saved place is close by, nothing is saved and you are told which: ask the user whether to move that one or save a new place."
            }
            PlaceToolKind::List => {
                "List the user's saved places with their address, radius, whether the phone is there now, when it was last there, and how far it is now."
            }
            PlaceToolKind::Delete => {
                "Forget a saved place by name. The routines that start there are deleted with it."
            }
            PlaceToolKind::Routine => {
                "Create a routine that starts when the user arrives at or leaves a saved place, such as \"when I get to the gym, remind me to log my weights\". Write the task as a note to yourself, as for other routines. A routine set to run once is deleted after it runs, so check the cron tools before telling the user one is still set. List, pause or delete it with the cron tools."
            }
        }
    }

    fn parameters(&self) -> Value {
        match self.kind {
            PlaceToolKind::Save => json!({
                "type": "object",
                "properties": {
                    "name": { "type": "string", "description": "Short name, e.g. 'Gym' or 'Home'" },
                    "radius_m": { "type": "integer", "minimum": places::MIN_RADIUS, "maximum": places::MAX_RADIUS, "description": "How near counts as being there, in metres. Default 100; 250 or more for a park or campus" },
                    "address": { "type": "string", "description": "Street address or area. Default: the phone's place name" },
                    "latitude": { "type": "number", "description": "Only to save somewhere other than where the phone is" },
                    "longitude": { "type": "number" },
                    "new_place": { "type": "boolean", "description": "Save even with another place close by" }
                },
                "required": ["name"],
                "additionalProperties": false
            }),
            PlaceToolKind::List => {
                json!({"type": "object", "properties": {}, "additionalProperties": false})
            }
            PlaceToolKind::Delete => json!({
                "type": "object",
                "properties": {
                    "name": { "type": "string", "description": "The saved place's name" }
                },
                "required": ["name"],
                "additionalProperties": false
            }),
            PlaceToolKind::Routine => json!({
                "type": "object",
                "properties": {
                    "place": { "type": "string", "description": "The saved place's name" },
                    "when": { "type": "string", "enum": ["arrive", "leave"] },
                    "label": { "type": "string", "description": "A few words naming the routine, e.g. 'Log my weights'" },
                    "task": { "type": "string", "description": "What to do when it starts, as a note to yourself" },
                    "repeat": { "type": "string", "enum": ["once", "daily", "always"], "description": "once: only the next time, then it is deleted, as for \"remind me when I leave\". daily: at most once a day, skipping a second visit the same day, as for a habit. always: every time, as for \"every time I get home\"" }
                },
                "required": ["place", "when", "label", "task", "repeat"],
                "additionalProperties": false
            }),
        }
    }

    async fn execute(&self, ctx: ToolContext<'_>) -> anyhow::Result<ToolResult> {
        let id = ctx.tool_call_id;
        let output = match self.kind {
            PlaceToolKind::Save => match self.save(&ctx.args).await? {
                Ok(output) => output,
                Err(message) => return Ok(ToolResult::failure(id, message)),
            },
            PlaceToolKind::List => {
                let here = self.user.get_location().await?;
                let places = self.user.list_places().await?;

                if places.is_empty() {
                    "No saved places.".to_owned()
                } else {
                    places
                        .iter()
                        .map(|place| format_place(place, here.as_ref()))
                        .collect::<Vec<_>>()
                        .join("\n")
                }
            }
            PlaceToolKind::Delete => {
                let Some(name) = text(&ctx.args, "name") else {
                    return Ok(ToolResult::failure(id, "name is required"));
                };
                let Some(place) = self.user.place_named(name).await? else {
                    return Ok(ToolResult::failure(id, format!("no place named '{name}'")));
                };
                self.user.delete_place(place.id).await?;
                self.user.changed("");
                format!(
                    "Deleted place {} ({} routines deleted).",
                    place.name, place.routines
                )
            }
            PlaceToolKind::Routine => match self.routine(&ctx.args).await? {
                Ok(output) => output,
                Err(message) => return Ok(ToolResult::failure(id, message)),
            },
        };
        Ok(ToolResult::success(id, output))
    }
}

impl PlaceTool {
    /// Saves a place; the inner error is a message for the model.
    async fn save(&self, args: &Value) -> anyhow::Result<Result<String, String>> {
        let Some(name) = text(args, "name") else {
            return Ok(Err("name is required".into()));
        };
        let here = self.user.get_location().await?;
        let given = match (
            args.get("latitude").and_then(Value::as_f64),
            args.get("longitude").and_then(Value::as_f64),
        ) {
            (Some(latitude), Some(longitude)) => Some(Point {
                latitude,
                longitude,
            }),
            (None, None) => None,
            _ => return Ok(Err("give both latitude and longitude, or neither".into())),
        };
        let point = match (given, &here) {
            (Some(point), _) => point,
            (None, None) => {
                return Ok(Err(
                    "the phone does not share its location. In the phone app, an Allow location \
                     button is under your reply: ask the user to tap it, and do not send them to \
                     the settings."
                        .into(),
                ));
            }
            (None, Some(fix)) => {
                let age = Utc::now() - fix.updated_at;

                if age > TimeDelta::minutes(FRESH_MINUTES) {
                    return Ok(Err(format!(
                        "the phone's last location is {} minutes old, so it may not be \
                         where the user is. Ask them to open the app there and say it again.",
                        age.num_minutes()
                    )));
                }

                Point::from(fix)
            }
        };
        let radius = match args.get("radius_m").and_then(Value::as_u64) {
            Some(radius) => u32::try_from(radius).unwrap_or(u32::MAX),
            None => places::DEFAULT_RADIUS,
        };
        let new_place = args
            .get("new_place")
            .and_then(Value::as_bool)
            .unwrap_or(false);

        let saved = self.user.list_places().await?;
        let moved = saved.iter().any(|p| p.name.eq_ignore_ascii_case(name));
        let nearby = saved
            .iter()
            .filter(|p| !p.name.eq_ignore_ascii_case(name))
            .map(|p| (p, Point::from(p).distance_m(point)))
            .filter(|(p, distance)| *distance <= f64::from(p.radius.max(radius)))
            .min_by(|a, b| a.1.total_cmp(&b.1));
        if let (Some((other, distance)), false) = (nearby, new_place) {
            return Ok(Ok(format!(
                "Not saved: nearby place {} is {}m away. Ask the user whether to move {0} here \
                 (place_save with name \"{0}\"), save a new place anyway (new_place true), or leave it.",
                other.name,
                distance.round() as i64,
            )));
        }

        let address = text(args, "address").or(match given {
            None => here.as_ref().and_then(|fix| fix.place.as_deref()),
            Some(_) => None,
        });
        let inside = here
            .as_ref()
            .is_some_and(|fix| Point::from(fix).distance_m(point) <= f64::from(radius));
        let place = NewPlace {
            name,
            latitude: point.latitude,
            longitude: point.longitude,
            radius,
            address,
            inside,
        };
        let place = match self.user.save_place(&place).await {
            Ok(place) => place,
            Err(error) => return Ok(Err(error.to_string())),
        };
        self.user.changed("");
        let verb = if moved { "Moved" } else { "Saved" };
        Ok(Ok(format!(
            "{verb} place:\n{}",
            format_place(&place, here.as_ref())
        )))
    }

    /// Creates a place routine; the inner error is a message for the model.
    async fn routine(&self, args: &Value) -> anyhow::Result<Result<String, String>> {
        let (Some(name), Some(when), Some(label), Some(task)) = (
            text(args, "place"),
            text(args, "when"),
            text(args, "label"),
            text(args, "task"),
        ) else {
            return Ok(Err("place, when, label and task are required".into()));
        };
        let Some(event) = when.parse::<PlaceEvent>().ok() else {
            return Ok(Err("when is arrive or leave".into()));
        };
        let Some(place) = self.user.place_named(name).await? else {
            return Ok(Err(format!(
                "no place named '{name}'. Save it first with place_save, or check place_list."
            )));
        };
        let Some(repeat) = text(args, "repeat").and_then(|text| text.parse::<PlaceRepeat>().ok())
        else {
            return Ok(Err("repeat is once, daily or always".into()));
        };
        let routine = NewPlaceRoutine {
            label,
            task,
            trigger: PlaceTrigger {
                event,
                place: place.id,
                repeat,
            },
            chat: None,
        };
        let id = match self.user.create_place_routine(&routine).await {
            Ok(id) => id,
            Err(error) => return Ok(Err(error.to_string())),
        };
        Ok(Ok(format!(
            "Created place routine \"{label}\" (`{id}`): {} {} ({}).",
            event.as_ref(),
            place.name,
            repeat.as_ref(),
        )))
    }
}
