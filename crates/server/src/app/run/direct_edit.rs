//! Direct `EditImage` execution: calls the selected image model API directly without
//! running a chat LLM turn, and saves no turn when the model refuses or fails.

use super::{
    super::{App, learning::drop_follow_ups, submit::Registered},
    attached,
};
use crate::{
    account::user::User,
    agent::{
        live::LiveRun,
        steps::{self, TurnsByTime},
    },
    apps::permissions,
    protocol::{
        ApiError, EditImage, EditImageReply, FileRef, RESTARTING, Run, RunEvent, StudioImageEdit,
    },
    store::{
        BotRow, BotTool, CreateRun, FinishedTurn, NewRun, PicturesOf, RunStatus, SessionRef,
        TurnRecord,
    },
    tools::media::{
        self, DirectEditOutcome, DirectImageEdit, EditPoint, EditPolygon, Media, SentPictures,
    },
};
use chrono::Utc;
use flashmind::{
    core::{CancellationToken, Conversation, ConversationEntry},
    types::{EditBox, ToolCall},
};
use futures::FutureExt;
use std::{collections::HashMap, sync::Arc, time::SystemTime};
use uuid::Uuid;

struct CancelOnDrop {
    cancel: CancellationToken,
    armed: bool,
}

struct SavedDirectEdit {
    file: FileRef,
    model: String,
    cost_usd: Option<String>,
    input_tokens: Option<u64>,
    output_tokens: Option<u64>,
    total_tokens: Option<u64>,
    tool_arguments: serde_json::Value,
    tool_output: serde_json::Value,
}

const MAX_COMPARE_MODELS: usize = 3;

fn collect_requested_models(primary: Option<&str>, extras: &[String]) -> Vec<Option<String>> {
    let primary_clean = primary
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    let mut selected = vec![primary_clean];

    for extra in extras {
        if selected.len() >= MAX_COMPARE_MODELS {
            break;
        }

        let trimmed = extra.trim();
        if trimmed.is_empty() {
            continue;
        }

        if selected
            .iter()
            .any(|existing| existing.as_deref() == Some(trimmed))
        {
            continue;
        }

        selected.push(Some(trimmed.to_owned()));
    }

    selected
}

impl CancelOnDrop {
    fn new(cancel: CancellationToken) -> Self {
        Self {
            cancel,
            armed: true,
        }
    }

    fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        if self.armed {
            self.cancel.cancel();
        }
    }
}

struct InPlaceEditGuard<'a> {
    app: &'a App,
    key: (String, Uuid),
    cancel: CancellationToken,
    armed: bool,
}

impl<'a> InPlaceEditGuard<'a> {
    fn register(app: &'a App, user_id: &str, request_id: Uuid) -> Option<Self> {
        let key = (user_id.to_owned(), request_id);
        let cancel = CancellationToken::new();
        let mut edits = crate::lock(&app.image_edits);
        if edits.contains_key(&key) {
            return None;
        }
        edits.insert(key.clone(), cancel.clone());
        Some(Self {
            app,
            key,
            cancel,
            armed: true,
        })
    }

    fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for InPlaceEditGuard<'_> {
    fn drop(&mut self) {
        crate::lock(&self.app.image_edits).remove(&self.key);
        if self.armed {
            self.cancel.cancel();
        }
    }
}

async fn save_inline_picture(
    user: &User,
    chat: Uuid,
    uri: &str,
    stem: &str,
) -> Result<String, ApiError> {
    use base64::{Engine as _, engine::general_purpose::STANDARD};

    let (header, encoded) = uri
        .strip_prefix("data:")
        .and_then(|rest| rest.split_once(";base64,"))
        .ok_or_else(|| ApiError::bad_request("expected a base64 image data URI"))?;
    let mime = header.trim();
    let ext = match mime {
        "image/png" => "png",
        "image/webp" => "webp",
        "image/gif" => "gif",
        _ => "jpg",
    };
    let bytes = STANDARD
        .decode(encoded.trim())
        .map_err(|_| ApiError::bad_request("invalid base64 image payload"))?;
    let name = format!("{stem}.{ext}");
    Ok(user.save_file(chat, &name, mime, &bytes).await?)
}

impl App {
    pub(crate) fn cancel_image_edit(&self, user_id: &str, request_id: Uuid) -> bool {
        let key = (user_id.to_owned(), request_id);
        let token = crate::lock(&self.image_edits).get(&key).cloned();
        if let Some(token) = token {
            token.cancel();
            true
        } else {
            false
        }
    }

