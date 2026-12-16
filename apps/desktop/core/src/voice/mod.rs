//! Live voice without a window: the microphone and player, whether a call
//! has the microphone, the Option key, what the bar and the orb hear about
//! live mode, and the avatar's geometry and motion.

pub mod asks;
pub mod audio;
pub mod avatar;
pub mod event;
pub mod hotkey;
pub mod presence;
pub mod rows;

pub use event::{Answered, LiveEvent, NotWaitingApproval, NoticeCard, Waiting};
