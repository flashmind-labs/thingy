//! The document library's tools: index a file or notes, search them, read a
//! page and forget a document.

use crate::tools::{
    Devices, SendFileTool,
    files::file::{Source, source},
    files::read_file::shown_text,
    files::{MAX_FILE, clean_name},
};
use crate::{
    account::user::User, agent::images::Describer, apps::permissions::Approved,
    documents::pdf_part, protocol::Upload,
};
use anyhow::Context;
use async_trait::async_trait;
use flashmind::types::{
    ToolRegistry,
    tool::{Tool, ToolContext, ToolResult},
};
use serde_json::{Value, json};
use std::sync::Arc;
use uuid::Uuid;

pub(crate) const INDEX: &str = "document_index";
pub(crate) const SEARCH: &str = "document_search";
pub(crate) const READ: &str = "document_read";
pub(crate) const FORGET: &str = "document_forget";

/// Results a search returns unless asked for more, and the most it does.
const RESULTS: i64 = 5;
const MOST_RESULTS: i64 = 20;
/// The most of each found page a search shows, in characters.
const SNIPPET: usize = 600;

/// What the tools share.
struct Library {
    user: Arc<User>,
    chat: Uuid,
    /// The files of the turn's message, which the chat keeps only after it.
    attached: Vec<Upload>,
    /// Gets a file from wherever `document_index` points.
    files: SendFileTool,
    /// Reads scanned pages for an embedding model that takes text only.
    reader: Option<Describer>,
}

/// One of the library's tools.
#[derive(Clone, Copy)]
enum Action {
    Index,
    Search,
    Read,
    Forget,
}

struct DocumentTool {
    library: Arc<Library>,
    action: Action,
}

pub(crate) fn register(
    registry: &mut ToolRegistry,
    user: &Arc<User>,
    chat: Uuid,
    devices: Arc<Devices>,
    reader: Option<Describer>,
    attached: Vec<Upload>,
) {
    let library = Arc::new(Library {
        user: user.clone(),
        chat,
        attached,
        files: SendFileTool::new(user.clone(), chat, devices, Approved::default(), false),
        reader,
    });

    for action in [Action::Index, Action::Search, Action::Read, Action::Forget] {
        registry.register(Arc::new(DocumentTool {
            library: library.clone(),
            action,
        }));
    }
}

#[async_trait]
impl Tool for DocumentTool {
    fn name(&self) -> &str {
        match self.action {
            Action::Index => INDEX,
            Action::Search => SEARCH,
            Action::Read => READ,
            Action::Forget => FORGET,
        }
    }

    fn description(&self) -> &str {
        match self.action {
            Action::Index => {
                "Keep a PDF, a text file or your own notes in the user's document library, \
                 searchable by meaning in any later chat. Give `source` or `text`, not both."
            }
            Action::Search => {
                "Find the pages of the user's indexed documents that answer a question. With no \
                 `query`, list the documents."
            }
            Action::Read => "Read one page of an indexed document.",
            Action::Forget => "Delete a document from the library, when the user asks.",
        }
    }

