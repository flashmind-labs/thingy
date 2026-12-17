//! Turns an accessibility tree into the few lines a model reads: one
//! element a line, indented by depth, the ones that can be clicked numbered.
//! Unlabelled containers drop out and their children move up, which is most
//! of what an app's tree is. A numbered element ends with its centre in
//! screen points, as in `[12] button "Save" @734,144`.

use std::fmt::Write;

use super::{privacy, tables::Frame};

/// The longest label shown; longer ones are cut.
const MAX_LABEL: usize = 80;
/// How many unnumbered lines, such as text, may come per numbered element.
const LINES_PER_ELEMENT: usize = 3;

/// One element as read from the app, its children already read.
#[derive(Debug, Clone, Default)]
pub struct Node<H> {
    /// The accessibility role, such as `AXButton`.
    pub role: String,
    /// Its subrole, such as `AXSecureTextField` for a web page's password.
    pub subrole: Option<String>,
    pub title: Option<String>,
    pub description: Option<String>,
    pub value: Option<String>,
    pub enabled: bool,
    pub focused: bool,
    /// It answers `AXPress`.
    pub pressable: bool,
    /// It has a size on screen.
    pub visible: bool,
    /// Where it is in screen points, when it has a frame.
    pub frame: Option<Frame>,
    pub children: Vec<Node<H>>,
    pub handle: H,
}

/// The lines for the model and the handles their indexes name.
#[derive(Debug)]
pub struct Compact<H> {
    pub text: String,
    /// `handles[i]` is element `i + 1`.
    pub handles: Vec<H>,
    pub truncated: bool,
}

/// Roles worth a number even without a press action.
const CONTROLS: &[&str] = &[
    "AXButton",
    "AXCheckBox",
    "AXRadioButton",
    "AXTextField",
    "AXTextArea",
    "AXSearchField",
    "AXSecureTextField",
    "AXComboBox",
    "AXPopUpButton",
    "AXMenuButton",
    "AXMenuItem",
    "AXMenuBarItem",
    "AXLink",
    "AXTab",
    "AXSlider",
    "AXIncrementor",
    "AXDisclosureTriangle",
    "AXCell",
    "AXRow",
    "AXSwitch",
    "AXToggle",
    "AXDockItem",
];

/// Roles that only hold others; without a label they are left out.
const CONTAINERS: &[&str] = &[
    "AXGroup",
    "AXScrollArea",
    "AXSplitGroup",
    "AXLayoutArea",
    "AXLayoutItem",
    "AXUnknown",
    "AXSplitter",
    "AXToolbar",
    "AXTabGroup",
    "AXList",
    "AXOutline",
    "AXTable",
    "AXColumn",
    "AXBrowser",
    "AXWebArea",
    "AXGenericElement",
    "AXSection",
];

/// Compacts `root`, numbering at most `max_elements` elements. When more
/// are listed, an app's own controls come first, then a web page's from
/// the middle of its view outwards, so the ones the user is looking at stay
/// even when the page holds far more than fit, as a long timeline does.
pub fn compact<H>(root: Node<H>, max_elements: usize) -> Compact<H> {
    let mut lines = Vec::new();
    let mut viewport = None;
    flatten(root, 0, false, &mut viewport, &mut lines);

    let max_lines = max_elements * (LINES_PER_ELEMENT + 1);
    let keep = choose(&lines, viewport, max_elements, max_lines);
    let mut out = Compact {
        text: String::new(),
        handles: Vec::new(),
        truncated: keep.iter().any(|kept| !kept),
    };

    for (line, _) in lines.into_iter().zip(keep).filter(|(_, kept)| *kept) {
        let indent = "  ".repeat(line.depth);
        let _ = write!(out.text, "{indent}");

        if let Some(handle) = line.handle {
            out.handles.push(handle);
            let _ = write!(out.text, "[{}] ", out.handles.len());
        }

        let _ = writeln!(out.text, "{}", line.body);
    }

    if out.text.ends_with('\n') {
        out.text.pop();
    }

    out
}

/// One shown element, before the budget decides whether it stays.
struct Line<H> {
    depth: usize,
    /// What follows its number, such as `button "Save" @734,144`.
    body: String,
    /// The element its number names; only controls are numbered.
    handle: Option<H>,
    center: Option<(f64, f64)>,
    /// It is part of a web page.
    web: bool,
}

/// Lists the elements worth a line in tree order. `viewport` becomes the
/// first web page's frame: what of the page is on screen.
fn flatten<H>(
    node: Node<H>,
    depth: usize,
    web: bool,
    viewport: &mut Option<Frame>,
    lines: &mut Vec<Line<H>>,
) {
    if !node.visible && depth > 0 {
        return;
    }

    let web_area = node.role == "AXWebArea";

    if web_area && viewport.is_none() {
        *viewport = node.frame;
    }

    let web = web || web_area;
    let label = label(&node);
    let control = node.pressable || CONTROLS.contains(&node.role.as_str());
    let shown =
        depth == 0 || control || label.is_some() && !CONTAINERS.contains(&node.role.as_str());
    let private = privacy::private_field(
        &node.role,
        node.subrole.as_deref(),
        label.as_deref().unwrap_or_default(),
    );
    let Node {
        role,
        value,
        enabled,
        focused,
        children,
        handle,
        frame,
        ..
    } = node;
    let child_depth = if shown {
        let center = frame.map(|frame| frame.center());
        let mut body = role_name(&role);

        if let Some(label) = &label {
            let _ = write!(body, " {label:?}");
        }
        // A field's value is what it holds, not its name. A password's
        // never leaves this Mac.
        if let Some(value) = value.as_deref().map(str::trim)
            && !private
            && !value.is_empty()
            && label.as_deref() != Some(&clip(value))
        {
            let _ = write!(body, " value={:?}", clip(value));
        }

        if !enabled {
            body.push_str(" (disabled)");
        }

        if focused {
            body.push_str(" (focused)");
        }

        if control && let Some((x, y)) = center {
            let _ = write!(body, " @{x:.0},{y:.0}");
        }

        lines.push(Line {
            depth,
            body,
            handle: control.then_some(handle),
            center,
            web,
        });
        depth + 1
    } else {
        depth
    };

    for child in children {
        flatten(child, child_depth, web, viewport, lines);
    }
}

