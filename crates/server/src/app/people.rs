//! The people on the server: inviting and removing members, and what the admin shares with them.

use super::App;
use crate::agent::direct::DirectService;
use crate::{
    account::user::User,
    protocol::{
        ApiError, MemberInvite, PendingMember, ServerMember, ServerPeople, ServerServiceKey,
        SharedUse, SharedUseState, link,
    },
    store::{Account, NewKey, Seat},
};
use anyhow::Result;
use futures::future::join_all;
use std::sync::Arc;
use uuid::Uuid;

/// The uses in the order Settings lists them.
const USES: [SharedUse; 6] = [
    SharedUse::WebSearch,
    SharedUse::Decisions,
    SharedUse::ChatModels,
    SharedUse::MemorySearch,
    SharedUse::Voice,
    SharedUse::Media,
];
const OPENROUTER: &str = "OpenRouter";

impl App {
    /// Who is on the server and what is shared: all of it for the admin, only what they may
    /// use for a member.
    pub async fn people(&self, user: &User) -> Result<ServerPeople> {
        let admin = self.is_owner(user).await?;
        let access = self.store.access();
        let uses = USES
            .into_iter()
            .filter_map(|shared_use| {
                Some(SharedUseState {
                    shared_use,
                    service: self.service_of(shared_use)?,
                    shared: access.is_shared(shared_use),
                })
            })
            .filter(|state| admin || state.shared)
            .collect();

        if !admin {
            return Ok(ServerPeople {
                admin,
                members: Vec::new(),
                invites: Vec::new(),
                uses,
            });
        }

        let (members, invites) =
            tokio::try_join!(self.store.members(), self.store.member_invites())?;

        Ok(ServerPeople {
            admin,
            members: members
                .into_iter()
                .map(|member| ServerMember {
                    id: member.user_id,
                    name: member.name,
                    joined_at: member.joined_at.into(),
                    removed: member.removed_at.is_some(),
                    cost_usd: member.cost_usd,
                })
                .collect(),
            invites: invites
                .into_iter()
                .map(|invite| PendingMember {
                    id: invite.id.to_string(),
                    name: invite.name,
                    expires_at: invite.expires_at.into(),
                })
                .collect(),
            uses,
        })
    }

    /// The services that do `shared_use` with the server's keys; `None` without a key for it.
    fn service_of(&self, shared_use: SharedUse) -> Option<String> {
        let openrouter = self
            .provider_auth
            .as_ref()
            .is_some_and(|auth| auth.multi.has_openrouter())
            .then_some(OPENROUTER);
        let key = |service, name| self.server_keys.key(service).map(|_| name);
        let google = key(ServerServiceKey::Google, "Google");
        let openai = key(ServerServiceKey::OpenAi, "OpenAI");
        let services: Vec<&str> = match shared_use {
            SharedUse::WebSearch => key(ServerServiceKey::Firecrawl, "Firecrawl")
                .into_iter()
                .collect(),
            SharedUse::Decisions => {
                let decision = self.decision()?;
                let on_google = decision.on_google().then_some("Google");
                let on_openrouter = decision.on_openrouter().then_some(OPENROUTER);
                on_openrouter.into_iter().chain(on_google).collect()
            }
            SharedUse::ChatModels => {
                let direct = DirectService::ALL.map(|service| key(service.key(), service.name()));
                std::iter::once(openrouter)
                    .chain(direct)
                    .flatten()
                    .collect()
            }
            SharedUse::MemorySearch if !self.store.has_embedders() => Vec::new(),
            SharedUse::MemorySearch => [openrouter, openai, google].into_iter().flatten().collect(),
            SharedUse::Voice => [
                key(ServerServiceKey::ElevenLabs, "ElevenLabs"),
                key(ServerServiceKey::Mistral, "Mistral"),
                openrouter,
            ]
            .into_iter()
            .flatten()
            .collect(),
            SharedUse::Media => [
                openrouter,
                openai,
                google,
                key(ServerServiceKey::Fal, "fal"),
                key(ServerServiceKey::Venice, "Venice"),
                key(ServerServiceKey::Kling, "Kling"),
                key(ServerServiceKey::Zai, "Z.ai"),
                key(ServerServiceKey::Meshy, "Meshy"),
                key(ServerServiceKey::Xai, "xAI"),
            ]
            .into_iter()
            .flatten()
            .collect(),
            SharedUse::Unknown => Vec::new(),
        };

        (!services.is_empty()).then(|| services.join(", "))
    }

    /// A single-use code that gives a person called `name` an account of their own.
    pub async fn invite_member(&self, user: &User, name: &str) -> Result<MemberInvite, ApiError> {
        self.check_admin(user).await?;
        let name = name.trim();

        if name.is_empty() || name.len() > link::MAX_NAME {
            return Err(ApiError::bad_request("the name is empty or too long"));
        }

        let invite = self.store.invite_member(name).await?;
        log::info!("a person was invited; by={user}");
        Ok(MemberInvite {
            code: invite.code,
            expires_at: invite.expires_at.into(),
        })
    }

    pub async fn cancel_member_invite(
        &self,
        user: &User,
        id: &str,
    ) -> Result<ServerPeople, ApiError> {
        self.check_admin(user).await?;
        let id = Uuid::parse_str(id).map_err(|_| ApiError::NotFound {})?;
        self.store.cancel_member_invite(id).await?;
        Ok(self.people(user).await?)
    }

