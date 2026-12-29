//! flashmind's Meshy tools for 3D models, in a chat: a call works on files kept in the chat,
//! a paid one shows the user a card first, and what it makes is kept with the chat.

use super::{
    input::{self, Picture, SentPictures},
    tools::{field, file_name, keep_file},
};
use crate::{
    account::user::User,
    apps::{
        permissions::{ApprovalPayload, Approved, shown_text},
        shelf::Group,
    },
    protocol::{Approval, ApprovalField},
    tools::files::{MAX_FILE, kept},
};
use anyhow::{Context, Result};
use async_trait::async_trait;
use base64::{Engine, engine::general_purpose::STANDARD};
use flashmind::{
    llm::three_d::{MeshyError, ThreeDClient},
    tools::{
        meshy::{FileKind, credits, file_arguments, hosted_tools},
        protected::ProtectedPaths,
    },
    types::{
        ToolRegistry,
        tool::{Tool, ToolContext, ToolResult},
    },
};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

/// The tools that can cost credits, with the action their card asks about. Apps offer no
/// "always" for an action that ends this way.
const PAID: [(&str, &str); 16] = [
    ("generate_3d", "make a 3D model with Meshy"),
    ("rig_3d", "rig a 3D model with Meshy"),
    ("animate_3d", "animate a 3D model with Meshy"),
    ("retexture_3d", "retexture a 3D model with Meshy"),
    ("remesh_3d", "remesh a 3D model with Meshy"),
    ("convert_3d", "convert a 3D model with Meshy"),
    ("resize_3d", "resize a 3D model with Meshy"),
    ("uv_unwrap_3d", "unwrap a 3D model with Meshy"),
    ("print_multicolor_3d", "prepare a color 3D print with Meshy"),
    ("repair_printability_3d", "repair a 3D model with Meshy"),
    ("split_3d", "split a 3D model with Meshy"),
    ("relief_3d", "make a relief with Meshy"),
    ("creative_lab_3d", "make a product with Meshy"),
    ("meshy_text_to_image", "make a picture with Meshy"),
    ("meshy_image_to_image", "change a picture with Meshy"),
    // Free, but it sends the model to Meshy.
    ("analyze_printability_3d", "check a 3D model with Meshy"),
];
/// The free tool that gets the files of an earlier task.
const FETCH: &str = "fetch_3d";
/// The free tool that reads the account's credits and past tasks.
const ACCOUNT: &str = "meshy_account";
/// Where a tool puts its files, inside the call's own folder.
const OUTPUT: &str = "out";
const GLB: &str = "model/gltf-binary";

/// Whether `tool` shows a card, runs once allowed, and settles its own stop.
pub(crate) fn pays(tool: &str) -> bool {
    PAID.iter().any(|(name, _)| *name == tool)
}

/// Whether the apps show the files in the results of `tool`.
pub(crate) fn makes_files(tool: &str) -> bool {
    pays(tool) || tool == FETCH
}

/// What the Meshy tools of a turn share.
pub(crate) struct Meshy {
    pub(crate) user: Arc<User>,
    pub(crate) chat: Uuid,
    pub(crate) sent: SentPictures,
    pub(crate) client: ThreeDClient,
    /// The call the user just allowed, until it runs: one yes pays once.
    pub(crate) approved: Mutex<Approved>,
    /// Whether the user owns the server. The account's records show everyone's tasks.
    pub(crate) owner: bool,
    /// Ends the turn. A paid call reads this one rather than its own, to settle with Meshy.
    pub(crate) stop: CancellationToken,
}

/// Registers every Meshy tool, for a turn someone watches: only they can answer the cards.
/// The group lets them load on demand.
pub(crate) fn register(registry: &mut ToolRegistry, meshy: Meshy) -> Result<Group> {
    let output = Path::new(OUTPUT);
    let protected = Arc::new(ProtectedPaths::new(output));
    let mut tools = hosted_tools(&meshy.client, output, &protected)?;
    tools.retain(|tool| meshy.owner || tool.name() != ACCOUNT);
    let names = tools
        .iter()
        .map(|tool| tool.name().to_ascii_uppercase())
        .collect();
    let shared = Arc::new(meshy);

    for inner in tools {
        registry.register(Arc::new(MeshyTool {
            inner,
            shared: shared.clone(),
        }));
    }

    Ok(Group::composio_dynamic(
        "meshy",
        "Meshy",
        "Make 3D models of objects and characters from words or pictures; retexture, simplify, \
         rig, animate, convert and 3D print them"
            .to_owned(),
        names,
    ))
}

struct MeshyTool {
    inner: Arc<dyn Tool>,
    shared: Arc<Meshy>,
}

/// A model kept in the chat.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ModelFile {
    file_id: String,
}

