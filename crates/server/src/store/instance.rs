//! The owner of a single-user instance, kept in `server_settings` so the first claim wins,
//! and the models the owner picked.

use super::{
    Seat, Store,
    members::OWNER,
    user_keys::{insert_account, new_account},
};
use crate::agent::direct::DirectService;
use crate::{app::TurnKind, protocol::ReasoningLevel, store::SignIn, voice::SpeechPick};
use anyhow::{Context, Result};
use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
use iroh::EndpointId;
use serde_json::Value;
use uuid::Uuid;

/// The `server_settings` key that holds the server's configured public base URL.
const PUBLIC_URL: &str = "public_url";
/// The `server_settings` key that holds the owner's picked decision model id.
const DECISION_MODEL: &str = "decision_model";
/// The `server_settings` keys that hold the owner's voice input model, speech model and its voice.
const VOICE_INPUT_MODEL: &str = "voice_input_model";
const SPEECH_MODEL: &str = "speech_model";
const SPEECH_VOICE: &str = "speech_voice";
/// The `server_settings` key for the stable ChatGPT OAuth `ext_agent_host_id` URN.
const CHATGPT_HOST_ID: &str = "chatgpt_host_id";
/// The `server_settings` key for the sealed ChatGPT OAuth credentials JSON.
const CHATGPT_AUTH: &str = "chatgpt_auth";
const GROK_AUTH: &str = "grok_auth";
/// The `server_settings` key for the sealed OpenRouter OAuth API key.
const OPENROUTER_KEY: &str = "openrouter_key";
/// The `server_settings` key of what publishing on Cloudflare made, sealed.
const CLOUDFLARE: &str = "cloudflare";
/// The `server_settings` key of whether the assistant may use that sign-in.
const CLOUDFLARE_ASSISTANT: &str = "cloudflare_assistant";
/// The `server_settings` key set when the owner explicitly disconnected a
/// `config.toml` `provider_key` so it stays disconnected across restarts.
const OPENROUTER_CONFIG_DISABLED: &str = "openrouter_config_disabled";
/// The `server_settings` key set while the owner keeps chat models off OpenRouter.
const OPENROUTER_CHAT_OFF: &str = "openrouter_chat_off";
/// The `server_settings` keys set while the owner keeps image or video generation off OpenRouter.
const OPENROUTER_IMAGES_OFF: &str = "openrouter_images_off";
const OPENROUTER_VIDEO_OFF: &str = "openrouter_video_off";
/// The `server_settings` key set while the assistant's browser runs over CDP on Kitesurf.
const KITESURF_BROWSER: &str = "kitesurf_browser";

/// The `server_settings` key set while the owner keeps chats off `service`.
fn direct_chat_off(service: DirectService) -> String {
    format!("{}_chat_off", Into::<&str>::into(service))
}

fn provider_media_off_key(
    service: Option<crate::protocol::ServerServiceKey>,
    kind: crate::protocol::MediaModelKind,
) -> Option<&'static str> {
    use crate::protocol::{MediaModelKind, ServerServiceKey};

    match (service, kind) {
        (None, MediaModelKind::Image) => Some(OPENROUTER_IMAGES_OFF),
        (None, MediaModelKind::Video) => Some(OPENROUTER_VIDEO_OFF),
        (Some(ServerServiceKey::OpenAi), MediaModelKind::Image) => Some("openai_images_off"),
        (Some(ServerServiceKey::Google), MediaModelKind::Image) => Some("google_images_off"),
        (Some(ServerServiceKey::Google), MediaModelKind::Video) => Some("google_video_off"),
        (Some(ServerServiceKey::Fal), MediaModelKind::Image) => Some("fal_images_off"),
        (Some(ServerServiceKey::Fal), MediaModelKind::Video) => Some("fal_video_off"),
        (Some(ServerServiceKey::Venice), MediaModelKind::Image) => Some("venice_images_off"),
        (Some(ServerServiceKey::Venice), MediaModelKind::Video) => Some("venice_video_off"),
        (Some(ServerServiceKey::Kling), MediaModelKind::Image) => Some("kling_images_off"),
        (Some(ServerServiceKey::Kling), MediaModelKind::Video) => Some("kling_video_off"),
        (Some(ServerServiceKey::Zai), MediaModelKind::Image) => Some("zai_images_off"),
        (Some(ServerServiceKey::Xai), MediaModelKind::Image) => Some("xai_images_off"),
        (Some(ServerServiceKey::Xai), MediaModelKind::Video) => Some("xai_video_off"),
        _ => None,
    }
}

