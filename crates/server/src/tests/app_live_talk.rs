use super::*;
use crate::{
    app::{
        ServerTools,
        testing::{WAIT, linked, with_mac},
    },
    memory::watchers::testing::Scripted as Model,
    protocol::desktop::KeyPress,
    voice::realtime::{
        Brains,
        fake::{Scripted, Step as Script},
    },
};
use tokio::{sync::mpsc, time::timeout};

fn call(id: &str, name: &str, arguments: serde_json::Value) -> Script {
    Script::Say(BrainEvent::Call {
        id: id.into(),
        name: name.into(),
        arguments: arguments.to_string(),
    })
}

/// Runs a session on `brain` for `user`, sending one chunk of audio and
/// keeping the microphone open until `until` is told.
async fn talk(
    app: &Arc<App>,
    user: &Arc<User>,
    engine: LiveEngine,
    until: impl Fn(&LiveTalkEvent) -> bool,
) -> Vec<LiveTalkEvent> {
    let (audio, heard) = mpsc::channel(8);
    let (out, mut events) = mpsc::unbounded_channel();
    audio.send(vec![0; 640]).await.unwrap();
    let session = {
        let (app, user) = (app.clone(), user.clone());
        tokio::spawn(async move {
            app.live_talk(&user, engine, Duration::from_secs(1), None, heard, out)
                .await
        })
    };
    let mut told = Vec::new();

    timeout(WAIT, async {
        while let Some(event) = events.recv().await {
            let last = until(&event);
            told.push(event);

            if last {
                break;
            }
        }
    })
    .await
    .expect("the session says what it should");
    drop(audio);
    timeout(WAIT, session)
        .await
        .expect("the session ends with the audio")
        .unwrap()
        .expect("the session ran");
    told
}

#[tokio::test]
async fn an_engine_not_set_up_is_unavailable() {
    let linked = linked(Arc::new(Model::default()), ServerTools::default()).await;
    let (user, _mac, _seen) = with_mac(&linked).await;
    let told = talk(&linked.app, &user, LiveEngine::OpenaiRealtime, |_| true).await;

    assert_eq!(told, vec![LiveTalkEvent::Unavailable {}]);
    let infos = linked.app.live_engines();
    assert!(!infos[1].configured);
}

#[tokio::test]
async fn the_engine_drives_the_mac_through_its_tools_without_asking() {
    let brain = Arc::new(Scripted::new(vec![
        Script::Audio,
        Script::Say(BrainEvent::Heard("new tab".into())),
        call("c1", "look", serde_json::json!({})),
        Script::Result,
        call(
            "c2",
            "act",
            serde_json::json!({ "lines": "click \"new note\"\npress cmd+t" }),
        ),
        Script::Result,
        Script::Say(BrainEvent::Text("Done.".into())),
        Script::Say(BrainEvent::ReplyDone),
    ]));
    let tools = ServerTools {
        brains: Brains {
            openai: Some(brain.clone()),
        },
        ..ServerTools::default()
    };
    let linked = linked(Arc::new(Model::default()), tools).await;
    let (user, _mac, seen) = with_mac(&linked).await;
    let told = talk(&linked.app, &user, LiveEngine::OpenaiRealtime, |event| {
        *event == LiveTalkEvent::ReplyDone {}
    })
    .await;

    assert_eq!(
        told[0],
        LiveTalkEvent::Heard {
            text: "new tab".into()
        }
    );
    assert!(told.iter().any(|event| matches!(event,
        LiveTalkEvent::Step { description, .. } if description == "click \"New Note\"")));
    assert!(told.contains(&LiveTalkEvent::Text {
        delta: "Done.".into()
    }));

    let results = brain.results.lock().unwrap().clone();
    assert_eq!(results[0].id, "c1");
    assert!(
        results[0].output.contains("[1] button \"New Note\""),
        "{results:?}"
    );
    assert!(
        results[1].output.contains("click \"new note\": pressed it"),
        "{results:?}"
    );
    assert!(linked.app.live_engines()[1].configured);
    assert!(
        brain.setups.lock().unwrap()[0]
            .tools
            .iter()
            .any(|tool| tool.name == "act")
    );

    drop(linked);
    let seen = seen.await.unwrap();
    assert!(matches!(seen.first(), Some(Request::Begin { .. })));
    assert!(seen.contains(&Request::Key {
        press: "cmd+t".parse::<KeyPress>().unwrap()
    }));
}

#[tokio::test]
async fn a_job_for_the_assistant_streams_its_answer_back() {
    let brain = Arc::new(Scripted::new(vec![
        Script::Audio,
        call("c1", "task", serde_json::json!({ "job": "read my mail" })),
        Script::Result,
    ]));
    let tools = ServerTools {
        brains: Brains {
            openai: Some(brain.clone()),
        },
        ..ServerTools::default()
    };
    let model = Model::default().answer("", "You have no new mail.");
    let linked = linked(Arc::new(model), tools).await;
    let (user, _mac, _seen) = with_mac(&linked).await;
    let told = talk(&linked.app, &user, LiveEngine::OpenaiRealtime, |event| {
        *event == LiveTalkEvent::ReplyDone {}
    })
    .await;

    let text: String = told
        .iter()
        .filter_map(|event| match event {
            LiveTalkEvent::Text { delta } => Some(delta.as_str()),
            _ => None,
        })
        .collect();
    assert!(text.contains("You have no new mail."), "{told:?}");
    assert!(
        brain.results.lock().unwrap()[0]
            .output
            .starts_with("Handed to the assistant")
    );
}

#[tokio::test]
async fn each_turn_begins_its_own_session_on_the_mac() {
    let brain = Arc::new(Scripted::new(vec![
        Script::Audio,
        call("c1", "act", serde_json::json!({ "lines": "press cmd+t" })),
        Script::Result,
        Script::Say(BrainEvent::ReplyDone),
        call("c2", "act", serde_json::json!({ "lines": "press cmd+w" })),
        Script::Result,
        Script::Say(BrainEvent::ReplyDone),
    ]));
    let tools = ServerTools {
        brains: Brains {
            openai: Some(brain.clone()),
        },
        ..ServerTools::default()
    };
    let linked = linked(Arc::new(Model::default()), tools).await;
    let (user, _mac, seen) = with_mac(&linked).await;
    let replies = std::sync::atomic::AtomicUsize::new(0);
    talk(&linked.app, &user, LiveEngine::OpenaiRealtime, |event| {
        *event == LiveTalkEvent::ReplyDone {}
            && replies.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 1
    })
    .await;

    drop(linked);
    let seen = seen.await.unwrap();
    let kinds: Vec<&str> = seen
        .iter()
        .filter_map(|request| match request {
            Request::Begin { .. } => Some("begin"),
            Request::End {} => Some("end"),
            Request::Key { .. } => Some("key"),
            _ => None,
        })
        .collect();
    assert_eq!(
        kinds,
        ["begin", "key", "end", "begin", "key", "end"],
        "{seen:?}"
    );
}
