//! Instant commands: a few short phrases live mode runs on the Mac at once,
//! with no model and no server. Anything longer, or that only looks like
//! one ("open the settings and turn on dark mode", "type a reply to Anna"),
//! is not one and goes to the assistant as before.
//!
//! ```text
//! open Safari | open github.com | open twitter   scroll down | scroll up 3 | scroll down a lot
//! next tab | previous tab           new tab | go back | go forward
//! zoom in | zoom out                press cmd shift t | press return
//! click | double click | right click   (where the pointer is)
//! type "hello"                      again | a little more   (after a scroll)
//! quit Slack | close YouTube         tile left | tile right | maximize | full screen
//! pause the video | skip forward    jump to halfway | skip to 30 percent
//! undo that | redo that             undo all of that   (takes back the last task)
//! ```
//!
//! The window, video and undo phrases follow Benson's instant commands
//! (MIT); see THIRD_PARTY_NOTICES.
//!
//! "Close this tab" is not one: the server closes it only when a browser is
//! in front, and checks that the screen changed.

use crate::command::normalize;
use std::time::{Duration, Instant};
use thingy_proto::desktop::{KeyPress, MouseButton, Request, SITES, Target};

/// How long after a scroll "again" repeats it.
pub const AGAIN_WITHIN: Duration = Duration::from_secs(15);
/// Lines a scroll moves when the phrase does not say.
const SCROLL_LINES: i32 = 5;
/// Lines one step of "scroll down 3" moves.
const LINES_PER_STEP: i32 = 3;
const MAX_SCROLL_LINES: i32 = 50;
/// The longest app name "open" takes, in words.
const MAX_OPEN_WORDS: usize = 4;
/// The longest text "type" takes.
const MAX_TYPE_CHARS: usize = 500;

/// Where a window goes on its screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tile {
    LeftHalf,
    RightHalf,
    /// The whole screen, not full screen mode.
    Fill,
}

/// What to do to the video playing in the browser in front.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Video {
    /// Pauses it, or plays it when paused.
    PlayPause,
    /// Skips a few seconds forward.
    Forward,
    /// Skips a few seconds back.
    Back,
    /// Jumps to this many tenths of the way through, 0 to 9.
    Seek(u8),
}

/// What an instant command does on the Mac.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    /// Opens an app by name, or a web address.
    Open(String),
    /// Quits an app by name.
    Quit(String),
    /// Closes the browser's tabs on a site, by its address.
    CloseSite(String),
    /// Moves the front window.
    Tile(Tile),
    /// Turns full screen on or off for the front window: the video's own
    /// full screen on a video site.
    FullScreen,
    Video(Video),
    /// Takes back what the last task did on the Mac, step by step.
    Rewind,
    /// Scrolls by lines where the pointer is: positive `dy` is down.
    Scroll {
        dx: i32,
        dy: i32,
    },
    Press(KeyPress),
    /// Clicks where the pointer is.
    Click {
        button: MouseButton,
        count: u8,
    },
    Type(String),
}

impl Action {
    /// The desktop request that does it; `pointer` is where the pointer is
    /// in screen points, which a click needs. `None` for an action the
    /// desktop runs itself, with no request for it.
    pub fn request(&self, pointer: Option<(f64, f64)>) -> Option<Request> {
        Some(match self {
            Self::Quit(_)
            | Self::CloseSite(_)
            | Self::Tile(_)
            | Self::FullScreen
            | Self::Video(_)
            | Self::Rewind => return None,
            Self::Open(name) => Request::Open {
                target: name.clone(),
            },
            Self::Scroll { dx, dy } => Request::Scroll {
                at: None,
                dx: *dx,
                dy: *dy,
            },
            Self::Press(press) => Request::Key {
                press: press.clone(),
            },
            Self::Click { button, count } => {
                let (x, y) = pointer?;
                Request::Click {
                    target: Target::Point { x, y },
                    button: *button,
                    count: *count,
                }
            }
            Self::Type(text) => Request::Type { text: text.clone() },
        })
    }

