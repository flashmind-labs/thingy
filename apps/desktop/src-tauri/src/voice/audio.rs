//! Sound for live mode: the microphone, cleaned of Thingy's own voice by
//! macOS voice processing, and the player for Thingy's answers. Both run in
//! one `AVAudioEngine`, which echo cancellation needs, on a thread of its
//! own since the engine stays where it was made.

#[cfg(not(target_os = "macos"))]
use std::path::Path;
use std::time::Duration;
#[cfg(not(target_os = "macos"))]
use tokio::sync::{mpsc::Sender, oneshot::Receiver};

/// The rate the server's live transcription takes.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub const RATE: u32 = thingy_proto::TRANSCRIBE_RATE;
/// How finely the loudness of an answer is kept, for the orb.
pub const ENVELOPE_STEP: Duration = Duration::from_millis(50);

/// A stretch of microphone sound: 16 kHz mono 16-bit little-endian PCM,
/// and how loud it was from 0 to 1.
#[derive(Debug, Clone)]
pub struct MicChunk {
    pub pcm: Vec<u8>,
    pub level: f32,
}

/// The user has not let Thingy use the microphone.
#[derive(Debug, thiserror::Error)]
#[error("Thingy is not allowed to use the microphone")]
pub struct MicDenied;

/// An answer that started playing.
#[derive(Debug, Clone, Default)]
pub struct Played {
    /// Loudness from 0 to 1 for each `ENVELOPE_STEP`.
    pub envelope: Vec<f32>,
}

impl Played {
    /// How loud the answer is `at` into it.
    pub fn level_at(&self, at: Duration) -> f32 {
        let step = ENVELOPE_STEP.as_millis().max(1);
        usize::try_from(at.as_millis() / step)
            .ok()
            .and_then(|i| self.envelope.get(i))
            .copied()
            .unwrap_or(0.0)
    }
}

/// Loudness of `samples` from 0 to 1. Speech peaks near 0.3 RMS, so it is
/// scaled up to fill the range.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn level(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }

    let sum: f32 = samples.iter().map(|s| s * s).sum();
    let rms = (sum / samples.len() as f32).sqrt();
    (rms * 4.0).min(1.0)
}

/// The channel of `channels` that carries the most sound.
/// With voice processing on, macOS hands the microphone over as several
/// channels (three for one Bluetooth headset microphone) and does not say
/// which one holds the voice, while the others can be near silent.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn loudest(channels: &[Vec<f32>]) -> Option<usize> {
    channels
        .iter()
        .map(|samples| level_of(samples))
        .enumerate()
        .reduce(|best, next| if next.1 > best.1 { next } else { best })
        .map(|(i, _)| i)
}

/// Mean square of `samples`, unscaled, to compare channels.
fn level_of(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }

    samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32
}

/// The loudest sample of each microphone channel over about a second, and
/// which channel was sent, for the log: what macOS gave tells a muted
/// microphone from a quiet room or the wrong channel.
#[derive(Debug, Default)]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub struct Meter {
    peaks: Vec<f32>,
    sent: Vec<u32>,
    frames: usize,
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
impl Meter {
    /// Counts `channels`, of which `sent` went on. Once `rate` frames came
    /// in, returns the line to log and starts over.
    pub fn add(&mut self, channels: &[Vec<f32>], sent: usize, rate: u32) -> Option<String> {
        self.peaks.resize(channels.len().max(self.peaks.len()), 0.0);
        self.sent.resize(self.peaks.len(), 0);

        for (peak, samples) in self.peaks.iter_mut().zip(channels) {
            *peak = samples.iter().fold(*peak, |max, s| max.max(s.abs()));
        }

        if let Some(count) = self.sent.get_mut(sent) {
            *count += 1;
        }

        self.frames += channels.first().map_or(0, Vec::len);

        if self.frames < rate as usize {
            return None;
        }

        let peaks = self
            .peaks
            .iter()
            .map(|p| format!("{p:.4}"))
            .collect::<Vec<_>>()
            .join(" ");
        let line = format!(
            "microphone peaks by channel: {peaks}; buffers sent by channel: {:?}",
            self.sent
        );
        *self = Self::default();
        Some(line)
    }
}

