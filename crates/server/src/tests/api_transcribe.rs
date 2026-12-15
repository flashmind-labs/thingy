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
async fn too_much_audio_is_refused() {
    let session = fake::Words.open().await.expect("the fake opens");
    let big = ByteBuf::from(vec![0u8; MAX_TRANSCRIBE_BYTES + 1]);
    let refused = relay(session, &mut List(vec![big]), &Said::default(), IDLE).await;
    assert!(matches!(refused, Err(ApiError::BadRequest { .. })));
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
    let refused = relay(session, &mut Stalled, &Said::default(), Duration::ZERO).await;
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