fn service_key_name(service: crate::protocol::ServerServiceKey) -> Option<&'static str> {
    match service {
        crate::protocol::ServerServiceKey::Firecrawl => Some("service_key_firecrawl"),
        crate::protocol::ServerServiceKey::ElevenLabs => Some("service_key_elevenlabs"),
        crate::protocol::ServerServiceKey::Mistral => Some("service_key_mistral"),
        crate::protocol::ServerServiceKey::OpenAi => Some("service_key_openai"),
        crate::protocol::ServerServiceKey::Google => Some("service_key_google"),
        crate::protocol::ServerServiceKey::Fal => Some("service_key_fal"),
        crate::protocol::ServerServiceKey::Venice => Some("service_key_venice"),
        crate::protocol::ServerServiceKey::Kling => Some("service_key_kling"),
        crate::protocol::ServerServiceKey::Zai => Some("service_key_zai"),
        crate::protocol::ServerServiceKey::Meshy => Some("service_key_meshy"),
        crate::protocol::ServerServiceKey::Xai => Some("service_key_xai"),
        crate::protocol::ServerServiceKey::Unknown => None,
    }
}

fn service_key_disabled_name(service: crate::protocol::ServerServiceKey) -> Option<&'static str> {
    match service {
        crate::protocol::ServerServiceKey::Firecrawl => {
            Some("service_key_firecrawl_config_disabled")
        }
        crate::protocol::ServerServiceKey::ElevenLabs => {
            Some("service_key_elevenlabs_config_disabled")
        }
        crate::protocol::ServerServiceKey::Mistral => Some("service_key_mistral_config_disabled"),
        crate::protocol::ServerServiceKey::OpenAi => Some("service_key_openai_config_disabled"),
        crate::protocol::ServerServiceKey::Google => Some("service_key_google_config_disabled"),
        // Only saved in Settings: config.toml has no key for them to disable.
        crate::protocol::ServerServiceKey::Fal
        | crate::protocol::ServerServiceKey::Venice
        | crate::protocol::ServerServiceKey::Kling
        | crate::protocol::ServerServiceKey::Zai
        | crate::protocol::ServerServiceKey::Meshy
        | crate::protocol::ServerServiceKey::Xai
        | crate::protocol::ServerServiceKey::Unknown => None,
    }
}

/// The `server_settings` key that holds the owner's model for jobs of `kind`.
fn model_key(kind: TurnKind) -> &'static str {
    match kind {
        TurnKind::Chat => "chat_model",
        TurnKind::Voice => "voice_model",
        TurnKind::Background => "background_model",
        TurnKind::SubAgents => "sub_agents_model",
        TurnKind::EventTriage => "event_triage_model",
        TurnKind::SkillReviewer => "skill_reviewer_model",
        TurnKind::ImprovementReviewer => "improvement_reviewer_model",
        TurnKind::Helpers => "helpers_model",
    }
}

/// The `server_settings` key that holds the owner's thinking level for jobs of `kind`.
fn thinking_key(kind: TurnKind) -> &'static str {
    match kind {
        TurnKind::Chat => "chat_thinking",
        TurnKind::Voice => "voice_thinking",
        TurnKind::Background => "background_thinking",
        TurnKind::SubAgents => "sub_agents_thinking",
        TurnKind::EventTriage => "event_triage_thinking",
        TurnKind::SkillReviewer => "skill_reviewer_thinking",
        TurnKind::ImprovementReviewer => "improvement_reviewer_thinking",
        TurnKind::Helpers => "helpers_thinking",
    }
}

/// The bytes saved as text under `key`.
fn sealed_bytes(key: &str, saved: Option<String>) -> Result<Option<Vec<u8>>> {
    saved
        .map(|encoded| {
            BASE64
                .decode(encoded.as_bytes())
                .with_context(|| format!("decoding sealed {key}"))
        })
        .transpose()
}

impl Store {
    /// The account that owns the instance, once one claimed it.
    pub async fn instance_owner(&self) -> Result<Option<String>> {
        let value: Option<Value> =
            sqlx::query_scalar("SELECT value FROM server_settings WHERE key = $1")
                .bind(OWNER)
                .fetch_optional(&self.pool)
                .await?;
        let owner = value.and_then(|value| value.as_str().map(str::to_owned));

        // Another store on this database may have claimed it.
        if let Some(owner) = &owner {
            self.access.set_admin(owner);
        }

        Ok(owner)
    }

