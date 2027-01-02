//! The user's sessions: listing, renaming, sharing, messages and turns.

use super::User;
use crate::{
    agent::{images::Picture, steps::Detail},
    app::UserNotice,
    protocol::{
        AddHighlight, ChatInfo, ChatPick, FilePart, FileRef, Highlight, ImageRef, RouteCard, Run,
        SentFiles, SentImages, Session, SessionPage, ShownCard, SyncSession, ToolArguments,
        ToolLabel, TurnMemories, TurnSources, UpdatePage, Upload, WebSource,
    },
    store::{
        AlertRow, ChatMessageHit, ChatSearchFilter, DeletedTurn, FinishedTurn, FoundSession,
        Listing, NewAttachment, NewFile, NewPicture, PicturesOf, RunStatus, SavedTurn,
        StoredContext, StoredMessage, TurnRecord, TurnsToDelete,
    },
};
use anyhow::Result;
use tokio::sync::watch;
use uuid::Uuid;

impl User {
    /// The user's sessions, pinned first, then newest first.
    pub async fn sessions(&self) -> Result<Vec<Session>> {
        self.store.sessions(&self.key).await
    }

    /// The user's sessions that are chats: alerts not replied to are left out.
    pub async fn chats(&self) -> Result<Vec<Session>> {
        self.store.chats(&self.key).await
    }

    /// Up to `limit` sessions with a message that holds `query`, ignoring case.
    pub async fn search_sessions(&self, query: &str, limit: i64) -> Result<Vec<FoundSession>> {
        self.store
            .search_sessions(&self.key, query, limit, Listing::All)
            .await
    }

    /// As `search_sessions`, leaving out alerts not replied to.
    pub async fn search_chats(&self, query: &str, limit: i64) -> Result<Vec<FoundSession>> {
        self.store
            .search_sessions(&self.key, query, limit, Listing::Chats)
            .await
    }

    /// Searches across all of the user's chats, including tool outputs, newest matches first.
    pub async fn search_chat_messages(
        &self,
        query: &str,
        filter: &ChatSearchFilter,
        limit: i64,
    ) -> Result<Vec<ChatMessageHit>> {
        self.store
            .search_chat_messages(&self.key, query, filter, limit)
            .await
    }

    /// The user's alerts, newest first.
    pub async fn alerts(&self) -> Result<Vec<AlertRow>> {
        self.store.alerts(&self.key).await
    }

    /// Makes session `chat` an alert that says `text`, and tells the apps.
    pub(crate) async fn add_alert(&self, chat: Uuid, source: &str, text: &str) -> Result<()> {
        self.store.add_alert(&self.key, chat, source, text).await?;
        self.changed("");
        Ok(())
    }

    /// Makes `chat` new again when it is an alert, saying `text`, and tells the apps.
    pub(crate) async fn renew_alert(&self, chat: Uuid, text: &str) -> Result<()> {
        self.store.renew_alert(&self.key, chat, text).await?;
        self.changed("");
        Ok(())
    }

    pub async fn read_alerts(&self, ids: &[Uuid]) -> Result<()> {
        self.store.read_alerts(&self.key, ids).await?;
        // Other devices' badges follow.
        self.changed("");
        Ok(())
    }

    pub async fn dismiss_alerts(&self, ids: &[Uuid]) -> Result<()> {
        self.store.dismiss_alerts(&self.key, ids).await?;
        self.changed("");
        Ok(())
    }

    /// Renames a session; `false` when the user has no such session.
    pub async fn rename_session(&self, session_id: Uuid, title: &str) -> Result<bool> {
        let renamed = self
            .store
            .rename_session(&self.key, session_id, title)
            .await?;
        self.changed("");
        Ok(renamed)
    }

    /// Deletes a session with its runs; `false` when the user has no such session.
    pub async fn delete_session(&self, session_id: Uuid) -> Result<bool> {
        let deleted = self.store.delete_session(&self.key, session_id).await?;
        if deleted {
            self.forget_external_chat_sessions(&[session_id]).await;
        }
        self.changed("");
        Ok(deleted)
    }

    /// Deletes sessions with their runs and returns how many existed.
    pub async fn delete_sessions(&self, ids: &[Uuid]) -> Result<u64> {
        let deleted = self.store.delete_sessions(&self.key, ids).await?;
        if deleted > 0 {
            self.forget_external_chat_sessions(ids).await;
        }
        self.changed("");
        Ok(deleted)
    }