/// Which lines stay: the most useful first, until a control finds no
/// number left or the lines run out. Without a web page that is tree order.
fn choose<H>(
    lines: &[Line<H>],
    viewport: Option<Frame>,
    max_elements: usize,
    max_lines: usize,
) -> Vec<bool> {
    let mut order: Vec<usize> = (0..lines.len()).collect();

    if let Some(viewport) = viewport {
        let ranks = ranks(lines, viewport, max_elements);
        // A stable sort keeps tree order between equal ranks.
        order.sort_by(|&a, &b| {
            let ((tier_a, far_a), (tier_b, far_b)) = (ranks[a], ranks[b]);
            tier_a.cmp(&tier_b).then(far_a.total_cmp(&far_b))
        });
    }

    let mut keep = vec![false; lines.len()];
    let (mut numbered, mut shown) = (0, 0);

    for index in order {
        let control = lines[index].handle.is_some();

        if shown >= max_lines || control && numbered >= max_elements {
            break;
        }

        keep[index] = true;
        shown += 1;
        numbered += usize::from(control);
    }

    keep
}

/// Each line's place in the queue, as a tier then a distance: the app's
/// own controls up to a third of the numbers, then the page's on-screen
/// elements by how far they sit from the middle of its view, then the rest.
/// A page's elements scrolled out of view can report a sliver at its edge,
/// which ranks them behind everything nearer the middle.
fn ranks<H>(lines: &[Line<H>], viewport: Frame, max_elements: usize) -> Vec<(u8, f64)> {
    let (mid_x, mid_y) = viewport.center();
    let mut own_controls = 0;

    lines
        .iter()
        .map(|line| {
            if !line.web {
                own_controls += usize::from(line.handle.is_some());
                return if own_controls <= max_elements / 3 {
                    (0, 0.0)
                } else {
                    (2, f64::INFINITY)
                };
            }

            match line.center {
                // Across matters less than up and down: a page's side
                // columns are as much in view as its middle.
                Some((x, y)) if viewport.contains((x, y)) => {
                    (1, (y - mid_y).abs() + (x - mid_x).abs() / 4.0)
                }
                _ => (2, f64::INFINITY),
            }
        })
        .collect()
}

/// What the element is called: its title, else its description, else the
/// text it shows.
fn label<H>(node: &Node<H>) -> Option<String> {
    name(&node.role, [&node.title, &node.description, &node.value])
}

/// What an element with `role` and its `[title, description, value]` is
/// called, as its line shows it.
pub fn name(role: &str, [title, description, value]: [&Option<String>; 3]) -> Option<String> {
    let text_role = matches!(role, "AXStaticText" | "AXHeading");
    [title, description]
        .into_iter()
        .chain(text_role.then_some(value))
        .flatten()
        .map(|text| text.trim())
        .find(|text| !text.is_empty())
        .map(clip)
}

/// The focused element as a line names it, with the text a field holds,
/// such as `text field "Address and search bar" = "github.com"`. A
/// password field's text is never shown.
pub fn focused(role: &str, [title, description, value]: [&Option<String>; 3]) -> String {
    let mut line = role_name(role);

    if let Some(name) = name(role, [title, description, value]) {
        let _ = write!(line, " {name:?}");
    }

    let holds_text = matches!(
        role,
        "AXTextField" | "AXTextArea" | "AXSearchField" | "AXComboBox"
    );

    if holds_text && let Some(value) = value.as_deref().filter(|v| !v.trim().is_empty()) {
        let _ = write!(line, " = {:?}", clip(value));
    }

    line
}

/// The first line of `text`, its secrets blanked, cut to `MAX_LABEL`.
/// Secrets go before the cut, so a key cut short is still found.
fn clip(text: &str) -> String {
    let text = privacy::shown(text);
    let line = text.lines().next().unwrap_or_default();

    if line.chars().count() <= MAX_LABEL && line.len() == text.len() {
        return line.to_owned();
    }

    let cut: String = line.chars().take(MAX_LABEL).collect();
    format!("{cut}...")
}

/// `AXPopUpButton` reads as `pop up button`, `AXStaticText` as `text`.
fn role_name(role: &str) -> String {
    let bare = role.strip_prefix("AX").unwrap_or(role);

    if bare == "StaticText" {
        return "text".into();
    }

    let mut out = String::new();

    for (i, c) in bare.chars().enumerate() {
        if c.is_uppercase() && i > 0 {
            out.push(' ');
        }
        out.extend(c.to_lowercase());
    }

    if out.is_empty() {
        "element".into()
    } else {
        out
    }
}

#[cfg(test)]
#[path = "../tests/desktop_tree.rs"]
mod tests;
