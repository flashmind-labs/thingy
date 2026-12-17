use super::*;
use crate::protocol::desktop::{
    ActTiming, Acted, CommandRun, KeyPress, ScreenUpdate, Screenshot, TabId, TableId,
};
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

/// The screen a Mac that keeps tables sends with a spoken message.
fn tabled() -> Tree {
    Tree {
        table: Some(TableId(7)),
        ..tree()
    }
}

/// The screen after an action, on table 8.
fn after() -> Tree {
    Tree {
        app: "Notes".into(),
        window: Some("Export".into()),
        text: "[1] button \"Export PDF\" @40,12\n[2] button \"Cancel\" @90,12".into(),
        elements: 2,
        truncated: false,
        table: Some(TableId(8)),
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
    /// Per call, per message, whether it held a picture.
    pictures: Mutex<Vec<Vec<bool>>>,
    /// Per call, the picture its last message held.
    images: Mutex<Vec<Option<String>>>,
    /// What the judgments say, in turn, then that it is done and nothing
    /// is stale; and what each was asked.
    judgments: Mutex<VecDeque<&'static str>>,
    judged: Mutex<Vec<String>>,
    /// What the route judgments say, in turn, then that the screen is
    /// meant; and what each was asked.
    routes: Mutex<VecDeque<&'static str>>,
    routed: Mutex<Vec<String>>,
    /// What the fast picks say, in turn, and how many were asked.
    picks: Mutex<VecDeque<&'static str>>,
    picked: Mutex<usize>,
}

impl Model {
    fn with(replies: Vec<Script>) -> Self {
        Self {
            replies: Mutex::new(replies.into()),
            asked: Mutex::default(),
            pictures: Mutex::default(),
            images: Mutex::default(),
            judgments: Mutex::default(),
            judged: Mutex::default(),
            routes: Mutex::default(),
            routed: Mutex::default(),
            picks: Mutex::default(),
            picked: Mutex::default(),
        }
    }

    fn picking(self, picks: Vec<&'static str>) -> Self {
        *self.picks.lock().unwrap() = picks.into();
        self
    }

    fn picked(&self) -> usize {
        *self.picked.lock().unwrap()
    }

    fn routing(self, routes: Vec<&'static str>) -> Self {
        *self.routes.lock().unwrap() = routes.into();
        self
    }

    fn routed(&self) -> Vec<String> {
        self.routed.lock().unwrap().clone()
    }

    fn judging(self, judgments: Vec<&'static str>) -> Self {
        *self.judgments.lock().unwrap() = judgments.into();
        self
    }

    fn judged(&self) -> Vec<String> {
        self.judged.lock().unwrap().clone()
    }

    fn asked(&self) -> Vec<Vec<String>> {
        self.asked.lock().unwrap().clone()
    }

    fn pictures(&self) -> Vec<Vec<bool>> {
        self.pictures.lock().unwrap().clone()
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
        // The fast pick is answered apart from the planner's replies.
        if request.messages[0]
            .content
            .starts_with("You turn one spoken command")
        {
            *self.picked.lock().unwrap() += 1;
            let answer = self
                .picks
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or("{\"do\": \"none\", \"sure\": 0}");
            return Box::pin(async_stream::stream! {
                yield Ok(StreamEvent::ContentDelta(answer.to_owned()));
                yield Ok(StreamEvent::Finished(FinishReason::Stop));
            });
        }

        // A judgment is answered apart from the planner's replies.
        // Where a request goes is answered apart from the other judgments.
        if request.messages[0].content.contains("\n- apps:") {
            self.routed
                .lock()
                .unwrap()
                .push(request.messages[1].content.clone());
            let answer = self
                .routes
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or("{\"apps\": 0, \"why\": \"about the screen\"}");
            return Box::pin(async_stream::stream! {
                yield Ok(StreamEvent::ContentDelta(answer.to_owned()));
                yield Ok(StreamEvent::Finished(FinishReason::Stop));
            });
        }

        if request.messages[0].content.starts_with("You judge") {
            self.judged
                .lock()
                .unwrap()
                .push(request.messages[1].content.clone());
            let answer = self
                .judgments
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or("{\"done\": 1, \"stale\": 0}");
            return Box::pin(async_stream::stream! {
                yield Ok(StreamEvent::ContentDelta(answer.to_owned()));
                yield Ok(StreamEvent::Finished(FinishReason::Stop));
            });
        }

        self.images.lock().unwrap().push(
            request
                .messages
                .last()
                .and_then(|message| message.parts.as_ref())
                .and_then(|parts| {
                    parts.iter().find_map(|part| match part {
                        ContentPart::Image { data, .. } => Some(data.clone()),
                        _ => None,
                    })
                }),
        );
        self.asked.lock().unwrap().push(
            request
                .messages
                .iter()
                .map(|message| message.content.clone())
                .collect(),
        );
        self.pictures.lock().unwrap().push(
            request
                .messages
                .iter()
                .map(|message| {
                    message
                        .parts
                        .iter()
                        .flatten()
                        .any(|part| matches!(part, ContentPart::Image { .. }))
                })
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
    /// Actions leave the screen as it was.
    unchanged: bool,
    /// The link breaks for reading the screen.
    lost: bool,
    /// What reading the screen gives, when not `tree()`.
    screen: Option<Tree>,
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

        if self.lost && matches!(request, Request::Tree { .. }) {
            return Err(MacError::Lost("connection lost".into()));
        }

        if self.fails.contains(request) {
            return Ok(Reply::Failed {
                reason: "it is greyed out".into(),
                missing: None,
            });
        }

        Ok(match request {
            Request::Tree { .. } => Reply::Tree(self.screen.clone().unwrap_or_else(tree)),
            Request::Act { .. } => {
                self.acted.notify_one();
                Reply::Acted(Acted {
                    detail: "Pressed it.".into(),
                    screen: Some(if self.unchanged { tabled() } else { after() }),
                    changed: !self.unchanged,
                    timing: ActTiming::default(),
                })
            }
            Request::Screenshot { .. } => Reply::Screenshot(Screenshot {
                jpeg: vec![1, 2, 3],
                width: 1280,
                height: 800,
                screen_width: 1440,
                screen_height: 900,
            }),
            Request::RunCommand { .. } => Reply::Ran(CommandRun {
                exit_code: Some(0),
                stdout: "ripgrep".into(),
                stderr: String::new(),
                timed_out: false,
            }),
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
        pick: None,
        sees_images: false,
    }
}

async fn run(model: &Model, mac: &Mac, screen: &Screen, said: &str) -> Outcome {
    let ask = Ask {
        message: said,
        earlier: &[],
        languages: None,
        screen: None,
        closed_before: false,
        apps: &[],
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
    let outcome = run(&model, &mac, &screen, "open notes and save it").await;

    assert_eq!(outcome.end, End::Done);
    // On a Mac that sends no screen with its steps, the click written after open waited for the model to see the screen.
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
        screen: None,
        closed_before: false,
        apps: &[],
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

#[test]
fn like_names_the_like_button_not_the_post_around_it() {
    let post = "\
  [60] group \"Someone @someone 5h a post that everyone likes\" @750,700
    [61] link \"5h\" @700,420
    [62] image \"Image\" @750,620
    [66] button \"12 Replies. Reply\" @590,900
    [67] button \"226 Likes. Like\" @860,900";

    assert_eq!(named(post, "Like"), Some(67));
    assert_eq!(named(post, "226 Likes. Like"), Some(67));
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
async fn see_shows_the_model_a_picture_once() {
    let model = Model::with(vec![
        Script::Fixed(vec!["see \"the posts\"\n"]),
        Script::Fixed(vec!["look\n"]),
        Script::Fixed(vec!["done \"Three posts.\"\n"]),
    ]);
    let mac = Mac::default();
    let screen = Screen::default();
    let ask = Ask {
        message: "which posts can you see?",
        earlier: &[],
        languages: None,
        screen: None,
        closed_before: false,
        apps: &[],
    };
    let brain = Brain {
        sees_images: true,
        ..brain(&model)
    };
    let outcome = plan(&brain, &mac, None, &screen, &ask, &CancellationToken::new()).await;

    assert_eq!(outcome.end, End::Done);
    // Seeing is not refused while the list holds elements and nothing acted.
    assert_eq!(
        mac.actions(),
        vec![Request::Screenshot {
            max_side: ROUTINE_SIDE
        }]
    );
    assert_eq!(
        *screen.started.lock().unwrap(),
        vec!["look at the screen", "look at the screen"]
    );
    assert_eq!(outcome.steps[0].tool, MacTool::Screenshot);
    // The reply after see has the picture; the one after that no longer does.
    let sent = model.pictures();
    assert_eq!(sent[1].last(), Some(&true));
    assert!(!sent[2].iter().any(|&picture| picture));
    assert!(model.asked()[1].last().unwrap().contains("is attached"));
}

#[tokio::test]
async fn see_describes_the_screen_for_a_model_that_cannot() {
    let model = Model::with(vec![
        Script::Fixed(vec!["see\n"]),
        Script::Fixed(vec!["done\n"]),
    ]);
    let mac = Mac::default();
    let screen = Screen::default();
    let outcome = run(&model, &mac, &screen, "what does it say?").await;

    assert_eq!(outcome.end, End::Done);
    // With no describer either, nothing is taken and the model is told.
    assert!(mac.actions().is_empty());
    assert!(model.pictures().iter().flatten().all(|&picture| !picture));
    assert!(
        model.asked()[1]
            .last()
            .unwrap()
            .contains("no model here reads screenshots")
    );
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

async fn run_on(
    model: &Model,
    mac: &Mac,
    screen: &Screen,
    describer: Option<&Describer>,
    sent: &Tree,
    said: &str,
) -> Outcome {
    let ask = Ask {
        message: said,
        earlier: &[],
        languages: None,
        screen: Some(sent),
        closed_before: false,
        apps: &[],
    };
    plan(
        &brain(model),
        mac,
        describer,
        screen,
        &ask,
        &CancellationToken::new(),
    )
    .await
}

#[tokio::test]
async fn the_screen_sent_with_the_message_is_not_read_again() {
    let model = Model::with(vec![Script::Fixed(vec!["done \"Nothing to do.\"\n"])]);
    let mac = Mac::default();
    let screen = Screen::default();
    let outcome = run_on(&model, &mac, &screen, None, &tabled(), "hi").await;

    assert_eq!(outcome.end, End::Done);
    assert!(mac.asked().is_empty());
    assert!(model.asked()[0][1].contains("[4] button \"Save\""));
}

#[tokio::test]
async fn acts_by_table_ref_and_sees_the_screen_it_left() {
    let model = Model::with(vec![
        Script::Fixed(vec!["click \"Save as PDF\"\npress return\n"]),
        Script::Fixed(vec!["click \"Export PDF\"\ndone\n"]),
    ]);
    let mac = Mac::default();
    let screen = Screen::default();
    let outcome = run_on(&model, &mac, &screen, None, &tabled(), "export").await;

    assert_eq!(outcome.end, End::Done);
    let act = |target, settle_ms| Request::Act {
        action: Box::new(Request::Click {
            target,
            button: MouseButton::Left,
            count: 1,
        }),
        settle_ms,
        max_elements: MAX_ELEMENTS,
    };
    let actions = mac.asked();
    // Lines written against table 7 keep naming table 7, even once the screen changed.
    assert_eq!(
        actions[0],
        act(
            Target::Ref {
                table: TableId(7),
                index: 3
            },
            SETTLE_CLICK_MS
        )
    );
    assert!(
        matches!(&actions[1], Request::Act { action, .. } if matches!(**action, Request::Key { .. }))
    );
    // The next reply was given the new screen, and acted on table 8 without a look.
    assert_eq!(
        actions[2],
        act(
            Target::Ref {
                table: TableId(8),
                index: 1
            },
            SETTLE_CLICK_MS
        )
    );
    assert_eq!(actions.len(), 3);
    assert!(model.asked()[1].last().unwrap().contains("The screen now:"));
    assert!(model.asked()[1].last().unwrap().contains("Export PDF"));
}

#[tokio::test]
async fn an_unlisted_name_is_clicked_where_the_vision_model_finds_it() {
    let model = Model::with(vec![Script::Fixed(vec![
        "click \"the blue paper plane\"\ndone\n",
    ])]);
    let eyes = Arc::new(Model::with(vec![Script::Fixed(vec!["412 88"])]));
    let describer = Describer {
        provider: eyes.clone(),
        model: "openai:test".parse().unwrap(),
        user: "alice".into(),
    };
    let mac = Mac::default();
    let screen = Screen::default();
    let outcome = run_on(&model, &mac, &screen, Some(&describer), &tabled(), "send").await;

    assert_eq!(outcome.end, End::Done);
    let asked = mac.asked();
    assert!(matches!(asked[0], Request::Screenshot { .. }));
    assert_eq!(
        asked[1],
        Request::Act {
            action: Box::new(Request::Click {
                target: Target::Point { x: 412.0, y: 88.0 },
                button: MouseButton::Left,
                count: 1,
            }),
            settle_ms: SETTLE_CLICK_MS,
            max_elements: MAX_ELEMENTS,
        }
    );
    assert_eq!(
        *screen.started.lock().unwrap(),
        vec!["click \"the blue paper plane\""]
    );
}

#[test]
fn a_loose_description_picks_the_element_it_means() {
    assert_eq!(fuzzy(TREE, "the save as pdf button"), Some(3));
    assert_eq!(fuzzy(TREE, "new note"), Some(1));
    assert_eq!(fuzzy(TREE, "search field"), Some(2));
    assert_eq!(fuzzy(TREE, "the button"), None);
    assert_eq!(fuzzy(TREE, "trash"), None);
}

#[test]
fn reads_a_point_from_the_vision_model() {
    use crate::agent::images::point_in;

    assert_eq!(point_in("412 88", (1280, 800)), Some((412.0, 88.0)));
    assert_eq!(point_in("(412, 88).", (1280, 800)), Some((412.0, 88.0)));
    assert_eq!(point_in("none", (1280, 800)), None);
    assert_eq!(point_in("2000 88", (1280, 800)), None);
}

#[tokio::test]
async fn quitting_or_closing_the_window_needs_the_users_words() {
    let model = Model::with(vec![
        Script::Fixed(vec!["press cmd+q\n"]),
        Script::Fixed(vec!["done \"Which one?\"\n"]),
    ]);
    let mac = Mac::default();
    let screen = Screen::default();
    let outcome = run(&model, &mac, &screen, "Close it. Okay.").await;

    assert_eq!(outcome.end, End::Done);
    // The Mac never got the key.
    assert!(mac.actions().is_empty(), "{:?}", mac.actions());
    let feedback = model.asked()[1].last().unwrap().clone();
    assert!(
        feedback.contains("press cmd+q: failed, refused: cmd+q quits the whole app"),
        "{feedback}"
    );

    let model = Model::with(vec![Script::Fixed(vec!["press cmd+q\ndone\n"])]);
    let mac = Mac::default();
    run(&model, &mac, &screen, "quit Notes").await;
    assert_eq!(
        mac.actions(),
        vec![Request::Key {
            press: "cmd+q".parse::<KeyPress>().unwrap()
        }]
    );
}

#[tokio::test]
async fn close_it_right_after_a_close_presses_nothing() {
    let model = Model::with(vec![
        Script::Fixed(vec!["press cmd+w\npress cmd+w\n"]),
        Script::Fixed(vec!["done \"Which tab?\"\n"]),
    ]);
    let mac = Mac::default();
    let screen = Screen::default();
    let ask = Ask {
        message: "Close it. Okay.",
        earlier: &[],
        languages: None,
        screen: None,
        closed_before: true,
        apps: &[],
    };
    let outcome = plan(
        &brain(&model),
        &mac,
        None,
        &screen,
        &ask,
        &CancellationToken::new(),
    )
    .await;

    assert_eq!(outcome.end, End::Done);
    assert!(mac.actions().is_empty(), "{:?}", mac.actions());
    assert!(outcome.steps.is_empty());
}

#[tokio::test]
async fn one_unnamed_close_closes_one_tab() {
    let model = Model::with(vec![
        Script::Fixed(vec!["press cmd+w\npress cmd+w\n"]),
        Script::Fixed(vec!["done\n"]),
    ]);
    let mac = Mac::default();
    let screen = Screen::default();
    run(&model, &mac, &screen, "Now close this screen.").await;

    assert_eq!(
        mac.actions(),
        vec![Request::Key {
            press: "cmd+w".parse::<KeyPress>().unwrap()
        }]
    );
}

#[tokio::test]
async fn a_broken_link_ends_the_turn_instead_of_claiming_a_result() {
    let model = Model::with(vec![
        Script::Fixed(vec!["press cmd+w\nlook\n"]),
        Script::Fixed(vec!["done \"Closed the Explore screen.\"\n"]),
    ]);
    let mac = Mac {
        lost: true,
        ..Mac::default()
    };
    let screen = Screen::default();
    let outcome = run_on(
        &model,
        &mac,
        &screen,
        None,
        &tree(),
        "Now close this screen.",
    )
    .await;

    assert!(matches!(outcome.end, End::Failed(_)), "{:?}", outcome.end);
    // The model was not asked again, so it claimed nothing.
    assert_eq!(model.asked().len(), 1);
    assert!(!outcome.said.contains("Closed"));
}

/// Chrome in front, on a Mac that keeps tables.
fn chrome() -> Tree {
    Tree {
        app: "Chrome".into(),
        ..tabled()
    }
}

fn acted(request: Request, settle_ms: u32) -> Request {
    Request::Act {
        action: Box::new(request),
        settle_ms,
        max_elements: MAX_ELEMENTS,
    }
}

#[tokio::test]
async fn one_reply_opens_and_clicks_by_name_on_the_new_screen() {
    let model = Model::with(vec![Script::Fixed(vec![
        "open \"Notes\"\nclick \"Export PDF\"\ndone \"Exported.\"\n",
    ])]);
    let mac = Mac::default();
    let screen = Screen::default();
    let outcome = run_on(&model, &mac, &screen, None, &tabled(), "export my note").await;

    assert_eq!(outcome.end, End::Done);
    assert_eq!(outcome.said, "Exported.");
    assert_eq!(model.asked().len(), 1);
    assert_eq!(
        mac.asked(),
        vec![
            acted(
                Request::Open {
                    target: "Notes".into()
                },
                SETTLE_OPEN_MS
            ),
            acted(
                Request::Click {
                    target: Target::Ref {
                        table: TableId(8),
                        index: 1
                    },
                    button: MouseButton::Left,
                    count: 1,
                },
                SETTLE_CLICK_MS
            ),
        ]
    );
}

#[tokio::test]
async fn a_number_after_open_waits_for_the_model_to_see_the_screen() {
    let model = Model::with(vec![
        Script::Fixed(vec!["open \"Notes\"\nclick #1\n"]),
        Script::Fixed(vec!["done\n"]),
    ]);
    let mac = Mac::default();
    let screen = Screen::default();
    run_on(&model, &mac, &screen, None, &tabled(), "export my note").await;

    assert_eq!(mac.actions().len(), 1);
    let results = model.asked()[1].last().unwrap().clone();
    assert!(results.contains("numbers are not known yet"), "{results}");
}

#[tokio::test]
async fn a_click_that_changes_nothing_asks_the_model_again() {
    let model = Model::with(vec![
        Script::Fixed(vec!["click #4\npress return\ndone\n"]),
        Script::Fixed(vec!["done \"It did not save.\"\n"]),
    ]);
    let mac = Mac {
        unchanged: true,
        ..Mac::default()
    };
    let screen = Screen::default();
    let outcome = run_on(&model, &mac, &screen, None, &tabled(), "save it").await;

    assert_eq!(outcome.said, "It did not save.");
    assert_eq!(mac.actions().len(), 1);
    let results = model.asked()[1].last().unwrap().clone();
    assert!(results.contains("the screen did not change"), "{results}");
}

#[tokio::test]
async fn a_click_deep_in_a_page_that_changed_its_list_goes_on() {
    // The Mac saw no change, but the screen it sent back reads differently.
    let model = Model::with(vec![Script::Fixed(vec!["click #4\ndone \"Liked.\"\n"])]);
    let mac = Mac {
        unchanged: true,
        ..Mac::default()
    };
    let screen = Screen::default();
    let sent = Tree {
        text: format!("{TREE}\n  [5] check box \"2 Likes. Like\""),
        elements: 5,
        ..tabled()
    };
    let outcome = run_on(&model, &mac, &screen, None, &sent, "like it").await;

    assert_eq!(outcome.said, "Liked.");
    assert_eq!(model.asked().len(), 1);
}

#[tokio::test]
async fn closes_the_tab_with_no_model() {
    let model = Model::default();
    let mac = Mac::default();
    let screen = Screen::default();
    let outcome = run_on(&model, &mac, &screen, None, &chrome(), "Close this tab.").await;

    assert_eq!(outcome.end, End::Done);
    assert_eq!(outcome.said, "Closed the tab.");
    assert!(model.asked().is_empty());
    assert_eq!(
        mac.asked(),
        vec![acted(
            Request::Key {
                press: "cmd+w".parse().unwrap()
            },
            SETTLE_KEY_MS
        )]
    );
}

#[tokio::test]
async fn a_shortcut_that_changes_nothing_goes_to_the_model() {
    let model = Model::with(vec![Script::Fixed(vec!["done \"No tab to close.\"\n"])]);
    let mac = Mac {
        unchanged: true,
        ..Mac::default()
    };
    let screen = Screen::default();
    let outcome = run_on(&model, &mac, &screen, None, &chrome(), "close this tab").await;

    assert_eq!(outcome.said, "No tab to close.");
    let first = model.asked()[0].last().unwrap().clone();
    assert!(first.contains("Already tried for this request"), "{first}");
    assert!(first.contains("press cmd+w"), "{first}");
}

/// A Mac that pushes its screen: Chrome on a new tab with "github.com"
/// typed in the address bar, where Return opens nothing and opening the
/// address shows GitHub.
#[derive(Default)]
struct Pushing {
    mac: Mac,
    screens: super::screen::Screens,
    /// What a click shows, pushed once it ran.
    clicked: Mutex<Option<ScreenUpdate>>,
}

fn chrome_update(window: &str, url: &str, focused: Option<&str>, table: u64) -> ScreenUpdate {
    ScreenUpdate {
        seq: table,
        tree: Tree {
            app: "Google Chrome".into(),
            window: Some(window.into()),
            text: "[1] text field \"Address and search bar\" @300,40".into(),
            elements: 1,
            truncated: false,
            table: Some(TableId(table)),
        },
        focused: focused.map(Into::into),
        url: Some(url.into()),
        loading: false,
        noticed: Vec::new(),
        frame: None,
        held: None,
    }
}

#[async_trait]
impl Hands for Pushing {
    async fn ask(&self, request: &Request) -> Result<Reply, MacError> {
        let reply = self.mac.ask(request).await;

        if let Request::Open { target } = request {
            self.screens
                .push(chrome_update("GitHub", &format!("{target}/"), None, 21));
        }

        if let Request::Click { .. } = request
            && let Some(update) = self.clicked.lock().unwrap().take()
        {
            self.screens.push(update);
        }

        reply
    }

    fn screens(&self) -> Option<&super::screen::Screens> {
        Some(&self.screens)
    }
}

#[tokio::test(start_paused = true)]
async fn return_that_opens_no_page_is_retried_and_the_model_hears_what_happened() {
    let model = Model::with(vec![
        Script::Fixed(vec!["press return\n"]),
        Script::Fixed(vec!["done\n"]),
    ]);
    let pushing = Pushing::default();
    pushing.screens.push(chrome_update(
        "New Tab",
        "chrome://newtab/",
        Some("text field \"Address and search bar\" = \"github.com\""),
        20,
    ));
    let screen = Screen::default();
    let ask = Ask {
        message: "show me what is new",
        earlier: &[],
        languages: None,
        screen: Some(&tabled()),
        closed_before: false,
        apps: &[],
    };
    let outcome = plan(
        &brain(&model),
        &pushing,
        None,
        &screen,
        &ask,
        &CancellationToken::new(),
    )
    .await;

    assert_eq!(outcome.end, End::Done);
    // The pushed screen, not the one sent with the message, went first.
    assert!(model.asked()[0][1].contains("Google Chrome"));
    let return_key = Request::Key {
        press: "return".parse().unwrap(),
    };
    // Plain requests: the server waits on the pushes, not the Mac.
    assert_eq!(
        pushing.mac.asked(),
        vec![
            return_key.clone(),
            return_key,
            Request::Open {
                target: "https://github.com".into()
            },
        ]
    );
    let output = &outcome.steps[0].output;
    assert!(output.contains("pressed Return again"), "{output}");
    assert!(output.contains("opened https://github.com"), "{output}");
    assert!(
        output.contains("the window is \"GitHub\"; the page is https://github.com/"),
        "{output}"
    );
    let told = model.asked()[1].last().unwrap().clone();
    assert!(told.contains("The screen now:"), "{told}");
    assert!(told.contains("window \"GitHub\""), "{told}");
}

#[tokio::test(start_paused = true)]
async fn a_click_that_changes_nothing_says_so() {
    let model = Model::with(vec![
        Script::Fixed(vec!["click \"Address and search bar\"\n"]),
        Script::Fixed(vec!["done\n"]),
    ]);
    let pushing = Pushing::default();
    pushing
        .screens
        .push(chrome_update("GitHub", "https://github.com/", None, 20));
    let screen = Screen::default();
    let outcome = plan(
        &brain(&model),
        &pushing,
        None,
        &screen,
        &Ask {
            message: "click the bar",
            earlier: &[],
            languages: None,
            screen: None,
            closed_before: false,
            apps: &[],
        },
        &CancellationToken::new(),
    )
    .await;

    assert_eq!(outcome.end, End::Done);
    let output = &outcome.steps[0].output;
    assert!(
        output.contains("nothing on the screen changed within 1500 ms; the click may have missed"),
        "{output}"
    );
}

fn picture(seq: u64, jpeg: Vec<u8>) -> Frame {
    Frame {
        seq,
        jpeg,
        width: 1280,
        height: 800,
        display: crate::protocol::desktop::Display {
            x: 0.0,
            y: 0.0,
            width: 1600.0,
            height: 1000.0,
        },
    }
}

#[tokio::test(start_paused = true)]
async fn a_click_that_only_changed_the_picture_skips_the_done_after_it() {
    let model = Model::with(vec![
        Script::Fixed(vec![
            "click \"Address and search bar\"\n",
            "done \"Opened the post.\"\n",
        ]),
        Script::Fixed(vec!["done \"The post did not open.\"\n"]),
    ]);
    let pushing = Pushing::default();
    pushing.screens.push(ScreenUpdate {
        frame: Some(picture(1, vec![1, 1, 1])),
        ..chrome_update("Home / X", "https://x.com/home", None, 20)
    });
    // A hover redraws the post: the list and the page stay the same.
    *pushing.clicked.lock().unwrap() = Some(ScreenUpdate {
        frame: Some(picture(2, vec![2, 2, 2])),
        ..chrome_update("Home / X", "https://x.com/home", None, 20)
    });
    let screen = Screen::default();
    let brain = Brain {
        sees_images: true,
        ..brain(&model)
    };
    let outcome = plan(
        &brain,
        &pushing,
        None,
        &screen,
        &Ask {
            message: "open the post",
            earlier: &[],
            languages: None,
            screen: None,
            closed_before: false,
            apps: &[],
        },
        &CancellationToken::new(),
    )
    .await;

    assert_eq!(outcome.end, End::Done);
    // The done in the same reply as the click was skipped, and the model
    // asked again with what the click did.
    assert_eq!(model.asked().len(), 2);
    let told = model.asked()[1].last().unwrap().clone();
    assert!(told.contains("the click may not have landed"), "{told}");
}

#[tokio::test(start_paused = true)]
async fn every_reply_sees_the_newest_picture_of_the_screen() {
    let model = Model::with(vec![
        Script::Fixed(vec!["click \"Address and search bar\"\n"]),
        Script::Fixed(vec!["done\n"]),
    ]);
    let pushing = Pushing::default();
    pushing.screens.push(ScreenUpdate {
        frame: Some(picture(1, vec![1, 1, 1])),
        ..chrome_update("GitHub", "https://github.com/", None, 20)
    });
    // The click only redraws pixels: the list reads the same.
    *pushing.clicked.lock().unwrap() = Some(ScreenUpdate {
        frame: Some(picture(2, vec![2, 2, 2])),
        ..chrome_update("GitHub", "https://github.com/", None, 20)
    });
    let screen = Screen::default();
    let brain = Brain {
        sees_images: true,
        ..brain(&model)
    };
    let outcome = plan(
        &brain,
        &pushing,
        None,
        &screen,
        &Ask {
            message: "click the bar",
            earlier: &[],
            languages: None,
            screen: None,
            closed_before: false,
            apps: &[],
        },
        &CancellationToken::new(),
    )
    .await;

    assert_eq!(outcome.end, End::Done);
    // A picture with the first message, then the newest with the results,
    // the one before it gone from the history.
    let images = model.images.lock().unwrap().clone();
    assert_eq!(
        images,
        vec![
            Some(STANDARD.encode([1, 1, 1])),
            Some(STANDARD.encode([2, 2, 2]))
        ]
    );
    let sent = model.pictures();
    assert_eq!(sent[1].iter().filter(|&&picture| picture).count(), 1);
    let first = &model.asked()[0][1];
    assert!(
        first.contains("1280 by 800 pixels of a display of 1600 by 1000 points"),
        "{first}"
    );
    assert!(first.contains("pixel x * 0.80, y * 0.80"), "{first}");
    // Pixels alone changing is told as such, not as nothing changing.
    let output = &outcome.steps[0].output;
    assert!(
        output.contains("the picture changed, the listed elements did not"),
        "{output}"
    );
    // No screenshot was asked for: the pictures came pushed.
    assert!(
        !pushing
            .mac
            .asked()
            .iter()
            .any(|request| matches!(request, Request::Screenshot { .. }))
    );
}

#[tokio::test(start_paused = true)]
async fn a_model_that_cannot_see_gets_only_the_list() {
    let model = Model::with(vec![Script::Fixed(vec!["done\n"])]);
    let pushing = Pushing::default();
    pushing.screens.push(ScreenUpdate {
        frame: Some(picture(1, vec![1, 1, 1])),
        ..chrome_update("GitHub", "https://github.com/", None, 20)
    });
    let screen = Screen::default();
    plan(
        &brain(&model),
        &pushing,
        None,
        &screen,
        &Ask {
            message: "what is new",
            earlier: &[],
            languages: None,
            screen: None,
            closed_before: false,
            apps: &[],
        },
        &CancellationToken::new(),
    )
    .await;

    assert_eq!(*model.images.lock().unwrap(), vec![None]);
    assert!(!model.asked()[0][1].contains("attached picture"));
}

#[tokio::test(start_paused = true)]
async fn see_on_a_mac_that_pushes_pictures_asks_it_for_none() {
    let model = Model::with(vec![
        Script::Fixed(vec!["see \"the posts\"\n"]),
        Script::Fixed(vec!["done \"Two posts.\"\n"]),
    ]);
    let pushing = Pushing::default();
    pushing.screens.push(ScreenUpdate {
        frame: Some(picture(1, vec![1, 1, 1])),
        ..chrome_update("X", "https://x.com/home", None, 20)
    });
    let screen = Screen::default();
    let brain = Brain {
        sees_images: true,
        ..brain(&model)
    };
    let outcome = plan(
        &brain,
        &pushing,
        None,
        &screen,
        &Ask {
            message: "which posts are there",
            earlier: &[],
            languages: None,
            screen: None,
            closed_before: false,
            apps: &[],
        },
        &CancellationToken::new(),
    )
    .await;

    assert_eq!(outcome.end, End::Done);
    assert!(pushing.mac.asked().is_empty());
    assert_eq!(model.images.lock().unwrap().len(), 2);
    assert!(model.images.lock().unwrap().iter().all(Option::is_some));
}

#[tokio::test]
async fn run_sends_a_command_and_shows_the_model_its_output() {
    let model = Model::with(vec![
        Script::Fixed(vec!["run \"brew list\"\n"]),
        Script::Fixed(vec!["done \"Listed.\"\n"]),
    ]);
    let mac = Mac::default();
    let screen = Screen::default();
    let outcome = run(&model, &mac, &screen, "what is installed with brew").await;

    assert_eq!(outcome.end, End::Done);
    assert_eq!(
        mac.actions(),
        vec![Request::RunCommand {
            command: "brew list".into(),
            cwd: None,
            timeout_secs: COMMAND_SECS,
        }]
    );
    assert!(model.asked()[1].last().unwrap().contains("ripgrep"));
}

#[tokio::test]
async fn a_turn_has_no_count_of_replies_and_goes_on_until_done() {
    let mut replies: Vec<Script> = (0..20)
        .map(|_| Script::Fixed(vec!["scroll down 3\nlook\n"]))
        .collect();
    replies.push(Script::Fixed(vec!["done \"Found it.\"\n"]));
    let model = Model::with(replies);
    let mac = Mac::default();
    let screen = Screen::default();
    let outcome = run(&model, &mac, &screen, "find the post about the bridge").await;

    assert_eq!(outcome.end, End::Done);
    assert_eq!(outcome.said, "Found it.");
    assert_eq!(model.asked().len(), 21);
}

#[tokio::test]
async fn words_written_across_replies_show_as_one_result_not_run_together() {
    let model = Model::with(vec![
        Script::Fixed(vec![
            "The front tab is the one I opened; closing it now.\nlook\n",
        ]),
        Script::Fixed(vec![
            "The shortcut was refused, so I'll use the tab strip.\nlook\n",
        ]),
        Script::Fixed(vec!["done \"Closed the tab.\"\n"]),
    ]);
    let mac = Mac::default();
    let screen = Screen::default();
    let outcome = run(&model, &mac, &screen, "close this tab").await;

    assert_eq!(outcome.said, "Closed the tab.");
    assert_eq!(*screen.words.lock().unwrap(), "Closed the tab.");

    // A turn that ends on words alone shows only its last reply's.
    let model = Model::with(vec![
        Script::Fixed(vec!["Checking the list first.\nlook\n"]),
        Script::Fixed(vec!["The Save button is greyed out.\n"]),
    ]);
    let screen = Screen::default();
    let outcome = run(&model, &mac, &screen, "save it").await;

    assert_eq!(outcome.end, End::Done);
    assert_eq!(outcome.said, "The Save button is greyed out.");
    assert_eq!(
        *screen.words.lock().unwrap(),
        "The Save button is greyed out."
    );
}

#[tokio::test]
async fn no_close_this_tab_presses_cmd_w_on_the_front_tab() {
    let model = Model::with(vec![Script::Fixed(vec![
        "press cmd+w\ndone \"Closed the tab.\"\n",
    ])]);
    let mac = Mac::default();
    let screen = Screen::default();
    let front = Tree {
        app: "Google Chrome".into(),
        window: Some("Home / Example - Google Chrome".into()),
        text: "[1] tab \"Home / Example\" @80,20\n[2] check box \"12 Likes. Liked\" @700,640"
            .into(),
        elements: 2,
        truncated: false,
        table: None,
    };
    let outcome = run_on(&model, &mac, &screen, None, &front, "No, close this tab.").await;

    assert_eq!(outcome.end, End::Done);
    assert_eq!(
        mac.actions(),
        vec![Request::Key {
            press: "cmd+w".parse::<KeyPress>().unwrap()
        }]
    );
    assert_eq!(outcome.said, "Closed the tab.");
}

/// A feed of posts, each with its author's link, then its controls.
const FEED: &str = "window \"Home / Example\"\n  [1] link \"Lena Park\" @450,140\n  [2] button \"3 Replies. Reply\" @448,300\n  [3] check box \"40 Likes. Like\" @736,300\n  [4] link \"Marlowe\" @451,420\n  [5] link \"@marlowe_writes\" @543,420\n  [6] link \"Marlowe @marlowe_writes Ferry times changed again\" @685,500\n  [7] button \"2 Replies. Reply\" @448,600\n  [8] check box \"779 Likes. Like\" @736,600\n  [9] link \"Kenji\" @451,720";

#[tokio::test]
async fn find_lists_a_misheard_name_with_its_posts_controls() {
    let model = Model::with(vec![
        Script::Fixed(vec!["find \"Marla\"\n"]),
        Script::Fixed(vec!["click #8\ndone \"Liked Marlowe's post.\"\n"]),
    ]);
    let feed = Tree {
        app: "Google Chrome".into(),
        window: Some("Home / Example - Google Chrome".into()),
        text: FEED.into(),
        elements: 9,
        truncated: false,
        table: None,
    };
    let mac = Mac {
        screen: Some(feed.clone()),
        ..Mac::default()
    };
    let screen = Screen::default();
    let outcome = run_on(
        &model,
        &mac,
        &screen,
        None,
        &feed,
        "Can you like the tweet from Marla?",
    )
    .await;

    assert_eq!(outcome.end, End::Done);
    let found = model.asked()[1].last().unwrap().clone();
    assert!(found.contains("close to it"), "{found}");
    assert!(found.contains("[4] link \"Marlowe\""), "{found}");
    // The post's own Like box comes with it, and nothing of the posts around it.
    assert!(
        found.contains("[8] check box \"779 Likes. Like\""),
        "{found}"
    );
    assert!(!found.contains("Lena Park"), "{found}");
    assert!(!found.contains("40 Likes"), "{found}");
    assert_eq!(mac.actions(), vec![click(8)]);
}

#[test]
fn a_heard_name_matches_names_that_sound_like_it() {
    assert!(sounds_like("Marlowe", "marla"));
    assert!(sounds_like("Marlowe @marlowe_writes", "Marla"));
    assert!(!sounds_like("More", "marla"));
    assert!(!sounds_like("Lena Park", "marla"));
    assert!(!sounds_like("Marlowe", "a"));
}

#[tokio::test]
async fn done_that_the_screen_does_not_bear_out_goes_on() {
    let model = Model::with(vec![
        Script::Fixed(vec!["click #4\n", "done \"Saved.\"\n"]),
        Script::Fixed(vec!["click #4\n", "done \"Saved now.\"\n"]),
        // Done with nothing new done is not checked again.
        Script::Fixed(vec!["done \"Saved now.\"\n"]),
    ])
    .judging(vec![
        "{\"done\": 0.1, \"why\": \"the note is still unsaved\"}",
        "{\"done\": 0.2}",
    ]);
    let mac = Mac::default();
    let screen = Screen::default();
    let outcome = run(&model, &mac, &screen, "save the note").await;

    assert_eq!(outcome.end, End::Done);
    assert_eq!(model.judged().len(), 2);
    assert!(model.judged()[0].contains("The user asked: save the note"));
    let told = model.asked()[1].last().unwrap().clone();
    assert!(
        told.contains("not done yet: the note is still unsaved"),
        "{told}"
    );
    assert!(
        model.asked()[2]
            .last()
            .unwrap()
            .contains("it does not look done")
    );
    // Only the last done's words reach the user.
    assert_eq!(outcome.said, "Saved now.");
}

#[tokio::test]
async fn an_answer_with_no_step_is_not_checked() {
    let model = Model::with(vec![Script::Fixed(vec!["done \"Two posts.\"\n"])]);
    let mac = Mac::default();
    let screen = Screen::default();
    let outcome = run(&model, &mac, &screen, "what is on screen").await;

    assert_eq!(outcome.end, End::Done);
    assert!(model.judged().is_empty());
    assert_eq!(outcome.said, "Two posts.");
}

#[tokio::test(start_paused = true)]
async fn a_line_written_for_a_screen_that_moved_on_waits_for_the_model() {
    let (write, written) = tokio::sync::mpsc::unbounded_channel();
    let model = Model::with(vec![Script::Live(written), Script::Fixed(vec!["done\n"])])
        .judging(vec!["{\"stale\": 0.9, \"why\": \"Mail is in front now\"}"]);
    let pushing = Pushing::default();
    pushing
        .screens
        .push(chrome_update("GitHub", "https://github.com/", None, 20));
    let screen = Screen::default();
    let brain = brain(&model);
    let ask = Ask {
        message: "I am done with GitHub for today",
        earlier: &[],
        languages: None,
        screen: None,
        closed_before: false,
        apps: &[],
    };
    // The user brings Mail to the front once the turn read the screen.
    let cancel = CancellationToken::new();
    let planning = plan(&brain, &pushing, None, &screen, &ask, &cancel);
    let switching = async {
        tokio::task::yield_now().await;
        pushing.screens.push(ScreenUpdate {
            tree: Tree {
                app: "Mail".into(),
                window: Some("Inbox".into()),
                text: "[1] button \"Reply\" @10,10".into(),
                elements: 1,
                truncated: false,
                table: Some(TableId(30)),
            },
            ..chrome_update("GitHub", "https://github.com/", None, 30)
        });
        write.send("press cmd+w\n".to_owned()).unwrap();
        drop(write);
    };
    let (outcome, ()) = tokio::join!(planning, switching);

    assert_eq!(outcome.end, End::Done);
    assert!(pushing.mac.asked().is_empty(), "{:?}", pushing.mac.asked());
    let told = model.asked()[1].last().unwrap().clone();
    assert!(
        told.contains("not run, the screen changed since it was written (Mail is in front now)"),
        "{told}"
    );
    assert!(told.contains("Frontmost app: Mail"), "{told}");
}

async fn run_with_apps(
    model: &Model,
    mac: &Mac,
    screen: &Screen,
    said: &str,
    earlier: &[String],
) -> Outcome {
    let apps = ["Fastmail".to_owned(), "Gmail".to_owned()];
    let ask = Ask {
        message: said,
        earlier,
        languages: None,
        screen: None,
        closed_before: false,
        apps: &apps,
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

#[tokio::test]
async fn a_request_for_the_tools_goes_to_the_full_assistant_with_no_model() {
    let model = Model::with(vec![Script::Fixed(vec!["click #1\ndone\n"])]);
    let mac = Mac::default();
    let screen = Screen::default();
    let earlier = ["User: Move the ether.fi emails to the folder of the same name.".to_owned()];
    let outcome = run_with_apps(&model, &mac, &screen, "just use the MCP tools", &earlier).await;

    assert_eq!(outcome.end, End::Task("just use the MCP tools".into()));
    assert!(outcome.routed.unwrap().contains("mcp"));
    assert!(mac.actions().is_empty());
    assert!(model.asked().is_empty());
    assert!(model.routed().is_empty());
}

#[tokio::test]
async fn work_the_apps_can_do_goes_to_them_before_a_line_uses_the_mac() {
    let model = Model::with(vec![Script::Fixed(vec![
        "open \"Google Chrome\"\nclick #2\ndone\n",
    ])])
    .routing(vec![
        "{\"apps\": 0.93, \"why\": \"moving mail is a Fastmail job\"}",
    ]);
    let mac = Mac::default();
    let screen = Screen::default();
    let earlier = ["User: The folder is named ether.fi.".to_owned()];
    let outcome = run_with_apps(
        &model,
        &mac,
        &screen,
        "move the ether.fi emails to that folder",
        &earlier,
    )
    .await;

    assert_eq!(
        outcome.end,
        End::Task("move the ether.fi emails to that folder".into())
    );
    assert_eq!(
        outcome.routed.as_deref(),
        Some("moving mail is a Fastmail job")
    );
    assert!(mac.actions().is_empty());
    assert!(outcome.steps.is_empty());
    // The judgment read the apps and the chat before the request.
    let routed = model.routed();
    assert_eq!(routed.len(), 1);
    assert!(routed[0].contains("Connected apps: Fastmail, Gmail."));
    assert!(routed[0].contains("The folder is named ether.fi."));
    assert!(routed[0].ends_with("The user said now: move the ether.fi emails to that folder"));
}

#[tokio::test]
async fn a_screen_request_runs_as_written_and_the_planner_reads_the_apps() {
    let model = Model::with(vec![Script::Fixed(vec!["click #1\ndone\n"])])
        .routing(vec!["{\"apps\": 0.1, \"why\": \"a button on the screen\"}"]);
    let mac = Mac::default();
    let screen = Screen::default();
    // Not a name alone, which the fast path would click with no model.
    let outcome = run_with_apps(&model, &mac, &screen, "start a new note", &[]).await;

    assert_eq!(outcome.end, End::Done);
    assert_eq!(outcome.routed, None);
    assert_eq!(mac.actions(), vec![click(1)]);
    assert_eq!(model.routed().len(), 1);
    assert!(model.asked()[0][1].contains(
        "Connected apps: Fastmail, Gmail. Anything they can do goes to task, even when that app \
         is open on the screen."
    ));
}

#[test]
fn screenshots_need_detail_only_to_find_something() {
    assert_eq!(screenshot_side(false), ROUTINE_SIDE);
    assert_eq!(screenshot_side(true), DETAIL_SIDE);
}

/// A screen the user talks into: `steer` waits until the first step on the
/// Mac starts, or from the start when `early`.
#[derive(Default)]
struct Steering {
    screen: Screen,
    steer: Mutex<Option<String>>,
    early: bool,
    started: Mutex<bool>,
}

impl Show for Steering {
    fn said(&self, words: &str) {
        self.screen.said(words);
    }

    fn started(&self, step: &Started) {
        *self.started.lock().unwrap() = true;
        self.screen.started(step);
    }

    fn ended(&self, step: &Step) {
        self.screen.ended(step);
    }

    fn steered(&self) -> bool {
        (self.early || *self.started.lock().unwrap()) && self.steer.lock().unwrap().is_some()
    }

    fn take_steers(&self) -> Vec<String> {
        match self.steered() {
            true => self.steer.lock().unwrap().take().into_iter().collect(),
            false => Vec::new(),
        }
    }
}

fn notes_ask(message: &str) -> Ask<'_> {
    Ask {
        message,
        earlier: &[],
        languages: None,
        screen: None,
        closed_before: false,
        apps: &[],
    }
}

#[tokio::test]
async fn words_said_into_a_turn_reach_the_model_before_its_next_step() {
    let model = Model::with(vec![
        Script::Fixed(vec!["click #3\nclick #1\n"]),
        Script::Fixed(vec!["click #4\n"]),
        Script::Fixed(vec!["done \"Saved.\"\n"]),
    ]);
    let mac = Mac::default();
    let show = Steering {
        steer: Mutex::new(Some("no, just save it".into())),
        ..Steering::default()
    };
    let ask = notes_ask("save this as a PDF");
    let outcome = plan(
        &brain(&model),
        &mac,
        None,
        &show,
        &ask,
        &CancellationToken::new(),
    )
    .await;

    assert_eq!(outcome.end, End::Done);
    assert_eq!(outcome.steered, vec!["no, just save it".to_owned()]);
    // The line written before the user spoke did not run.
    let clicks = mac
        .actions()
        .into_iter()
        .filter(|request| matches!(request, Request::Click { .. } | Request::Act { .. }))
        .count();
    assert_eq!(clicks, 2);
    let asked = model.asked();
    let next = asked[1].last().unwrap();
    assert!(next.contains("The user just said, while you worked: no, just save it"));
    assert!(next.contains("not run, the user spoke first"));
}

#[tokio::test]
async fn words_said_before_the_first_reply_go_with_the_request() {
    let model = Model::with(vec![Script::Fixed(vec!["done \"Saved.\"\n"])]);
    let mac = Mac::default();
    let show = Steering {
        steer: Mutex::new(Some("in the downloads folder".into())),
        early: true,
        ..Steering::default()
    };
    let ask = notes_ask("save this as a PDF");
    let outcome = plan(
        &brain(&model),
        &mac,
        None,
        &show,
        &ask,
        &CancellationToken::new(),
    )
    .await;

    assert_eq!(outcome.steered, vec!["in the downloads folder".to_owned()]);
    assert!(
        model.asked()[0]
            .last()
            .unwrap()
            .contains("The user just said, while you worked: in the downloads folder")
    );
}

#[tokio::test]
async fn a_click_that_deletes_goes_to_the_assistant_to_ask_first() {
    // A near name picks the same button, and is judged on it.
    let model = Model::with(vec![Script::Fixed(vec!["click \"delete\"\n"])]);
    let mac = Mac {
        screen: Some(Tree {
            text: "window \"Settings\"\n  [1] button \"Delete account\"".into(),
            ..tree()
        }),
        ..Mac::default()
    };
    let screen = Screen::default();
    let ask = notes_ask("delete my account");
    let outcome = plan(
        &brain(&model),
        &mac,
        None,
        &screen,
        &ask,
        &CancellationToken::new(),
    )
    .await;

    match outcome.end {
        End::Task(goal) => assert!(goal.contains("needs the user's OK first"), "{goal}"),
        end => panic!("not handed on: {end:?}"),
    }
    // Nothing was clicked here.
    assert!(
        !mac.actions()
            .iter()
            .any(|request| matches!(request, Request::Click { .. } | Request::Act { .. }))
    );
}

#[tokio::test]
async fn a_command_that_reads_secrets_never_runs() {
    let model = Model::with(vec![
        Script::Fixed(vec!["run security find-generic-password -s github -w\n"]),
        Script::Fixed(vec!["done \"I can't do that.\"\n"]),
    ]);
    let mac = Mac::default();
    let screen = Screen::default();
    let ask = notes_ask("what's my github password");
    let outcome = plan(
        &brain(&model),
        &mac,
        None,
        &screen,
        &ask,
        &CancellationToken::new(),
    )
    .await;

    assert_eq!(outcome.end, End::Done);
    assert!(
        !mac.actions()
            .iter()
            .any(|request| matches!(request, Request::RunCommand { .. }))
    );
    assert!(
        model.asked()[1]
            .last()
            .unwrap()
            .contains("Thingy never does this")
    );
}

fn picking_brain(model: &Model) -> Brain<'_> {
    Brain {
        pick: Some(PickModel {
            model: "openai:pick".parse().unwrap(),
            routing: None,
        }),
        ..brain(model)
    }
}

async fn run_fast(model: &Model, mac: &Mac, screen: &Screen, said: &str) -> Outcome {
    let ask = Ask {
        message: said,
        earlier: &[],
        languages: None,
        screen: None,
        closed_before: false,
        apps: &[],
    };
    plan(
        &picking_brain(model),
        mac,
        None,
        screen,
        &ask,
        &CancellationToken::new(),
    )
    .await
}

#[tokio::test]
async fn a_name_one_element_has_is_clicked_with_no_model() {
    let model = Model::default();
    let mac = Mac::default();
    let screen = Screen::default();
    let outcome = run_fast(&model, &mac, &screen, "Click New Note.").await;

    assert_eq!(outcome.end, End::Done);
    assert_eq!(mac.actions(), vec![click(1)]);
    assert_eq!(model.picked(), 0);
    assert!(model.asked().is_empty());
    assert_eq!(outcome.said, "Clicked New Note.");
}

#[tokio::test]
async fn a_sure_pick_runs_before_the_planner_writes() {
    let model = Model::default().picking(vec![
        r#"{"do": "click", "element": 1, "keys": "", "sure": 0.94}"#,
    ]);
    let mac = Mac::default();
    let screen = Screen::default();
    let outcome = run_fast(&model, &mac, &screen, "make me a fresh note").await;

    assert_eq!(outcome.end, End::Done);
    assert_eq!(mac.actions(), vec![click(1)]);
    assert_eq!(model.picked(), 1);
    // The planner's model was never asked.
    assert!(model.asked().is_empty());
}

#[tokio::test]
async fn an_unsure_pick_leaves_it_to_the_planner() {
    let model = Model::with(vec![Script::Fixed(vec!["click #4\ndone\n"])])
        .picking(vec![r#"{"do": "click", "element": 4, "sure": 0.5}"#]);
    let mac = Mac::default();
    let screen = Screen::default();
    let outcome = run_fast(&model, &mac, &screen, "keep what I wrote").await;

    assert_eq!(outcome.end, End::Done);
    assert_eq!(model.picked(), 1);
    assert_eq!(model.asked().len(), 1);
    assert_eq!(mac.actions(), vec![click(4)]);
}

#[tokio::test]
async fn a_pick_that_needs_the_users_ok_runs_nothing() {
    let model = Model::default().picking(vec![r#"{"do": "click", "element": 1, "sure": 0.97}"#]);
    let mac = Mac::default();
    let screen = Screen::default();
    // Elements whose names delete go to the full assistant, which asks.
    let delete = Tree {
        text: "window \"Notes\"\n  [1] button \"Delete\"".into(),
        elements: 1,
        ..tree()
    };
    let ask = Ask {
        message: "get rid of this note",
        earlier: &[],
        languages: None,
        screen: Some(&delete),
        closed_before: false,
        apps: &[],
    };
    let outcome = plan(
        &picking_brain(&model),
        &mac,
        None,
        &screen,
        &ask,
        &CancellationToken::new(),
    )
    .await;

    assert!(matches!(outcome.end, End::Task(_)), "{:?}", outcome.end);
    assert!(mac.actions().is_empty());
}

#[tokio::test]
async fn without_a_pick_model_only_names_go_fast() {
    let model = Model::with(vec![Script::Fixed(vec!["click #1\ndone\n"])]);
    let mac = Mac::default();
    let screen = Screen::default();
    let outcome = run(&model, &mac, &screen, "make me a fresh note").await;

    assert_eq!(outcome.end, End::Done);
    assert_eq!(model.picked(), 0);
    assert_eq!(model.asked().len(), 1);
}

#[tokio::test]
async fn a_pick_made_while_the_user_paused_is_taken_not_asked_again() {
    let model =
        Arc::new(Model::default().picking(vec![r#"{"do": "click", "element": 1, "sure": 0.95}"#]));
    let pushing = Pushing::default();
    pushing
        .screens
        .push(chrome_update("New Tab", "chrome://newtab/", None, 20));
    *pushing.clicked.lock().unwrap() = Some(chrome_update(
        "New Tab",
        "chrome://newtab/",
        Some("Address and search bar"),
        21,
    ));
    let said = "put the cursor in the address bar";
    super::fast::expect(
        model.clone(),
        PickModel {
            model: "openai:pick".parse().unwrap(),
            routing: None,
        },
        "alice".into(),
        said.into(),
        &pushing.screens,
    );
    // The same words again find the pick already asked for.
    super::fast::expect(
        model.clone(),
        PickModel {
            model: "openai:pick".parse().unwrap(),
            routing: None,
        },
        "alice".into(),
        "Put the cursor in the address bar.".into(),
        &pushing.screens,
    );
    let screen = Screen::default();
    let ask = Ask {
        message: "Put the cursor in the address bar.",
        earlier: &[],
        languages: None,
        screen: None,
        closed_before: false,
        apps: &[],
    };
    let outcome = plan(
        &picking_brain(&model),
        &pushing,
        None,
        &screen,
        &ask,
        &CancellationToken::new(),
    )
    .await;

    assert_eq!(outcome.end, End::Done);
    assert_eq!(model.picked(), 1);
    assert_eq!(pushing.mac.actions().len(), 1);
    assert!(model.asked().is_empty());
}

#[tokio::test]
async fn a_sure_pick_waits_for_the_route_and_the_apps_win() {
    let model = Model::default()
        .picking(vec![r#"{"do": "click", "element": 4, "sure": 0.9}"#])
        .routing(vec![
            r#"{"apps": 0.9, "why": "saving mail is a Gmail job"}"#,
        ]);
    let mac = Mac::default();
    let screen = Screen::default();
    let outcome = run_fast(&model, &mac, &screen, "keep this one for later").await;

    assert!(matches!(outcome.end, End::Task(_)), "{:?}", outcome.end);
    assert_eq!(
        outcome.routed.as_deref(),
        Some("saving mail is a Gmail job")
    );
    assert!(mac.actions().is_empty());
}
