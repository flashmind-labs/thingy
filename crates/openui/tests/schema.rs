//! The Rust component library against the JSON schema the desktop's
//! library generates (`tests/goldens/schema.json`), so the two cannot drift.

use std::fs;
use std::path::Path;

use indexmap::IndexMap;
use serde::Deserialize;
use serde_json::Value as Json;
use thingy_openui::{Component, Shape};

/// A shape as text, from the Rust side.
fn describe(shape: Shape) -> String {
    match shape {
        Shape::Any => "any".into(),
        Shape::Scalar => "scalar".into(),
        Shape::Str => "string".into(),
        Shape::Num => "number".into(),
        Shape::Bool => "boolean".into(),
        Shape::Enum(values) => format!("enum({})", values.join("|")),
        Shape::List(items) => format!("list({})", describe(*items)),
        Shape::Components(names) => format!(
            "components({})",
            names
                .iter()
                .map(|name| name.as_ref())
                .collect::<Vec<_>>()
                .join("|")
        ),
        Shape::Object(params) => {
            let mut fields: Vec<String> = params
                .iter()
                .map(|param| format!("{}: {}", param.name, describe(param.shape)))
                .collect();
            fields.sort_unstable();
            format!("object({})", fields.join(", "))
        }
        Shape::Union => "union".into(),
    }
}

/// A shape as text, from the JSON schema, with non-component `$defs` inlined
/// the way the parser compiles them.
fn describe_json(schema: &Json, defs: &Json, components: &[&str]) -> String {
    if let Some(reference) = schema["$ref"].as_str() {
        let name = reference.trim_start_matches("#/$defs/");
        return if components.contains(&name) {
            format!("components({name})")
        } else {
            describe_json(&defs[name], defs, components)
        };
    }

    if let Some(options) = schema["anyOf"].as_array() {
        let names: Vec<&str> = options
            .iter()
            .filter_map(|option| option["$ref"].as_str())
            .map(|reference| reference.trim_start_matches("#/$defs/"))
            .collect();
        return if names.len() == options.len() && names.iter().all(|name| components.contains(name))
        {
            format!("components({})", names.join("|"))
        } else {
            "union".into()
        };
    }

    if let Some(values) = schema["enum"].as_array() {
        return format!(
            "enum({})",
            values
                .iter()
                .filter_map(Json::as_str)
                .collect::<Vec<_>>()
                .join("|")
        );
    }

    match &schema["type"] {
        Json::String(kind) if kind == "object" => {
            let mut fields: Vec<String> = schema["properties"]
                .as_object()
                .into_iter()
                .flatten()
                .map(|(name, field)| format!("{name}: {}", describe_json(field, defs, components)))
                .collect();
            fields.sort_unstable();
            format!("object({})", fields.join(", "))
        }
        Json::Array(_) => "scalar".into(),
        Json::String(kind) if kind == "array" => format!(
            "list({})",
            describe_json(&schema["items"], defs, components)
        ),
        Json::String(kind) => kind.clone(),
        _ => "any".into(),
    }
}

/// The parts of the schema whose key order is the positional order.
#[derive(Deserialize)]
struct Schema {
    properties: IndexMap<String, Json>,
    #[serde(rename = "$defs")]
    defs: IndexMap<String, Def>,
}

#[derive(Deserialize)]
struct Def {
    #[serde(default)]
    properties: IndexMap<String, Json>,
    #[serde(default)]
    required: Vec<String>,
}

#[test]
fn the_component_library_matches_the_desktop_schema() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/goldens/schema.json");
    let text = fs::read_to_string(path).expect("schema");
    let schema: Schema = serde_json::from_str(&text).expect("schema json");
    let defs: Json = serde_json::from_str::<Json>(&text).expect("schema json")["$defs"].clone();
    let components: Vec<&str> = schema.properties.keys().map(String::as_str).collect();
    let in_order: Vec<&str> = schema
        .defs
        .keys()
        .map(String::as_str)
        .filter(|name| components.contains(name))
        .collect();

    assert_eq!(
        in_order,
        Component::ALL
            .iter()
            .map(|component| component.as_ref())
            .collect::<Vec<_>>()
    );

    for component in Component::ALL {
        let def = &schema.defs[component.as_ref()];
        let want: Vec<(String, bool, String)> = def
            .properties
            .iter()
            .map(|(name, prop)| {
                (
                    name.clone(),
                    def.required.contains(name),
                    describe_json(prop, &defs, &components),
                )
            })
            .collect();
        let got: Vec<(String, bool, String)> = component
            .params()
            .iter()
            .map(|param| (param.name.to_owned(), param.required, describe(param.shape)))
            .collect();

        assert_eq!(got, want, "{component}");
    }
}
