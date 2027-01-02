//! Chats: listing, searching and deleting them, and what they hold.

use super::{Reply, chat_id, found};
use crate::{
    agent::steps::{self, Detail},
    api::router::{Cx, Sink},
    app::{
        display_model_id, openrouter_model,
        terminals::{ChatKey, Terminals},
    },
    apps::permissions::open_calls,
    protocol::{search::match_snippet, *},
    store::{DeletedTurn, FoundSession, Listing, TurnsToDelete},
};
use std::collections::HashSet;
use uuid::Uuid;

/// The longest model id a chat keeps, as the apps bound it.
const MAX_MODEL_ID_BYTES: usize = 200;
/// The longest unsent draft a chat keeps.
const MAX_CHAT_DRAFT_BYTES: usize = 256 * 1024;
/// Maximum ids accepted in one pinned-chat reorder call.
const MAX_PINNED_ORDER_IDS: usize = 500;

pub(super) async fn list_sessions(cx: Cx, _: ListSessions) -> Reply<Vec<Session>> {
    Ok(cx.user.sessions().await?)
}

pub(super) async fn list_chats(cx: Cx, _: ListChats) -> Reply<Vec<Session>> {
    Ok(cx.user.chats().await?)
}

pub(super) async fn get_session(
    cx: Cx,
    GetSession { id, slim }: GetSession,
) -> Reply<Vec<HistoryEntry>> {
    let messages = cx
        .user
        .session_messages(chat_id(&id)?)
        .await?
        .ok_or(ApiError::NotFound {})?;
    Ok(steps::history(&messages, Detail::from(slim)))
}

pub(super) async fn sync_session(cx: Cx, req: SyncSession) -> Reply<SessionPage> {
    if req.known.len() > 50 {
        return Err(ApiError::bad_request("Too many turn revisions"));
    }

    cx.user
        .sync_session(req)
        .await?
        .ok_or(ApiError::NotFound {})
}

pub(super) async fn get_session_images(
    cx: Cx,
    GetSessionImages { session_id }: GetSessionImages,
) -> Reply<Vec<SentImages>> {
    Ok(cx.user.session_pictures(chat_id(&session_id)?).await?)
}

pub(super) async fn get_session_files(
    cx: Cx,
    GetSessionFiles { session_id }: GetSessionFiles,
) -> Reply<Vec<SentFiles>> {
    Ok(cx.user.session_files(chat_id(&session_id)?).await?)
}

pub(super) async fn get_session_agents(
    cx: Cx,
    GetSessionAgents { session_id }: GetSessionAgents,
) -> Reply<Vec<TurnAgent>> {
    // No turn runs as an agent now, so the apps show none.
    if !cx.user.owns_session(chat_id(&session_id)?).await? {
        return Err(ApiError::NotFound {});
    }

    Ok(Vec::new())
}

pub(super) async fn get_tool_labels(
    cx: Cx,
    GetToolLabels { session_id }: GetToolLabels,
) -> Reply<Vec<ToolLabel>> {
    cx.user
        .tool_labels(session_id)
        .await?
        .ok_or(ApiError::NotFound {})
}

pub(super) async fn get_tool_arguments(
    cx: Cx,
    GetToolArguments { session_id, slim }: GetToolArguments,
) -> Reply<Vec<ToolArguments>> {
    let mut calls = cx
        .user
        .tool_arguments(session_id)
        .await?
        .ok_or(ApiError::NotFound {})?;

    if slim {
        for call in &mut calls {
            call.arguments = steps::brief_arguments(&call.arguments);
        }
    }

    Ok(calls)
}

pub(super) async fn get_tool_output(
    cx: Cx,
    GetToolOutput { message_id }: GetToolOutput,
) -> Reply<ToolOutput> {
    let output = cx
        .user
        .tool_output(message_id)
        .await?
        .ok_or(ApiError::NotFound {})?;
    Ok(ToolOutput { output })
}

/// How full the context of one of the caller's chats is.
pub(super) async fn get_context_usage(
    cx: Cx,
    GetContextUsage { session_id }: GetContextUsage,
) -> Reply<ContextUsage> {
    cx.app
        .context_usage(&cx.user, session_id)
        .await?
        .ok_or(ApiError::NotFound {})
}