    pub(crate) async fn edit_image(
        self: &Arc<Self>,
        user: &Arc<User>,
        req: EditImage,
    ) -> Result<EditImageReply, ApiError> {
        let chat = req.session_id;
        let bot: Option<BotRow> = user.chat_bot(chat).await?;

        if let Some(requested) = &req.bot_id
            && let Some(bound) = &bot
            && bound.id != *requested
        {
            return Err(ApiError::bad_request(
                "The requested bot does not own this chat.",
            ));
        }

        if let Some(bound) = &bot
            && !bound.has_builtin(BotTool::Files)
        {
            return Err(ApiError::bad_request(
                "This bot does not have permission to edit images.",
            ));
        }

        if req.in_place {
            if self.draining() {
                return Err(ApiError::Conflict {
                    message: RESTARTING.into(),
                });
            }

            let Some(mut guard) = InPlaceEditGuard::register(self, user.id(), req.request_id)
            else {
                return Err(ApiError::Conflict {
                    message: "image edit already running".into(),
                });
            };

            let result = self.execute_in_place_edit(user, &guard.cancel, req).await;
            guard.disarm();
            return result;
        }

        let (app, started_user) = (self.clone(), user.clone());
        let request_id = req.request_id.to_string();
        let opener_text = req.user_message.clone();
        let bot_id = req.bot_id.clone();

        let (run, live) = self
            .starting
            .run(
                chat,
                async move {
                    let id = Uuid::new_v4();
                    let live = Arc::new(LiveRun::new(CancellationToken::new()));
                    let Some(registered) = Registered::new(&app, id.to_string(), live.clone())
                    else {
                        return Err(ApiError::Conflict {
                            message: RESTARTING.into(),
                        });
                    };
                    let new = NewRun {
                        id,
                        chat,
                        request: &request_id,
                        message: &opener_text,
                        bot_id: bot_id.as_deref(),
                    };
                    match started_user.create_run_for_bot(new).await? {
                        CreateRun::Created(run) => {
                            registered.keep();
                            Ok((run, live))
                        }
                        CreateRun::Existing(_) | CreateRun::Conflict => Err(ApiError::Conflict {
                            message: "session busy".into(),
                        }),
                        CreateRun::Restarting => Err(ApiError::Conflict {
                            message: RESTARTING.into(),
                        }),
                    }
                }
                .boxed(),
            )
            .await?;

        let mut drop_guard = CancelOnDrop::new(live.cancel.clone());
        let task_app = self.clone();
        let task_user = user.clone();
        let task_live = live.clone();

        let joined = tokio::spawn(async move {
            let result = task_app
                .execute_direct_edit(&task_user, &run, &task_live, req)
                .await;
            task_app.forget_run(&run.id);
            task_live.done.cancel();
            task_app.subagents.turn_ended();
            result
        })
        .await;

        drop_guard.disarm();
        match joined {
            Ok(result) => result,
            Err(error) => {
                log::error!("direct image edit task panicked: {error}");
                Err(ApiError::Internal {})
            }
        }
    }

    async fn execute_direct_edit(
        self: &Arc<Self>,
        user: &Arc<User>,
        run: &Run,
        live: &LiveRun,
        req: EditImage,
    ) -> Result<EditImageReply, ApiError> {
        let chat = req.session_id;
        let base_file_id = req
            .base_file_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        let base_image = req
            .base_image
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        let guide_image = req
            .guide_image
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        let reference_file_id = req
            .reference_file_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        let reference_image = req
            .reference_image
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);

        let mut sent_uris = Vec::new();
        let mut user_images = Vec::new();
        if let Some(base) = base_image {
            sent_uris.push(base.clone());
            user_images.push(base);
        }
        let guide_attached = guide_image.is_some();
        if let Some(guide) = guide_image {
            sent_uris.push(guide);
        }
        let (reference_sent_place, reference_user_place) = if reference_file_id.is_none() {
            if let Some(reference) = reference_image {
                sent_uris.push(reference.clone());
                user_images.push(reference);
                (Some(sent_uris.len()), Some(user_images.len()))
            } else {
                (None, None)
            }
        } else {
            (None, None)
        };

