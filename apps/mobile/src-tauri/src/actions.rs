use super::{Attachment, Phone, uploads};
use tauri::State;
use thingy_proto::{
    AnswerApproval, AnswerChoice, AnswerSecret, ApiError, ApprovalDecision, Call, ChoiceAnswer,
    QueryDashboardTool, SecretAnswer, SecretText, SteerRun, SteerRunWith, Steered,
};
use uuid::Uuid;

macro_rules! reads {
    ($($name:ident: $request:ident),* $(,)?) => {$(
        #[tauri::command]
        pub(super) async fn $name(phone: State<'_,Phone>,request: thingy_proto::$request) -> tauri::Result<<thingy_proto::$request as Call>::Reply>{
            Ok(phone.read(&request).await?)
        }
    )*}
}

// Mutations never use the automatic retry path for reads.
macro_rules! actions {
    ($($name:ident: $request:ident),* $(,)?) => {$(
        #[tauri::command]
        pub(super) async fn $name(phone: State<'_,Phone>,request: thingy_proto::$request) -> tauri::Result<<thingy_proto::$request as Call>::Reply>{
            Ok(phone.current()?.call(&request).await?)
        }
    )*}
}

reads! {
    search_sessions:SearchChats, existing_sessions:ExistingSessions,
    alerts_list:ListAlerts,
    provider_auth:GetProviderAuth, routed_models:ListRoutedModels, secret_allows:ListSecretAllows, active_runs:ListActiveRuns, providers:GetProviderRouting,model_privacy:GetModelPrivacy,endpoints:ListModelEndpoints,secrets_list:ListSecrets,devices:ListDevices, profile:GetUserProfile, dashboards:ListDashboards,
    graph:ListMemoryGraph, grants:ListGrants, credits:GetCredits, usage:GetUsageDetails,
    owner_models:GetOwnerModels, permissions:GetAppTools, accounts:ListAppAccounts,
    active_run:ActiveRun, session_files:GetSessionFiles,
    session_images:GetSessionImages, sources:GetSessionSources, context_usage:GetContextUsage,
    search_apps:SearchApps, memory_history:ListMemoryHistory, improvements:ListMemoryImprovements,
}
actions! {
    delete_turns_from:DeleteTurnsFrom,
    alerts_read:ReadAlerts, alerts_dismiss:DismissAlerts,
    disconnect_provider_auth:DisconnectProviderAuth,
    forget_secret_allow:ForgetSecretAllow, set_providers:SetProviderRouting,set_model_privacy:SetModelPrivacy,save_secret:UpdateSecret,add_secret:AddSecret,remove_secret:DeleteSecret,timezone:SetTimezone, stop:CancelRun, remove_device:RemoveDevice, delete_dashboard:DeleteDashboard,
    delete_memory:DeleteMemory, delete_skill:DeleteSkill, undo_skill:UndoSkill,
    run_routine:RunCron, delete_routine:DeleteCron, revoke:RevokeGrant,
    create_hook:CreateWebhook, update_hook:UpdateWebhook, delete_hook:DeleteWebhook,
    connect_app:ConnectApp, disconnect_app:DisconnectApp, remove_account:RemoveAppAccount,
    start_telegram_auth:StartTelegramAuth, submit_telegram_code:SubmitTelegramCode,
    submit_telegram_password:SubmitTelegramPassword,
    add_server:AddMcpServer, connect_server:ConnectMcpServer, remove_server:RemoveMcpServer,
    rename_server:RenameMcpServer, curate:CurateUserProfile, improve:StartMemoryImprovement,
    pause_improvement:PauseMemoryImprovement, set_model:SetOwnerModel, set_thinking:SetJobThinking,
    save_entry:UpsertProfileEntry, delete_entry:DeleteProfileEntry,
    save_person:UpsertPersonProfile, delete_person:DeletePersonProfile,
}

#[tauri::command]
pub(super) async fn steer_run(phone: State<'_, Phone>, request: SteerRun) -> tauri::Result<bool> {
    steered(phone.current()?.call(&request).await)
}

/// `steer_run` for a message with images and files.
#[tauri::command]
pub(super) async fn steer_run_with(
    phone: State<'_, Phone>,
    run_id: String,
    id: Uuid,
    message: String,
    images: Vec<String>,
    files: Vec<Attachment>,
) -> tauri::Result<bool> {
    let request = SteerRunWith {
        run_id,
        id,
        message,
        images,
        files: uploads(files)?,
    };
    steered(phone.current()?.call(&request).await)
}

/// Whether the reply took the message; a server too old to take one did not.
fn steered(answer: anyhow::Result<Steered>) -> tauri::Result<bool> {
    match answer {
        Ok(Steered::Taken {}) => Ok(true),
        Ok(Steered::Ended {}) => Ok(false),
        Err(e)
            if matches!(e.downcast_ref::<ApiError>(), Some(ApiError::BadRequest { message })
            if message.starts_with("unknown op") || message.ends_with(" is not a request")) =>
        {
            Ok(false)
        }
        Err(e) => Err(e.into()),
    }
}

