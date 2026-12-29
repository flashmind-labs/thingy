//! What the Mac plays, which on a call is everyone else: its sound without
//! Thingy's own, through ScreenCaptureKit, under the permission live mode
//! uses to see the screen.

use tokio::sync::mpsc::Sender;

#[cfg(target_os = "macos")]
pub use mac::CallSound;

#[cfg(not(target_os = "macos"))]
pub struct CallSound;

#[cfg(not(target_os = "macos"))]
impl CallSound {
    pub fn open(_: Sender<Vec<u8>>) -> Result<Self, String> {
        Err("Meeting notes work on a Mac only.".to_owned())
    }

    pub async fn ended(&self) {}
}

#[cfg(target_os = "macos")]
mod mac {
    use super::Sender;
    use crate::voice::audio::{RATE, pcm16};
    use block2::RcBlock;
    use dispatch2::{DispatchQueue, DispatchQueueAttr, DispatchRetained};
    use objc2::{
        AnyThread, DefinedClass, define_class, msg_send, rc::Retained, runtime::ProtocolObject,
    };
    use objc2_core_graphics::{CGPreflightScreenCaptureAccess, CGRequestScreenCaptureAccess};
    use objc2_core_media::{CMSampleBuffer, CMTime};
    use objc2_foundation::{NSArray, NSError, NSObject, NSObjectProtocol};
    use objc2_screen_capture_kit::{
        SCContentFilter, SCShareableContent, SCStream, SCStreamConfiguration, SCStreamDelegate,
        SCStreamOutput, SCStreamOutputType,
    };
    use std::{
        ptr::NonNull,
        sync::{
            Arc,
            atomic::{AtomicU32, Ordering},
            mpsc,
        },
        time::Duration,
    };
    use tokio::sync::Notify;

    /// How long macOS gets to answer.
    const WAIT: Duration = Duration::from_secs(10);
    const DENIED: &str = "Thingy cannot hear the call. Allow it in System Settings, Privacy & Security, Screen & System Audio Recording, then open Thingy again.";
    const FAILED: &str = "The Mac's sound did not start. Try again in a moment.";

    struct Hearing {
        sound: Sender<Vec<u8>>,
        ended: Arc<Notify>,
        /// Stretches of sound nobody took in time.
        dropped: AtomicU32,
    }

    define_class!(
        // SAFETY: `NSObject` has no subclassing requirements and `Ear` does
        // not implement `Drop`.
        #[unsafe(super(NSObject))]
        #[ivars = Hearing]
        struct Ear;

        // SAFETY: `NSObjectProtocol` has no safety requirements.
        unsafe impl NSObjectProtocol for Ear {}

        // SAFETY: the signature is that of the protocol.
        unsafe impl SCStreamOutput for Ear {
            #[unsafe(method(stream:didOutputSampleBuffer:ofType:))]
            fn heard(&self, _: &SCStream, buffer: &CMSampleBuffer, kind: SCStreamOutputType) {
                if kind != SCStreamOutputType::Audio {
                    return;
                }

                if let Some(samples) = samples(buffer) {
                    // A full queue drops a stretch, which the track fills.
                    if self.ivars().sound.try_send(pcm16(&samples)).is_err() {
                        self.ivars().dropped.fetch_add(1, Ordering::Relaxed);
                    }
                }
            }
        }

        // SAFETY: the signature is that of the protocol.
        unsafe impl SCStreamDelegate for Ear {
            #[unsafe(method(stream:didStopWithError:))]
            fn stopped(&self, _: &SCStream, error: &NSError) {
                log::warn!("the Mac's sound stopped: {}", error.localizedDescription());
                self.ivars().ended.notify_one();
            }
        }
    );

    impl Ear {
        fn new(sound: Sender<Vec<u8>>, ended: Arc<Notify>) -> Retained<Self> {
            let this = Self::alloc().set_ivars(Hearing {
                sound,
                ended,
                dropped: AtomicU32::new(0),
            });
            // SAFETY: `NSObject`'s `init` takes nothing.
            unsafe { msg_send![super(this), init] }
        }
    }

