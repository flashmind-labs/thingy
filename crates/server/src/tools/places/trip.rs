//! `show_route`: any trip, flights included, drawn on a map under the reply.
//! The model names the stops and how each leg goes; the server finds where the
//! stops are. `get_route` plans public transport itself, from timetables.

use crate::{
    routines::places::Point,
    tools::places::{
        maps::{closest, named},
        route::{self, Transitous},
    },
};
use async_trait::async_trait;
use chrono::NaiveTime;
use flashmind::types::tool::{Tool, ToolContext, ToolResult};
use futures::future::try_join_all;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::Arc;

pub(crate) const NAME: &str = "show_route";

const MAX_STOPS: usize = 30;
const MAX_NAME: usize = 200;
const MAX_CODE: usize = 8;
const MAX_CARRIER: usize = 80;
const MAX_NUMBER: usize = 40;
const MAX_DAYS: u8 = 7;
/// The hour and minute a leg's times come in.
const CLOCK: &str = "%H:%M";

pub(crate) struct ShowRouteTool {
    pub transitous: Option<Arc<Transitous>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
enum Mode {
    Flight,
    Train,
    Bus,
    Car,
    Ferry,
    Bicycle,
    Walk,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Args {
    stops: Vec<AskedStop>,
    legs: Vec<Leg>,
    language: Option<String>,
}

/// A stop as the model gives it.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct AskedStop {
    name: String,
    label: Option<String>,
    code: Option<String>,
    latitude: Option<f64>,
    longitude: Option<f64>,
}

/// How the trip goes from one stop to the next.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Leg {
    mode: Mode,
    #[serde(skip_serializing_if = "Option::is_none")]
    carrier: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    number: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    departs: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    arrives: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    arrives_days_later: Option<u8>,
}

/// A stop on the map.
#[derive(Serialize)]
struct Stop {
    label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    code: Option<String>,
    /// The place the label stands for, so the model can check it.
    place: String,
    latitude: f64,
    longitude: f64,
}

#[async_trait]
impl Tool for ShowRouteTool {
    fn name(&self) -> &str {
        NAME
    }

    fn description(&self) -> &str {
        "Draw a trip on a map under your reply: its stops, and a line for each leg by plane, train, bus, car, ferry, bicycle or on foot. Use it when your reply says how to travel between cities or countries, flights above all. Find the connections first: this draws what you give it and checks no timetable. For public transport or a walk within a city use get_route instead, which plans it. It fails when it cannot place a stop: then nothing is drawn, so never mention a map."
    }

    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "stops": {
                    "type": "array",
                    "minItems": 2,
                    "maxItems": MAX_STOPS,
                    "description": "Every stop in order, from the start to the destination.",
                    "items": {
                        "type": "object",
                        "properties": {
                            "name": {
                                "type": "string",
                                "minLength": 1,
                                "maxLength": MAX_NAME,
                                "description": "The full name to look up, such as 'Lisbon Airport' or 'Porto'. Never a code alone."
                            },
                            "label": {
                                "type": "string",
                                "maxLength": MAX_NAME,
                                "description": "What the map calls it, usually the city. Defaults to the name."
                            },
                            "code": {
                                "type": "string",
                                "maxLength": MAX_CODE,
                                "description": "Its airport or station code, such as LIS."
                            },
                            "latitude": {
                                "type": "number",
                                "minimum": -90,
                                "maximum": 90,
                                "description": "Only with longitude, and only when a page or tool gave them."
                            },
                            "longitude": { "type": "number", "minimum": -180, "maximum": 180 }
                        },
                        "required": ["name"],
                        "additionalProperties": false
                    }
                },
                "legs": {
                    "type": "array",
                    "minItems": 1,
                    "maxItems": MAX_STOPS - 1,
                    "description": "One leg between each stop and the next, so one fewer than the stops.",
                    "items": {
                        "type": "object",
                        "properties": {
                            "mode": {
                                "type": "string",
                                "enum": ["flight", "train", "bus", "car", "ferry", "bicycle", "walk"]
                            },
                            "carrier": {
                                "type": "string",
                                "maxLength": MAX_CARRIER,
                                "description": "The airline or operator."
                            },
                            "number": {
                                "type": "string",
                                "maxLength": MAX_NUMBER,
                                "description": "The flight number or line. Only when a source gave it."
                            },
                            "departs": {
                                "type": "string",
                                "pattern": "^[0-2][0-9]:[0-5][0-9]$",
                                "description": "Local time at the start of the leg, 24 hours, like 09:05. Only when a source gave it; never estimate."
                            },
                            "arrives": {
                                "type": "string",
                                "pattern": "^[0-2][0-9]:[0-5][0-9]$",
                                "description": "Local time at the end of the leg, as for departs."
                            },
                            "arrives_days_later": {
                                "type": "integer",
                                "minimum": 0,
                                "maximum": MAX_DAYS,
                                "description": "How many days after it leaves the leg arrives, by the local dates."
                            }
                        },
                        "required": ["mode"],
                        "additionalProperties": false
                    }
                },
                "language": {
                    "type": "string",
                    "description": "Language code for place names, the language of the names you give, like en or ja. Defaults to en."
                }
            },
            "required": ["stops", "legs"],
            "additionalProperties": false
        })
    }

    async fn execute(&self, ctx: ToolContext<'_>) -> anyhow::Result<ToolResult> {
        let args: Args = match serde_json::from_value(ctx.args.clone()) {
            Ok(args) => args,
            Err(error) => {
                return Ok(ToolResult::failure(
                    ctx.tool_call_id,
                    format!("Invalid arguments: {error}"),
                ));
            }
        };

        Ok(match self.show(args).await {
            Ok(output) => ToolResult::success(ctx.tool_call_id, output.to_string()),
            Err(message) => {
                ToolResult::failure(ctx.tool_call_id, format!("No map was shown: {message}"))
            }
        })
    }
}

