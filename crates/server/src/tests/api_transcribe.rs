use super::*;
use crate::voice::stt::{RealtimeStt, fake};
use std::sync::Mutex;

struct List(Vec<ByteBuf>);

impl Chunks for List {
    async fn next_chunk(&mut self) -> Result<Option<ByteBuf>, ApiError> {
        Ok(if self.0.is_empty() {
            None
        } else {
            Some(self.0.remove(0))
        })
    }
}

#[derive(Default)]
struct Said(Mutex<Vec<Heard>>);

impl Words for Said {
    async fn say(&self, heard: Heard) -> Result<(), Closed> {
        self.0.lock().expect("not poisoned in tests").push(heard);
        Ok(())
    }
}

#[tokio::test]
async fn too_much_audio_ends_with_the_words_heard() {
    let said = Said::default();
    let speech = tone(3000, 8000);
    let big = ByteBuf::from(vec![0u8; MAX_TRANSCRIBE_BYTES]);
    let session = hearing(&["Hola", " qué tal"]);
    // The chunk past the limit never reaches the provider, and nothing
    // after it is read.
    let chunks = vec![speech, big, tone(3000, 8000)];
    relay(
        session,
        &Languages::default(),
        &mut List(chunks),
        &said,
        IDLE,
    )
    .await
    .expect("ends as asked");
    assert_eq!(
        heard(&said),
        [Heard::Delta("Hola".into()), Heard::Done("Hola".into())]
    );
}

/// A client that never sends again.
struct Stalled;

impl Chunks for Stalled {
    async fn next_chunk(&mut self) -> Result<Option<ByteBuf>, ApiError> {
        std::future::pending().await
    }
}

#[tokio::test]
async fn a_client_that_goes_quiet_is_cut_off() {
    let session = fake::Words.open().await.expect("the fake opens");
    let refused = relay(
        session,
        &Languages::default(),
        &mut Stalled,
        &Said::default(),
        Duration::ZERO,
    )
    .await;
    assert!(matches!(refused, Err(ApiError::BadRequest { .. })));
}

#[test]
fn a_click_in_silence_is_not_loud_but_speech_is() {
    let samples =
        |values: &[i16]| -> Vec<[u8; 2]> { values.iter().map(|v| v.to_le_bytes()).collect() };
    let mut click = vec![0i16; 2730];
    click[0] = 7168;
    assert!(rms(&samples(&click)) < LOUD_RMS);
    let speech: Vec<i16> = (0..2730)
        .map(|i| if i % 2 == 0 { 3000 } else { -3000 })
        .collect();
    assert!(rms(&samples(&speech)) >= LOUD_RMS);
    assert_eq!(rms(&[]), 0.0);
}

/// A session that hears each chunk as the next of `lines`, as settled words.
fn hearing(lines: &'static [&'static str]) -> Session {
    use crate::voice::stt::{AUDIO_QUEUE, HEARD_QUEUE};
    let (audio, mut chunks) = tokio::sync::mpsc::channel::<Vec<u8>>(AUDIO_QUEUE);
    let (said, heard) = tokio::sync::mpsc::channel(HEARD_QUEUE);
    tokio::spawn(async move {
        let mut lines = lines.iter();
        let mut all = String::new();

        while chunks.recv().await.is_some() {
            if let Some(line) = lines.next() {
                all.push_str(line);
                let _ = said.send(Ok(Heard::Delta((*line).to_owned()))).await;
            }
        }
        let _ = said.send(Ok(Heard::Done(all))).await;
    });
    Session { audio, heard }
}

/// A chunk of `samples` at `value`, alternating sign.
fn tone(value: i16, samples: usize) -> ByteBuf {
    ByteBuf::from(
        (0..samples)
            .flat_map(|i| if i % 2 == 0 { value } else { -value }.to_le_bytes())
            .collect::<Vec<_>>(),
    )
}

fn heard(said: &Said) -> Vec<Heard> {
    said.0.lock().expect("not poisoned in tests").clone()
}

#[tokio::test]
async fn words_from_a_quiet_room_are_dropped() {
    let said = Said::default();
    let quiet = vec![tone(40, 2730), tone(40, 2730)];
    let session = hearing(&["سلام", " و احوالپرسی"]);
    relay(
        session,
        &Languages::default(),
        &mut List(quiet),
        &said,
        IDLE,
    )
    .await
    .expect("relays");
    assert_eq!(
        heard(&said),
        [
            Heard::Partial(String::new()),
            Heard::Partial(String::new()),
            Heard::Done(String::new())
        ]
    );
}