    /// Makes `user` the owner, claimed by key `by`; false when already claimed.
    pub async fn claim_instance(&self, user: &str, by: &EndpointId) -> Result<bool> {
        let claimed = sqlx::query(
            "INSERT INTO server_settings (key, value, updated_by) VALUES ($1, $2, $3)
             ON CONFLICT (key) DO NOTHING",
        )
        .bind(OWNER)
        .bind(Value::String(user.to_owned()))
        .bind(by.to_string())
        .execute(&self.pool)
        .await?
        .rows_affected();

        if claimed > 0 {
            self.access.set_admin(user);
        }

        Ok(claimed > 0)
    }

    /// Makes a new account for `endpoint` and the owner, atomically; `None` if owned or the key already has an account.
    pub async fn claim_instance_new(&self, endpoint: &EndpointId) -> Result<Option<SignIn>> {
        let user = Uuid::new_v4().simple().to_string();
        let mut tx = self.pool.begin().await?;
        // Claimed first: a second claim waits on this row and then finds it.
        let claimed = sqlx::query(
            "INSERT INTO server_settings (key, value, updated_by) VALUES ($1, $2, $3)
             ON CONFLICT (key) DO NOTHING",
        )
        .bind(OWNER)
        .bind(Value::String(user.clone()))
        .bind(endpoint.to_string())
        .execute(&mut *tx)
        .await?
        .rows_affected();

        if claimed == 0 || !insert_account(&mut tx, &user, endpoint).await? {
            tx.rollback().await?;
            return Ok(None);
        }

        tx.commit().await?;
        self.access.set_admin(&user);
        Ok(Some(new_account(&user)))
    }

    /// The model picked in `seat` for turns of `kind`, as `provider:model`.
    pub(crate) async fn picked_model(&self, seat: &Seat, kind: TurnKind) -> Result<Option<String>> {
        self.seat_setting(seat, model_key(kind)).await
    }

    /// Picks `model` in `seat` for turns of `kind`, by account `by`; `None` forgets the pick.
    pub(crate) async fn set_picked_model(
        &self,
        seat: &Seat,
        kind: TurnKind,
        model: Option<&str>,
        by: &str,
    ) -> Result<()> {
        self.set_seat_setting(seat, model_key(kind), model, by)
            .await
    }

    /// The thinking level picked in `seat` for jobs of `kind`. One the server no
    /// longer knows is ignored.
    pub(crate) async fn picked_thinking(
        &self,
        seat: &Seat,
        kind: TurnKind,
    ) -> Result<Option<ReasoningLevel>> {
        let saved = self.seat_setting(seat, thinking_key(kind)).await?;
        Ok(saved.and_then(|level| level.parse().ok()))
    }

    /// Picks how long jobs of `kind` think in `seat`, by account `by`; `None` forgets the pick.
    pub(crate) async fn set_picked_thinking(
        &self,
        seat: &Seat,
        kind: TurnKind,
        thinking: Option<ReasoningLevel>,
        by: &str,
    ) -> Result<()> {
        let level = thinking.map(|level| level.to_string());
        self.set_seat_setting(seat, thinking_key(kind), level.as_deref(), by)
            .await
    }

    /// The server's saved public base URL / custom domain, overriding `config.toml`.
    pub(crate) async fn public_url(&self) -> Result<Option<String>> {
        self.owner_setting(PUBLIC_URL).await
    }

    /// Saves the server's public base URL / custom domain, by account `by`; `None` clears it.
    pub(crate) async fn set_public_url(&self, url: Option<&str>, by: &str) -> Result<()> {
        self.set_owner_setting(PUBLIC_URL, url, by).await
    }

    /// The decision model the owner picked, as `DecisionModel` writes it.
    pub(crate) async fn decision_model(&self) -> Result<Option<String>> {
        self.owner_setting(DECISION_MODEL).await
    }

    /// Picks `model` for decision calls, by account `by`; `None` restores the server default.
    pub(crate) async fn set_decision_model(&self, model: Option<&str>, by: &str) -> Result<()> {
        self.set_owner_setting(DECISION_MODEL, model, by).await
    }