    /// What it did, in a few words, for the user.
    pub fn label(&self) -> String {
        match self {
            Self::Open(name) => format!("Opened {}", name.trim_start_matches("https://")),
            Self::Scroll { dy, .. } if *dy > 0 => "Scrolled down".to_owned(),
            Self::Scroll { dy, .. } if *dy < 0 => "Scrolled up".to_owned(),
            Self::Scroll { dx, .. } if *dx > 0 => "Scrolled right".to_owned(),
            Self::Scroll { .. } => "Scrolled left".to_owned(),
            Self::Press(press) => format!("Pressed {press}"),
            Self::Click {
                button: MouseButton::Right,
                ..
            } => "Right-clicked".to_owned(),
            Self::Click { count: 2, .. } => "Double-clicked".to_owned(),
            Self::Click { .. } => "Clicked".to_owned(),
            Self::Type(_) => "Typed it".to_owned(),
            Self::Quit(name) => format!("Quit {name}"),
            Self::CloseSite(address) => {
                format!("Closed {}", address.trim_start_matches("https://"))
            }
            Self::Tile(Tile::LeftHalf) => "Moved to the left half".to_owned(),
            Self::Tile(Tile::RightHalf) => "Moved to the right half".to_owned(),
            Self::Tile(Tile::Fill) => "Filled the screen".to_owned(),
            Self::FullScreen => "Toggled full screen".to_owned(),
            Self::Video(Video::PlayPause) => "Paused or played".to_owned(),
            Self::Video(Video::Forward) => "Skipped forward".to_owned(),
            Self::Video(Video::Back) => "Skipped back".to_owned(),
            Self::Video(Video::Seek(tenth)) => format!("Jumped to {}%", u32::from(*tenth) * 10),
            Self::Rewind => "Undid the last task".to_owned(),
        }
    }
}

/// Instant commands within one live session, which remembers the last
/// scroll for "again".
#[derive(Debug, Default)]
pub struct Instants {
    last_scroll: Option<(Instant, i32, i32)>,
}

impl Instants {
    /// The action `said` asks for at `now`, when it is an instant command.
    pub fn take(&mut self, said: &str, now: Instant) -> Option<Action> {
        let action = match phrase(said)? {
            Phrase::Do(action) => action,
            Phrase::Again { half } => {
                let (at, dx, dy) = self.last_scroll?;

                if now.saturating_duration_since(at) > AGAIN_WITHIN {
                    return None;
                }

                let scale = |lines: i32| match half {
                    true if lines != 0 => (lines / 2).max(1) * lines.signum(),
                    _ => lines,
                };
                Action::Scroll {
                    dx: scale(dx),
                    dy: scale(dy),
                }
            }
        };

        if let Action::Scroll { dx, dy } = action {
            self.last_scroll = Some((now, dx, dy));
        }

        Some(action)
    }
}

/// Whether `said` is an instant command that may run while the user
/// still talks: any but typing, which a dictation does as it is heard.
pub(crate) fn runs_ahead(said: &str) -> bool {
    match phrase(said) {
        Some(Phrase::Do(Action::Type(_))) | None => false,
        Some(_) => true,
    }
}

/// What a phrase asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Phrase {
    Do(Action),
    /// The last scroll again, or half of it.
    Again {
        half: bool,
    },
}

/// Words that make a phrase a task for the assistant rather than a command.
pub(crate) const TASK_WORDS: &[&str] = &[
    "and", "then", "in", "into", "on", "onto", "to", "with", "for", "from", "at", "about", "after",
    "before", "until", "so", "that", "which", "if", "a", "an", "the", "my", "some", "this", "new",
];
/// Words that start a polite phrase and change nothing.
const POLITE: &[&str] = &["please", "can you", "could you", "hey thingy", "thingy"];

fn phrase(said: &str) -> Option<Phrase> {
    if said.trim().is_empty() || said.contains('\n') {
        return None;
    }

    // "type" keeps the words as said, quotes and case included.
    if let Some(text) = typed(said) {
        return Some(Phrase::Do(Action::Type(text)));
    }

    // A domain keeps its dots, which `normalize` drops.
    if let Some(address) = site(said) {
        return Some(Phrase::Do(Action::Open(address)));
    }

    let words = strip_polite(normalize(said));
    let (verb, rest) = match words.split_once(' ') {
        Some((verb, rest)) => (verb, rest),
        None => (words.as_str(), ""),
    };

    if let Some(tenth) = seek(&words) {
        return Some(Phrase::Do(Action::Video(Video::Seek(tenth))));
    }

    let action = match (fixed(&words), verb) {
        (Some(fixed), _) => fixed,
        (None, "open" | "launch" | "abre" | "abrir" | "ábreme" | "abreme") => open(rest)?,
        (None, "scroll") => scroll(rest)?,
        (None, "desplázate" | "desplazate") => scroll(spanish_way(rest)?)?,
        (None, "press") => Action::Press(keys_from_words(rest)?).into(),
        (None, "quit" | "close") => close(verb, rest)?,
        (None, _) => open(
            OPEN_VERBS
                .iter()
                .find_map(|open| words.strip_prefix(open))?,
        )?,
    };
    Some(match action {
        Fixed::Action(action) => Phrase::Do(action),
        Fixed::Again { half } => Phrase::Again { half },
    })
}

