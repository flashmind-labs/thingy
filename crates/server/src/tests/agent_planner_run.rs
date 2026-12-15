use super::*;
use crate::protocol::desktop::{KeyPress, TabId};
use flashmind::types::{CompletionStream, FinishReason, Provider};
use std::{collections::VecDeque, sync::Arc};
use tokio::sync::{Notify, mpsc::UnboundedReceiver};

const TREE: &str = "window \"Notes\"\n  [1] button \"New Note\"\n  [2] text field \"Search\"\n  [3] button \"Save as PDF\"\n  [4] button \"Save\"";

const PAGE: &str =
    "# Search\nQuery [1] text field \"Search\" [2] button \"Go\"\n[3] link \"Sign in\" /login";

fn tree() -> Tree {
    Tree {
        app: "Notes".into(),
        window: Some("Notes".into()),
        text: TREE.into(),
        elements: 4,
        truncated: false,
        table: None,
    }
}

/// One reply of the model: written at once, or piece by piece as the test sends it.
enum Script {
    Fixed(Vec<&'static str>),
    Live(UnboundedReceiver<String>),
}

#[derive(Default)]
struct Model {
    replies: Mutex<VecDeque<Script>>,
    asked: Mutex<Vec<Vec<String>>>,
}

impl Model {
    fn with(replies: Vec<Script>) -> Self {
        Self {
            replies: Mutex::new(replies.into()),
            asked: Mutex::default(),
        }
    }

    fn asked(&self) -> Vec<Vec<String>> {
        self.asked.lock().unwrap().clone()
    }
}

#[async_trait]
impl LlmProvider for Model {
    fn name(&self) -> &str {
        "planner-test"
    }

    fn provider(&self) -> Provider {
        Provider::OpenAi
    }

    fn complete(&self, request: CompletionRequest) -> CompletionStream {
        self.asked.lock().unwrap().push(
            request
                .messages
                .iter()
                .map(|message| message.content.clone())
                .collect(),
        );
        let script = self
            .replies
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or(Script::Fixed(vec!["done\n"]));
        Box::pin(async_stream::stream! {
            match script {
                Script::Fixed(pieces) => {
                    for piece in pieces {
                        yield Ok(StreamEvent::ContentDelta(piece.to_owned()));
                    }
                }
                Script::Live(mut pieces) => {
                    while let Some(piece) = pieces.recv().await {
                        yield Ok(StreamEvent::ContentDelta(piece));
                    }
                }
            }
            yield Ok(StreamEvent::Finished(FinishReason::Stop));
        })
    }
}

/// A Mac that does everything asked, failing the requests in `fails`.
#[derive(Default)]
struct Mac {
    asked: Mutex<Vec<Request>>,
    fails: Vec<Request>,
    stopped: bool,
    acted: Notify,
}

impl Mac {
    fn asked(&self) -> Vec<Request> {
        self.asked.lock().unwrap().clone()
    }

    fn actions(&self) -> Vec<Request> {
        self.asked()
            .into_iter()
            .filter(|request| !matches!(request, Request::Tree { .. }))
            .collect()
    }
}

#[async_trait]
impl Hands for Mac {
    async fn ask(&self, request: &Request) -> Result<Reply, MacError> {
        self.asked.lock().unwrap().push(request.clone());

        if self.stopped && !matches!(request, Request::Tree { .. }) {
            return Err(MacError::Stopped);
        }

        if self.fails.contains(request) {
            return Ok(Reply::Failed {
                reason: "it is greyed out".into(),
                missing: None,
            });
        }

        Ok(match request {
            Request::Tree { .. } => Reply::Tree(tree()),
            Request::BrowserRead { .. } => Reply::Page(Page {
                tab: TabId(4),
                title: "Search".into(),
                url: "https://example.com".into(),
                text: PAGE.into(),
                truncated: false,
            }),
            _ => {
                self.acted.notify_one();
                Reply::Done {
                    detail: "did it".into(),
                }
            }
        })
    }
}

#[derive(Default)]
struct Screen {
    words: Mutex<String>,
    started: Mutex<Vec<String>>,
    ended: Mutex<Vec<(String, bool)>>,
}

impl Show for Screen {
    fn said(&self, words: &str) {
        self.words.lock().unwrap().push_str(words);
    }

