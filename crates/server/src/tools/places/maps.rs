//! `open_maps`: places on a map under the reply. The server looks them up, so
//! the model knows what the map shows and never claims an empty one.

use crate::tools::places::route::{self, Found, Transitous};
use crate::{account::user::User, routines::places::Point};
use anyhow::Result;
use async_trait::async_trait;
use chrono::{TimeDelta, Utc};
use flashmind::types::tool::{Tool, ToolContext, ToolResult};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::Arc;
use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};

pub(crate) const NAME: &str = "open_maps";
/// The most pins one map gets.
const MAX_PINS: usize = 8;
/// A match farther than this from where a search looks is not near it.
const NEARBY_M: f64 = 30_000.0;
/// A location older than this does not say where the user is.
pub(crate) const FRESH_LOCATION: TimeDelta = TimeDelta::hours(3);

/// Words a place's name is as often written without.
const SMALL_WORDS: [&str; 21] = [
    "a", "al", "an", "and", "at", "da", "de", "del", "der", "des", "di", "die", "do", "du", "el",
    "in", "la", "le", "of", "the", "y",
];

const NO_LOCATION: &str = "No map was shown: the user's phone has not shared where it is in the \
last 3 hours, so what is near them is unknown. An Allow location button is under your reply: ask \
them to tap it, and do not send them to the settings. If they named an area, call this again with its latitude and longitude.";

pub(crate) struct OpenMapsTool {
    pub user: Arc<User>,
    pub transitous: Option<Arc<Transitous>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum MapsAction {
    Search,
    Place,
    Directions,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
enum TravelMode {
    #[default]
    Driving,
    Walking,
    Transit,
    Bicycling,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Args {
    action: MapsAction,
    #[serde(default)]
    query: String,
    latitude: Option<f64>,
    longitude: Option<f64>,
    origin: Option<String>,
    #[serde(default)]
    travel_mode: TravelMode,
    language: Option<String>,
}

/// A place on the map.
#[derive(Serialize)]
struct Pin {
    label: String,
    latitude: f64,
    longitude: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    address: Option<String>,
    /// From the user, or from the middle of a search somewhere else.
    #[serde(skip_serializing_if = "Option::is_none")]
    distance_m: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
enum MapsMode {
    /// A search or a single place.
    Search,
    Directions,
}

/// The card as phone apps from before the server looked places up read it.
/// They geocode `query` or `destination` themselves.
#[derive(Serialize)]
struct Place {
    name: Option<String>,
    query: Option<String>,
    mode: MapsMode,
    /// Directions only: the place name or `lat,lng` to navigate to.
    destination: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    latitude: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    longitude: Option<f64>,
    /// Directions only: where to start, when not from the user's location.
    #[serde(skip_serializing_if = "Option::is_none")]
    origin: Option<String>,
    /// Directions only: driving, walking, transit or bicycling.
    #[serde(skip_serializing_if = "Option::is_none")]
    travel_mode: Option<TravelMode>,
    /// Search only: where to look, the given point or else the user's last location.
    #[serde(skip_serializing_if = "Option::is_none")]
    near: Option<Near>,
}

#[derive(Serialize)]
struct Near {
    latitude: f64,
    longitude: f64,
}

#[async_trait]
impl Tool for OpenMapsTool {
    fn name(&self) -> &str {
        NAME
    }

    fn description(&self) -> &str {
        "Show places on a map under your reply. Use it whenever the user asks where something is or what is near them. It finds places by name, such as a shop, a chain, a venue or an address. It does not know kinds of places: for \"italian restaurant\" or \"pharmacy\", search the web for names first. It returns the places on the map with how far they are; check they are the ones meant, and say in your reply which is nearest or which you mean. It fails when it shows nothing: then never mention a map. For directions, query is the destination alone; the map shows the destination, not the drawn route. Google Maps does not open by itself; to open its app, use open_app with app \"maps\"."
    }

    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "action": {
                    "type": "string",
                    "enum": ["search", "directions", "place"],
                    "description": "search: every match near the user, or near latitude/longitude when given; place: one place; directions: the place the user is going to"
                },
                "query": {
                    "type": "string",
                    "description": "The place's name. For place and directions add its city, e.g. 'Central Market, Lisbon'. For search give the name alone, e.g. 'Lidl'."
                },
                "latitude": {
                    "type": "number",
                    "minimum": -90,
                    "maximum": 90,
                    "description": "Of the place or destination, or the middle of a search somewhere other than where the user is"
                },
                "longitude": { "type": "number", "minimum": -180, "maximum": 180 },
                "origin": {
                    "type": "string",
                    "description": "Directions only: the starting place, e.g. 'Changi Airport Terminal 3'. Leave out to start from the user's location."
                },
                "travel_mode": {
                    "type": "string",
                    "enum": ["driving", "walking", "transit", "bicycling"],
                    "description": "Travel mode for directions"
                },
                "language": {
                    "type": "string",
                    "description": "Language code for place names, the language you are answering in, like en or ja. Defaults to en."
                }
            },
            "required": ["action"],
            "additionalProperties": false
        })
    }