/// The loudest sample of 16-bit little-endian `pcm`. Zero for silence that
/// is exact, which is what macOS hands an app it does not let listen.
pub fn peak(pcm: &[u8]) -> u16 {
    pcm.as_chunks::<2>()
        .0
        .iter()
        .map(|s| i16::from_le_bytes(*s).unsigned_abs())
        .max()
        .unwrap_or(0)
}

/// Resamples by linear interpolation. Plenty for speech going to a model.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn resample(samples: &[f32], from: u32, to: u32) -> Vec<f32> {
    if from == to || samples.is_empty() || from == 0 || to == 0 {
        return samples.to_vec();
    }

    let step = f64::from(from) / f64::from(to);
    let len = (samples.len() as f64 / step).floor() as usize;
    (0..len)
        .map(|i| {
            let at = i as f64 * step;
            let low = at.floor() as usize;
            let high = (low + 1).min(samples.len() - 1);
            let frac = (at - low as f64) as f32;
            samples[low] * (1.0 - frac) + samples[high] * frac
        })
        .collect()
}

/// `samples` as 16-bit little-endian PCM.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn pcm16(samples: &[f32]) -> Vec<u8> {
    let mut out = Vec::with_capacity(samples.len() * 2);

    for s in samples {
        let v = (s.clamp(-1.0, 1.0) * f32::from(i16::MAX)) as i16;
        out.extend_from_slice(&v.to_le_bytes());
    }

    out
}

/// Loudness of each `ENVELOPE_STEP` of `samples` at `rate`.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn envelope(samples: &[f32], rate: f64) -> Vec<f32> {
    let per = ((rate * ENVELOPE_STEP.as_secs_f64()) as usize).max(1);
    samples.chunks(per).map(level).collect()
}

#[cfg(target_os = "macos")]
mod engine {
    use super::{
        Meter, MicChunk, MicDenied, Played, RATE, envelope, level, loudest, pcm16, resample,
    };
    use anyhow::{Context, anyhow};
    use block2::RcBlock;
    use objc2::{
        AllocAnyThread,
        rc::Retained,
        runtime::{Bool, NSObjectProtocol},
        sel,
    };
    use objc2_av_foundation::{AVAuthorizationStatus, AVCaptureDevice, AVMediaTypeAudio};
    use objc2_avf_audio::{
        AVAudioEngine, AVAudioFile, AVAudioFormat, AVAudioInputNode, AVAudioPCMBuffer,
        AVAudioPlayerNode, AVAudioPlayerNodeCompletionCallbackType, AVAudioTime,
        AVAudioVoiceProcessingOtherAudioDuckingConfiguration,
        AVAudioVoiceProcessingOtherAudioDuckingLevel,
    };
    use objc2_foundation::{NSString, NSURL};
    use std::{
        path::{Path, PathBuf},
        ptr::NonNull,
        sync::{
            Mutex, PoisonError,
            atomic::{AtomicBool, Ordering},
            mpsc,
        },
        thread,
        time::Duration,
    };
    use tokio::sync::{mpsc::Sender, oneshot};

    /// Frames the microphone tap asks for at a time: about 100 ms.
    const TAP_FRAMES: u32 = 4096;
    /// How long Bluetooth headphones get to finish switching modes.
    const DEVICE_SETTLE: Duration = Duration::from_millis(500);

    enum Command {
        Play {
            path: PathBuf,
            started: oneshot::Sender<anyhow::Result<Played>>,
            done: oneshot::Sender<()>,
        },
        StopPlaying,
    }

    /// The engine, running until dropped.
    pub struct Audio {
        commands: mpsc::Sender<Command>,
    }