    /// Removes the turn whose user message was sent at `timestamp` (ms), or it and those after.
    pub async fn delete_turn(
        &self,
        session_id: Uuid,
        timestamp: i64,
        which: TurnsToDelete,
    ) -> Result<DeletedTurn> {
        let deleted = self
            .store
            .delete_turn(&self.key, session_id, timestamp, which)
            .await?;
        if deleted == DeletedTurn::Deleted {
            self.changed(&session_id.to_string());
        }

        Ok(deleted)
    }

    /// The ones of `ids` the user still has.
    pub async fn existing_sessions(&self, ids: &[Uuid]) -> Result<Vec<Uuid>> {
        self.store.existing_sessions(&self.key, ids).await
    }

    /// Pins or unpins a session; `false` when the user has no such session.
    pub async fn pin_session(&self, session_id: Uuid, pinned: bool) -> Result<bool> {
        let pinned = self
            .store
            .pin_session(&self.key, session_id, pinned)
            .await?;
        self.changed("");
        Ok(pinned)
    }

    /// Sets the order of the user's pinned sessions.
    pub async fn reorder_pinned_sessions(&self, ids: &[Uuid]) -> Result<()> {
        self.store.reorder_pinned_sessions(&self.key, ids).await?;
        self.changed("");
        Ok(())
    }

    /// What the user picked for a chat; `None` when they have no such chat.
    pub async fn chat_pick(&self, chat: Uuid) -> Result<Option<ChatPick>> {
        self.store.chat_pick(&self.key, chat).await
    }

    /// Keeps what the user picked for a chat; `false` when they have no such chat.
    pub async fn set_chat_pick(&self, chat: Uuid, pick: &ChatPick) -> Result<bool> {
        self.store.set_chat_pick(&self.key, chat, pick).await
    }

    /// The unsent draft the user keeps in a chat; `None` when they have no such chat.
    pub async fn chat_draft(&self, chat: Uuid) -> Result<Option<String>> {
        self.store.chat_draft(&self.key, chat).await
    }

    /// Keeps the unsent draft for a chat; `false` when they have no such chat.
    pub async fn set_chat_draft(&self, chat: Uuid, draft: &str) -> Result<bool> {
        self.store.set_chat_draft(&self.key, chat, draft).await
    }

    /// Archives a chat or restores it; `false` when the user has no such chat.
    pub async fn archive_session(&self, session_id: Uuid, archived: bool) -> Result<bool> {
        let found = self
            .store
            .archive_session(&self.key, session_id, archived)
            .await?;
        self.changed("");
        Ok(found)
    }

    /// What the user marked in their chats, newest first.
    pub async fn highlights(&self) -> Result<Vec<Highlight>> {
        self.store.highlights(&self.key).await
    }

    /// Marks words of a chat; `None` when the user has no such chat or message.
    pub async fn add_highlight(&self, new: &AddHighlight) -> Result<Option<Highlight>> {
        self.store.add_highlight(&self.key, new).await
    }

    pub async fn remove_highlight(&self, id: Uuid) -> Result<()> {
        self.store.remove_highlight(&self.key, id).await
    }

    /// Marks a chat read; `false` when the user has no such chat.
    pub async fn read_session(&self, session_id: Uuid) -> Result<bool> {
        let found = self.store.read_session(&self.key, session_id).await?;
        self.changed("");
        Ok(found)
    }

    /// Marks a chat unread; `false` when the user has no such chat.
    pub async fn unread_session(&self, session_id: Uuid) -> Result<bool> {
        let found = self.store.unread_session(&self.key, session_id).await?;
        self.changed("");
        Ok(found)
    }

    /// Marks a chat unread and unarchives it, as something in it waits for the user.
    pub(crate) async fn surface_session(&self, session_id: Uuid) -> Result<()> {
        self.store.surface_session(&self.key, session_id).await?;
        self.changed("");
        Ok(())
    }

    /// Restores the chat of run `run_id` if it was archived.
    pub async fn restore_run_chat(&self, run_id: &str) -> Result<()> {
        self.store.restore_run_chat(&self.key, run_id).await?;
        self.changed("");
        Ok(())
    }

    /// Keeps a file Thingy sends in `session_id` and returns its id.
    pub(crate) async fn save_file(
        &self,
        chat: Uuid,
        name: &str,
        mime: &str,
        data: &[u8],
    ) -> Result<String> {
        let file = NewFile {
            chat,
            name,
            mime,
            data,
        };
        self.store.save_file(&self.key, file).await
    }