    /// Lets members use the server's keys for `shared_use`, or stops it, from the next call on.
    pub async fn set_shared_use(
        &self,
        user: &User,
        shared_use: SharedUse,
        shared: bool,
    ) -> Result<ServerPeople, ApiError> {
        self.check_admin(user).await?;

        if shared_use == SharedUse::Unknown {
            return Err(ApiError::bad_request("unknown use"));
        }

        self.store.set_shared_use(shared_use, shared).await?;
        log::info!("sharing changed; use={shared_use:?} shared={shared}");

        // Which models members may pick follows the chats' switch.
        if shared_use == SharedUse::ChatModels {
            self.catalog.clear();
        }

        for member in self.users().iter().filter(|user| user.is_member()) {
            self.sharing_changed(member, shared_use, shared).await;
        }

        Ok(self.people(user).await?)
    }

    async fn sharing_changed(&self, member: &Arc<User>, shared_use: SharedUse, shared: bool) {
        match shared_use {
            SharedUse::ChatModels => self.refresh_plan_default_model(member.id()).await,
            // What was written while it was off gets its vectors now.
            SharedUse::MemorySearch if shared => {
                let member = member.clone();
                tokio::spawn(async move {
                    let _ = member.reconcile_memory_space().await;

                    while member
                        .heal_memory_vectors(64)
                        .await
                        .is_ok_and(|healed| healed > 0)
                    {}
                });
            }
            _ => {}
        }

        member.changed("");
    }

    /// Makes `key` the first device of a new member account, using live `code` up.
    pub(crate) async fn join_as_member(
        self: &Arc<Self>,
        code: &str,
        key: &NewKey<'_>,
    ) -> Result<bool> {
        let Some(id) = self.store.join_as_member(code, key).await? else {
            return Ok(false);
        };
        self.user_for(&Account::new(&id));
        log::info!("a person joined the server; user={id}");
        Ok(true)
    }

    /// Ends the access of member `id` at once: their devices, runs, routines, shares and
    /// connections. Their other data stays.
    pub async fn remove_member(&self, user: &User, id: &str) -> Result<ServerPeople, ApiError> {
        self.check_admin(user).await?;

        // Refused from here on, so nothing below can start again.
        let Some(shares) = self.store.remove_member(id).await? else {
            return Err(ApiError::NotFound {});
        };

        self.shares.let_go(&shares);

        self.unload_plans(id);
        let member = crate::lock(&self.users).remove(id);

        if let Some(member) = member {
            member.stop();
        }

        let runs = self.store.running_runs(id).await?;
        join_all(runs.iter().map(|run| self.cancel(run))).await;
        self.desktops.close_user(id);

        for key in self.store.live_keys(id).await? {
            if let Ok(key) = key.endpoint_id.parse()
                && let Err(error) = self.store.end_streams(&key).await
            {
                log::warn!("the streams of a removed person were not ended: {error:#}");
            }
        }

        self.store.notify_crons_changed();
        self.listeners.refresh();
        log::info!("a person was removed; user={id}");
        Ok(self.people(user).await?)
    }

    /// Deletes all that removed member `id` had on the server.
    pub async fn delete_member_data(
        &self,
        user: &User,
        id: &str,
    ) -> Result<ServerPeople, ApiError> {
        self.check_admin(user).await?;
        let members = self.store.members().await?;
        let member = members
            .iter()
            .find(|member| member.user_id == id)
            .ok_or(ApiError::NotFound {})?;

        if member.removed_at.is_none() {
            return Err(ApiError::Conflict {
                message: "remove their access first".into(),
            });
        }

        let member_user = User::new(&Account::new(id), &self.shared);
        match member_user.wipe_external_memories().await {
            Ok(()) => {
                crate::lock(&self.failed_member_wipes).remove(id);
            }
            Err(error) => {
                let permanent = error
                    .downcast_ref::<crate::memory::provider::MemoryBackendError>()
                    .is_some_and(
                        crate::memory::provider::MemoryBackendError::is_permanent_for_wipe,
                    );
                if permanent {
                    crate::lock(&self.failed_member_wipes).remove(id);
                    log::warn!(
                        "external memory target permanently unusable during member deletion; deleting local rows; user={id} error={error:#}"
                    );
                } else {
                    let repeated = {
                        let now = std::time::Instant::now();
                        let window = std::time::Duration::from_secs(600);
                        let mut guard = crate::lock(&self.failed_member_wipes);
                        guard.retain(|_, at| now.duration_since(*at) < window);
                        if guard.remove(id).is_some() {
                            true
                        } else {
                            if guard.len() >= 256 {
                                guard.clear();
                            }
                            guard.insert(id.to_owned(), now);
                            false
                        }
                    };

                    if repeated {
                        log::warn!(
                            "proceeding with local member deletion after repeated external memory wipe failure; user={id} error={error:#}"
                        );
                    } else {
                        log::warn!(
                            "external memory wipe failed before member deletion; user={id} error={error:#}"
                        );
                        return Err(ApiError::bad_request(format!(
                            "unable to wipe external memory workspace before deleting member data ({error}); repeat delete to remove local data anyway"
                        )));
                    }
                }
            }
        }

        self.store.delete_member(id).await?;
        crate::write(&self.picked).remove(&Seat::Member(id.to_owned()));
        log::info!("a removed person's data was deleted; user={id}");
        Ok(self.people(user).await?)
    }

    async fn check_admin(&self, user: &User) -> Result<(), ApiError> {
        match self.is_owner(user).await? {
            true => Ok(()),
            false => Err(ApiError::Unauthorized {}),
        }
    }
}