    impl Audio {
        /// Opens the microphone with echo cancellation and starts sending
        /// it to `mic`. The first time, macOS asks the user. Blocks until
        /// the engine runs, or fails with `MicDenied` when not allowed.
        /// Without `mic` only the player runs, which needs no permission.
        pub fn open(mic: Option<Sender<MicChunk>>) -> anyhow::Result<Self> {
            if mic.is_some() {
                allowed()?;
            }

            let (commands, inbox) = mpsc::channel();
            let (ready, opened) = mpsc::channel();
            thread::Builder::new()
                .name("thingy-audio".into())
                .spawn(move || run(mic, inbox, ready))
                .context("starting the audio thread")?;
            opened
                .recv()
                .map_err(|_| anyhow!("the audio thread stopped"))??;
            Ok(Self { commands })
        }

        /// Plays the MP3 at `path`. Returns once it started, with its
        /// loudness; `done` fires when it ends or is stopped.
        pub async fn play(&self, path: &Path) -> anyhow::Result<(Played, oneshot::Receiver<()>)> {
            let (started, start) = oneshot::channel();
            let (done, finished) = oneshot::channel();
            self.commands
                .send(Command::Play {
                    path: path.to_owned(),
                    started,
                    done,
                })
                .map_err(|_| anyhow!("the audio thread stopped"))?;
            let played = start
                .await
                .map_err(|_| anyhow!("the audio thread stopped"))??;
            Ok((played, finished))
        }

        pub fn stop_playing(&self) {
            // A stopped thread plays nothing already.
            let _ = self.commands.send(Command::StopPlaying);
        }
    }

    /// Whether the user already let Thingy use the microphone. Never asks.
    pub fn mic_allowed() -> bool {
        // SAFETY: AVMediaTypeAudio is a constant AVFoundation defines.
        let Some(audio) = (unsafe { AVMediaTypeAudio }) else {
            return false;
        };
        // SAFETY: a class method safe to call from any thread.
        let status = unsafe { AVCaptureDevice::authorizationStatusForMediaType(audio) };
        status == AVAuthorizationStatus::Authorized
    }

    /// Allow on the setup sheet's Microphone step: macOS's own prompt when it
    /// has not asked yet, else its page in System Settings, where a switch
    /// that is off is turned on.
    /// Blocks until the prompt is answered.
    pub fn allow_mic() {
        if allowed().is_ok() {
            return;
        }

        let url = "x-apple.systempreferences:com.apple.preference.security?Privacy_Microphone";

        if let Err(e) = std::process::Command::new("open").arg(url).status() {
            log::warn!("opening System Settings: {e}");
        }
    }

    /// Asks the user for the microphone when macOS has not yet, and waits
    /// for the answer. An engine started before that hears only silence, or
    /// does not start at all.
    fn allowed() -> anyhow::Result<()> {
        // SAFETY: AVMediaTypeAudio is a constant AVFoundation defines.
        let audio = unsafe { AVMediaTypeAudio }.context("AVFoundation has no audio media type")?;
        // SAFETY: a class method safe to call from any thread.
        let status = unsafe { AVCaptureDevice::authorizationStatusForMediaType(audio) };

        match status {
            AVAuthorizationStatus::Authorized => Ok(()),
            AVAuthorizationStatus::NotDetermined => {
                let (answer, answered) = mpsc::channel();
                let asked = RcBlock::new(move |granted: Bool| {
                    // `allowed` waits for this, so it is there to hear it.
                    let _ = answer.send(granted.as_bool());
                });
                // SAFETY: the handler may run on any thread, which the
                // channel allows.
                unsafe {
                    AVCaptureDevice::requestAccessForMediaType_completionHandler(audio, &asked)
                };

                match answered.recv() {
                    Ok(true) => Ok(()),
                    Ok(false) => Err(MicDenied.into()),
                    Err(_) => Err(anyhow!("macOS did not answer the microphone request")),
                }
            }
            _ => Err(MicDenied.into()),
        }
    }