pub(super) async fn get_session_memories(
    cx: Cx,
    GetSessionMemories { session_id }: GetSessionMemories,
) -> Reply<Vec<TurnMemories>> {
    cx.user
        .session_memories(session_id)
        .await?
        .ok_or(ApiError::NotFound {})
}

pub(super) async fn get_session_sources(
    cx: Cx,
    GetSessionSources { session_id }: GetSessionSources,
) -> Reply<Vec<TurnSources>> {
    cx.user
        .session_sources(session_id)
        .await?
        .ok_or(ApiError::NotFound {})
}

pub(super) async fn get_route(cx: Cx, GetRoute { call_id }: GetRoute) -> Reply<RouteCardV1> {
    get_route_card(cx, GetRouteCard { call_id })
        .await
        .map(RouteCardV1::from)
}

pub(super) async fn get_route_card(
    cx: Cx,
    GetRouteCard { call_id }: GetRouteCard,
) -> Reply<RouteCard> {
    cx.user
        .route_card(&call_id)
        .await?
        .ok_or(ApiError::NotFound {})
}

pub(super) async fn get_shown_card(
    cx: Cx,
    GetShownCard { call_id }: GetShownCard,
) -> Reply<ShownCard> {
    cx.user
        .shown_card(&call_id)
        .await?
        .ok_or(ApiError::NotFound {})
}

pub(super) async fn get_file(cx: Cx, GetFile { id, offset }: GetFile) -> Reply<FilePart> {
    cx.user
        .file_part(&id, offset, FILE_PART)
        .await?
        .ok_or(ApiError::NotFound {})
}

const THUMB_MAX_SIDE_PX: u32 = 480;
const THUMB_PASSTHROUGH_MAX_BYTES: usize = 120_000;
const THUMB_MAX_SOURCE_BYTES: u64 = 80 * 1024 * 1024;
const THUMB_MAX_DECODE_ALLOC_BYTES: u64 = 256 * 1024 * 1024;
const THUMB_CACHE_MAX_ENTRIES: usize = 256;

static PICTURE_THUMB_CACHE: std::sync::LazyLock<
    std::sync::Mutex<std::collections::VecDeque<(String, PictureThumb)>>,
> = std::sync::LazyLock::new(|| std::sync::Mutex::new(std::collections::VecDeque::new()));

fn cached_server_thumb(id: &str) -> Option<PictureThumb> {
    let mut cache = PICTURE_THUMB_CACHE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let pos = cache.iter().position(|(key, _)| key == id)?;
    let (key, thumb) = cache.remove(pos)?;
    cache.push_back((key, thumb.clone()));
    Some(thumb)
}

fn store_server_thumb(id: String, thumb: PictureThumb) {
    let mut cache = PICTURE_THUMB_CACHE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(pos) = cache.iter().position(|(key, _)| key == &id) {
        cache.remove(pos);
    }
    while cache.len() >= THUMB_CACHE_MAX_ENTRIES {
        cache.pop_front();
    }
    cache.push_back((id, thumb));
}

pub(super) async fn get_picture_thumb(
    cx: Cx,
    GetPictureThumb { id }: GetPictureThumb,
) -> Reply<PictureThumb> {
    let (mime, size) = cx
        .user
        .readable_file_meta(&id)
        .await?
        .ok_or(ApiError::NotFound {})?;

    if !matches!(
        mime.as_str(),
        "image/jpeg" | "image/png" | "image/webp" | "image/gif"
    ) || size == 0
        || size > THUMB_MAX_SOURCE_BYTES
    {
        return Err(ApiError::bad_request("picture cannot be thumbnailed"));
    }

    if let Some(cached) = cached_server_thumb(&id) {
        return Ok(cached);
    }

    let part = cx
        .user
        .file_part(&id, 0, THUMB_MAX_SOURCE_BYTES)
        .await?
        .ok_or(ApiError::NotFound {})?;
    if u64::try_from(part.data.len()).unwrap_or(u64::MAX) < part.size {
        return Err(ApiError::bad_request("picture exceeds thumbnail limit"));
    }

    let bytes = part.data;
    let thumb = crate::agent::images::run_image_work(move || encode_server_thumb(&mime, bytes))
        .await
        .map_err(anyhow::Error::from)?
        .ok_or_else(|| ApiError::bad_request("picture cannot be decoded for thumbnail"))?;

    store_server_thumb(id, thumb.clone());
    Ok(thumb)
}