    fn started(&self, step: &Started) {
        self.started.lock().unwrap().push(step.description.clone());
    }

    fn ended(&self, step: &Step) {
        self.ended
            .lock()
            .unwrap()
            .push((step.output.clone(), step.success));
    }
}

fn brain(model: &Model) -> Brain<'_> {
    Brain {
        provider: model,
        model: "openai:test".parse().unwrap(),
        reasoning: ReasoningLevel::Off,
        user: "alice".into(),
        routing: None,
    }
}

async fn run(model: &Model, mac: &Mac, screen: &Screen, said: &str) -> Outcome {
    let ask = Ask {
        message: said,
        earlier: &[],
        languages: None,
    };
    plan(
        &brain(model),
        mac,
        None,
        screen,
        &ask,
        &CancellationToken::new(),
    )
    .await
}

fn click(index: u32) -> Request {
    Request::Click {
        target: Target::Element { index },
        button: MouseButton::Left,
        count: 1,
    }
}

#[tokio::test]
async fn runs_a_line_before_the_model_finishes_writing() {
    let (write, pieces) = mpsc::unbounded_channel();
    let model = Model::with(vec![Script::Live(pieces)]);
    let mac = Arc::new(Mac::default());
    let screen = Screen::default();

    write.send("click #1\npress cm".to_owned()).unwrap();
    let writing = {
        let mac = mac.clone();
        async move {
            // The click ran while the reply was still being written.
            mac.acted.notified().await;
            assert_eq!(mac.actions(), vec![click(1)]);
            write.send("d+n\ndone\n".to_owned()).unwrap();
        }
    };
    let (outcome, ()) = tokio::join!(run(&model, &mac, &screen, "new note"), writing);

    assert_eq!(outcome.end, End::Done);
    assert_eq!(
        mac.actions(),
        vec![
            click(1),
            Request::Key {
                press: "cmd+n".parse::<KeyPress>().unwrap()
            }
        ]
    );
    assert_eq!(outcome.steps.len(), 2);
    assert_eq!(outcome.steps[0].tool, MacTool::Click);
    assert_eq!(
        *screen.started.lock().unwrap(),
        vec!["click \"New Note\"", "press cmd+n"]
    );
    // One reply did it all: no second model call.
    assert_eq!(model.asked().len(), 1);
    assert!(model.asked()[0][1].contains("[4] button \"Save\""));
    assert!(model.asked()[0][1].contains("The user said: new note"));
}

#[tokio::test]
async fn streams_words_as_they_are_written() {
    let model = Model::with(vec![Script::Fixed(vec![
        "say \"Open",
        "ing it\"\nclick \"save\"\ndone \"Saved.\"\n",
    ])]);
    let mac = Mac::default();
    let screen = Screen::default();
    let outcome = run(&model, &mac, &screen, "save it").await;

    assert_eq!(outcome.end, End::Done);
    // The say line is held; the user reads only the result.
    assert_eq!(*screen.words.lock().unwrap(), "Saved.");
    assert_eq!(outcome.said, "Saved.");
    // "save" is the button named Save, not the longer "Save as PDF".
    assert_eq!(mac.actions(), vec![click(4)]);
}

#[tokio::test]
async fn a_failed_line_skips_the_rest_and_shows_the_screen_again() {
    let model = Model::with(vec![
        Script::Fixed(vec!["click #3\nclick #4\n"]),
        Script::Fixed(vec!["done \"Could not.\"\n"]),
    ]);
    let mac = Mac {
        fails: vec![click(3)],
        ..Mac::default()
    };
    let screen = Screen::default();
    let outcome = run(&model, &mac, &screen, "export").await;

    assert_eq!(outcome.end, End::Done);
    assert_eq!(mac.actions(), vec![click(3)]);
    let asked = model.asked();
    assert_eq!(asked.len(), 2);
    let feedback = asked[1].last().unwrap();
    assert!(feedback.contains("click #3: failed, it is greyed out"));
    assert!(feedback.contains("Frontmost app: Notes"));
    assert_eq!(outcome.steps.len(), 1);
    assert!(!outcome.steps[0].success);
}

