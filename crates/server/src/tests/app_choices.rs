//! Choice cards through a real app: `ask_user` waits for the card's answer,
//! a message sent into the turn answers it, and stopping the turn ends it.

use super::*;
use crate::{
    agent::live::{LiveRun, SteerMessage},
    app::{ServerTools, testing},
    protocol::Steered,
    tools::ask_user::{Answered, AskUserTool},
};
use async_trait::async_trait;
use flashmind::types::{
    CompletionRequest, CompletionStream, LlmProvider, Provider,
    tool::{Tool, ToolContext, ToolResult},
};
use serde_json::json;
use std::sync::Arc;
use tokio::task::JoinHandle;

struct NoModel;

#[async_trait]
impl LlmProvider for NoModel {
    fn name(&self) -> &str {
        "none"
    }
    fn provider(&self) -> Provider {
        Provider::OpenAi
    }
    fn complete(&self, _request: CompletionRequest) -> CompletionStream {
        unreachable!("these tests make no model calls")
    }
}

const RUN: &str = "run-1";
const USER: &str = "user-1";
const SESSION: &str = "00000000-0000-0000-0000-000000000009";

/// An app with a running turn `RUN` of `USER`.
async fn app() -> (testing::Linked, Arc<LiveRun>) {
    let linked = testing::linked(Arc::new(NoModel), ServerTools::default()).await;
    let live = Arc::new(LiveRun::new(CancellationToken::new()));
    linked
        .app
        .runs
        .lock()
        .await
        .insert(RUN.to_owned(), live.clone());
    (linked, live)
}

/// Starts an `ask_user` call of `RUN` asking which account, with `cancel`
/// as the call's own token, and returns it with the card's query id once
/// the card shows.
async fn ask(
    app: &Arc<App>,
    live: &LiveRun,
    multi_select: bool,
    cancel: CancellationToken,
) -> (JoinHandle<ToolResult>, String) {
    let mut events = live.subscribe(0);
    let tool = AskUserTool {
        app: app.clone(),
        user: USER.to_owned(),
        run_id: RUN.to_owned(),
        session_id: SESSION.to_owned(),
        cards: true,
    };
    let args = json!({
        "question": "Which account?",
        "options": [
            { "label": "Work", "description": "you@work.example" },
            { "label": "Personal" },
            { "label": "Both" }
        ],
        "multi_select": multi_select
    });
    let call = tokio::spawn(async move {
        tool.execute(ToolContext::new("call-1", args, None, &cancel))
            .await
            .expect("the tool runs")
    });

    loop {
        let event = events.live.recv().await.expect("an event").event;
        if let RunEvent::DeviceQuery {
            query_id,
            query: DeviceQuery::Choice { ask },
        } = event
        {
            assert_eq!(ask.question, "Which account?");
            assert_eq!(ask.options.len(), 3);
            assert_eq!(ask.options[0].description, "you@work.example");
            assert_eq!(ask.multi_select, multi_select);
            return (call, query_id);
        }
    }
}

fn answered(result: &ToolResult) -> Answered {
    assert!(result.is_success(), "{}", result.output());
    serde_json::from_str(&result.output()).expect("the result is the answered card")
}

#[tokio::test]
async fn a_picked_option_is_the_tool_result() {
    let (linked, live) = app().await;
    let app = &linked.app;
    let (call, query) = ask(app, &live, false, CancellationToken::new()).await;

    let picked = ChoiceAnswer::Picked { options: vec![1] };
    assert_eq!(
        app.answer_choice(USER, RUN, &query, picked.clone()),
        Ok(true)
    );

    let result = answered(&call.await.expect("the call ends"));
    assert_eq!(result.card, "choice");
    assert_eq!(result.question, "Which account?");
    assert_eq!(result.picked, ["Personal"]);
    assert_eq!(result.typed, None);
    assert_eq!(result.options[0].label, "Work");
    // The card is gone: a second answer finds nothing waiting.
    assert_eq!(app.answer_choice(USER, RUN, &query, picked), Ok(false));
}

#[tokio::test]
async fn several_options_need_a_card_that_takes_several() {
    let (linked, live) = app().await;
    let app = &linked.app;
    let (call, query) = ask(app, &live, false, CancellationToken::new()).await;

    let two = ChoiceAnswer::Picked {
        options: vec![2, 0],
    };
    assert!(app.answer_choice(USER, RUN, &query, two.clone()).is_err());
    let missing = ChoiceAnswer::Picked { options: vec![7] };
    assert!(app.answer_choice(USER, RUN, &query, missing).is_err());
    let blank = ChoiceAnswer::Typed { text: "  ".into() };
    assert!(app.answer_choice(USER, RUN, &query, blank).is_err());
    // A refused answer leaves the card waiting.
    let one = ChoiceAnswer::Picked { options: vec![0] };
    assert_eq!(app.answer_choice(USER, RUN, &query, one), Ok(true));
    assert_eq!(
        answered(&call.await.expect("the call ends")).picked,
        ["Work"]
    );

    let (call, query) = ask(app, &live, true, CancellationToken::new()).await;
    assert_eq!(app.answer_choice(USER, RUN, &query, two), Ok(true));
    assert_eq!(
        answered(&call.await.expect("the call ends")).picked,
        ["Work", "Both"]
    );
}