    /// File `id` kept in chat `chat` by `save_file`, while it lasts.
    pub(crate) async fn kept_file(&self, chat: Uuid, id: &str) -> Result<Option<FileRef>> {
        self.store.kept_file(&self.key, chat, id).await
    }

    /// Saves a silent Photo Studio image edit row in `chat` without adding a chat turn.
    pub(crate) async fn save_studio_image_edit(
        &self,
        chat: Uuid,
        file: FileRef,
        tool_arguments: &serde_json::Value,
        tool_output: &serde_json::Value,
    ) -> Result<crate::protocol::StudioImageEdit> {
        self.store
            .save_studio_image_edit(&self.key, chat, file, tool_arguments, tool_output)
            .await
    }

    /// Lists silent Photo Studio image edits saved for `chat`, oldest first.
    pub async fn studio_image_edits(
        &self,
        chat: Uuid,
    ) -> Result<Vec<crate::protocol::StudioImageEdit>> {
        self.store.studio_image_edits(&self.key, chat).await
    }

    /// Keeps the pictures the user sent with a message.
    pub(crate) async fn save_pictures(
        &self,
        of: PicturesOf,
        pictures: &[Picture],
    ) -> Result<Vec<ImageRef>> {
        let pictures: Vec<NewPicture> = pictures
            .iter()
            .map(|picture| NewPicture {
                mime: &picture.mime,
                data: &picture.data,
                width: picture.width,
                height: picture.height,
            })
            .collect();
        self.store.save_pictures(&self.key, of, &pictures).await
    }

    /// Keeps the files other than pictures the user sent with a message.
    pub(crate) async fn save_attachments(&self, of: PicturesOf, files: &[Upload]) -> Result<()> {
        let files: Vec<NewAttachment> = files
            .iter()
            .map(|file| NewAttachment {
                name: &file.name,
                mime: &file.mime,
                data: &file.data,
            })
            .collect();
        self.store.save_attachments(&self.key, of, &files).await
    }

    pub(crate) async fn mark_spoken(&self, of: PicturesOf) -> Result<()> {
        self.store.mark_spoken(&self.key, of).await
    }

    /// Keeps `@` mentions picked with a user message so clients can highlight and open them.
    pub(crate) async fn save_mentions(
        &self,
        chat: Uuid,
        message_id: i64,
        mentions: &[crate::protocol::Mention],
    ) -> Result<()> {
        self.store.save_mentions(chat, message_id, mentions).await
    }

    /// When each spoken prompt of a session was sent.
    pub(crate) async fn spoken_turns(&self, session_id: Uuid) -> Result<Vec<i64>> {
        self.store.spoken_turns(&self.key, session_id).await
    }

    /// The files other than pictures the user sent in a session, by turn.
    pub(crate) async fn session_files(&self, session_id: Uuid) -> Result<Vec<SentFiles>> {
        self.store.session_files(&self.key, session_id).await
    }

    /// The pictures the user sent in a session, by turn.
    pub(crate) async fn session_pictures(&self, session_id: Uuid) -> Result<Vec<SentImages>> {
        self.store.session_pictures(&self.key, session_id).await
    }

    pub(crate) async fn save_route_card(
        &self,
        chat: Uuid,
        call_id: &str,
        card: &RouteCard,
    ) -> Result<()> {
        self.store
            .save_route_card(&self.key, chat, call_id, card)
            .await
    }

    pub(crate) async fn route_card(&self, call_id: &str) -> Result<Option<RouteCard>> {
        self.store.route_card(&self.key, call_id).await
    }

    /// Saves what `show` call `call_id` put in chat `chat`, for its card.
    pub(crate) async fn save_shown_card(
        &self,
        chat: Uuid,
        call_id: &str,
        card: &ShownCard,
    ) -> Result<()> {
        self.store
            .save_shown_card(&self.key, chat, call_id, card)
            .await
    }

    pub(crate) async fn shown_card(&self, call_id: &str) -> Result<Option<ShownCard>> {
        self.store.shown_card(&self.key, call_id).await
    }

    /// Up to `len` bytes of a sent file from `offset`; `None` when gone or not the user's.
    pub(crate) async fn file_part(
        &self,
        id: &str,
        offset: u64,
        len: u64,
    ) -> Result<Option<FilePart>> {
        self.store.file_part(&self.key, id, offset, len).await
    }

    /// MIME type and byte size of a kept file; `None` when gone or not the user's.
    pub(crate) async fn readable_file_meta(&self, id: &str) -> Result<Option<(String, u64)>> {
        self.store.readable_file_meta(&self.key, id).await
    }