        let sent = SentPictures::default();
        sent.sent(&sent_uris);
        let media = Media {
            user: user.clone(),
            chat,
            services: self.media_services(user),
            sent,
            voices: self.openrouter_voices(),
            vision: None,
        };
        let edit_boxes: Vec<EditBox> = req
            .edit_boxes
            .into_iter()
            .map(|bounds| EditBox {
                ymin: bounds.ymin,
                xmin: bounds.xmin,
                ymax: bounds.ymax,
                xmax: bounds.xmax,
            })
            .collect();
        let edit_polygons: Vec<EditPolygon> = req
            .edit_polygons
            .into_iter()
            .map(|poly| EditPolygon {
                points: poly
                    .points
                    .into_iter()
                    .map(|pt| EditPoint { x: pt.x, y: pt.y })
                    .collect(),
            })
            .collect();

        let expand_padding = req.expand_padding.map(media::ExpandPadding::from);

        let selected_models = collect_requested_models(req.model.as_deref(), &req.extra_models);
        let edit_futures = selected_models.into_iter().map(|model| {
            media::run_direct_edit(
                &media,
                DirectImageEdit {
                    base_file_id: base_file_id.clone(),
                    guide_attached,
                    reference_file_id: reference_file_id.clone(),
                    reference_sent_place,
                    reference_user_place,
                    prompt: req.prompt.clone(),
                    model,
                    size: req.size.clone(),
                    edit_boxes: edit_boxes.clone(),
                    edit_polygons: edit_polygons.clone(),
                    crop_edit: req.crop_edit,
                    expand_padding,
                    name: req.name.clone(),
                },
                &live.cancel,
            )
        });
        let outcomes = futures::future::join_all(edit_futures).await;

        if live.cancel.is_cancelled() {
            let status = self.stopped();
            let _ = user.finish(run, None, status).await;
            live.push(RunEvent::RunFinished {
                status: status.as_ref().to_owned(),
                updated_at: None,
            });
            return Err(ApiError::Conflict {
                message: "cancelled".into(),
            });
        }

        let mut saved_edits = Vec::new();
        let mut first_non_saved = None;

        for outcome in outcomes {
            match outcome {
                Ok(DirectEditOutcome::Saved {
                    file,
                    model,
                    cost_usd,
                    input_tokens,
                    output_tokens,
                    total_tokens,
                    tool_arguments,
                    tool_output,
                }) => {
                    saved_edits.push(SavedDirectEdit {
                        file,
                        model,
                        cost_usd,
                        input_tokens,
                        output_tokens,
                        total_tokens,
                        tool_arguments,
                        tool_output,
                    });
                }
                other => {
                    if first_non_saved.is_none() {
                        first_non_saved = Some(other);
                    }
                }
            }
        }

        if saved_edits.is_empty() {
            match first_non_saved {
                Some(Ok(DirectEditOutcome::Failed(failure))) => {
                    let _ = user.finish(run, None, RunStatus::Failed).await;
                    live.push(RunEvent::RunFinished {
                        status: RunStatus::Failed.as_ref().to_owned(),
                        updated_at: None,
                    });
                    return Ok(EditImageReply {
                        session_id: chat,
                        file: None,
                        extra_files: Vec::new(),
                        model: Some(failure.model.clone()),
                        cost_usd: None,
                        failure: Some(failure),
                        input_tokens: None,
                        output_tokens: None,
                        total_tokens: None,
                        edits: Vec::new(),
                    });
                }
                Some(Ok(DirectEditOutcome::Cancelled)) => {
                    let status = self.stopped();
                    let _ = user.finish(run, None, status).await;
                    live.push(RunEvent::RunFinished {
                        status: status.as_ref().to_owned(),
                        updated_at: None,
                    });
                    return Err(ApiError::Conflict {
                        message: "cancelled".into(),
                    });
                }
                Some(Err(reason)) => {
                    let _ = user.finish(run, None, RunStatus::Failed).await;
                    live.push(RunEvent::RunFinished {
                        status: RunStatus::Failed.as_ref().to_owned(),
                        updated_at: None,
                    });
                    return Err(ApiError::bad_request(reason));
                }
                None | Some(Ok(DirectEditOutcome::Saved { .. })) => {
                    return Err(ApiError::Internal {});
                }
            }
        }

        let stored_context = user.context(chat).await?;
        let mut conversation =
            stored_context.map_or_else(Conversation::new, |context| context.conversation);
        drop_follow_ups(&mut conversation);
        permissions::close_open_calls(&mut conversation, permissions::SKIPPED);

