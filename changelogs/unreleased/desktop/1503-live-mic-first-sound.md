### Fixed

- macOS: the microphone no longer shows "Listening..." while hearing nothing. A microphone that sends no sound within 1.2 seconds is started again without echo cancellation, which then stays off until Thingy quits, and fails with a message if it still sends nothing. When a headset connects, switches modes or goes away, the microphone starts again on the new device.