#[tauri::command]
pub(super) async fn query_dashboard_tool(
    phone: State<'_, Phone>,
    tool: String,
    arguments: String,
) -> tauri::Result<String> {
    Ok(phone
        .current()?
        .call(&QueryDashboardTool { tool, arguments })
        .await?)
}

#[derive(Clone, Copy, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Decision {
    Allow,
    Session,
    Always,
    Deny,
}

impl Decision {
    pub(super) fn answer(self, session_id: Uuid, query_id: String) -> AnswerApproval {
        let decision = match self {
            Self::Allow | Self::Session => ApprovalDecision::Allow {},
            Self::Always => ApprovalDecision::Always {},
            Self::Deny => ApprovalDecision::Deny {},
        };
        AnswerApproval {
            session_id,
            query_id,
            decision,
            for_session: matches!(self, Self::Session),
            secrets: true,
            choices: true,
            browser: false,
        }
    }
}

#[tauri::command]
pub(super) async fn approve(
    phone: State<'_, Phone>,
    id: Uuid,
    query_id: String,
    decision: Decision,
) -> tauri::Result<String> {
    Ok(phone
        .current()?
        .call(&decision.answer(id, query_id))
        .await?
        .id)
}

#[tauri::command]
pub(super) async fn choose_answer(
    phone: State<'_, Phone>,
    run_id: String,
    query_id: String,
    options: Vec<u32>,
    text: Option<String>,
) -> tauri::Result<bool> {
    let answer = match text {
        Some(text) => ChoiceAnswer::Typed { text },
        None => ChoiceAnswer::Picked { options },
    };
    Ok(phone
        .current()?
        .call(&AnswerChoice {
            run_id,
            query_id,
            answer,
        })
        .await?)
}

#[tauri::command]
pub(super) async fn secret_answer(
    phone: State<'_, Phone>,
    run_id: String,
    query_id: String,
    secret: Option<SecretText>,
) -> tauri::Result<bool> {
    let answer = match secret {
        Some(secret) => SecretAnswer::Typed { secret },
        None => SecretAnswer::Cancelled {},
    };
    Ok(phone
        .current()?
        .call(&AnswerSecret {
            run_id,
            query_id,
            answer,
        })
        .await?)
}

#[tauri::command]
pub(super) async fn save_permissions(
    phone: State<'_, Phone>,
    slug: String,
    level: String,
    allowed: Vec<String>,
) -> tauri::Result<()> {
    let level = level
        .parse()
        .map_err(|_| anyhow::anyhow!("Unknown permission level"))?;
    Ok(phone
        .current()?
        .call(&thingy_proto::SetAppPermissions {
            slug,
            level,
            allowed,
        })
        .await?)
}

#[tauri::command]
pub(super) async fn file_data(phone: State<'_, Phone>, id: String) -> tauri::Result<String> {
    use base64::{Engine, engine::general_purpose::STANDARD};
    let mut bytes = Vec::new();
    loop {
        let offset = u64::try_from(bytes.len()).map_err(anyhow::Error::from)?;
        let part = phone
            .read(&thingy_proto::GetFile {
                id: id.clone(),
                offset,
            })
            .await?;
        if part.size > 16 * 1024 * 1024 || part.data.is_empty() && offset < part.size {
            return Err(anyhow::anyhow!("File unavailable or too large to preview").into());
        }
        bytes.extend(part.data);
        if bytes.len() as u64 >= part.size {
            return Ok(STANDARD.encode(bytes));
        }
    }
}

#[tauri::command]
pub(super) async fn dictate(phone: State<'_, Phone>, audio: String) -> tauri::Result<String> {
    use base64::{Engine, engine::general_purpose::STANDARD};
    use std::time::Duration;
    use thingy_proto::{Transcribe, Transcription};
    let data = STANDARD.decode(audio).map_err(anyhow::Error::from)?;
    if data.is_empty() || data.len() > 16000 * 2 * 60 || !data.len().is_multiple_of(2) {
        return Err(anyhow::anyhow!("Record up to one minute").into());
    }
    let result = tokio::time::timeout(Duration::from_secs(90), async {
        let (mut uplink, mut replies) = phone
            .current()?
            .duplex(&Transcribe { sample_rate: 16000 })
            .await?;
        for chunk in data.chunks(16000) {
            uplink.send(&chunk.to_vec().into()).await?;
        }
        uplink.finish()?;
        while let Some(event) = replies.next().await? {
            match event {
                Transcription::Done { text } => return Ok(text),
                Transcription::Delta { .. } => {}
                Transcription::Unavailable {} => break,
            }
        }
        Err(anyhow::anyhow!(
            "Transcription unavailable on this assistant"
        ))
    })
    .await
    .map_err(anyhow::Error::from)??;
    Ok(result)
}

#[tauri::command]
pub(super) async fn read_email(
    phone: State<'_, Phone>,
    email: thingy_proto::EmailRef,
) -> tauri::Result<super::email::EmailView> {
    let read = phone.read(&thingy_proto::ReadEmail { email }).await?;
    Ok(
        tauri::async_runtime::spawn_blocking(move || super::email::EmailView::from(read))
            .await
            .map_err(anyhow::Error::from)?,
    )
}
