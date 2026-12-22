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