enum Fixed {
    Action(Action),
    Again { half: bool },
}

impl From<Action> for Fixed {
    fn from(action: Action) -> Self {
        Self::Action(action)
    }
}

/// The phrases that are always the same words.
fn fixed(words: &str) -> Option<Fixed> {
    let keys = |keys: &str| keys.parse::<KeyPress>().ok().map(Action::Press);
    let click = |button, count| Some(Action::Click { button, count });

    let action = match words {
        "next tab" | "go to the next tab" | "switch to the next tab" => keys("ctrl+tab"),
        "previous tab" | "prev tab" | "last tab" | "go to the previous tab" => {
            keys("ctrl+shift+tab")
        }
        "new tab" | "open a new tab" | "open new tab" => keys("cmd+t"),
        "siguiente pestaña" | "pestaña siguiente" => keys("ctrl+tab"),
        "pestaña anterior" => keys("ctrl+shift+tab"),
        "nueva pestaña" | "abre una pestaña nueva" | "abre una nueva pestaña" => keys("cmd+t"),
        "go back" | "atrás" | "vuelve atrás" | "ve atrás" => keys("cmd+["),
        "go forward" => keys("cmd+]"),
        "zoom in" => keys("cmd+="),
        "zoom out" => keys("cmd+-"),
        "baja" | "bájalo" | "desplázate hacia abajo" | "scroll hacia abajo" => {
            Some(Action::Scroll {
                dx: 0,
                dy: SCROLL_LINES,
            })
        }
        "sube" | "súbelo" | "desplázate hacia arriba" | "scroll hacia arriba" => {
            Some(Action::Scroll {
                dx: 0,
                dy: -SCROLL_LINES,
            })
        }
        "pantalla completa" => Some(Action::FullScreen),
        "click" | "click here" | "click there" | "click it" | "click that" => {
            click(MouseButton::Left, 1)
        }
        "double click" | "double click here" | "double click it" => click(MouseButton::Left, 2),
        "right click" | "right click here" | "right click it" => click(MouseButton::Right, 1),
        "again" | "once more" | "one more time" | "keep going" | "keep scrolling" | "more" => {
            return Some(Fixed::Again { half: false });
        }
        "a little more" | "a bit more" | "little more" | "bit more" | "a tiny bit more" => {
            return Some(Fixed::Again { half: true });
        }
        // A bare "undo" said to no one in particular is not one: an open
        // microphone hears it in passing.
        "undo that" | "undo it" | "undo the last thing" => keys("cmd+z"),
        "redo that" | "redo it" => keys("cmd+shift+z"),
        "undo all of that"
        | "undo what you just did"
        | "undo everything you did"
        | "undo everything"
        | "rewind that"
        | "rewind last task"
        | "undo that task"
        | "take that back" => Some(Action::Rewind),
        "tile left"
        | "snap left"
        | "move window left"
        | "window left half"
        | "left half"
        | "move it left"
        | "move this window left"
        | "move the window left" => Some(Action::Tile(Tile::LeftHalf)),
        "tile right"
        | "snap right"
        | "move window right"
        | "window right half"
        | "right half"
        | "move it right"
        | "move this window right"
        | "move the window right" => Some(Action::Tile(Tile::RightHalf)),
        "maximize"
        | "maximize window"
        | "maximize this window"
        | "maximize the window"
        | "fill screen"
        | "fill the screen"
        | "make it bigger" => Some(Action::Tile(Tile::Fill)),
        "full screen"
        | "fullscreen"
        | "go full screen"
        | "make it full screen"
        | "enter full screen"
        | "exit full screen"
        | "leave full screen" => Some(Action::FullScreen),
        "pause the video" | "pause video" | "pause youtube" | "pause this video"
        | "play the video" | "play video" | "resume the video" | "resume video"
        | "play youtube" | "unpause the video" => Some(Action::Video(Video::PlayPause)),
        "skip forward"
        | "skip ahead"
        | "skip 10 seconds"
        | "forward 10 seconds"
        | "skip forward 10 seconds"
        | "skip ahead 10 seconds" => Some(Action::Video(Video::Forward)),
        "skip back"
        | "skip backward"
        | "go back 10 seconds"
        | "back 10 seconds"
        | "rewind 10 seconds"
        | "skip back 10 seconds" => Some(Action::Video(Video::Back)),
        _ => None,
    };
    action.map(Fixed::from)
}