    /// The voice input model the owner picked, as `VoiceInput` writes it.
    pub(crate) async fn voice_input_model(&self) -> Result<Option<String>> {
        self.owner_setting(VOICE_INPUT_MODEL).await
    }

    /// Picks the voice input model, by account `by`; `None` forgets the pick.
    pub(crate) async fn set_voice_input_model(&self, model: Option<&str>, by: &str) -> Result<()> {
        self.set_owner_setting(VOICE_INPUT_MODEL, model, by).await
    }

    /// The speech model the owner picked, with its voice.
    pub(crate) async fn speech_pick(&self) -> Result<Option<SpeechPick>> {
        let model = self.owner_setting(SPEECH_MODEL).await?;
        let voice = self.owner_setting(SPEECH_VOICE).await?;
        Ok(model
            .zip(voice)
            .map(|(model, voice)| SpeechPick { model, voice }))
    }

    /// Picks the speech model and its voice, by account `by`; `None` forgets the pick.
    pub(crate) async fn set_speech_pick(&self, pick: Option<&SpeechPick>, by: &str) -> Result<()> {
        self.set_owner_setting(SPEECH_VOICE, pick.map(|pick| pick.voice.as_str()), by)
            .await?;
        self.set_owner_setting(SPEECH_MODEL, pick.map(|pick| pick.model.as_str()), by)
            .await
    }

    /// Stable `urn:uuid:<uuid>` host id for ChatGPT dynamic client registration,
    /// created once and kept across restarts.
    pub async fn ensure_chatgpt_host_id(&self) -> Result<String> {
        if let Some(existing) = self.owner_setting(CHATGPT_HOST_ID).await? {
            return Ok(existing);
        }

        let generated = format!("urn:uuid:{}", Uuid::new_v4());
        sqlx::query(
            "INSERT INTO server_settings (key, value, updated_by) VALUES ($1, $2, $3)
             ON CONFLICT (key) DO NOTHING",
        )
        .bind(CHATGPT_HOST_ID)
        .bind(Value::String(generated))
        .bind("server")
        .execute(&self.pool)
        .await?;

        self.owner_setting(CHATGPT_HOST_ID)
            .await?
            .context("chatgpt_host_id was just created")
    }

    /// The sealed ChatGPT OAuth credential bytes of `seat`, if stored.
    pub async fn chatgpt_auth_sealed(&self, seat: &Seat) -> Result<Option<Vec<u8>>> {
        sealed_bytes(CHATGPT_AUTH, self.seat_setting(seat, CHATGPT_AUTH).await?)
    }

    /// Stores or clears the sealed ChatGPT OAuth credential bytes of `seat`.
    pub async fn set_chatgpt_auth_sealed(
        &self,
        seat: &Seat,
        sealed: Option<&[u8]>,
        by: &str,
    ) -> Result<()> {
        let encoded = sealed.map(|bytes| BASE64.encode(bytes));
        self.set_seat_setting(seat, CHATGPT_AUTH, encoded.as_deref(), by)
            .await
    }

    /// The sealed Grok sign-in of `seat`, if stored.
    pub async fn grok_auth_sealed(&self, seat: &Seat) -> Result<Option<Vec<u8>>> {
        sealed_bytes(GROK_AUTH, self.seat_setting(seat, GROK_AUTH).await?)
    }

    /// Stores or clears the sealed Grok sign-in of `seat`.
    pub async fn set_grok_auth_sealed(
        &self,
        seat: &Seat,
        sealed: Option<&[u8]>,
        by: &str,
    ) -> Result<()> {
        let encoded = sealed.map(|bytes| BASE64.encode(bytes));
        self.set_seat_setting(seat, GROK_AUTH, encoded.as_deref(), by)
            .await
    }

    /// The sealed OpenRouter OAuth API key bytes, if stored.
    pub async fn openrouter_key_sealed(&self) -> Result<Option<Vec<u8>>> {
        self.owner_bytes(OPENROUTER_KEY).await
    }

    /// Stores or clears the sealed OpenRouter OAuth API key bytes.
    pub async fn set_openrouter_key_sealed(&self, sealed: Option<&[u8]>, by: &str) -> Result<()> {
        self.set_owner_bytes(OPENROUTER_KEY, sealed, by).await
    }

    /// The sealed record of what publishing on Cloudflare made.
    pub(crate) async fn cloudflare_sealed(&self) -> Result<Option<Vec<u8>>> {
        self.owner_bytes(CLOUDFLARE).await
    }

