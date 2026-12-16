//! Where a run goes in this app: the bar's channel, and live mode when it
//! reads the run out.

use crate::voice::news::Teller;
use tauri::ipc::Channel;
use thingy_desktop_core::thingy::{BarEvent, Listener, RunSink};
pub use thingy_desktop_core::voice::RunNews;

/// The run streamed into the bar's `channel`, and told to `news` too when
/// live mode reads it out. It stops once the bar is gone.
pub fn to_bar(channel: Channel<BarEvent>, news: Option<&Teller>) -> RunSink<'_> {
    RunSink::new(move |event| channel.send(event).is_ok())
        .heard_by(news.map(|news| news as &dyn Listener))
}