    /// Tells the user's phones `session_id` changed, or the chat list when it is empty.
    pub fn changed(&self, session_id: &str) {
        // Nobody listening just means no phone is online; it syncs on connect.
        let _ = self
            .notifications
            .send(UserNotice::changed(self.id(), session_id));
    }

    /// Whether the user has the chat `session`.
    pub async fn owns_session(&self, session: Uuid) -> Result<bool> {
        self.store.owns_session(&self.key, session).await
    }

    /// The user's session `session`; `None` for no such session.
    pub async fn session_info(&self, session: Uuid) -> Result<Option<ChatInfo>> {
        if !self.store.owns_session(&self.key, session).await? {
            return Ok(None);
        }

        Ok(self.store.chat_infos(&self.key, &[session]).await?.pop())
    }

    /// The messages of the user's session, oldest first; `None` for no such session.
    pub async fn session_messages(&self, session: Uuid) -> Result<Option<Vec<StoredMessage>>> {
        if !self.store.owns_session(&self.key, session).await? {
            return Ok(None);
        }

        Ok(Some(self.store.chat_messages(session).await?))
    }

    pub async fn sync_session(&self, req: SyncSession) -> Result<Option<SessionPage>> {
        if !self.store.owns_session(&self.key, req.id).await? {
            return Ok(None);
        }

        Ok(Some(self.store.session_page(self.id(), req).await?))
    }

    /// What each tool step of the user's session showed, oldest first; `None` for no such session.
    pub async fn tool_labels(&self, session: Uuid) -> Result<Option<Vec<ToolLabel>>> {
        if !self.store.owns_session(&self.key, session).await? {
            return Ok(None);
        }

        Ok(Some(self.store.tool_labels(session).await?))
    }

    /// What each tool call of the user's session was called with, oldest
    /// first; `None` for no such session.
    pub async fn tool_arguments(&self, session: Uuid) -> Result<Option<Vec<ToolArguments>>> {
        if !self.store.owns_session(&self.key, session).await? {
            return Ok(None);
        }

        Ok(Some(self.store.tool_arguments(session).await?))
    }

    /// What the call of message `message` returned; `None` when no session of the user has it.
    pub async fn tool_output(&self, message: i64) -> Result<Option<String>> {
        self.store.tool_output(&self.key, message).await
    }

    /// Adds the web pages the reply to message `turn` used.
    pub(crate) async fn save_sources(
        &self,
        session: Uuid,
        turn: i64,
        sources: &[WebSource],
        bump: bool,
    ) -> Result<()> {
        self.store.save_sources(session, turn, sources, bump).await
    }

    /// Only the owner can read the memories included in the session.
    pub async fn session_memories(&self, session: Uuid) -> Result<Option<Vec<TurnMemories>>> {
        if !self.store.owns_session(&self.key, session).await? {
            return Ok(None);
        }

        Ok(Some(self.store.session_memories(&self.key, session).await?))
    }

    /// The web pages each turn of the user's session used; `None` for no such session.
    pub async fn session_sources(&self, session: Uuid) -> Result<Option<Vec<TurnSources>>> {
        if !self.store.owns_session(&self.key, session).await? {
            return Ok(None);
        }

        Ok(Some(self.store.session_sources(session).await?))
    }

    /// What the newest turn of a session ran with.
    pub async fn last_turn(&self, session: Uuid) -> Result<Option<TurnRecord>> {
        self.store.last_turn(session).await
    }

    /// What the model sees for a session.
    pub async fn context(&self, session: Uuid) -> Result<Option<StoredContext>> {
        self.store.context(&self.key, session).await
    }

    /// The user's updates after `after`, a page at a time.
    pub async fn updates_page(&self, after: i64, detail: Detail) -> Result<UpdatePage> {
        self.store.updates_page(&self.key, after, detail).await
    }

    /// The user's newest update id, now and as it moves.
    pub async fn watch_updates(&self) -> Result<watch::Receiver<i64>> {
        self.store.watch_updates(self.key.as_ref()).await
    }

    /// Ends a run with `status`, saving its turn if any; `None` when none was saved.
    pub async fn finish(
        &self,
        run: &Run,
        turn: Option<FinishedTurn<'_>>,
        status: RunStatus,
    ) -> Result<Option<SavedTurn>> {
        let saved = self.store.finish(&self.key, run, turn, status).await?;

        if saved.is_some() {
            self.changed(&run.session_id);
        }

        Ok(saved)
    }
}