#[tokio::test]
async fn typed_words_and_a_message_sent_into_the_turn_answer_it() {
    let (linked, live) = app().await;
    let app = &linked.app;
    let (call, query) = ask(app, &live, false, CancellationToken::new()).await;

    let typed = ChoiceAnswer::Typed {
        text: " The shared one ".into(),
    };
    assert_eq!(app.answer_choice(USER, RUN, &query, typed), Ok(true));
    let result = answered(&call.await.expect("the call ends"));
    assert_eq!(result.typed.as_deref(), Some("The shared one"));
    assert!(result.picked.is_empty());

    // With no card waiting, a message steers the turn as usual.
    assert!(!app.answer_choice_with_message(USER, RUN, "hello"));

    let (call, _query) = ask(app, &live, false, CancellationToken::new()).await;
    assert!(!app.answer_choice_with_message("someone-else", RUN, "Work"));
    assert!(!app.answer_choice_with_message(USER, "run-2", "Work"));
    assert!(app.answer_choice_with_message(USER, RUN, "use my work one"));
    let result = answered(&call.await.expect("the call ends"));
    assert_eq!(result.typed.as_deref(), Some("use my work one"));
}

#[tokio::test]
async fn a_card_answers_only_its_own_user_and_run() {
    let (linked, live) = app().await;
    let app = &linked.app;
    let (call, query) = ask(app, &live, false, CancellationToken::new()).await;
    let pick = ChoiceAnswer::Picked { options: vec![0] };

    assert_eq!(
        app.answer_choice("someone-else", RUN, &query, pick.clone()),
        Ok(false)
    );
    assert_eq!(
        app.answer_choice(USER, "run-2", &query, pick.clone()),
        Ok(false)
    );
    assert_eq!(app.answer_choice(USER, RUN, &query, pick), Ok(true));
    call.await.expect("the call ends");
}

#[tokio::test]
async fn stopping_the_turn_ends_the_wait_and_takes_the_card_away() {
    let (linked, live) = app().await;
    let app = &linked.app;

    let call_cancel = CancellationToken::new();
    let (call, query) = ask(app, &live, false, call_cancel.clone()).await;
    call_cancel.cancel();
    let result = call.await.expect("the call ends");
    assert!(!result.is_success());
    let pick = ChoiceAnswer::Picked { options: vec![0] };
    assert_eq!(
        app.answer_choice(USER, RUN, &query, pick.clone()),
        Ok(false)
    );

    let (call, query) = ask(app, &live, false, CancellationToken::new()).await;
    live.cancel.cancel();
    let result = call.await.expect("the call ends");
    assert!(!result.is_success());
    assert!(result.output().contains("stopped"));
    assert_eq!(app.answer_choice(USER, RUN, &query, pick), Ok(false));
    assert!(!app.answer_choice_with_message(USER, RUN, "Work"));
}

#[tokio::test]
async fn an_app_without_cards_gets_the_question_as_text() {
    let (linked, live) = app().await;
    let tool = AskUserTool {
        app: linked.app.clone(),
        user: USER.to_owned(),
        run_id: RUN.to_owned(),
        session_id: SESSION.to_owned(),
        cards: false,
    };
    let cancel = CancellationToken::new();
    let args = json!({ "question": "Which account?", "options": [{ "label": "Work" }, { "label": "Personal" }] });

    let result = tool
        .execute(ToolContext::new("call-1", args, None, &cancel))
        .await
        .expect("the tool runs");
    assert!(result.is_success());
    assert!(result.output().contains("numbered list"));
    assert!(live.since(0).is_empty());
}

#[tokio::test]
async fn asking_a_choice_sends_a_waiting_notification() {
    let (linked, live) = app().await;
    let app = &linked.app;
    let mut notices = app.notifications.subscribe();
    let (call, query) = ask(app, &live, false, CancellationToken::new()).await;

    let sent = notices.try_recv().expect("a notification was sent");
    assert_eq!(sent.user, USER);
    assert_eq!(sent.to, Reach::Everyone);
    assert_eq!(sent.notice.title, "Input needed");
    assert_eq!(sent.notice.body, "Which account?");
    assert_eq!(sent.notice.session_id, SESSION);
    assert!(sent.notice.waiting);
    assert!(sent.notice.approval.is_none());

    let pick = ChoiceAnswer::Picked { options: vec![0] };
    assert_eq!(app.answer_choice(USER, RUN, &query, pick), Ok(true));
    call.await.expect("the call ends");
}

#[tokio::test]
async fn a_message_with_pictures_answers_the_card_and_goes_into_the_turn_too() {
    let (linked, live) = app().await;
    let app = &linked.app;
    live.open_steering();

    let (call, _query) = ask(app, &live, false, CancellationToken::new()).await;
    let words = app.steer(USER, RUN, &live, "the work one".into()).await;
    assert_eq!(words, Steered::Taken {});
    assert!(!live.has_steers(), "words alone are the card's answer");
    call.await.expect("the call ends");

    let (call, _query) = ask(app, &live, false, CancellationToken::new()).await;
    let message = SteerMessage {
        images: vec!["data:image/png;base64,AAAA".into()],
        ..SteerMessage::from("this one")
    };
    let (sent, taken) = tokio::join!(app.steer(USER, RUN, &live, message), async {
        let result = answered(&call.await.expect("the call ends"));
        assert_eq!(result.typed.as_deref(), Some("this one"));
        live.take_steers()
            .into_iter()
            .map(|steer| {
                let images = steer.message.images.len();
                steer.taken();
                images
            })
            .collect::<Vec<_>>()
    });
    assert_eq!(sent, Steered::Taken {});
    assert_eq!(taken, [1], "the turn reads the picture");
}