#[tokio::test]
async fn an_unknown_name_fails_without_touching_the_mac() {
    let model = Model::with(vec![
        Script::Fixed(vec!["click \"Delete everything\"\n"]),
        Script::Fixed(vec!["say \"It is not there.\"\n"]),
    ]);
    let mac = Mac::default();
    let screen = Screen::default();
    let outcome = run(&model, &mac, &screen, "delete").await;

    assert_eq!(outcome.end, End::Done);
    assert!(mac.actions().is_empty());
    assert!(
        model.asked()[1]
            .last()
            .unwrap()
            .contains("no element named")
    );
}

#[tokio::test]
async fn hands_other_requests_to_the_assistant() {
    let model = Model::with(vec![Script::Fixed(vec![
        "task \"what is on my calendar\"\nclick #1\n",
    ])]);
    let mac = Mac::default();
    let screen = Screen::default();
    let outcome = run(&model, &mac, &screen, "what is on my calendar").await;

    assert_eq!(outcome.end, End::Task("what is on my calendar".into()));
    assert!(mac.actions().is_empty());
    assert!(outcome.steps.is_empty());
}

#[tokio::test]
async fn a_plain_answer_ends_after_one_reply() {
    let model = Model::with(vec![Script::Fixed(vec!["It is the Notes app.\n"])]);
    let mac = Mac::default();
    let screen = Screen::default();
    let outcome = run(&model, &mac, &screen, "which app is this").await;

    assert_eq!(outcome.end, End::Done);
    assert_eq!(outcome.said, "It is the Notes app.");
    assert_eq!(model.asked().len(), 1);
}

#[tokio::test]
async fn look_and_open_end_the_reply_and_show_the_screen() {
    let model = Model::with(vec![
        Script::Fixed(vec!["open \"Notes\"\nclick #1\n"]),
        Script::Fixed(vec!["find \"save\"\n"]),
        Script::Fixed(vec!["done\n"]),
    ]);
    let mac = Mac::default();
    let screen = Screen::default();
    let outcome = run(&model, &mac, &screen, "open notes").await;

    assert_eq!(outcome.end, End::Done);
    // The click written after open waited for the model to see the screen.
    assert_eq!(
        mac.actions(),
        vec![Request::Open {
            target: "Notes".into()
        }]
    );
    let asked = model.asked();
    assert!(asked[1].last().unwrap().contains("[1] button \"New Note\""));
    let found = asked[2].last().unwrap();
    assert!(found.contains("[3] button \"Save as PDF\""));
    assert!(!found.contains("New Note"));
}

#[tokio::test]
async fn stop_on_the_mac_ends_the_turn() {
    let model = Model::with(vec![Script::Fixed(vec!["click #1\nclick #2\n"])]);
    let mac = Mac {
        stopped: true,
        ..Mac::default()
    };
    let screen = Screen::default();
    let outcome = run(&model, &mac, &screen, "go").await;

    assert_eq!(outcome.end, End::MacStopped);
    assert_eq!(mac.actions(), vec![click(1)]);
}

#[tokio::test]
async fn a_cancelled_turn_stops_at_once() {
    let (_write, pieces) = mpsc::unbounded_channel();
    let model = Model::with(vec![Script::Live(pieces)]);
    let mac = Mac::default();
    let screen = Screen::default();
    let cancel = CancellationToken::new();
    let ask = Ask {
        message: "go",
        earlier: &[],
        languages: None,
    };
    let brain = brain(&model);
    let planning = plan(&brain, &mac, None, &screen, &ask, &cancel);
    cancel.cancel();

    assert_eq!(planning.await.end, End::Cancelled);
}