    /// The audio thread: builds the engine, then plays what it is asked
    /// until `Audio` drops.
    fn run(
        mic: Option<Sender<MicChunk>>,
        inbox: mpsc::Receiver<Command>,
        ready: mpsc::Sender<anyhow::Result<()>>,
    ) {
        let listens = mic.is_some();
        // Voice processing refuses to start when the microphone and the
        // output run at different rates. Bluetooth headphones switch to
        // their call mode when it starts, so the first try can read the
        // microphone's rate from before the switch; the second sees the
        // new one. Failing that, headphones need no echo cancellation.
        let built = match mic {
            Some(mic) => build(Some(mic.clone()), true)
                .or_else(|e| {
                    log::warn!("starting voice processing again: {e:#}");
                    thread::sleep(DEVICE_SETTLE);
                    build(Some(mic.clone()), true)
                })
                .or_else(|e| {
                    log::warn!("starting without voice processing: {e:#}");
                    build(Some(mic), false)
                }),
            None => build(None, false),
        };
        let (engine, player) = match built {
            Ok(built) => {
                log::info!(
                    "audio running, microphone {}",
                    if listens { "on" } else { "off" }
                );
                // `open` waits for this, so it is there to hear it.
                let _ = ready.send(Ok(()));
                built
            }
            Err(e) => {
                let _ = ready.send(Err(e));
                return;
            }
        };

        while let Ok(command) = inbox.recv() {
            match command {
                Command::Play {
                    path,
                    started,
                    done,
                } => {
                    let played = play(&engine, &player, &path, done);
                    // Nobody waiting means nobody wants to know.
                    let _ = started.send(played);
                }
                // SAFETY: the player belongs to this thread's engine.
                Command::StopPlaying => unsafe { player.stop() },
            }
        }
        // SAFETY: the player belongs to this thread's engine.
        unsafe { player.stop() };
        tear_down(&engine, listens);
    }

    /// Stops `engine`, and when it `listens` removes its microphone tap
    /// and turns voice processing off. Left on, voice processing holds the
    /// devices and the next engine, even one without it, hears nothing.
    fn tear_down(engine: &AVAudioEngine, listens: bool) {
        if !listens {
            // SAFETY: the engine was made on this thread.
            unsafe { engine.stop() };
            return;
        }
        // SAFETY: the engine was made on this thread, and the tap, when
        // there is one, is on bus 0 of its input node.
        unsafe {
            let input = engine.inputNode();
            input.removeTapOnBus(0);
            engine.stop();

            if input.isVoiceProcessingEnabled()
                && let Err(e) = input.setVoiceProcessingEnabled_error(false)
            {
                log::warn!("voice processing stayed on: {}", e.localizedDescription());
            }
        }
    }

