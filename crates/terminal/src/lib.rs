//! Commands that keep running with their input open, for the assistant on
//! the server and on the Mac, and hiding the secrets typed into them.

#[cfg(unix)]
mod lifeline;
#[cfg(unix)]
mod registry;
mod scrub;
#[cfg(unix)]
mod session;

#[cfg(unix)]
pub use lifeline::Lifeline;
#[cfg(unix)]
pub use registry::{IDLE, Sessions};
pub use scrub::{MARK, Scrubber};
#[cfg(unix)]
pub use session::{Ended, MAX_OUTPUT, Output, Session};
