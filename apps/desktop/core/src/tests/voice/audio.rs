use super::*;

#[test]
fn silence_is_level_zero_and_loud_speech_tops_out() {
    assert_eq!(level(&[]), 0.0);
    assert_eq!(level(&[0.0; 100]), 0.0);
    assert_eq!(level(&[0.5, -0.5, 0.5, -0.5]), 1.0);
    let quiet = level(&[0.05, -0.05]);
    assert!(quiet > 0.1 && quiet < 0.3);
}

#[test]
fn a_second_at_48k_becomes_a_second_at_16k() {
    let out = resample(&vec![0.1; 48_000], 48_000, 16_000);
    assert_eq!(out.len(), 16_000);
    assert!(out.iter().all(|s| (s - 0.1).abs() < 1e-6));
}

#[test]
fn pcm_is_little_endian_and_clamped() {
    assert_eq!(pcm16(&[0.0, 1.0, -2.0]), [0, 0, 0xff, 0x7f, 0x01, 0x80]);
}

#[test]
fn the_envelope_follows_the_answer() {
    let mut samples = vec![0.0; 2400];
    samples.extend(vec![0.5; 2400]);
    let played = Played {
        envelope: envelope(&samples, 24_000.0),
    };
    assert_eq!(played.envelope.len(), 4);
    assert_eq!(played.level_at(Duration::from_millis(10)), 0.0);
    assert_eq!(played.level_at(Duration::from_millis(160)), 1.0);
    assert_eq!(played.level_at(Duration::from_secs(5)), 0.0);
}

#[test]
fn exact_silence_has_no_peak() {
    assert_eq!(peak(&[0; 64]), 0);
    assert_eq!(peak(&[]), 0);
    let quiet = [3i16, -7, 2]
        .iter()
        .flat_map(|s| s.to_le_bytes())
        .collect::<Vec<_>>();
    assert_eq!(peak(&quiet), 7);
    assert_eq!(peak(&i16::MIN.to_le_bytes()), 32768);
}

#[test]
fn the_channel_with_the_voice_is_sent() {
    let voice = vec![0.2, -0.3, 0.25, -0.2];
    assert_eq!(loudest(&[vec![0.001; 4], voice, vec![0.0; 4]]), Some(1));
}

#[test]
fn one_channel_goes_as_it_is_and_none_gives_nothing() {
    assert_eq!(loudest(&[vec![0.1, -0.1]]), Some(0));
    assert_eq!(loudest(&[]), None);
}

#[test]
fn equal_channels_keep_the_first() {
    let same = vec![0.1, -0.1];
    assert_eq!(loudest(&[same.clone(), same]), Some(0));
}

#[test]
fn the_meter_reports_each_second_and_starts_over() {
    let mut meter = Meter::default();
    let buffer = vec![vec![0.01; 100], vec![-0.5; 100], vec![0.0; 100]];
    assert_eq!(meter.add(&buffer, 1, 200), None);
    let line = meter.add(&buffer, 1, 200).expect("a second went by");
    assert_eq!(
        line,
        "microphone peaks by channel: 0.0100 0.5000 0.0000; buffers sent by channel: [0, 2, 0]"
    );
    assert_eq!(meter.add(&[vec![0.0; 10]], 0, 200), None);
}

#[test]
fn one_silent_channel_is_still_sent() {
    // A headset microphone under voice processing can come as one channel;
    // its silence still goes on, so the server hears the pause.
    assert_eq!(loudest(&[vec![0.0; 2048]]), Some(0));
}

#[test]
fn the_meter_reports_one_channel() {
    let mut meter = Meter::default();
    let line = meter
        .add(&[vec![0.25; 24_000]], 0, 24_000)
        .expect("a second went by");
    assert_eq!(
        line,
        "microphone peaks by channel: 0.2500; buffers sent by channel: [1]"
    );
}

#[test]
fn bluetooth_and_remembered_microphones_start_without_voice_processing() {
    let uid = DeviceUid::from("built-in".to_owned());
    let wired = InputDevice {
        uid: Some(uid.clone()),
        bluetooth: false,
    };
    let headset = InputDevice {
        uid: Some(DeviceUid::from("headset".to_owned())),
        bluetooth: true,
    };
    let none = BTreeSet::new();
    let remembered = BTreeSet::from([uid]);

    assert_eq!(tries(&wired, &none).first(), Some(&(true, Duration::ZERO)));
    assert_eq!(tries(&wired, &none).len(), 3);
    assert!(tries(&headset, &none).iter().all(|(on, _)| !on));
    assert!(tries(&wired, &remembered).iter().all(|(on, _)| !on));
    assert_eq!(
        tries(&headset, &none).first(),
        Some(&(false, Duration::ZERO))
    );
}