    fn build(
        mic: Option<Sender<MicChunk>>,
        voice_processing: bool,
    ) -> anyhow::Result<(Retained<AVAudioEngine>, Retained<AVAudioPlayerNode>)> {
        let Some(mic) = mic else {
            return build_player();
        };
        // SAFETY: everything below runs on this one thread, on objects it
        // made, with the arguments AVFoundation documents.
        unsafe {
            let engine = AVAudioEngine::new();
            let input = engine.inputNode();

            if voice_processing {
                match input.setVoiceProcessingEnabled_error(true) {
                    Ok(()) => duck_lightly(&input),
                    Err(e) => log::warn!(
                        "voice processing is off, so Thingy may hear itself: {}",
                        e.localizedDescription()
                    ),
                }
            }

            let format = input.outputFormatForBus(0);
            let rate = format.sampleRate();
            log::info!(
                "microphone at {rate} Hz, {} channel(s){}, voice processing {}",
                format.channelCount(),
                if format.isInterleaved() {
                    " interleaved"
                } else {
                    ""
                },
                if voice_processing { "on" } else { "off" }
            );
            let heard = AtomicBool::new(false);
            let meter = Mutex::new(Meter::default());
            let tap = RcBlock::new(
                move |buffer: NonNull<AVAudioPCMBuffer>, _: NonNull<AVAudioTime>| {
                    if !heard.swap(true, Ordering::Relaxed) {
                        log::info!("first sound from the microphone");
                    }
                    // SAFETY: AVFoundation passes a live buffer for the length
                    // of the call.
                    let buffer = buffer.as_ref();
                    let mut all = channels(buffer);
                    let Some(sent) = loudest(&all) else {
                        return;
                    };
                    let line = meter.lock().unwrap_or_else(PoisonError::into_inner).add(
                        &all,
                        sent,
                        rate as u32,
                    );

                    if let Some(line) = line {
                        log::info!("{line}");
                    }

                    let samples = all.swap_remove(sent);
                    let level = level(&samples);
                    let speech = resample(&samples, rate as u32, RATE);
                    // A full queue drops a stretch; the next one goes through.
                    let _ = mic.try_send(MicChunk {
                        pcm: pcm16(&speech),
                        level,
                    });
                },
            );
            input.installTapOnBus_bufferSize_format_block(
                0,
                super::engine::TAP_FRAMES,
                Some(&format),
                &*tap as *const _ as *mut _,
            );
            let player = AVAudioPlayerNode::new();
            engine.attachNode(&player);
            engine.connect_to_format(&player, &engine.mainMixerNode(), None);

            if voice_processing {
                // Voice processing wants the output at the microphone's
                // rate; left alone it takes the speakers' rate, and when
                // the two differ the engine does not start.
                let Some(output) = AVAudioFormat::initStandardFormatWithSampleRate_channels(
                    AVAudioFormat::alloc(),
                    rate,
                    2,
                ) else {
                    tear_down(&engine, true);
                    return Err(anyhow!("no output format at {rate} Hz"));
                };
                engine.connect_to_format(
                    &engine.mainMixerNode(),
                    &engine.outputNode(),
                    Some(&output),
                );
            }

            engine.prepare();

            if let Err(e) = engine.startAndReturnError() {
                tear_down(&engine, true);
                return Err(anyhow!(
                    "the microphone could not start: {}",
                    e.localizedDescription()
                ));
            }

            Ok((engine, player))
        }
    }

    /// Voice processing turns other apps' sound down, and by default keeps
    /// it down until Thingy quits, even after the engine stops. Advanced
    /// ducking lowers it only while someone speaks, and only a little.
    /// macOS 14 added the setting; older versions keep the default.
    fn duck_lightly(input: &AVAudioInputNode) {
        if !input.respondsToSelector(sel!(setVoiceProcessingOtherAudioDuckingConfiguration:)) {
            return;
        }
        // SAFETY: the node answers the selector, so the setter exists, and
        // it takes this plain struct by value.
        unsafe {
            input.setVoiceProcessingOtherAudioDuckingConfiguration(
                AVAudioVoiceProcessingOtherAudioDuckingConfiguration {
                    enableAdvancedDucking: Bool::YES,
                    duckingLevel: AVAudioVoiceProcessingOtherAudioDuckingLevel::Min,
                },
            );
        }
    }

    /// An engine that only plays, never touching the microphone, so it
    /// needs no permission.
    fn build_player() -> anyhow::Result<(Retained<AVAudioEngine>, Retained<AVAudioPlayerNode>)> {
        // SAFETY: everything below runs on this one thread, on objects it
        // made, with the arguments AVFoundation documents.
        unsafe {
            let engine = AVAudioEngine::new();
            let player = AVAudioPlayerNode::new();
            engine.attachNode(&player);
            engine.connect_to_format(&player, &engine.mainMixerNode(), None);
            engine.prepare();

            if let Err(e) = engine.startAndReturnError() {
                engine.stop();
                return Err(anyhow!(
                    "the speaker could not start: {}",
                    e.localizedDescription()
                ));
            }

            Ok((engine, player))
        }
    }