/// A file a call works on, read and ready to hand over.
struct Input {
    /// Its name in the call's folder.
    path: String,
    data: Vec<u8>,
    /// What the card calls it.
    shown: String,
}

/// A checked call: its arguments, with each file named by its path in the call's folder.
struct Call {
    args: Map<String, Value>,
    inputs: Vec<Input>,
    /// What to name the result.
    name: Option<String>,
}

fn model_schema(what: &str) -> Value {
    json!({
        "type": "object",
        "description": format!("{what} Use input_task_id instead when an earlier Meshy task made it"),
        "properties": {
            "file_id": { "type": "string", "minLength": 1, "description": "The id a tool result in this chat gave for a GLB file" }
        },
        "required": ["file_id"],
        "additionalProperties": false
    })
}

/// `key` as a card shows it.
fn label(key: &str) -> String {
    let mut words = key.replace('_', " ");

    if let Some(first) = words.get_mut(..1) {
        first.make_ascii_uppercase();
    }

    words
}

/// What in `args` the tool or Meshy would refuse by `schema`, found before the user is asked.
fn refused_by(schema: &Value, args: &Map<String, Value>) -> Option<String> {
    let known = &schema["properties"];

    for (key, value) in args {
        if schema["additionalProperties"] == false && known.get(key).is_none() {
            return Some(format!("There is no argument `{key}`."));
        }

        if let Some(choices) = known[key]["enum"].as_array()
            && !choices.contains(value)
        {
            return Some(format!("`{key}` takes one of {}.", known[key]["enum"]));
        }
    }

    let missing = schema["required"]
        .as_array()?
        .iter()
        .filter_map(Value::as_str)
        .find(|key| !args.contains_key(*key))?;
    Some(format!("`{missing}` is missing."))
}

fn shown_value(value: &Value) -> String {
    match value {
        Value::String(text) => shown_text(text),
        Value::Bool(true) => "Yes".to_owned(),
        Value::Bool(false) => "No".to_owned(),
        Value::Array(items) => items.iter().map(shown_value).collect::<Vec<_>>().join(", "),
        other => other.to_string(),
    }
}

