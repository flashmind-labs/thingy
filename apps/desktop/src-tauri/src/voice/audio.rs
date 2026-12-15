//! Sound for live mode: the microphone, cleaned of Thingy's own voice by
//! macOS voice processing, and the player for Thingy's answers. Both run in
//! one `AVAudioEngine`, which echo cancellation needs, on a thread of its
//! own since the engine stays where it was made.

use serde::{Deserialize, Serialize};
#[cfg(not(target_os = "macos"))]
use std::path::Path;
use std::{collections::BTreeSet, time::Duration};
#[cfg(not(target_os = "macos"))]
use tokio::sync::{mpsc::Sender, oneshot::Receiver};

/// The rate the server's live transcription takes.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub const RATE: u32 = thingy_proto::TRANSCRIBE_RATE;
/// How finely the loudness of an answer is kept, for the orb.
pub const ENVELOPE_STEP: Duration = Duration::from_millis(50);

/// How long Bluetooth headphones get to finish switching modes.
const DEVICE_SETTLE: Duration = Duration::from_millis(500);

/// An audio device as Core Audio names it, the same across launches.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct DeviceUid(String);

impl From<String> for DeviceUid {
    fn from(uid: String) -> Self {
        Self(uid)
    }
}

impl std::fmt::Display for DeviceUid {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// The default input device, as far as Core Audio says.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub struct InputDevice {
    pub uid: Option<DeviceUid>,
    pub bluetooth: bool,
}

/// What the microphone learned on earlier launches: the input devices that
/// sent no sound with voice processing on, and how to remember another.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub struct Mics {
    pub without_processing: BTreeSet<DeviceUid>,
    pub remember: Box<dyn Fn(DeviceUid) + Send>,
}