    /// The samples in `buffer`, which the configuration asks for as one
    /// channel of 32-bit floats.
    fn samples(buffer: &CMSampleBuffer) -> Option<Vec<f32>> {
        // SAFETY: the buffer is live for the length of the call, and the
        // copy is bounded by the length the block says it has.
        unsafe {
            let block = buffer.data_buffer()?;
            let length = block.data_length();
            let mut bytes = vec![0u8; length];
            let to = NonNull::new(bytes.as_mut_ptr())?.cast();

            if length == 0 || block.copy_data_bytes(0, length, to) != 0 {
                return None;
            }

            Some(
                bytes
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|sample| f32::from_le_bytes(*sample))
                    .collect(),
            )
        }
    }

    /// The Mac's sound, until dropped.
    pub struct CallSound {
        stream: Retained<SCStream>,
        ear: Retained<Ear>,
        ended: Arc<Notify>,
        _queue: DispatchRetained<DispatchQueue>,
    }

    // SAFETY: ScreenCaptureKit takes its calls from any thread, and the ear
    // only sends on a channel.
    unsafe impl Send for CallSound {}
    // SAFETY: as above; nothing is reachable through a shared reference.
    unsafe impl Sync for CallSound {}

    impl CallSound {
        /// Starts sending the Mac's sound to `sound` as 16-bit mono at
        /// `RATE`. Blocks until macOS says it runs.
        pub fn open(sound: Sender<Vec<u8>>) -> Result<Self, String> {
            if !CGPreflightScreenCaptureAccess() && !CGRequestScreenCaptureAccess() {
                return Err(DENIED.to_owned());
            }

            let (tx, rx) = mpsc::sync_channel(1);
            let on_content = RcBlock::new(
                move |content: *mut SCShareableContent, error: *mut NSError| {
                    // SAFETY: each is live or null for the length of the call.
                    let stream = match unsafe { content.as_ref() } {
                        Some(content) => start(content, sound.clone(), &tx),
                        None => {
                            // SAFETY: as above.
                            let why = unsafe { error.as_ref() }
                                .map(|e| e.localizedDescription().to_string());
                            log::warn!("no display to hear the Mac through: {why:?}");
                            Err(FAILED.to_owned())
                        }
                    };

                    if let Err(e) = stream {
                        let _ = tx.try_send(Err(e));
                    }
                },
            );
            // SAFETY: the handler is a valid block, which ScreenCaptureKit
            // copies.
            unsafe { SCShareableContent::getShareableContentWithCompletionHandler(&on_content) };
            rx.recv_timeout(WAIT).map_err(|_| FAILED.to_owned())?
        }

        /// Waits until macOS ends the sound by itself.
        pub async fn ended(&self) {
            self.ended.notified().await;
        }
    }

    fn start(
        content: &SCShareableContent,
        sound: Sender<Vec<u8>>,
        opened: &mpsc::SyncSender<Result<CallSound, String>>,
    ) -> Result<(), String> {
        // SAFETY: plain getters, constructors and setters on live objects,
        // with the values ScreenCaptureKit documents.
        unsafe {
            let display = content.displays().firstObject().ok_or(FAILED)?;
            let filter = SCContentFilter::initWithDisplay_excludingWindows(
                SCContentFilter::alloc(),
                &display,
                &NSArray::new(),
            );
            let config = SCStreamConfiguration::new();
            config.setCapturesAudio(true);
            config.setExcludesCurrentProcessAudio(true);
            config.setSampleRate(RATE as isize);
            config.setChannelCount(1);
            // A stream always has a picture; nobody looks at this one.
            config.setWidth(2);
            config.setHeight(2);
            config.setMinimumFrameInterval(CMTime::new(10, 1));

            let ended = Arc::new(Notify::new());
            let ear = Ear::new(sound, ended.clone());
            let queue = DispatchQueue::new("thingy.meeting.call", DispatchQueueAttr::SERIAL);
            let stream = SCStream::initWithFilter_configuration_delegate(
                SCStream::alloc(),
                &filter,
                &config,
                Some(ProtocolObject::from_ref(&*ear)),
            );
            stream
                .addStreamOutput_type_sampleHandlerQueue_error(
                    ProtocolObject::from_ref(&*ear),
                    SCStreamOutputType::Audio,
                    Some(&queue),
                )
                .map_err(|e| {
                    log::warn!(
                        "the Mac's sound has no listener: {}",
                        e.localizedDescription()
                    );
                    FAILED.to_owned()
                })?;
            let call = std::sync::Mutex::new(Some(CallSound {
                stream: stream.clone(),
                ear,
                ended,
                _queue: queue,
            }));
            let opened = opened.clone();
            let on_start = RcBlock::new(move |error: *mut NSError| {
                let call = call.lock().ok().and_then(|mut call| call.take());
                // SAFETY: live or null for the length of the call.
                let answer = match (error.as_ref(), call) {
                    (None, Some(call)) => Ok(call),
                    (error, _) => {
                        let why = error.map(|e| e.localizedDescription().to_string());
                        log::warn!("the Mac's sound did not start: {why:?}");
                        Err(FAILED.to_owned())
                    }
                };
                // Whoever waited may have given up; the sound then stops.
                let _ = opened.try_send(answer);
            });
            stream.startCaptureWithCompletionHandler(Some(&on_start));
        }
        Ok(())
    }

    impl Drop for CallSound {
        fn drop(&mut self) {
            log::info!(
                "the Mac's sound was let go; stretches dropped: {}",
                self.ear.ivars().dropped.load(Ordering::Relaxed)
            );
            // SAFETY: stopping a stream that stopped already only fails.
            unsafe { self.stream.stopCaptureWithCompletionHandler(None) };
        }
    }
}
