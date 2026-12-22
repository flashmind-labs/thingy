use super::*;

#[test]
fn a_second_at_48k_becomes_a_second_at_16k() {
    let out = resample(&vec![0.1; 48_000], 48_000, 16_000);
    assert_eq!(out.len(), 16_000);
    assert!(out.iter().all(|s| (s - 0.1).abs() < 1e-6));
}

#[test]
fn the_channel_with_the_voice_is_sent() {
    let voice = vec![0.2, -0.3, 0.25, -0.2];
    assert_eq!(loudest(&[vec![0.001; 4], voice, vec![0.0; 4]]), Some(1));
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