/// How the microphone is tried for `input`: with voice processing, again
/// after the devices settle, then without it. Voice processing refuses to
/// start when the microphone and the output run at different rates, and
/// Bluetooth headphones switch to their call mode as it starts, so the first
/// try can read the rate from before the switch. A Bluetooth microphone, or
/// one that sent nothing with voice processing before, goes without it from
/// the start: headphones need no echo cancellation, and each try that sends
/// nothing costs over a second.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn tries(
    input: &InputDevice,
    without_processing: &BTreeSet<DeviceUid>,
) -> Vec<(bool, Duration)> {
    let known = input
        .uid
        .as_ref()
        .is_some_and(|uid| without_processing.contains(uid));

    if input.bluetooth || known {
        return vec![(false, Duration::ZERO), (false, DEVICE_SETTLE)];
    }

    vec![
        (true, Duration::ZERO),
        (true, DEVICE_SETTLE),
        (false, Duration::ZERO),
    ]
}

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
        Meter, MicChunk, MicDenied, Mics, Played, RATE, envelope, level, loudest, pcm16, resample,
        tries,
    };
    use crate::voice::presence::default_input;
    use anyhow::{Context, anyhow};
    use block2::RcBlock;
    use objc2::{
        AllocAnyThread,
        rc::Retained,
        runtime::{AnyObject, Bool, NSObjectProtocol, ProtocolObject},
        sel,
    };
    use objc2_av_foundation::{AVAuthorizationStatus, AVCaptureDevice, AVMediaTypeAudio};
    use objc2_avf_audio::{
        AVAudioEngine, AVAudioEngineConfigurationChangeNotification, AVAudioFile, AVAudioFormat,
        AVAudioInputNode, AVAudioPCMBuffer, AVAudioPlayerNode,
        AVAudioPlayerNodeCompletionCallbackType, AVAudioTime,
        AVAudioVoiceProcessingOtherAudioDuckingConfiguration,
        AVAudioVoiceProcessingOtherAudioDuckingLevel,
    };
    use objc2_foundation::{NSNotification, NSNotificationCenter, NSString, NSURL};
    use std::{
        path::{Path, PathBuf},
        ptr::NonNull,
        sync::{
            Mutex, PoisonError,
            atomic::{AtomicBool, Ordering},
            mpsc,
        },
        thread,
        time::{Duration, Instant},
    };
    use tokio::sync::{mpsc::Sender, oneshot};

    /// Frames the microphone tap asks for at a time: about 100 ms.
    const TAP_FRAMES: u32 = 4096;
    /// How long a started microphone gets to send its first sound. A
    /// Bluetooth headset that was still switching modes can leave the
    /// engine running and sending nothing; it usually sends within 0.4 s.
    const FIRST_SOUND: Duration = Duration::from_millis(1200);
    /// The least time between two restarts for changed devices, which
    /// macOS can announce several times for one change.
    const RESTART_GAP: Duration = Duration::from_secs(1);

    enum Command {
        Play {
            path: PathBuf,
            started: oneshot::Sender<anyhow::Result<Played>>,
            done: oneshot::Sender<()>,
        },
        StopPlaying,
        /// The devices changed under the engine, which stopped it.
        Restart,
        /// `Audio` dropped.
        Stop,
    }

    /// A running engine and its player.
    struct Running {
        engine: Retained<AVAudioEngine>,
        player: Retained<AVAudioPlayerNode>,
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
        /// `mics` says which input devices go without voice processing.
        pub fn open(mic: Option<Sender<MicChunk>>, mics: Mics) -> anyhow::Result<Self> {
            if mic.is_some() {
                allowed()?;
            }

            let (commands, inbox) = mpsc::channel();
            let (ready, opened) = mpsc::channel();
            let restart = commands.clone();
            thread::Builder::new()
                .name("thingy-audio".into())
                .spawn(move || run(mic, mics, inbox, restart, ready))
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

    impl Drop for Audio {
        fn drop(&mut self) {
            // The thread holds a sender of its own for restarts, so it is
            // told to stop rather than left to see the channel close.
            let _ = self.commands.send(Command::Stop);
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
    /// until `Audio` drops, starting the engine again when the devices
    /// change under it.
    fn run(
        mic: Option<Sender<MicChunk>>,
        mut mics: Mics,
        inbox: mpsc::Receiver<Command>,
        restart: mpsc::Sender<Command>,
        ready: mpsc::Sender<anyhow::Result<()>>,
    ) {
        let listens = mic.is_some();
        let mut start = || match &mic {
            Some(mic) => listen(mic, &mut mics),
            None => build_player(),
        };
        let mut running = match start() {
            Ok(running) => {
                log::info!(
                    "audio running, microphone {}",
                    if listens { "on" } else { "off" }
                );
                // `open` waits for this, so it is there to hear it.
                let _ = ready.send(Ok(()));
                running
            }
            Err(e) => {
                let _ = ready.send(Err(e));
                return;
            }
        };
        let mut watching = watch(&running.engine, restart.clone());
        let mut restarted: Option<Instant> = None;

        while let Ok(command) = inbox.recv() {
            match command {
                Command::Play {
                    path,
                    started,
                    done,
                } => {
                    let played = play(&running.engine, &running.player, &path, done);
                    // Nobody waiting means nobody wants to know.
                    let _ = started.send(played);
                }
                // SAFETY: the player belongs to this thread's engine.
                Command::StopPlaying => unsafe { running.player.stop() },
                Command::Restart => {
                    if restarted.is_some_and(|at| at.elapsed() < RESTART_GAP) {
                        continue;
                    }

                    log::info!("the audio devices changed; starting the engine again");
                    unwatch(&watching);
                    stop(&running, listens);
                    restarted = Some(Instant::now());

                    match start() {
                        Ok(again) => {
                            running = again;
                            watching = watch(&running.engine, restart.clone());
                        }
                        Err(e) => {
                            // Dropping the microphone's sender tells the
                            // listener the sound ended.
                            log::warn!("the audio did not start again: {e:#}");
                            return;
                        }
                    }
                }
                Command::Stop => break,
            }
        }

        unwatch(&watching);
        stop(&running, listens);
    }

    /// Opens the microphone as `tries` says for the default input device,
    /// until one try sends sound within `FIRST_SOUND`. A microphone that
    /// never does fails, so whoever listens hears why rather than waiting on
    /// silence. One that sent nothing with voice processing on goes without
    /// it from then on, which `mics` remembers across launches.
    fn listen(mic: &Sender<MicChunk>, mics: &mut Mics) -> anyhow::Result<Running> {
        let began = Instant::now();
        let input = default_input();
        let plan = tries(&input, &mics.without_processing);
        log::info!(
            "opening the microphone: Bluetooth {}, voice processing {}",
            input.bluetooth,
            if plan.first().is_some_and(|(on, _)| *on) {
                "on"
            } else {
                "off"
            }
        );
        let mut failed = anyhow!("the microphone did not start");
        let mut silent_with_processing = false;

        for (voice_processing, settle) in plan {
            if voice_processing && silent_with_processing {
                continue;
            }

            thread::sleep(settle);
            let processing = if voice_processing { "on" } else { "off" };

            match build(mic.clone(), voice_processing) {
                Ok((running, first)) => {
                    if first.recv_timeout(FIRST_SOUND).is_ok() {
                        log::info!(
                            "the microphone sent its first sound {} ms after opening, voice processing {processing}",
                            began.elapsed().as_millis()
                        );
                        return Ok(running);
                    }

                    log::warn!(
                        "no sound from the microphone within {} ms, voice processing {processing}; starting it again",
                        FIRST_SOUND.as_millis()
                    );
                    stop(&running, true);
                    failed = anyhow!("the microphone sent no sound");

                    if voice_processing {
                        silent_with_processing = true;

                        if let Some(uid) = &input.uid
                            && mics.without_processing.insert(uid.clone())
                        {
                            log::warn!("this microphone goes without voice processing from now on");
                            (mics.remember)(uid.clone());
                        }
                    }
                }
                Err(e) => {
                    log::warn!(
                        "the microphone did not start, voice processing {processing}: {e:#}"
                    );
                    failed = e;
                }
            }
        }

        Err(failed)
    }

    /// Stops the player and the engine.
    fn stop(running: &Running, listens: bool) {
        // SAFETY: the player belongs to this thread's engine.
        unsafe { running.player.stop() };
        tear_down(&running.engine, listens);
    }

    /// Asks for `Command::Restart` when `engine`'s devices change, as when
    /// a headset connects, switches modes or goes.
    fn watch(
        engine: &AVAudioEngine,
        restart: mpsc::Sender<Command>,
    ) -> Retained<ProtocolObject<dyn NSObjectProtocol>> {
        let changed = RcBlock::new(move |_: NonNull<NSNotification>| {
            // A stopped thread has nothing to restart.
            let _ = restart.send(Command::Restart);
        });
        let engine: &AnyObject = engine.as_ref();
        // SAFETY: the name is a constant AVFoundation defines, the block
        // only sends on a channel, which any thread may, and `unwatch`
        // removes the observer before the engine goes.
        unsafe {
            NSNotificationCenter::defaultCenter().addObserverForName_object_queue_usingBlock(
                Some(AVAudioEngineConfigurationChangeNotification),
                Some(engine),
                None,
                &changed,
            )
        }
    }

    fn unwatch(observer: &ProtocolObject<dyn NSObjectProtocol>) {
        let observer: &AnyObject = observer.as_ref();
        // SAFETY: the observer came from `addObserverForName` on this center.
        unsafe { NSNotificationCenter::defaultCenter().removeObserver(observer) };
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

    /// Starts the engine with the microphone tapped into `mic`, and gives
    /// it with a receiver that hears when the first sound came.
    fn build(
        mic: Sender<MicChunk>,
        voice_processing: bool,
    ) -> anyhow::Result<(Running, mpsc::Receiver<()>)> {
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
            let (first, first_heard) = mpsc::sync_channel(1);
            let meter = Mutex::new(Meter::default());
            let tap = RcBlock::new(
                move |buffer: NonNull<AVAudioPCMBuffer>, _: NonNull<AVAudioTime>| {
                    if !heard.swap(true, Ordering::Relaxed) {
                        log::info!("first sound from the microphone");
                        // Gone once `listen` stopped waiting.
                        let _ = first.try_send(());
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

            Ok((Running { engine, player }, first_heard))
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
    fn build_player() -> anyhow::Result<Running> {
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

            Ok(Running { engine, player })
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
    pub fn open(_: Option<Sender<MicChunk>>, _: Mics) -> anyhow::Result<Self> {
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