impl ShowRouteTool {
    /// The trip as the apps draw it, or what the model should change.
    async fn show(&self, args: Args) -> Result<Value, String> {
        check(&args)?;

        let language = route::language(args.language.as_deref());
        let stops = try_join_all(args.stops.iter().map(|stop| self.place(stop, language))).await?;

        Ok(json!({
            "stops": stops,
            "legs": args.legs,
            "message": "The trip is on a map under your reply, with its legs listed. Check that each place is the one meant. Keep the reply short and do not repeat the legs.",
        }))
    }

    /// Where `asked` is: as given, or the one place its name fits.
    async fn place(&self, asked: &AskedStop, language: &str) -> Result<Stop, String> {
        let name = asked.name.trim();
        let stop = |place: String, point: Point| Stop {
            label: tidy(asked.label.as_deref()).unwrap_or_else(|| name.to_owned()),
            code: tidy(asked.code.as_deref()),
            place,
            latitude: point.latitude,
            longitude: point.longitude,
        };

        if let Some((latitude, longitude)) = asked.latitude.zip(asked.longitude) {
            return Ok(stop(
                name.to_owned(),
                Point {
                    latitude,
                    longitude,
                },
            ));
        }

        let Some(transitous) = &self.transitous else {
            return Err("places cannot be looked up here; give each stop's latitude and longitude from a page.".into());
        };
        let found = transitous
            .geocode(name, None, language)
            .await
            .map_err(|error| {
                log::warn!("show_route: unable to look a place up: {error:#}");
                "the place lookup is not answering. Give each stop's latitude and longitude from a \
                 page, or answer without a map."
                    .to_owned()
            })?;

        match named(name, &found) {
            Some(best) => {
                let best = &found[best];
                let place = [Some(best.name.clone()), best.address()]
                    .into_iter()
                    .flatten()
                    .collect::<Vec<_>>()
                    .join(", ");

                Ok(stop(place, best.point()))
            }
            None => {
                let closest = found.first().map_or_else(String::new, |found| {
                    format!(
                        " The closest match was {}. If that is certainly the place meant, give \
                         those coordinates.",
                        closest(found)
                    )
                });

                Err(format!(
                    "no place named {name:?} was found.{closest} Otherwise give the stop's full \
                     name, or the latitude and longitude a page gives for it. Never estimate them."
                ))
            }
        }
    }
}

/// Refuses what the schema does, for models that do not keep to it, and legs
/// that do not join the stops.
fn check(args: &Args) -> Result<(), String> {
    if !(2..=MAX_STOPS).contains(&args.stops.len()) {
        return Err(format!("give 2 to {MAX_STOPS} stops."));
    }

    if args.legs.len() + 1 != args.stops.len() {
        return Err(format!(
            "{} stops need {} legs, one between each stop and the next, but there are {}.",
            args.stops.len(),
            args.stops.len() - 1,
            args.legs.len()
        ));
    }

    for stop in &args.stops {
        let name = stop.name.trim();

        if name.is_empty() {
            return Err("every stop needs a name.".into());
        }

        within("a stop's name", Some(name), MAX_NAME)?;
        within("a stop's label", stop.label.as_deref(), MAX_NAME)?;
        within("a stop's code", stop.code.as_deref(), MAX_CODE)?;

        match (stop.latitude, stop.longitude) {
            (Some(latitude), Some(longitude))
                if (-90.0..=90.0).contains(&latitude) && (-180.0..=180.0).contains(&longitude) => {}
            // The lookup knows no codes: it answers one with a shop of that name.
            (None, None) if is_code(name) => {
                return Err(format!(
                    "{name:?} is a code. Put it in code, and the full name of the place in name."
                ));
            }
            (None, None) => {}
            _ => {
                return Err(format!(
                    "{name:?} needs a valid latitude and longitude, or neither."
                ));
            }
        }
    }

    for leg in &args.legs {
        within("a carrier", leg.carrier.as_deref(), MAX_CARRIER)?;
        within("a number", leg.number.as_deref(), MAX_NUMBER)?;

        for time in [&leg.departs, &leg.arrives].into_iter().flatten() {
            if time.len() != "00:00".len() || NaiveTime::parse_from_str(time, CLOCK).is_err() {
                return Err(format!("{time:?} is not a time like 09:05."));
            }
        }

        if leg.arrives_days_later.is_some_and(|days| days > MAX_DAYS) {
            return Err(format!("arrives_days_later is at most {MAX_DAYS}."));
        }
    }

    Ok(())
}

fn within(what: &str, text: Option<&str>, most: usize) -> Result<(), String> {
    match text {
        Some(text) if text.chars().count() > most => {
            Err(format!("{what} is at most {most} characters."))
        }
        _ => Ok(()),
    }
}

/// Whether `name` reads as an airport's code, such as `LIS` or `LPPT`.
fn is_code(name: &str) -> bool {
    (3..=4).contains(&name.len()) && name.chars().all(|c| c.is_ascii_uppercase())
}

fn tidy(text: Option<&str>) -> Option<String> {
    text.map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
}