impl MeshyTool {
    fn files(&self) -> &'static [(&'static str, FileKind)] {
        file_arguments(self.inner.name())
    }

    /// Reads the files `args` names. Only files of this chat count, never a path or an address,
    /// so nothing else on the server can be sent.
    async fn read(&self, args: &Value) -> Result<Call, String> {
        let Value::Object(mut args) = args.clone() else {
            return Err("The arguments must be an object.".to_owned());
        };
        let name = match args.remove("name") {
            Some(Value::String(name)) if self.names_files() => Some(name),
            None => None,
            Some(_) => return Err("`name` is not taken here.".to_owned()),
        };

        if let Some(reason) = refused_by(&self.inner.parameters(), &args) {
            return Err(reason);
        }

        let other = args.get("model").and_then(Value::as_str);

        if other.is_some_and(|model| !model.starts_with("meshy:")) {
            return Err("`model` takes a Meshy model, such as meshy:latest.".to_owned());
        }

        let mut inputs = Vec::new();

        for (key, kind) in self.files() {
            let Some(value) = args.get_mut(*key) else {
                continue;
            };

            if let Value::Array(items) = value {
                for item in items {
                    *item = self.input(item, *kind, &mut inputs).await?;
                }
            } else {
                *value = self.input(value, *kind, &mut inputs).await?;
            }
        }

        Ok(Call { args, inputs, name })
    }

    /// Reads one file into `inputs` and gives the path that stands for it.
    async fn input(
        &self,
        named: &Value,
        kind: FileKind,
        inputs: &mut Vec<Input>,
    ) -> Result<Value, String> {
        let unread = |error: serde_json::Error| format!("Name the file by its id: {error}");
        let shared = &self.shared;
        let (extension, data, shown) = match kind {
            FileKind::Model => {
                let file: ModelFile = serde_json::from_value(named.clone()).map_err(unread)?;
                let loaded = kept(&shared.user, shared.chat, &file.file_id, MAX_FILE).await?;

                if !loaded.data.starts_with(b"glTF") {
                    return Err(format!("{} is not a GLB model.", loaded.name));
                }

                ("glb", loaded.data, loaded.name)
            }
            FileKind::Image => {
                let picture: Picture = serde_json::from_value(named.clone()).map_err(unread)?;
                let url = input::load(&shared.user, shared.chat, &shared.sent, &picture).await?;
                let (mime, data) = url
                    .strip_prefix("data:")
                    .and_then(|rest| rest.split_once(";base64,"))
                    .ok_or("The picture could not be read.")?;
                let extension = match mime {
                    "image/png" => "png",
                    "image/jpeg" => "jpg",
                    "image/webp" => "webp",
                    _ => return Err("Meshy takes PNG, JPEG and WebP pictures.".to_owned()),
                };
                let data = STANDARD
                    .decode(data)
                    .map_err(|error| format!("The picture could not be read: {error}"))?;
                (extension, data, "a picture".to_owned())
            }
        };
        let path = format!("input-{}.{extension}", inputs.len() + 1);
        inputs.push(Input {
            path: path.clone(),
            data,
            shown,
        });
        Ok(Value::String(path))
    }

    /// Whether a call can name what it makes.
    fn names_files(&self) -> bool {
        makes_files(self.inner.name()) && self.inner.name() != "analyze_printability_3d"
    }

    /// The card `call` waits on, or why it cannot run.
    async fn card(&self, action: &str, call: &Call) -> Result<Approval, String> {
        let files: Vec<&str> = self.files().iter().map(|(key, _)| *key).collect();
        let mut fields: Vec<ApprovalField> = call
            .args
            .iter()
            .filter(|(key, _)| !files.contains(&key.as_str()))
            .map(|(key, value)| field(&label(key), shown_value(value)))
            .collect();

        if !call.inputs.is_empty() {
            let names: Vec<&str> = call.inputs.iter().map(|file| file.shown.as_str()).collect();
            let sends = format!("{} from this chat", names.join(", "));
            fields.push(field("Sends", sends));
        }

        fields.push(field("Cost", self.cost(call).await?));
        Ok(Approval {
            app: "Meshy".to_owned(),
            action: action.to_owned(),
            fields,
            arguments: String::new(),
        })
    }

    /// What `call` costs, or why the account cannot pay for it.
    async fn cost(&self, call: &Call) -> Result<String, String> {
        let account = "on this server's Meshy account";
        let price = credits(self.inner.name(), &Value::Object(call.args.clone()));

        if price == Some(0) {
            return Ok("Free".to_owned());
        }

        if price.is_none() && self.inner.name() == "creative_lab_3d" {
            return Err("`stage` must be prototype or build.".to_owned());
        }

        // The registry leaves these calls to end by themselves.
        let balance = tokio::select! {
            biased;
            () = self.shared.stop.cancelled() => {
                return Err("The user stopped it before anything was sent.".to_owned());
            }
            balance = self.shared.client.meshy_get("openapi/v2/balance", &[]) => balance,
        };
        let left = match balance {
            Ok(balance) => balance["balance"].as_u64(),
            Err(error) if refusal(&error).is_some_and(|refused| refused.status == 401) => {
                return Err(explain(&error));
            }
            Err(error) => {
                log::warn!("could not read the Meshy balance: {error:#}");
                None
            }
        };

        match (price, left) {
            (Some(price), Some(left)) if left < price => Err(format!(
                "Meshy has {left} credits left and this needs {price}. Add credits at meshy.ai."
            )),
            (Some(price), Some(left)) => Ok(format!("About {price} of {left} credits, {account}")),
            (Some(price), None) => Ok(format!("About {price} credits, {account}")),
            (None, Some(left)) => Ok(format!(
                "Not known before it is made, of {left} credits {account}"
            )),
            (None, None) => Ok(format!("Not known before it is made, {account}")),
        }
    }

    /// Runs `call` in a folder of its own and keeps what it makes with the chat.
    async fn run(&self, ctx: &ToolContext<'_>, call: Call) -> Result<ToolResult> {
        let folder = tempfile::tempdir().context("making a folder for the call")?;
        let dir = folder.path().to_owned();

        for file in &call.inputs {
            tokio::fs::write(dir.join(&file.path), &file.data).await?;
        }

        let paid = pays(self.inner.name());
        let stop = if paid {
            &self.shared.stop
        } else {
            ctx.cancel_token()
        };
        let named = call.name.clone().or_else(|| {
            let prompt = call.args.get("prompt")?.as_str()?;
            Some(file_name(None, prompt))
        });
        let inner = ToolContext::new(ctx.tool_call_id, Value::Object(call.args), Some(&dir), stop);
        let result = self.inner.execute(inner).await?;

        if !result.is_success() || result.files().is_empty() {
            return Ok(result);
        }

        let name = named.unwrap_or_else(|| "3D model".to_owned());
        let output = self
            .keep(result.files(), &name)
            .await
            .with_context(|| format!("{} The file could not be kept", result.output()))?;
        let mut output = output;
        output["result"] = json!(result.output());
        Ok(ToolResult::success(ctx.tool_call_id, output.to_string()))
    }

    /// Keeps `files` with the chat; the value is the result the apps draw. They draw pictures,
    /// or one other file, so more than one is listed for the model to send.
    async fn keep(&self, files: &[PathBuf], name: &str) -> Result<Value> {
        let mut pictures = Vec::new();
        let mut others: Vec<Value> = Vec::new();

        for (index, path) in files.iter().enumerate() {
            let data = tokio::fs::read(path).await.context("reading the file")?;
            let extension = path
                .extension()
                .and_then(|extension| extension.to_str())
                .unwrap_or("bin");
            let mime = match extension {
                "glb" => GLB.to_owned(),
                other => mime_guess::from_ext(other)
                    .first_or_octet_stream()
                    .to_string(),
            };
            let place = match index {
                0 => String::new(),
                more => format!("-{}", more + 1),
            };
            let stem = name.strip_suffix(&format!(".{extension}")).unwrap_or(name);
            let name = format!("{stem}{place}.{extension}");
            let output = keep_file(&self.shared.user, self.shared.chat, &name, mime, data).await?;

            match output["images"].as_array() {
                Some(images) => pictures.extend(images.iter().cloned()),
                None => others.push(output["file"].clone()),
            }
        }

        // The model itself, which a scene can show, before other formats.
        others.sort_by_key(|file| file["mime"] != GLB);

        if others.is_empty() {
            let file = pictures.first().map(|picture| picture["file"].clone());
            return Ok(json!({ "action": "send_image", "images": pictures, "file": file }));
        }

        let more: Vec<Value> = pictures
            .into_iter()
            .map(|mut picture| picture["file"].take())
            .collect();
        let mut others = others.into_iter();
        let mut output = json!({ "action": "send_file", "file": others.next(), "caption": "" });
        let more: Vec<Value> = others.chain(more).collect();

        if !more.is_empty() {
            output["not_shown_yet"] = json!(more);
        }

        Ok(output)
    }
}