    async fn execute(&self, ctx: ToolContext<'_>) -> Result<ToolResult> {
        let args: Args = match serde_json::from_value(ctx.args.clone()) {
            Ok(args) => args,
            Err(error) => {
                return Ok(ToolResult::failure(
                    ctx.tool_call_id,
                    format!("Invalid arguments: {error}"),
                ));
            }
        };

        Ok(match self.show(&args).await? {
            Ok(output) => ToolResult::success(ctx.tool_call_id, output.to_string()),
            Err(message) => ToolResult::failure(ctx.tool_call_id, message),
        })
    }
}

impl OpenMapsTool {
    /// The map's places; the inner error is a message for the model.
    async fn show(&self, args: &Args) -> Result<Result<Value, String>> {
        let query = args.query.trim();
        let given = match (args.latitude, args.longitude) {
            (Some(latitude), Some(longitude))
                if (-90.0..=90.0).contains(&latitude) && (-180.0..=180.0).contains(&longitude) =>
            {
                Some(Point {
                    latitude,
                    longitude,
                })
            }
            (None, None) => None,
            _ => return Ok(Err("give both latitude and longitude, or neither".into())),
        };

        if query.is_empty() && (given.is_none() || args.action == MapsAction::Search) {
            return Ok(Err("query is required".into()));
        }

        let here = self
            .user
            .get_location()
            .await?
            .filter(|fix| Utc::now() - fix.updated_at < FRESH_LOCATION)
            .map(|fix| Point::from(&fix));
        let near = given.or(here);

        let pins = match (args.action, given) {
            (MapsAction::Search, _) => {
                let Some(middle) = near else {
                    return Ok(Err(NO_LOCATION.into()));
                };
                let found = match self.find(args, Some(middle)).await {
                    Ok(found) => found,
                    Err(message) => return Ok(Err(message)),
                };
                let near = nearby(found, middle);
                let closest = near.first().map(closest);
                let pins: Vec<Pin> = near
                    .into_iter()
                    .filter(|found| has_words(query, found))
                    .take(MAX_PINS)
                    .map(|found| pin(found, Some(middle)))
                    .collect();

                if pins.is_empty() {
                    return Ok(Err(not_found(query, " within 30 km", closest)));
                }

                pins
            }
            (MapsAction::Place | MapsAction::Directions, Some(point)) => vec![Pin {
                label: if query.is_empty() {
                    format!("{:.5}, {:.5}", point.latitude, point.longitude)
                } else {
                    query.to_owned()
                },
                latitude: point.latitude,
                longitude: point.longitude,
                address: None,
                distance_m: here.map(|here| here.distance_m(point).round() as u64),
            }],
            (MapsAction::Place | MapsAction::Directions, None) => {
                let mut found = match self.find(args, here).await {
                    Ok(found) => found,
                    Err(message) => return Ok(Err(message)),
                };
                let Some(best) = named(query, &found) else {
                    return Ok(Err(not_found(query, "", found.first().map(closest))));
                };

                vec![pin(found.swap_remove(best), here)]
            }
        };

        Ok(Ok(json!({
            "action": "open_maps",
            "uri": uri(args, near),
            "place": legacy_place(args, near),
            "title": query,
            "pins": pins,
            "message": "These places are on a map under your reply. Name the nearest or the one meant in the reply too.",
        })))
    }

    /// The places named `args.query`, best first.
    async fn find(&self, args: &Args, near: Option<Point>) -> Result<Vec<Found>, String> {
        let Some(transitous) = &self.transitous else {
            return Err("Places cannot be looked up here; give latitude and longitude.".into());
        };

        transitous
            .geocode(
                args.query.trim(),
                near,
                route::language(args.language.as_deref()),
            )
            .await
            .map_err(|error| {
                log::warn!("open_maps: unable to look a place up: {error:#}");
                "No map was shown: the place lookup is not answering. Give latitude and longitude, \
                 or answer without a map."
                    .into()
            })
    }
}

/// The matches near `middle`, nearest first.
fn nearby(found: Vec<Found>, middle: Point) -> Vec<Found> {
    let mut near: Vec<(f64, Found)> = found
        .into_iter()
        .map(|found| (found.point().distance_m(middle), found))
        .filter(|(distance, _)| *distance <= NEARBY_M)
        .collect();
    near.sort_by(|a, b| a.0.total_cmp(&b.0));

    near.into_iter().map(|(_, found)| found).collect()
}

/// Which of `found` is the one place `query` names. The geocoder answers a name
/// it does not know with others that look like it, so the whole name has to be
/// in the query and the rest of the query has to say where the place is. With
/// nothing said about where, only the geocoder's first match counts.
pub(super) fn named(query: &str, found: &[Found]) -> Option<usize> {
    found.iter().enumerate().position(|(rank, found)| {
        let mut rest = words(query);
        let whole_name = words(&found.name).into_iter().all(|word| {
            let at = rest.iter().position(|asked| *asked == word);
            at.map(|at| rest.swap_remove(at)).is_some()
        });
        let whereabouts = words(&found.whereabouts());

        whole_name
            && (rank == 0 || !rest.is_empty())
            && rest.iter().all(|word| whereabouts.contains(word))
    })
}