    /// Saves that record, by account `by`; `None` forgets it.
    pub(crate) async fn set_cloudflare_sealed(
        &self,
        sealed: Option<&[u8]>,
        by: &str,
    ) -> Result<()> {
        self.set_owner_bytes(CLOUDFLARE, sealed, by).await
    }

    /// Whether the owner lets the assistant use the Cloudflare sign-in.
    pub(crate) async fn cloudflare_assistant(&self) -> Result<bool> {
        Ok(self.owner_setting(CLOUDFLARE_ASSISTANT).await?.as_deref() == Some("1"))
    }

    pub(crate) async fn set_cloudflare_assistant(&self, on: bool, by: &str) -> Result<()> {
        self.set_owner_setting(CLOUDFLARE_ASSISTANT, on.then_some("1"), by)
            .await
    }

    /// Whether the owner runs the assistant's browser over CDP on Kitesurf.
    pub(crate) async fn kitesurf_browser(&self) -> Result<bool> {
        Ok(self.owner_setting(KITESURF_BROWSER).await?.as_deref() == Some("1"))
    }

    pub(crate) async fn set_kitesurf_browser(&self, on: bool, by: &str) -> Result<()> {
        self.set_owner_setting(KITESURF_BROWSER, on.then_some("1"), by)
            .await
    }

    /// Whether the owner disconnected a `config.toml` OpenRouter key.
    pub async fn openrouter_config_disabled(&self) -> Result<bool> {
        Ok(self
            .owner_setting(OPENROUTER_CONFIG_DISABLED)
            .await?
            .as_deref()
            == Some("1"))
    }

    /// Marks or clears the `config.toml` OpenRouter disconnected override.
    pub async fn set_openrouter_config_disabled(&self, disabled: bool, by: &str) -> Result<()> {
        self.set_owner_setting(OPENROUTER_CONFIG_DISABLED, disabled.then_some("1"), by)
            .await
    }

    /// Whether the owner lets chat models run on OpenRouter; they may until told otherwise.
    pub async fn openrouter_chat(&self) -> Result<bool> {
        Ok(self.owner_setting(OPENROUTER_CHAT_OFF).await?.as_deref() != Some("1"))
    }

    /// Lets chat models run on OpenRouter or not, by account `by`.
    pub async fn set_openrouter_chat(&self, allowed: bool, by: &str) -> Result<()> {
        self.set_owner_setting(OPENROUTER_CHAT_OFF, (!allowed).then_some("1"), by)
            .await
    }

    /// Whether the owner lets chats run on `service`; they may until told otherwise.
    pub async fn direct_chat(&self, service: DirectService) -> Result<bool> {
        let off = self.owner_setting(&direct_chat_off(service)).await?;
        Ok(off.as_deref() != Some("1"))
    }

    /// Lets chats run on `service` or not, by account `by`.
    pub async fn set_direct_chat(
        &self,
        service: DirectService,
        allowed: bool,
        by: &str,
    ) -> Result<()> {
        self.set_owner_setting(&direct_chat_off(service), (!allowed).then_some("1"), by)
            .await
    }

    /// Whether the owner lets `kind` media generation run on `service` (`None` for OpenRouter).
    pub async fn provider_media_allowed(
        &self,
        service: Option<crate::protocol::ServerServiceKey>,
        kind: crate::protocol::MediaModelKind,
    ) -> Result<bool> {
        let Some(key) = provider_media_off_key(service, kind) else {
            return Ok(true);
        };
        Ok(self.owner_setting(key).await?.as_deref() != Some("1"))
    }

    /// Lets `kind` media generation run on `service` (`None` for OpenRouter) or not, by account `by`.
    pub async fn set_provider_media_allowed(
        &self,
        service: Option<crate::protocol::ServerServiceKey>,
        kind: crate::protocol::MediaModelKind,
        allowed: bool,
        by: &str,
    ) -> Result<()> {
        let Some(key) = provider_media_off_key(service, kind) else {
            return Ok(());
        };
        self.set_owner_setting(key, (!allowed).then_some("1"), by)
            .await
    }

    /// The sealed API key bytes for a configurable server service, if stored.
    pub async fn server_key_sealed(
        &self,
        service: crate::protocol::ServerServiceKey,
    ) -> Result<Option<Vec<u8>>> {
        let Some(key) = service_key_name(service) else {
            return Ok(None);
        };
        self.owner_bytes(key).await
    }

