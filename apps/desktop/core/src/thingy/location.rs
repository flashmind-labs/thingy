//! Sharing the phone's position with the server: when a fix is due, and sending it.

use super::Thingy;
use crate::{error::Result, state::LocationSharing};
use std::{
    sync::{Mutex, PoisonError},
    time::{Duration, SystemTime},
};
use thingy_proto::{DeleteLocation, GetUserProfile, UpdateLocation};

/// A fix this recent still says where the phone is.
const FRESH: Duration = Duration::from_secs(60);
/// How far the phone goes before a check on a timer is worth a report.
const MOVED_METERS: f64 = 50.0;
const EARTH_RADIUS_METERS: f64 = 6_371_000.0;

/// Where the phone is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fix {
    pub latitude: f64,
    pub longitude: f64,
    /// Radius in meters.
    pub accuracy: f64,
}

/// Why the position is looked up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LocateReason {
    /// The user opened the app, sends a message or turned sharing on.
    User,
    /// The regular check while the app is open.
    Timer,
}

#[derive(Debug, Clone, Copy)]
struct Reported {
    fix: Fix,
    at: SystemTime,
}

/// The last fix the server took. It is timed by the wall clock, since the
/// monotonic one stops while a phone sleeps.
#[derive(Debug, Default)]
pub struct LastReport(Mutex<Option<Reported>>);

impl LastReport {
    /// Whether the last report is too old to stand for where the phone is.
    pub fn stale(&self, now: SystemTime) -> bool {
        self.get().is_none_or(|last| {
            now.duration_since(last.at)
                .map_or(true, |since| since >= FRESH)
        })
    }

    /// Whether `fix` tells the server something worth a call.
    pub fn worth_sending(&self, fix: Fix, reason: LocateReason) -> bool {
        match reason {
            LocateReason::User => true,
            LocateReason::Timer => self
                .get()
                .is_none_or(|last| meters_between(last.fix, fix) >= MOVED_METERS),
        }
    }

    pub fn note(&self, fix: Fix, at: SystemTime) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(Reported { fix, at });
    }

    /// Forgets the last report, so the next fix goes out whatever its age.
    pub fn clear(&self) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }

    fn get(&self) -> Option<Reported> {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Great-circle distance between two fixes.
fn meters_between(a: Fix, b: Fix) -> f64 {
    let (from, to) = (a.latitude.to_radians(), b.latitude.to_radians());
    let north = (to - from) / 2.0;
    let east = (b.longitude - a.longitude).to_radians() / 2.0;
    let h = north.sin().powi(2) + from.cos() * to.cos() * east.sin().powi(2);

    2.0 * EARTH_RADIUS_METERS * h.sqrt().min(1.0).asin()
}

impl Thingy {
    /// Whether the user shares this phone's position with the assistant.
    pub fn shares_location(&self) -> bool {
        self.location_sharing() == LocationSharing::On
    }

    pub fn location_sharing(&self) -> LocationSharing {
        self.saved().location_sharing
    }

    pub fn set_location_sharing(&self, sharing: LocationSharing) {
        self.update_saved_now(|s| s.location_sharing = sharing);
    }

    /// Whether the app has yet to ask for the location on its own.
    pub fn location_unasked(&self) -> bool {
        let saved = self.saved();
        saved.location_sharing == LocationSharing::Off && !saved.location_asked
    }

    /// Notes that the user answered, so the app does not ask on its own again.
    pub fn location_answered(&self) {
        self.update_saved(|s| s.location_asked = true);
    }

    /// Deletes the last position on the server, for a phone that stopped
    /// sharing. One that could not be deleted stays due.
    pub async fn delete_location(&self) -> Result<()> {
        self.call(DeleteLocation {}).await?;
        self.update_saved(|s| {
            // The user can turn sharing on again during the call.
            if s.location_sharing == LocationSharing::Deleting {
                s.location_sharing = LocationSharing::Off;
            }
        });
        Ok(())
    }

    /// Sends the phone's position. The server also takes the timezone from a
    /// report, so one the user picked by hand is sent back as it is.
    pub async fn report_location(&self, fix: Fix) -> Result<()> {
        let system = if self.timezone_manual() {
            None
        } else {
            Self::system_timezone()
        };
        let timezone = match system {
            Some(timezone) => timezone,
            None => self.call(GetUserProfile {}).await?.timezone,
        };

        self.call(UpdateLocation {
            latitude: fix.latitude,
            longitude: fix.longitude,
            accuracy: fix.accuracy,
            timezone,
            place: None,
        })
        .await
    }
}