        let turn_started = Utc::now();
        let user_entry = ConversationEntry::user_with_parts(
            req.user_message.clone(),
            attached::unread(&user_images, &[]),
        );
        let user_ms = user_entry.timestamp.timestamp_millis();
        conversation.add(user_entry);

        let mut tool_calls = Vec::with_capacity(saved_edits.len());
        let mut tool_outputs = Vec::with_capacity(saved_edits.len());
        let mut descriptions = HashMap::with_capacity(saved_edits.len());

        for item in &saved_edits {
            let call_id = format!("direct-edit-{}", Uuid::new_v4().simple());
            descriptions.insert(call_id.clone(), "Making a picture…".to_owned());
            tool_calls.push(ToolCall {
                id: call_id.clone(),
                name: media::IMAGE.to_owned(),
                arguments: item.tool_arguments.clone(),
            });
            tool_outputs.push((call_id, item.tool_output.to_string()));
        }

        conversation.add(ConversationEntry::assistant_with_tool_calls(
            String::new(),
            tool_calls,
            None,
        ));

        for (call_id, output) in tool_outputs {
            conversation.add(ConversationEntry::tool(&call_id, output));
        }

        let calls = steps::CallNotes {
            descriptions,
            ..steps::CallNotes::default()
        };
        let mut iter = saved_edits.into_iter();
        let first = iter
            .next()
            .expect("saved_edits was checked non-empty above");
        let extra_files: Vec<FileRef> = iter.map(|item| item.file).collect();

        let mut turns = TurnsByTime::new();
        turns.insert(
            user_ms,
            TurnRecord {
                model: first.model.clone(),
                ..TurnRecord::default()
            },
        );
        let saved = steps::steps(conversation.entries(), Some(turn_started), &calls, &turns);
        let finished_turn = FinishedTurn {
            memories: &[],
            context: &conversation,
            prompt_tokens: None,
            steps: &saved.steps,
            bump: true,
            carried: TurnRecord::default(),
            thoughts: &saved.thoughts,
        };
        let finished = user
            .finish(run, Some(finished_turn), RunStatus::Completed)
            .await?;

        if let Some(message_id) = finished.as_ref().and_then(|saved| saved.opened) {
            let of = PicturesOf {
                chat,
                message: message_id,
            };
            attached::keep(user, run, of, &user_images, &[]).await;

            if !req.mentions.is_empty() {
                match user.save_mentions(chat, message_id, &req.mentions).await {
                    Ok(()) => user.changed(&run.session_id),
                    Err(error) => log::warn!(
                        "unable to keep direct edit mentions: {error:#}; run_id={}",
                        run.id
                    ),
                }
            }
        }

        let session = SessionRef {
            user: user.id().to_owned(),
            id: chat,
        };
        self.spawn_first_title(session, &req.user_message, &run.id)
            .await;

        user.changed(&run.session_id);
        live.push(RunEvent::RunFinished {
            status: RunStatus::Completed.as_ref().to_owned(),
            updated_at: finished.map(|saved| SystemTime::from(saved.updated_at)),
        });