pub(super) async fn get_session_image_edits(
    cx: Cx,
    GetSessionImageEdits { session_id }: GetSessionImageEdits,
) -> Reply<Vec<StudioImageEdit>> {
    Ok(cx.user.studio_image_edits(session_id).await?)
}

fn encode_server_thumb(mime: &str, bytes: Vec<u8>) -> Option<PictureThumb> {
    use image::{
        DynamicImage, ImageDecoder, ImageReader, Limits, imageops::FilterType,
        metadata::Orientation,
    };
    use std::io::Cursor;

    let mut reader = ImageReader::new(Cursor::new(&bytes))
        .with_guessed_format()
        .ok()?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(crate::agent::images::MAX_IMAGE_SIDE);
    limits.max_image_height = Some(crate::agent::images::MAX_IMAGE_SIDE);
    limits.max_alloc = Some(THUMB_MAX_DECODE_ALLOC_BYTES);
    reader.limits(limits);

    let mut decoder = reader.into_decoder().ok()?;
    let (width, height) = decoder.dimensions();
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);

    if width <= THUMB_MAX_SIDE_PX
        && height <= THUMB_MAX_SIDE_PX
        && bytes.len() <= THUMB_PASSTHROUGH_MAX_BYTES
        && orientation == Orientation::NoTransforms
    {
        drop(decoder);
        return Some(PictureThumb {
            data: bytes,
            mime: mime.to_owned(),
        });
    }

    let icc = decoder.icc_profile().ok().flatten();
    let mut decoded = DynamicImage::from_decoder(decoder).ok()?;
    decoded.apply_orientation(orientation);

    let resized = if decoded.width() > THUMB_MAX_SIDE_PX || decoded.height() > THUMB_MAX_SIDE_PX {
        decoded.resize(THUMB_MAX_SIDE_PX, THUMB_MAX_SIDE_PX, FilterType::Triangle)
    } else {
        decoded
    };
    let rgb = DynamicImage::ImageRgb8(crate::apps::kept::opaque(resized));
    let jpeg =
        crate::apps::kept::jpeg(&rgb, icc).or_else(|| crate::apps::kept::jpeg(&rgb, None))?;

    Some(PictureThumb {
        data: jpeg,
        mime: "image/jpeg".to_owned(),
    })
}

/// Sessions the database may hand over for a search, before tool-only matches are dropped.
const SEARCH_CANDIDATES: i64 = 100;
/// Sessions a search returns.
const SEARCH_RESULTS: usize = 30;
pub(super) async fn search_sessions(
    cx: Cx,
    SearchSessions { query }: SearchSessions,
) -> Reply<Vec<SessionMatch>> {
    search(&cx, &query, Listing::All).await
}

/// `search_sessions` without the alerts the user has not replied to.
pub(super) async fn search_chats(
    cx: Cx,
    SearchChats { query }: SearchChats,
) -> Reply<Vec<SessionMatch>> {
    search(&cx, &query, Listing::Chats).await
}

async fn search(cx: &Cx, query: &str, listing: Listing) -> Reply<Vec<SessionMatch>> {
    let query = query.trim();

    if query.chars().count() < 2 {
        return Ok(Vec::new());
    }

    if query.len() > 200 {
        return Err(ApiError::bad_request("search is at most 200 bytes"));
    }

    let found = match listing {
        Listing::All => cx.user.search_sessions(query, SEARCH_CANDIDATES).await?,
        Listing::Chats => cx.user.search_chats(query, SEARCH_CANDIDATES).await?,
    };
    Ok(found
        .into_iter()
        .filter_map(|found| session_match(found, query))
        .take(SEARCH_RESULTS)
        .collect())
}