/// Verbs that open an app or a site, beyond "open" and "launch".
const OPEN_VERBS: &[&str] = &["pull up ", "bring up ", "switch to ", "open up "];

/// Apps "quit" never takes: Thingy itself, and the Finder, which the Mac
/// keeps open.
const NEVER_QUIT: &[&str] = &["thingy", "finder", "mac", "my mac", "computer", "system"];

/// `quit <app>` or `close <app or site>`: "close YouTube" closes its tabs,
/// "close Slack" quits it. "Close this tab" and "close the window" are not
/// one: the assistant checks what is in front.
fn close(verb: &str, rest: &str) -> Option<Fixed> {
    let name = rest
        .strip_prefix("out of ")
        .unwrap_or(rest)
        .strip_suffix(" app")
        .or_else(|| rest.strip_suffix(" application"))
        .unwrap_or(rest)
        .trim();
    let (name, tab) = match name
        .strip_suffix(" tab")
        .or_else(|| name.strip_suffix(" tabs"))
    {
        Some(name) => (name.trim(), true),
        None => (name, false),
    };
    let site = name.strip_suffix(" website").unwrap_or(name);

    if let Some((_, address)) = SITES.iter().find(|(known, _)| *known == site) {
        return Some(Action::CloseSite((*address).to_owned()).into());
    }

    if let Some(address) = spoken_domain(site) {
        return Some(Action::CloseSite(address).into());
    }

    let words: Vec<&str> = name.split_whitespace().collect();

    if tab
        || words.is_empty()
        || words.len() > MAX_OPEN_WORDS
        || words.iter().any(|word| TASK_WORDS.contains(word))
        || NEVER_QUIT.contains(&name)
        || matches!(name, "it" | "up" | "out")
        || words.iter().any(|word| {
            matches!(
                *word,
                "tab" | "tabs" | "window" | "windows" | "all" | "every" | "everything"
            )
        })
    {
        return None;
    }

    // "close" on its own word ends many sentences ("close it", "close
    // enough"): only a known-looking app name of one or two words counts.
    if verb == "close" && words.len() > 2 {
        return None;
    }

    Some(Action::Quit(title_case(&words)).into())
}

/// `github dot com` said aloud: the site's address.
fn spoken_domain(words: &str) -> Option<String> {
    let (name, tld) = words.rsplit_once(" dot ")?;
    let name = name.replace(" dot ", ".").replace(' ', "");
    let valid = !name.is_empty()
        && name.split('.').all(|label| {
            !label.is_empty() && label.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
        })
        && tld.len() >= 2
        && tld.chars().all(|c| c.is_ascii_alphabetic());
    valid.then(|| format!("https://{name}.{tld}"))
}