        Ok(EditImageReply {
            session_id: chat,
            file: Some(first.file),
            extra_files,
            model: Some(first.model),
            cost_usd: first.cost_usd,
            failure: None,
            input_tokens: first.input_tokens,
            output_tokens: first.output_tokens,
            total_tokens: first.total_tokens,
            edits: Vec::new(),
        })
    }

    async fn execute_in_place_edit(
        self: &Arc<Self>,
        user: &Arc<User>,
        cancel: &CancellationToken,
        req: EditImage,
    ) -> Result<EditImageReply, ApiError> {
        let chat = req.session_id;
        let mut base_file_id = req
            .base_file_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        let base_image = req
            .base_image
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let guide_image = req
            .guide_image
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        let mut reference_file_id = req
            .reference_file_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        let reference_image = req
            .reference_image
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());

        if base_file_id.is_none() {
            let Some(base_uri) = base_image else {
                return Err(ApiError::bad_request(
                    "give either base_file_id or base_image",
                ));
            };
            let saved_id = save_inline_picture(user, chat, base_uri, "original-picture").await?;
            base_file_id = Some(saved_id);
        }

        if reference_file_id.is_none()
            && let Some(ref_uri) = reference_image
        {
            let saved_ref = save_inline_picture(user, chat, ref_uri, "reference-picture").await?;
            reference_file_id = Some(saved_ref);
        }

        let guide_attached = guide_image.is_some();
        let mut sent_uris = Vec::new();
        if let Some(guide) = guide_image {
            sent_uris.push(guide);
        }

        let sent = SentPictures::default();
        sent.sent(&sent_uris);
        let media = Media {
            user: user.clone(),
            chat,
            services: self.media_services(user),
            sent,
            voices: self.openrouter_voices(),
            vision: None,
        };
        let edit_boxes: Vec<EditBox> = req
            .edit_boxes
            .into_iter()
            .map(|bounds| EditBox {
                ymin: bounds.ymin,
                xmin: bounds.xmin,
                ymax: bounds.ymax,
                xmax: bounds.xmax,
            })
            .collect();
        let edit_polygons: Vec<EditPolygon> = req
            .edit_polygons
            .into_iter()
            .map(|poly| EditPolygon {
                points: poly
                    .points
                    .into_iter()
                    .map(|pt| EditPoint { x: pt.x, y: pt.y })
                    .collect(),
            })
            .collect();
        let expand_padding = req.expand_padding.map(media::ExpandPadding::from);

        let selected_models = collect_requested_models(req.model.as_deref(), &req.extra_models);
        let edit_futures = selected_models.into_iter().map(|model| {
            media::run_direct_edit(
                &media,
                DirectImageEdit {
                    base_file_id: base_file_id.clone(),
                    guide_attached,
                    reference_file_id: reference_file_id.clone(),
                    reference_sent_place: None,
                    reference_user_place: None,
                    prompt: req.prompt.clone(),
                    model,
                    size: req.size.clone(),
                    edit_boxes: edit_boxes.clone(),
                    edit_polygons: edit_polygons.clone(),
                    crop_edit: req.crop_edit,
                    expand_padding,
                    name: req.name.clone(),
                },
                cancel,
            )
        });
        let outcomes = futures::future::join_all(edit_futures).await;

        if cancel.is_cancelled() {
            return Err(ApiError::Conflict {
                message: "cancelled".into(),
            });
        }

        let mut saved_edits = Vec::new();
        let mut first_non_saved = None;

        for outcome in outcomes {
            match outcome {
                Ok(DirectEditOutcome::Saved {
                    file,
                    model,
                    cost_usd,
                    input_tokens,
                    output_tokens,
                    total_tokens,
                    tool_arguments,
                    tool_output,
                }) => {
                    saved_edits.push(SavedDirectEdit {
                        file,
                        model,
                        cost_usd,
                        input_tokens,
                        output_tokens,
                        total_tokens,
                        tool_arguments,
                        tool_output,
                    });
                }
                other => {
                    if first_non_saved.is_none() {
                        first_non_saved = Some(other);
                    }
                }
            }
        }

        if saved_edits.is_empty() {
            return match first_non_saved {
                Some(Ok(DirectEditOutcome::Failed(failure))) => Ok(EditImageReply {
                    session_id: chat,
                    file: None,
                    extra_files: Vec::new(),
                    model: Some(failure.model.clone()),
                    cost_usd: None,
                    failure: Some(failure),
                    input_tokens: None,
                    output_tokens: None,
                    total_tokens: None,
                    edits: Vec::new(),
                }),
                Some(Ok(DirectEditOutcome::Cancelled)) => Err(ApiError::Conflict {
                    message: "cancelled".into(),
                }),
                Some(Err(reason)) => Err(ApiError::bad_request(reason)),
                None | Some(Ok(DirectEditOutcome::Saved { .. })) => Err(ApiError::Internal {}),
            };
        }

        let mut edits: Vec<StudioImageEdit> = Vec::with_capacity(saved_edits.len());
        for item in &saved_edits {
            let stored = user
                .save_studio_image_edit(
                    chat,
                    item.file.clone(),
                    &item.tool_arguments,
                    &item.tool_output,
                )
                .await?;
            edits.push(stored);
        }

        let mut iter = saved_edits.into_iter();
        let first = iter
            .next()
            .expect("saved_edits was checked non-empty above");
        let extra_files: Vec<FileRef> = iter.map(|item| item.file).collect();

        user.changed(&chat.to_string());

        Ok(EditImageReply {
            session_id: chat,
            file: Some(first.file),
            extra_files,
            model: Some(first.model),
            cost_usd: first.cost_usd,
            failure: None,
            input_tokens: first.input_tokens,
            output_tokens: first.output_tokens,
            total_tokens: first.total_tokens,
            edits,
        })
    }
}