    /// Each channel of `buffer`, as floats.
    ///
    /// # Safety
    ///
    /// `buffer` must hold float samples, as the engine's taps and files
    /// opened for reading do.
    unsafe fn channels(buffer: &AVAudioPCMBuffer) -> Vec<Vec<f32>> {
        // SAFETY: per the caller, the data is float and `frameLength` frames
        // long. Deinterleaved, each of the format's channels has a pointer
        // of its own; interleaved, the first holds them all, `stride` apart.
        unsafe {
            let pointers = buffer.floatChannelData();

            if pointers.is_null() {
                return Vec::new();
            }

            let count = buffer.format().channelCount() as usize;
            let stride = buffer.stride().max(1);
            let interleaved = stride > 1;
            let frames = buffer.frameLength() as usize;
            (0..count)
                .map(|channel| {
                    if interleaved {
                        let first = (*pointers).as_ptr().add(channel);
                        (0..frames).map(|i| *first.add(i * stride)).collect()
                    } else {
                        let first = *pointers.add(channel);
                        std::slice::from_raw_parts(first.as_ptr(), frames).to_vec()
                    }
                })
                .collect()
        }
    }

    fn play(
        engine: &AVAudioEngine,
        player: &AVAudioPlayerNode,
        path: &Path,
        done: oneshot::Sender<()>,
    ) -> anyhow::Result<Played> {
        let url = NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()));
        // SAFETY: the engine and player belong to this thread; the file
        // is read into a buffer of its own processing format and length.
        unsafe {
            let file = AVAudioFile::initForReading_error(AVAudioFile::alloc(), &url)
                .map_err(|e| anyhow!("reading the answer: {}", e.localizedDescription()))?;
            let format = file.processingFormat();
            let frames = u32::try_from(file.length()).context("the answer is too long")?;
            let buffer = AVAudioPCMBuffer::initWithPCMFormat_frameCapacity(
                AVAudioPCMBuffer::alloc(),
                &format,
                frames,
            )
            .context("no room for the answer")?;
            file.readIntoBuffer_error(&buffer)
                .map_err(|e| anyhow!("reading the answer: {}", e.localizedDescription()))?;
            let rate = format.sampleRate();
            let samples = channels(&buffer).into_iter().next().unwrap_or_default();
            player.stop();
            engine.connect_to_format(player, &engine.mainMixerNode(), Some(&format));
            let done = Mutex::new(Some(done));
            let finished = RcBlock::new(move || {
                let done = done.lock().unwrap_or_else(PoisonError::into_inner).take();

                if let Some(done) = done {
                    // Gone when live mode ended meanwhile.
                    let _ = done.send(());
                }
            });
            player.scheduleBuffer_completionCallbackType_completionHandler(
                &buffer,
                AVAudioPlayerNodeCompletionCallbackType::DataPlayedBack,
                &*finished as *const _ as *mut _,
            );
            player.play();
            Ok(Played {
                envelope: envelope(&samples, rate),
            })
        }
    }
}

#[cfg(target_os = "macos")]
pub use engine::{Audio, allow_mic, mic_allowed};

// Live voice is disabled. Fail explicitly if it is requested on a platform
// without an audio engine.
#[cfg(not(target_os = "macos"))]
pub struct Audio;

#[cfg(not(target_os = "macos"))]
impl Audio {
    pub fn open(_: Option<Sender<MicChunk>>) -> anyhow::Result<Self> {
        anyhow::bail!("Voice is unavailable on this platform")
    }
    pub async fn play(&self, _: &Path) -> anyhow::Result<(Played, Receiver<()>)> {
        anyhow::bail!("Voice is unavailable on this platform")
    }
    pub fn stop_playing(&self) {}
}

#[cfg(not(target_os = "macos"))]
pub fn mic_allowed() -> bool {
    false
}

#[cfg(not(target_os = "macos"))]
pub fn allow_mic() {}

#[cfg(test)]
#[path = "../tests/voice_audio.rs"]
mod tests;