/// Whether every word of `query` is in the place's name or whereabouts. Its
/// name can say more, as a chain's branches do.
fn has_words(query: &str, found: &Found) -> bool {
    let mut known = words(&found.name);
    known.extend(words(&found.whereabouts()));

    words(query).iter().all(|word| known.contains(word))
}

/// The words of `text` that tell places apart, without case or accents. All of
/// them when it has only small ones.
fn words(text: &str) -> Vec<String> {
    let plain: String = text
        .nfkd()
        .filter(|c| !is_combining_mark(*c) && !matches!(c, '\'' | '’'))
        .flat_map(char::to_lowercase)
        .collect();
    let all: Vec<String> = plain
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_owned)
        .collect();
    let telling: Vec<String> = all
        .iter()
        .filter(|word| !SMALL_WORDS.contains(&word.as_str()))
        .cloned()
        .collect();

    if telling.is_empty() { all } else { telling }
}

/// A match that did not fit, for the model to judge.
pub(super) fn closest(found: &Found) -> String {
    let Point {
        latitude,
        longitude,
    } = found.point();
    format!(
        "{} ({}) at {latitude}, {longitude}",
        found.name,
        found.whereabouts()
    )
}

/// Tells the model that no match fits, with the closest one there was.
fn not_found(query: &str, within: &str, closest: Option<String>) -> String {
    let closest = closest.map_or_else(String::new, |closest| {
        format!(
            " The closest match was {closest}. Only if that is certainly the place meant, call \
             this again with action place and those coordinates."
        )
    });

    format!(
        "No map was shown: no place named {query:?} was found{within}.{closest} Otherwise search \
         the web for the place, then call this again with action place and the latitude and \
         longitude a page gives for it. Never estimate them: when no page has them, answer with \
         the address and no map."
    )
}

fn pin(found: Found, from: Option<Point>) -> Pin {
    let point = found.point();
    Pin {
        address: found.address(),
        label: found.name,
        latitude: point.latitude,
        longitude: point.longitude,
        distance_m: from.map(|from| from.distance_m(point).round() as u64),
    }
}

/// The link phone apps from before the map open.
fn uri(args: &Args, near: Option<Point>) -> String {
    let query = args.query.trim().replace(' ', "+");
    let given = args.latitude.zip(args.longitude);

    match args.action {
        MapsAction::Search => match near {
            Some(p) => format!("geo:{},{}?q={query}", p.latitude, p.longitude),
            None => format!("geo:0,0?q={query}"),
        },
        MapsAction::Place => match given {
            Some((latitude, longitude)) => format!("geo:{latitude},{longitude}?q={query}"),
            None => format!("geo:0,0?q={query}"),
        },
        MapsAction::Directions => {
            let to = given.map_or(query, |(latitude, longitude)| {
                format!("{latitude},{longitude}")
            });

            // google.navigation always starts from the phone, so a start needs the Maps URL.
            if let Some(origin) = args
                .origin
                .as_deref()
                .map(str::trim)
                .filter(|o| !o.is_empty())
            {
                let mode = match args.travel_mode {
                    TravelMode::Driving => "driving",
                    TravelMode::Walking => "walking",
                    TravelMode::Transit => "transit",
                    TravelMode::Bicycling => "bicycling",
                };
                return format!(
                    "https://www.google.com/maps/dir/?api=1&origin={}&destination={to}&travelmode={mode}",
                    origin.replace(' ', "+")
                );
            }

            let mode = match args.travel_mode {
                TravelMode::Driving => "d",
                TravelMode::Walking => "w",
                TravelMode::Transit => "r",
                TravelMode::Bicycling => "b",
            };
            format!("google.navigation:q={to}&mode={mode}")
        }
    }
}

fn legacy_place(args: &Args, near: Option<Point>) -> Place {
    let query = args.query.trim();
    let name = (!query.is_empty()).then(|| query.to_owned());
    let directions = args.action == MapsAction::Directions;
    let search = args.action == MapsAction::Search;

    Place {
        name: name.clone(),
        query: name,
        mode: if directions {
            MapsMode::Directions
        } else {
            MapsMode::Search
        },
        destination: directions.then(|| match (args.latitude, args.longitude) {
            (Some(latitude), Some(longitude)) => format!("{latitude},{longitude}"),
            _ => query.to_owned(),
        }),
        latitude: args.latitude.filter(|_| !search),
        longitude: args.longitude.filter(|_| !search),
        origin: args.origin.clone().filter(|_| directions),
        travel_mode: directions.then_some(args.travel_mode),
        near: near.filter(|_| search).map(|point| Near {
            latitude: point.latitude,
            longitude: point.longitude,
        }),
    }
}