/// Excerpts covering every search term in the matching chat.
fn session_match(found: FoundSession, query: &str) -> Option<SessionMatch> {
    Some(SessionMatch {
        snippet: {
            let mut snippets = Vec::new();
            for term in query.split_whitespace() {
                let snippet = match_snippet(&found.text, term)?;
                if !snippets.contains(&snippet) {
                    snippets.push(snippet);
                }
            }
            snippets.join(" · ")
        },
        session: found.session,
        from_user: found.from_user,
    })
}

pub(super) async fn rename_session(
    cx: Cx,
    RenameSession { id, title }: RenameSession,
) -> Reply<()> {
    if title.is_empty() {
        return Err(ApiError::bad_request("title required"));
    }

    found(cx.user.rename_session(chat_id(&id)?, &title).await?)
}

pub(super) async fn delete_session(cx: Cx, DeleteSession { id }: DeleteSession) -> Reply<()> {
    let id = chat_id(&id)?;
    let deleted = cx.user.delete_session(id).await?;
    drop_cards(&cx, [id]);
    found(deleted)
}

pub(super) async fn delete_sessions(cx: Cx, DeleteSessions { ids }: DeleteSessions) -> Reply<u64> {
    if ids.len() > 200 {
        return Err(ApiError::bad_request("at most 200 sessions at once"));
    }

    let ids: Vec<Uuid> = ids.iter().filter_map(|id| chat_id(id).ok()).collect();
    let deleted = cx.user.delete_sessions(&ids).await?;
    drop_cards(&cx, ids);
    Ok(deleted)
}

/// Lets the command sessions of `chats` stop, whose cards are gone.
fn drop_cards(cx: &Cx, chats: impl IntoIterator<Item = Uuid>) {
    for chat in chats {
        cx.app.terminals().release(&ChatKey {
            user: cx.user.id().to_owned(),
            chat,
        });
    }
}

pub(super) async fn existing_sessions(
    cx: Cx,
    ExistingSessions { ids }: ExistingSessions,
) -> Reply<Vec<String>> {
    if ids.len() > 1000 {
        return Err(ApiError::bad_request("at most 1000 sessions at once"));
    }

    let parsed: Vec<Uuid> = ids.iter().filter_map(|id| chat_id(id).ok()).collect();
    let existing: HashSet<Uuid> = (cx.user.existing_sessions(&parsed).await?)
        .into_iter()
        .collect();
    // Answered in the caller's own spelling of each id.
    Ok(ids
        .into_iter()
        .filter(|id| chat_id(id).is_ok_and(|id| existing.contains(&id)))
        .collect())
}

pub(super) async fn delete_turn(
    cx: Cx,
    DeleteTurn {
        session_id,
        timestamp,
    }: DeleteTurn,
) -> Reply<()> {
    delete_turns(&cx, &session_id, timestamp, TurnsToDelete::One).await
}

pub(super) async fn delete_turns_from(
    cx: Cx,
    DeleteTurnsFrom {
        session_id,
        timestamp,
    }: DeleteTurnsFrom,
) -> Reply<()> {
    delete_turns(&cx, &session_id, timestamp, TurnsToDelete::Onward).await
}

async fn delete_turns(
    cx: &Cx,
    session_id: &str,
    timestamp: i64,
    turns: TurnsToDelete,
) -> Reply<()> {
    let chat = chat_id(session_id)?;

    match cx.user.delete_turn(chat, timestamp, turns).await? {
        DeletedTurn::Deleted => {
            // The turn can have taken the card that waited with it.
            if let Ok(context) = cx.user.context(chat).await
                && context.is_none_or(|context| open_calls(&context.conversation).is_empty())
            {
                drop_cards(cx, [chat]);
            }

            Ok(())
        }
        DeletedTurn::NotFound => Err(ApiError::NotFound {}),
        DeletedTurn::Busy => Err(ApiError::Conflict {
            message: "the chat has a run in progress".into(),
        }),
        DeletedTurn::Copied => Err(ApiError::Conflict {
            message: "this message came with a shared chat: you can delete it, but not edit it or \
                      send it again"
                .into(),
        }),
    }
}

pub(super) async fn pin_session(cx: Cx, PinSession { id, pinned }: PinSession) -> Reply<()> {
    found(cx.user.pin_session(chat_id(&id)?, pinned).await?)
}