    fn parameters(&self) -> Value {
        let (properties, required) = match self.action {
            Action::Index => (
                json!({
                    "source": {
                        "type": "object",
                        "description": "The file: exactly one of attached, file_id, path, url, or email_id with blob_id.",
                        "properties": {
                            "attached": { "type": "string", "description": "Name of a file the user sent with a message in this chat" },
                            "file_id": { "type": "string", "description": "Id of a file a tool result kept in this chat" },
                            "path": { "type": "string", "description": "Path of a file on a device" },
                            "device": { "type": "string", "description": "The device path is on. Default the server" },
                            "url": { "type": "string", "description": "http or https URL" },
                            "email_id": { "type": "string", "description": "Fastmail email id" },
                            "blob_id": { "type": "string", "description": "The Fastmail attachment's blobId" },
                            "account": { "type": "string", "description": "The Fastmail account" }
                        },
                        "additionalProperties": false
                    },
                    "text": { "type": "string", "description": "Text to keep, instead of a file" },
                    "name": { "type": "string", "maxLength": 120, "description": "A title that says what it is; required with `text`" }
                }),
                json!([]),
            ),
            Action::Search => (
                json!({
                    "query": { "type": "string", "maxLength": 2000 },
                    "document_id": { "type": "string", "description": "Search only this document" },
                    "limit": { "type": "integer", "minimum": 1, "maximum": MOST_RESULTS }
                }),
                json!([]),
            ),
            Action::Read => (
                json!({
                    "document_id": { "type": "string" },
                    "page": { "type": "integer", "minimum": 1 },
                    "as_pdf": { "type": "boolean", "description": "See the page itself, for tables, charts or layout" }
                }),
                json!(["document_id", "page"]),
            ),
            Action::Forget => (
                json!({ "document_id": { "type": "string" } }),
                json!(["document_id"]),
            ),
        };

        json!({
            "type": "object",
            "properties": properties,
            "required": required,
            "additionalProperties": false
        })
    }

    fn concurrent(&self) -> bool {
        matches!(self.action, Action::Search | Action::Read)
    }

    /// Indexing embeds every page, which takes as long as the document is.
    fn timeout_secs(&self) -> Option<u64> {
        None
    }

    fn humanize(&self, args: &Value) -> String {
        match self.action {
            Action::Index => match text(args, "name") {
                Some(name) => format!("Indexing {name}"),
                None => "Indexing a document".to_owned(),
            },
            Action::Search => "Searching your documents".to_owned(),
            Action::Read => "Reading a page".to_owned(),
            Action::Forget => "Forgetting a document".to_owned(),
        }
    }

    async fn execute(&self, ctx: ToolContext<'_>) -> anyhow::Result<ToolResult> {
        let id = ctx.tool_call_id;
        let done = match self.action {
            Action::Index => self.library.index(&ctx).await,
            Action::Search => self.library.search(&ctx).await,
            Action::Read => self.library.read(&ctx).await,
            Action::Forget => self.library.forget(&ctx).await,
        };

        // The model can put each of these right, so it reads why.
        Ok(done.unwrap_or_else(|error| ToolResult::failure(id, format!("{error:#}"))))
    }
}

impl Library {
    async fn index(&self, ctx: &ToolContext<'_>) -> anyhow::Result<ToolResult> {
        let id = ctx.tool_call_id;
        let given_name = text(&ctx.args, "name");
        let (name, data) = match (text(&ctx.args, "text"), ctx.args.get("source")) {
            (Some(notes), None) => {
                let Some(name) = given_name else {
                    return Ok(ToolResult::failure(id, "Give `name` with `text`."));
                };
                (name.to_owned(), notes.as_bytes().to_vec())
            }
            (None, Some(source)) if text(source, "attached").is_some() => {
                let attached = text(source, "attached").unwrap_or_default();
                let data = self.attached(attached).await?;
                (given_name.unwrap_or(attached).to_owned(), data)
            }
            (None, Some(_)) => {
                let source: Source<'_> = source(&ctx.args).map_err(anyhow::Error::msg)?;
                let loaded = self
                    .files
                    .load(ctx, source, MAX_FILE)
                    .await
                    .map_err(anyhow::Error::msg)?;
                let name = given_name.map_or_else(|| loaded.name.clone(), str::to_owned);
                (name, loaded.data)
            }
            _ => return Ok(ToolResult::failure(id, "Give one of `source` and `text`.")),
        };
        let name = clean_name(&name);
        let indexed = self
            .user
            .index_document(&name, data, self.reader.as_ref())
            .await?;
        let mut output = format!(
            "Indexed {name} as document {} ({} pages).",
            indexed.id, indexed.pages
        );

        if indexed.unread > 0 {
            output.push_str(&format!(
                " {} pages could not be embedded yet, so this search may miss them; \
                 searching tries them again.",
                indexed.unread
            ));
        }

        Ok(ToolResult::success(id, output))
    }