/// Meshy's clear no in `error`. After a server error it may have taken the request.
fn refusal(error: &anyhow::Error) -> Option<&MeshyError> {
    error
        .downcast_ref::<MeshyError>()
        .filter(|refused| refused.status < 500)
}

/// Why Meshy did not do it, for the model to correct or tell.
fn explain(error: &anyhow::Error) -> String {
    match refusal(error) {
        Some(MeshyError { status: 401, .. }) => {
            "Meshy refused this server's key. The owner can change it in Settings, under Models."
                .to_owned()
        }
        Some(MeshyError { status: 402, .. }) => format!(
            "The Meshy account has too few credits, or a plan without API access: {error:#}."
        ),
        _ => format!("{error:#}."),
    }
}

#[async_trait]
impl Tool for MeshyTool {
    fn name(&self) -> &str {
        self.inner.name()
    }

    fn description(&self) -> &str {
        self.inner.description()
    }

    /// The tool's own, with its file arguments taking files of the chat.
    fn parameters(&self) -> Value {
        let mut schema = self.inner.parameters();

        for (key, kind) in self.files() {
            let argument = &mut schema["properties"][*key];
            let list = argument["type"] == "array";
            let file = match kind {
                FileKind::Image => input::schema("A PNG, JPEG or WebP picture"),
                FileKind::Model => model_schema("The model."),
            };

            if list {
                argument["items"] = file;
                argument["description"] = json!("Pictures of this chat, the front view first");
            } else {
                *argument = file;
            }
        }

        if let Some(model) = schema["properties"].get_mut("model") {
            model["description"] = json!(
                "meshy: and a Meshy model, such as meshy:meshy-t2.5 for a clean low-poly mesh. Default meshy:latest"
            );
        }

        if self.names_files() {
            schema["properties"]["name"] = json!({ "type": "string", "maxLength": 100, "description": "A short name for the file it makes" });
        }

        schema
    }

    fn timeout_secs(&self) -> Option<u64> {
        self.inner.timeout_secs()
    }

    fn humanize(&self, args: &Value) -> String {
        match PAID.iter().find(|(name, _)| *name == self.inner.name()) {
            Some((_, action)) => format!("Asked to {action}"),
            None => self.inner.humanize(args),
        }
    }

    async fn execute(&self, ctx: ToolContext<'_>) -> anyhow::Result<ToolResult> {
        let id = ctx.tool_call_id;
        // Read before asking, so the user never allows a call that cannot run.
        let call = match self.read(&ctx.args).await {
            Ok(call) => call,
            Err(reason) => return Ok(ToolResult::failure(id, reason)),
        };
        let paid = PAID.iter().find(|(name, _)| *name == self.inner.name());
        let allowed = self
            .shared
            .approved
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take(id);

        if let Some((_, action)) = paid
            && !allowed
        {
            return Ok(match self.card(action, &call).await {
                Ok(approval) => ToolResult::interrupt(id, Arc::new(ApprovalPayload { approval })),
                Err(reason) => ToolResult::failure(id, reason),
            });
        }

        Ok(match self.run(&ctx, call).await {
            Ok(result) => result,
            Err(error) => ToolResult::failure(id, explain(&error)),
        })
    }
}

#[cfg(test)]
#[path = "../../tests/tools_meshy.rs"]
mod tests;
