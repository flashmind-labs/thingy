//! The element tables the Mac keeps: each tree it reads is a table, by an
//! id counted from the app's start, and the last `KEPT` stay, so a server
//! can name an element of a table a little older than the newest
//! (`Target::Ref`). Before acting on one, the element is read again and
//! compared with how it was seen: a stale one is refused rather than
//! clicked in its new place.

use std::{collections::VecDeque, fmt};
use thingy_proto::desktop::TableId;

/// Tables kept, the newest last.
const KEPT: usize = 64;
/// How far an element's edge may move, in points, and still be the same.
const MOVE_TOLERANCE: f64 = 1.0;

/// The tables kept, each its elements' handles in number order.
pub(crate) struct Tables<H> {
    last: u64,
    kept: VecDeque<(TableId, Vec<H>)>,
}

impl<H> Tables<H> {
    pub(crate) const fn new() -> Self {
        Self {
            last: 0,
            kept: VecDeque::new(),
        }
    }

    /// Keeps `handles` as a new table, dropping the oldest past `KEPT`.
    pub(crate) fn add(&mut self, handles: Vec<H>) -> TableId {
        self.last += 1;
        let id = TableId(self.last);
        self.kept.push_back((id, handles));

        while self.kept.len() > KEPT {
            self.kept.pop_front();
        }

        id
    }

    /// Element `index`, from 1, of `table`.
    pub(crate) fn get(&self, table: TableId, index: u32) -> Result<&H, Stale> {
        let (_, handles) = self
            .kept
            .iter()
            .find(|(id, _)| *id == table)
            .ok_or(Stale::OldTable)?;
        let at = usize::try_from(index)
            .ok()
            .and_then(|index| index.checked_sub(1))
            .ok_or(Stale::NoElement(index))?;
        handles.get(at).ok_or(Stale::NoElement(index))
    }
}

/// An element's frame in screen points.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Frame {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Frame {
    /// Its centre in screen points.
    pub fn center(&self) -> (f64, f64) {
        (self.x + self.width / 2.0, self.y + self.height / 2.0)
    }

    pub fn contains(&self, (x, y): (f64, f64)) -> bool {
        (self.x..=self.x + self.width).contains(&x) && (self.y..=self.y + self.height).contains(&y)
    }
}

/// How an element looked when read.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Seen {
    pub role: String,
    /// Its name as its line showed it; a field's value is not part of it.
    pub name: String,
    pub frame: Option<Frame>,
    pub enabled: bool,
}

/// Why an element cannot be acted on.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Stale {
    /// Its table is older than the ones kept.
    OldTable,
    NoElement(u32),
    /// It is no longer on screen.
    Gone,
    Changed {
        was: String,
        now: String,
    },
    Moved,
    Disabled,
}

impl fmt::Display for Stale {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::OldTable => f.write_str("stale_target: that element list is too old; look again"),
            Self::NoElement(index) => write!(f, "stale_target: there is no element {index}"),
            Self::Gone => f.write_str("stale_target: the element is gone from the screen"),
            Self::Changed { was, now } => {
                write!(f, "stale_target: the element was {was} and is now {now}")
            }
            Self::Moved => f.write_str("stale_target: the element moved"),
            Self::Disabled => f.write_str("element_disabled: the element is greyed out"),
        }
    }
}

/// Whether an element seen as `was` and read again as `now` (`None` when
/// it could not be read) is still the same and usable.
pub(crate) fn check(was: &Seen, now: Option<&Seen>) -> Result<(), Stale> {
    let now = now.ok_or(Stale::Gone)?;

    if now.role != was.role || now.name != was.name {
        return Err(Stale::Changed {
            was: format!("{} {:?}", was.role, was.name),
            now: format!("{} {:?}", now.role, now.name),
        });
    }

    let moved = match (was.frame, now.frame) {
        (Some(a), Some(b)) => [
            (a.x, b.x),
            (a.y, b.y),
            (a.x + a.width, b.x + b.width),
            (a.y + a.height, b.y + b.height),
        ]
        .iter()
        .any(|(a, b)| (a - b).abs() > MOVE_TOLERANCE),
        (Some(_), None) => return Err(Stale::Gone),
        (None, _) => false,
    };

    if moved {
        return Err(Stale::Moved);
    }

    if !now.enabled {
        return Err(Stale::Disabled);
    }

    Ok(())
}

#[cfg(test)]
#[path = "../tests/desktop_tables.rs"]
mod tests;
