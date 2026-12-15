//! Whether the user is at this Mac and free to hear a voice note: they used
//! the keyboard or mouse lately, the screen is unlocked, and no other app is
//! using the microphone, as one does during a call.

use std::time::Duration;

/// Longest since the last input for the user to count as here.
const AWAY: Duration = Duration::from_secs(3 * 60);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Presence {
    /// Time since the last key, click or mouse move.
    pub idle: Duration,
    pub locked: bool,
    /// The default microphone is in use by some app.
    pub mic_busy: bool,
}

impl Presence {
    pub fn can_speak(&self) -> bool {
        !self.locked && !self.mic_busy && self.idle <= AWAY
    }
}

#[cfg(target_os = "macos")]
mod mac {
    use super::Presence;
    use crate::voice::audio::{DeviceUid, InputDevice};
    use objc2_core_audio::{
        AudioObjectGetPropertyData, AudioObjectID, AudioObjectPropertyAddress,
        kAudioDevicePropertyDeviceIsRunningSomewhere, kAudioDevicePropertyDeviceUID,
        kAudioDevicePropertyTransportType, kAudioDeviceTransportTypeBluetooth,
        kAudioDeviceTransportTypeBluetoothLE, kAudioHardwarePropertyDefaultInputDevice,
        kAudioObjectPropertyElementMain, kAudioObjectPropertyScopeGlobal, kAudioObjectSystemObject,
    };
    use objc2_core_foundation::{CFBoolean, CFDictionary, CFRetained, CFString, CFType};
    use objc2_core_graphics::{
        CGEventSource, CGEventSourceStateID, CGEventType, CGSessionCopyCurrentDictionary,
    };
    use std::{ffi::c_void, mem::size_of, ptr::NonNull, time::Duration};

    /// `kCGAnyInputEventType`, which the bindings leave out.
    const ANY_INPUT: CGEventType = CGEventType(u32::MAX);

    impl Presence {
        pub fn now() -> Self {
            Self {
                idle: idle(),
                locked: locked(),
                mic_busy: mic_busy(),
            }
        }
    }

    fn idle() -> Duration {
        let secs = CGEventSource::seconds_since_last_event_type(
            CGEventSourceStateID::CombinedSessionState,
            ANY_INPUT,
        );
        Duration::try_from_secs_f64(secs).unwrap_or(Duration::MAX)
    }

    /// True while the lock screen is up. No session at all, as over SSH,
    /// counts as locked: nobody is there to hear.
    fn locked() -> bool {
        let Some(session) = CGSessionCopyCurrentDictionary() else {
            return true;
        };
        // SAFETY: the session dictionary maps CFString keys to CF objects.
        let session: CFRetained<CFDictionary<CFString, CFType>> =
            unsafe { CFRetained::cast_unchecked(session) };
        let key = CFString::from_static_str("CGSSessionScreenIsLocked");
        session
            .get(&key)
            .and_then(|value| value.downcast::<CFBoolean>().ok())
            .is_some_and(|value| value.as_bool())
    }

    /// Whether any app is recording from the default input device.
    fn mic_busy() -> bool {
        let Some(device) = default_input_id() else {
            return false;
        };

        property::<u32>(device, kAudioDevicePropertyDeviceIsRunningSomewhere)
            .is_some_and(|running| running != 0)
    }

    /// The default input device: its UID and whether it is Bluetooth.
    pub(in crate::voice) fn default_input() -> InputDevice {
        let Some(device) = default_input_id() else {
            return InputDevice::default();
        };
        let transport = property::<u32>(device, kAudioDevicePropertyTransportType);
        InputDevice {
            uid: string_property(device, kAudioDevicePropertyDeviceUID).map(DeviceUid::from),
            bluetooth: transport.is_some_and(|t| {
                t == kAudioDeviceTransportTypeBluetooth || t == kAudioDeviceTransportTypeBluetoothLE
            }),
        }
    }

    fn default_input_id() -> Option<AudioObjectID> {
        property::<AudioObjectID>(
            kAudioObjectSystemObject as AudioObjectID,
            kAudioHardwarePropertyDefaultInputDevice,
        )
        .filter(|device| *device != 0)
    }

    /// Reads a global property that holds a string.
    fn string_property(object: AudioObjectID, selector: u32) -> Option<String> {
        let mut address = AudioObjectPropertyAddress {
            mSelector: selector,
            mScope: kAudioObjectPropertyScopeGlobal,
            mElement: kAudioObjectPropertyElementMain,
        };
        let mut value: *const CFString = std::ptr::null();
        let mut size = u32::try_from(size_of::<*const CFString>()).ok()?;
        // SAFETY: the address, size and value pointers are valid for the
        // call, and `size` is the size of `value`, one CFString reference.
        let status = unsafe {
            AudioObjectGetPropertyData(
                object,
                NonNull::from(&mut address),
                0,
                std::ptr::null(),
                NonNull::from(&mut size),
                NonNull::from(&mut value).cast::<c_void>(),
            )
        };

        if status != 0 {
            return None;
        }

        let value = NonNull::new(value.cast_mut())?;
        // SAFETY: Core Audio hands out a string the caller owns and
        // releases, which `CFRetained` does as it drops.
        let string = unsafe { CFRetained::from_raw(value) };
        Some(string.to_string())
    }

    /// Reads a global property that holds one plain value.
    fn property<T: Default>(object: AudioObjectID, selector: u32) -> Option<T> {
        let mut address = AudioObjectPropertyAddress {
            mSelector: selector,
            mScope: kAudioObjectPropertyScopeGlobal,
            mElement: kAudioObjectPropertyElementMain,
        };
        let mut value = T::default();
        let mut size = u32::try_from(size_of::<T>()).ok()?;
        // SAFETY: the address, size and value pointers are valid for the
        // call, and `size` is the size of `value`, which CoreAudio does not
        // write past.
        let status = unsafe {
            AudioObjectGetPropertyData(
                object,
                NonNull::from(&mut address),
                0,
                std::ptr::null(),
                NonNull::from(&mut size),
                NonNull::from(&mut value).cast::<c_void>(),
            )
        };
        (status == 0).then_some(value)
    }
}

#[cfg(target_os = "macos")]
pub(super) use mac::default_input;

#[cfg(not(target_os = "macos"))]
impl Presence {
    pub fn now() -> Self {
        Self {
            idle: Duration::MAX,
            locked: true,
            mic_busy: true,
        }
    }
}

#[cfg(test)]
#[path = "../tests/voice_presence.rs"]
mod tests;