#[test]
fn reads_list_lines_and_finds_names() {
    assert_eq!(
        element("    [12] button \"Say \\\"hi\\\"\" (disabled)"),
        Some((12, "button".into(), "Say \"hi\"".into()))
    );
    assert_eq!(element("  text \"no number\""), None);
    assert_eq!(named(TREE, "SAVE"), Some(4));
    assert_eq!(named(TREE, "save as"), Some(3));
    assert_eq!(named(TREE, "search"), Some(2));
    assert_eq!(named(TREE, "nothing"), None);
}

#[tokio::test]
async fn a_screenshot_never_comes_first() {
    let model = Model::with(vec![
        Script::Fixed(vec!["screenshot \"the save button\"\n"]),
        Script::Fixed(vec!["click \"Save\"\ndone\n"]),
    ]);
    let mac = Mac::default();
    let screen = Screen::default();
    let outcome = run(&model, &mac, &screen, "save it").await;

    assert_eq!(outcome.end, End::Done);
    // No screenshot was asked of the Mac, and no step was shown for it.
    assert_eq!(mac.actions(), vec![click(4)]);
    assert_eq!(*screen.started.lock().unwrap(), vec!["click \"Save\""]);
    assert!(model.asked()[1].last().unwrap().contains("act first"));
}

#[tokio::test]
async fn reads_and_uses_the_page_in_chrome() {
    let model = Model::with(vec![
        Script::Fixed(vec!["page\n"]),
        Script::Fixed(vec![
            "page type \"search\" \"rust\" submit\npage click \"Sign in\"\ndone\n",
        ]),
    ]);
    let mac = Mac::default();
    let screen = Screen::default();
    let outcome = run(&model, &mac, &screen, "search rust").await;

    assert_eq!(outcome.end, End::Done);
    assert_eq!(
        mac.actions(),
        vec![
            Request::BrowserRead {
                tab: None,
                max_chars: PAGE_CHARS
            },
            Request::BrowserType {
                tab: None,
                element: ElementRef(1),
                text: "rust".into(),
                submit: true
            },
            Request::BrowserClick {
                tab: None,
                element: ElementRef(3)
            },
        ]
    );
    assert!(
        model.asked()[1]
            .last()
            .unwrap()
            .contains("[2] button \"Go\"")
    );
    assert_eq!(
        *screen.started.lock().unwrap(),
        vec![
            "read the page",
            "type \"rust\" on the page",
            "click \"Sign in\" on the page"
        ]
    );
}

#[test]
fn finds_elements_written_inside_page_lines() {
    assert_eq!(
        page_elements("Query [1] text field \"Search\" [2] button [x] \"Go\""),
        vec![
            (1, "text field".into(), "Search".into()),
            (2, "button [x]".into(), "Go".into())
        ]
    );
    assert_eq!(page_named(PAGE, "go"), Some(2));
    assert_eq!(page_named(PAGE, "sign"), Some(3));
}

#[tokio::test]
async fn shows_only_the_result_not_every_step_line() {
    let model = Model::with(vec![Script::Fixed(vec![
        "say \"Opening notes\"\nclick #1\nsay \"PRs and issues listed.\"\ndone \"Opened \u{2014} 64 notifications.\"\n",
    ])]);
    let mac = Mac::default();
    let screen = Screen::default();
    let outcome = run(&model, &mac, &screen, "open my notifications").await;

    assert_eq!(outcome.said, "Opened, 64 notifications.");
    assert_eq!(*screen.words.lock().unwrap(), "Opened, 64 notifications.");
}

#[tokio::test]
async fn a_turn_without_done_shows_its_last_line() {
    let model = Model::with(vec![Script::Fixed(vec![
        "say \"Opening notes\"\nsay \"The Save button is greyed out.\"\n",
    ])]);
    let mac = Mac::default();
    let screen = Screen::default();
    let outcome = run(&model, &mac, &screen, "save it").await;

    assert_eq!(outcome.said, "The Save button is greyed out.");
}