    /// Stores or clears the sealed API key bytes for a configurable server service.
    pub async fn set_server_key_sealed(
        &self,
        service: crate::protocol::ServerServiceKey,
        sealed: Option<&[u8]>,
        by: &str,
    ) -> Result<()> {
        let Some(key) = service_key_name(service) else {
            return Ok(());
        };
        self.set_owner_bytes(key, sealed, by).await
    }

    /// Whether the owner explicitly disabled a `config.toml` key for `service`.
    pub async fn server_key_config_disabled(
        &self,
        service: crate::protocol::ServerServiceKey,
    ) -> Result<bool> {
        let Some(key) = service_key_disabled_name(service) else {
            return Ok(false);
        };
        Ok(self.owner_setting(key).await?.as_deref() == Some("1"))
    }

    /// Marks or clears the `config.toml` disabled override for `service`.
    pub async fn set_server_key_config_disabled(
        &self,
        service: crate::protocol::ServerServiceKey,
        disabled: bool,
        by: &str,
    ) -> Result<()> {
        let Some(key) = service_key_disabled_name(service) else {
            return Ok(());
        };
        self.set_owner_setting(key, disabled.then_some("1"), by)
            .await
    }

    async fn owner_bytes(&self, key: &str) -> Result<Option<Vec<u8>>> {
        sealed_bytes(key, self.owner_setting(key).await?)
    }

    async fn set_owner_bytes(&self, key: &str, value: Option<&[u8]>, by: &str) -> Result<()> {
        let encoded = value.map(|bytes| BASE64.encode(bytes));
        self.set_owner_setting(key, encoded.as_deref(), by).await
    }

    /// The text saved under `key` in `seat`: the server's own settings for the admin.
    async fn seat_setting(&self, seat: &Seat, key: &str) -> Result<Option<String>> {
        let Seat::Member(user) = seat else {
            return self.owner_setting(key).await;
        };
        let value: Option<Value> =
            sqlx::query_scalar("SELECT value FROM member_settings WHERE user_id = $1 AND key = $2")
                .bind(user)
                .bind(key)
                .fetch_optional(&self.pool)
                .await?;
        Ok(value.and_then(|value| value.as_str().map(str::to_owned)))
    }

    /// Saves `value` under `key` in `seat`, by account `by`; `None` forgets it.
    async fn set_seat_setting(
        &self,
        seat: &Seat,
        key: &str,
        value: Option<&str>,
        by: &str,
    ) -> Result<()> {
        let Seat::Member(user) = seat else {
            return self.set_owner_setting(key, value, by).await;
        };

        match value {
            Some(value) => sqlx::query(
                "INSERT INTO member_settings (user_id, key, value) VALUES ($1, $2, $3)
                 ON CONFLICT (user_id, key)
                 DO UPDATE SET value = EXCLUDED.value, updated_at = now()",
            )
            .bind(user)
            .bind(key)
            .bind(Value::String(value.to_owned())),
            None => sqlx::query("DELETE FROM member_settings WHERE user_id = $1 AND key = $2")
                .bind(user)
                .bind(key),
        }
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// The text the owner saved under `key`.
    async fn owner_setting(&self, key: &str) -> Result<Option<String>> {
        let value: Option<Value> =
            sqlx::query_scalar("SELECT value FROM server_settings WHERE key = $1")
                .bind(key)
                .fetch_optional(&self.pool)
                .await?;
        Ok(value.and_then(|value| value.as_str().map(str::to_owned)))
    }

    /// Saves `value` under `key`, by account `by`; `None` forgets it.
    async fn set_owner_setting(&self, key: &str, value: Option<&str>, by: &str) -> Result<()> {
        let Some(value) = value else {
            sqlx::query("DELETE FROM server_settings WHERE key = $1")
                .bind(key)
                .execute(&self.pool)
                .await?;
            return Ok(());
        };

        sqlx::query(
            "INSERT INTO server_settings (key, value, updated_by) VALUES ($1, $2, $3)
             ON CONFLICT (key) DO UPDATE
             SET value = EXCLUDED.value, updated_by = EXCLUDED.updated_by, updated_at = now()",
        )
        .bind(key)
        .bind(Value::String(value.to_owned()))
        .bind(by)
        .execute(&self.pool)
        .await?;
        Ok(())
    }
}

#[cfg(test)]
#[path = "../tests/store_instance.rs"]
mod tests;