    /// The bytes of the file `name` the user sent, with this message or an earlier one.
    async fn attached(&self, name: &str) -> anyhow::Result<Vec<u8>> {
        if let Some(file) = self.attached.iter().find(|file| file.name == name) {
            return Ok(file.data.clone());
        }

        self.user
            .attached_data(self.chat, name)
            .await?
            .with_context(|| format!("The user sent no file named {name} in this chat."))
    }

    async fn search(&self, ctx: &ToolContext<'_>) -> anyhow::Result<ToolResult> {
        let id = ctx.tool_call_id;
        let Some(query) = text(&ctx.args, "query") else {
            let lines: Vec<String> = self
                .user
                .documents()
                .await?
                .into_iter()
                .map(|d| {
                    format!(
                        "- {} {} ({} pages, added {})",
                        d.id, d.name, d.pages, d.created_at
                    )
                })
                .collect();
            let output = match lines.is_empty() {
                true => "No documents are indexed.".to_owned(),
                false => lines.join("\n"),
            };
            return Ok(ToolResult::success(id, output));
        };
        let limit = ctx
            .args
            .get("limit")
            .and_then(Value::as_i64)
            .unwrap_or(RESULTS)
            .clamp(1, MOST_RESULTS);
        let found = self
            .user
            .search_documents(
                query,
                text(&ctx.args, "document_id"),
                limit,
                self.reader.as_ref(),
            )
            .await?;
        let pages: Vec<String> = found
            .into_iter()
            .map(|page| {
                let start: String = page.text.chars().take(SNIPPET).collect();
                let start = match start.is_empty() {
                    true => "(a scanned page: read it to see it)".to_owned(),
                    false => start,
                };
                format!(
                    "## {}, page {} (document {})\n{start}",
                    page.name, page.page, page.document
                )
            })
            .collect();
        let output = match pages.is_empty() {
            true => "Nothing found: no documents are indexed there.".to_owned(),
            false => pages.join("\n\n"),
        };

        Ok(ToolResult::success(id, output))
    }

    async fn read(&self, ctx: &ToolContext<'_>) -> anyhow::Result<ToolResult> {
        let id = ctx.tool_call_id;
        let number = ctx
            .args
            .get("page")
            .and_then(Value::as_i64)
            .and_then(|page| i32::try_from(page).ok());
        let (Some(document), Some(number)) = (text(&ctx.args, "document_id"), number) else {
            return Ok(ToolResult::failure(id, "Give `document_id` and `page`."));
        };
        let Some(page) = self.user.document_page(document, number).await? else {
            return Ok(ToolResult::failure(id, "There is no such page."));
        };
        let as_pdf = ctx.args.get("as_pdf").and_then(Value::as_bool) == Some(true);
        let is_pdf = page.mime == "application/pdf";

        if is_pdf && (as_pdf || page.text.is_empty()) {
            let data = self.user.document_pdf_page(document, number).await?;
            let shown = format!("{}, page {number}, attached.", page.name);
            return Ok(ToolResult::success(id, shown).with_parts(vec![pdf_part(&page.name, data)]));
        }

        Ok(ToolResult::success(id, shown_text(&page.text)))
    }

    async fn forget(&self, ctx: &ToolContext<'_>) -> anyhow::Result<ToolResult> {
        let id = ctx.tool_call_id;
        let Some(document) = text(&ctx.args, "document_id") else {
            return Ok(ToolResult::failure(id, "Give `document_id`."));
        };

        Ok(match self.user.forget_document(document).await? {
            true => ToolResult::success(id, "Forgotten."),
            false => ToolResult::failure(id, "There is no such document."),
        })
    }
}

/// The string argument `key`, when it has any text.
fn text<'a>(args: &'a Value, key: &str) -> Option<&'a str> {
    args.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
}