/// Words said with a capital each, as an app's name is.
fn title_case(words: &[&str]) -> String {
    words
        .iter()
        .map(|word| {
            let mut chars = word.chars();
            chars.next().map_or_else(String::new, |first| {
                first.to_uppercase().chain(chars).collect()
            })
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Words that ask to jump somewhere in a video, as Benson's seek does.
const SEEK_VERBS: &[&str] = &[
    "go to ",
    "jump to ",
    "skip to ",
    "seek to ",
    "scrub to ",
    "take me to ",
    "move to ",
    "start from ",
];

/// "jump to halfway", "skip to 30 percent", "restart the video": how many
/// tenths of the way through, for a video's number keys.
fn seek(words: &str) -> Option<u8> {
    if matches!(
        words,
        "restart the video" | "restart video" | "start the video over" | "start over"
    ) {
        return Some(0);
    }

    let place = SEEK_VERBS
        .iter()
        .find_map(|verb| words.strip_prefix(verb))?;
    let place = place
        .strip_prefix("the ")
        .unwrap_or(place)
        .trim_end_matches(" of the video")
        .trim_end_matches(" through")
        .trim_end_matches(" way");

    match place {
        "halfway" | "half way" | "middle" | "half" => return Some(5),
        "beginning" | "start" => return Some(0),
        "three quarters" | "three quarter" => return Some(7),
        "quarter" | "a quarter" | "first quarter" => return Some(2),
        _ => {}
    }

    let number = place
        .strip_suffix(" percent")
        .or_else(|| place.strip_suffix("%"))?;
    let tens = [
        "zero", "ten", "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety",
    ];
    let percent = match tens.iter().position(|word| *word == number) {
        Some(tenth) => u8::try_from(tenth * 10).ok()?,
        None => number.parse::<u8>().ok()?,
    };

    (percent % 10 == 0 && percent < 100).then_some(percent / 10)
}

/// Words that make a Spanish `abre` a task: "abre la pestaña de ajustes".
const TAREA: &[&str] = &[
    "y", "de", "del", "en", "con", "para", "a", "al", "que", "mi", "mis", "un", "una", "esta",
    "este", "eso", "nueva", "nuevo", "pestaña", "ventana", "luego",
];

/// Words no app is named by: "open the other tab", "open it".
const NOT_APPS: &[&str] = &[
    "tab", "tabs", "window", "windows", "other", "one", "ones", "it", "them", "that", "page",
];

/// Words before an app's name that are not part of it: "open the
/// calculator", "abre la calculadora".
const ARTICLES: &[&str] = &["the ", "el ", "la ", "los ", "las "];

/// `open <app>`: a short name that does not read like a task.
fn open(name: &str) -> Option<Fixed> {
    let name = ARTICLES
        .iter()
        .find_map(|article| name.strip_prefix(article))
        .unwrap_or(name);
    let name = name
        .strip_suffix(" app")
        .or_else(|| name.strip_suffix(" application"))
        .unwrap_or(name)
        .trim();
    // A site said by name is a page, never an app.
    if let Some((_, address)) = SITES
        .iter()
        .find(|(site, _)| *site == name.strip_suffix(" website").unwrap_or(name))
    {
        return Some(Action::Open((*address).to_owned()).into());
    }

    if let Some(address) = spoken_domain(name) {
        return Some(Action::Open(address).into());
    }

    let words: Vec<&str> = name.split_whitespace().collect();

    if words.is_empty()
        || words.len() > MAX_OPEN_WORDS
        || words
            .iter()
            .any(|word| TASK_WORDS.contains(word) || TAREA.contains(word))
        || words.iter().any(|word| NOT_APPS.contains(word))
        || matches!(name, "up")
    {
        return None;
    }

    // Spoken words come lowercase; apps open by name whatever its case.
    Some(Action::Open(title_case(&words)).into())
}

/// `open github.com` or `go to news.ycombinator.com`: the site's address.
fn site(said: &str) -> Option<String> {
    let said = said.trim().trim_end_matches(['.', '!']).to_lowercase();
    let words = strip_polite(said.split_whitespace().collect::<Vec<_>>().join(" "));
    let domain = ["open ", "go to "]
        .iter()
        .find_map(|verb| words.strip_prefix(verb))?
        .trim();
    let labels: Vec<&str> = domain.split('.').collect();
    let tld = labels.last().copied().unwrap_or_default();
    let valid = labels.len() >= 2
        && labels.iter().all(|label| {
            !label.is_empty() && label.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
        })
        && tld.len() >= 2
        && tld.chars().all(|c| c.is_ascii_alphabetic());
    valid.then(|| format!("https://{domain}"))
}

/// `scroll up|down|left|right [N [times]] | [a little|a bit|a lot]`.
fn scroll(rest: &str) -> Option<Fixed> {
    let (way, amount) = match rest.split_once(' ') {
        Some((way, amount)) => (way, amount.trim()),
        None => (rest, ""),
    };
    let lines = match amount {
        "" | "more" => SCROLL_LINES,
        "a little" | "a bit" | "a little bit" | "a tiny bit" => 2,
        "a lot" | "way down" | "way up" => 15,
        amount => {
            let number = amount
                .strip_suffix(" times")
                .or_else(|| amount.strip_suffix(" steps"))
                .unwrap_or(amount);
            let steps = number_word(number)?;
            (steps * LINES_PER_STEP).clamp(1, MAX_SCROLL_LINES)
        }
    };
    let (dx, dy) = match way {
        "down" => (0, lines),
        "up" => (0, -lines),
        "right" => (lines, 0),
        "left" => (-lines, 0),
        _ => return None,
    };
    Some(Action::Scroll { dx, dy }.into())
}

/// "hacia abajo" and the like as the English way `scroll` takes.
fn spanish_way(rest: &str) -> Option<&'static str> {
    match rest {
        "hacia abajo" | "abajo" => Some("down"),
        "hacia arriba" | "arriba" => Some("up"),
        "a la derecha" | "hacia la derecha" => Some("right"),
        "a la izquierda" | "hacia la izquierda" => Some("left"),
        _ => None,
    }
}

fn number_word(word: &str) -> Option<i32> {
    let spelled = [
        "zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten",
    ];

    match spelled.iter().position(|spelled| *spelled == word) {
        Some(number) => i32::try_from(number).ok().filter(|n| *n > 0),
        None => word.parse::<i32>().ok().filter(|n| (1..=99).contains(n)),
    }
}

/// `press command shift t`: spoken key names into a key press.
fn keys_from_words(words: &str) -> Option<KeyPress> {
    let words = words
        .strip_prefix("the ")
        .unwrap_or(words)
        .trim_end_matches(" key")
        .trim_end_matches(" keys");
    let mut names = Vec::new();
    let mut parts = words.split_whitespace().peekable();

    while let Some(word) = parts.next() {
        let name = match (word, parts.peek().copied()) {
            ("page", Some("down")) | ("page", Some("up")) => {
                let next = parts.next().unwrap_or_default();
                format!("page{next}")
            }
            ("forward", Some("delete")) => {
                parts.next();
                "forwarddelete".to_owned()
            }
            ("plus", _) => "plus".to_owned(),
            ("minus", _) => "-".to_owned(),
            ("equals", _) => "=".to_owned(),
            ("arrow", _) => continue,
            (word, _) => word.to_owned(),
        };
        names.push(name);
    }

    if names.is_empty() || names.len() > 5 {
        return None;
    }

    let press: KeyPress = names.join("+").parse().ok()?;
    // A press of a name the Mac would refuse is no command.
    known_key(&press.key).then_some(press)
}

/// Key names the Mac takes.
fn known_key(key: &str) -> bool {
    const NAMED: &[&str] = &[
        "return",
        "tab",
        "space",
        "delete",
        "escape",
        "forwarddelete",
        "home",
        "end",
        "pageup",
        "pagedown",
        "left",
        "right",
        "down",
        "up",
        "+",
        "-",
        "=",
        "[",
        "]",
        ",",
        ".",
        "/",
    ];
    let one_char = key.chars().count() == 1 && key.chars().all(|c| c.is_ascii_alphanumeric());
    let function = key
        .strip_prefix('f')
        .and_then(|n| n.parse::<u8>().ok())
        .is_some_and(|n| (1..=12).contains(&n));
    one_char || function || NAMED.contains(&key)
}

/// The text of `type "..."`, or of `type <words>` when they do not read
/// like a task.
fn typed(said: &str) -> Option<String> {
    let said = said.trim();
    let (verb, rest) = said.split_once(char::is_whitespace)?;

    if !verb.eq_ignore_ascii_case("type") {
        return None;
    }

    let rest = rest.trim().trim_end_matches(['.', '!']);
    let quoted = ['"', '\u{201c}', '\'']
        .iter()
        .find_map(|open| rest.strip_prefix(*open))
        .and_then(|inner| inner.strip_suffix(['"', '\u{201d}', '\'']));
    let text = match quoted {
        Some(text) => text.to_owned(),
        None => {
            let normalized = normalize(rest);
            let first = normalized.split(' ').next().unwrap_or_default();

            if normalized.split(' ').any(|word| TASK_WORDS.contains(&word))
                || TASK_WORDS.contains(&first)
            {
                return None;
            }

            rest.to_owned()
        }
    };

    (!text.trim().is_empty() && text.chars().count() <= MAX_TYPE_CHARS).then_some(text)
}

fn strip_polite(mut words: String) -> String {
    loop {
        let before = words.len();

        for polite in POLITE {
            if let Some(rest) = words.strip_prefix(polite)
                && (rest.is_empty() || rest.starts_with(' '))
            {
                words = rest.trim_start().to_owned();
            }
        }

        if let Some(rest) = words.strip_suffix(" please") {
            words = rest.to_owned();
        }

        if words.len() == before {
            return words;
        }
    }
}

#[cfg(test)]
#[path = "tests/instant.rs"]
mod tests;