#[tokio::test]
async fn words_in_a_script_the_user_never_writes_are_dropped() {
    let said = Said::default();
    let speech = vec![tone(3000, 8000), tone(3000, 8000), tone(3000, 8000)];
    let session = hearing(&["سلام", " Hello", " there"]);
    let speaks = Languages::named_in("Speaks Spanish and English");
    relay(session, &speaks, &mut List(speech), &said, IDLE)
        .await
        .expect("relays");
    assert_eq!(
        heard(&said),
        [
            Heard::Partial(String::new()),
            Heard::Delta("Hello".into()),
            Heard::Delta(" there".into()),
            Heard::Done("Hello there".into())
        ]
    );
}

#[tokio::test]
async fn speech_comes_through_as_the_provider_heard_it() {
    let said = Said::default();
    let speech = vec![tone(3000, 8000), tone(3000, 8000)];
    let session = hearing(&["Hola", " qué tal"]);
    let speaks = Languages::named_in("Speaks Spanish and English");
    relay(session, &speaks, &mut List(speech), &said, IDLE)
        .await
        .expect("relays");
    assert_eq!(
        heard(&said),
        [
            Heard::Delta("Hola".into()),
            Heard::Delta(" qué tal".into()),
            Heard::Done("Hola qué tal".into())
        ]
    );
}

#[tokio::test]
async fn quiet_speech_from_a_headset_comes_through() {
    // A Bluetooth headset kept speech under the old -30 dBFS bar, and every
    // word heard was dropped.
    let said = Said::default();
    let speech = vec![tone(600, 8000), tone(600, 8000)];
    let session = hearing(&["Abre", " Safari"]);
    let speaks = Languages::named_in("Speaks Spanish and English");
    relay(session, &speaks, &mut List(speech), &said, IDLE)
        .await
        .expect("relays");
    assert_eq!(
        heard(&said),
        [
            Heard::Delta("Abre".into()),
            Heard::Delta(" Safari".into()),
            Heard::Done("Abre Safari".into())
        ]
    );
}

/// A session that hears `lines` as settled words once the audio ended, so
/// every chunk counts before it judges them.
fn hearing_at_end(lines: &'static [&'static str]) -> Session {
    use crate::voice::stt::{AUDIO_QUEUE, HEARD_QUEUE};
    let (audio, mut chunks) = tokio::sync::mpsc::channel::<Vec<u8>>(AUDIO_QUEUE);
    let (said, heard) = tokio::sync::mpsc::channel(HEARD_QUEUE);
    tokio::spawn(async move {
        while chunks.recv().await.is_some() {}
        let mut all = String::new();

        for line in lines {
            all.push_str(line);
            let _ = said.send(Ok(Heard::Delta((*line).to_owned()))).await;
        }
        let _ = said.send(Ok(Heard::Done(all))).await;
    });
    Session { audio, heard }
}

/// A chunk of the app's size, about 170 ms, with a soft voice at `value`
/// for its second half and quiet before it.
fn half_spoken(value: i16) -> ByteBuf {
    let quiet = tone(20, 1365).into_vec();
    let voice = tone(value, 1365).into_vec();
    ByteBuf::from([quiet, voice].concat())
}

#[tokio::test]
async fn a_short_soft_word_comes_through() {
    // A short word from a headset filled half of each chunk, and the quiet
    // around it pulled every chunk under the bar, so it was dropped.
    let chunk = half_spoken(400);
    let samples = chunk.as_chunks::<2>().0;
    assert!(rms(samples) < LOUD_RMS);
    let said = Said::default();
    let speech = vec![chunk.clone(), chunk.clone(), chunk];
    let session = hearing_at_end(&["Thingy"]);
    let speaks = Languages::named_in("Speaks Spanish and English");
    relay(session, &speaks, &mut List(speech), &said, IDLE)
        .await
        .expect("relays");
    assert_eq!(
        heard(&said),
        [Heard::Delta("Thingy".into()), Heard::Done("Thingy".into())]
    );
}

#[tokio::test]
async fn clicks_in_a_quiet_room_still_drop_its_words() {
    let mut click = vec![0i16; 2730];
    click[0] = 7168;
    let click: Vec<u8> = click.iter().flat_map(|s| s.to_le_bytes()).collect();
    let quiet = vec![
        ByteBuf::from(click.clone()),
        tone(40, 2730),
        ByteBuf::from(click),
    ];
    let said = Said::default();
    let session = hearing_at_end(&["Hola"]);
    relay(
        session,
        &Languages::default(),
        &mut List(quiet),
        &said,
        IDLE,
    )
    .await
    .expect("relays");
    assert_eq!(
        heard(&said),
        [Heard::Partial(String::new()), Heard::Done(String::new())]
    );
}