pub(super) async fn reorder_pinned_sessions(
    cx: Cx,
    ReorderPinnedSessions { ids }: ReorderPinnedSessions,
) -> Reply<()> {
    if ids.len() > MAX_PINNED_ORDER_IDS {
        return Err(ApiError::bad_request(format!(
            "at most {MAX_PINNED_ORDER_IDS} pinned chats can be reordered at once"
        )));
    }

    cx.user.reorder_pinned_sessions(&ids).await?;
    Ok(())
}

pub(super) async fn get_chat_pick(cx: Cx, GetChatPick { chat }: GetChatPick) -> Reply<ChatPick> {
    cx.user.chat_pick(chat).await?.ok_or(ApiError::NotFound {})
}

pub(super) async fn set_chat_pick(cx: Cx, SetChatPick { chat, pick }: SetChatPick) -> Reply<()> {
    if pick
        .model
        .as_ref()
        .is_some_and(|model| model.len() > MAX_MODEL_ID_BYTES)
    {
        return Err(ApiError::bad_request(format!(
            "a model id is at most {MAX_MODEL_ID_BYTES} bytes"
        )));
    }

    let model = pick.model.as_deref().map(openrouter_model).transpose()?;
    let pick = ChatPick {
        model: model.as_ref().map(display_model_id),
        ..pick
    };
    found(cx.user.set_chat_pick(chat, &pick).await?)
}

pub(super) async fn get_chat_draft(cx: Cx, GetChatDraft { chat }: GetChatDraft) -> Reply<String> {
    cx.user.chat_draft(chat).await?.ok_or(ApiError::NotFound {})
}

pub(super) async fn set_chat_draft(
    cx: Cx,
    SetChatDraft { chat, draft }: SetChatDraft,
) -> Reply<()> {
    if draft.len() > MAX_CHAT_DRAFT_BYTES {
        return Err(ApiError::bad_request(format!(
            "a draft is at most {MAX_CHAT_DRAFT_BYTES} bytes"
        )));
    }

    found(cx.user.set_chat_draft(chat, &draft).await?)
}

pub(super) async fn archive_session(
    cx: Cx,
    ArchiveSession { id, archived }: ArchiveSession,
) -> Reply<()> {
    found(cx.user.archive_session(id, archived).await?)
}

pub(super) async fn list_highlights(cx: Cx, _: ListHighlights) -> Reply<Vec<Highlight>> {
    Ok(cx.user.highlights().await?)
}

pub(super) async fn add_highlight(cx: Cx, new: AddHighlight) -> Reply<Highlight> {
    if new.text.trim().is_empty() {
        return Err(ApiError::bad_request("a highlight needs text"));
    }

    cx.user
        .add_highlight(&new)
        .await?
        .ok_or(ApiError::NotFound {})
}

pub(super) async fn remove_highlight(cx: Cx, RemoveHighlight { id }: RemoveHighlight) -> Reply<()> {
    Ok(cx.user.remove_highlight(id).await?)
}

pub(super) async fn read_session(cx: Cx, ReadSession { id }: ReadSession) -> Reply<()> {
    found(cx.user.read_session(id).await?)
}

pub(super) async fn unread_session(cx: Cx, UnreadSession { id }: UnreadSession) -> Reply<()> {
    found(cx.user.unread_session(id).await?)
}

/// Says which commands of the chat still run, now and on each change, until
/// the app stops reading.
pub(super) async fn watch_commands(
    cx: Cx,
    WatchCommands { session_id }: WatchCommands,
    sink: Sink<RunningCommands>,
) -> Reply<()> {
    let owner = ChatKey {
        user: cx.user.id().to_owned(),
        chat: session_id,
    };
    let mut running = cx.app.terminals().watch_running();
    let mut sent = None;

    loop {
        let commands = Terminals::running_in(&running.borrow_and_update(), &owner);

        if sent.as_ref() != Some(&commands) {
            sink.send(&RunningCommands {
                commands: commands.clone(),
            })
            .await?;
            sent = Some(commands);
        }

        tokio::select! {
            _ = sink.closed() => return Ok(()),
            changed = running.changed() => {
                if changed.is_err() {
                    return Ok(());
                }
            }
        }
    }
}
