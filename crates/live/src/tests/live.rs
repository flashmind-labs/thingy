use super::*;

fn at(t: Instant, ms: u64) -> Instant {
    t + Duration::from_millis(ms)
}

fn sends(effects: &[Effect]) -> Option<&str> {
    effects.iter().find_map(|e| match e {
        Effect::Send { text, .. } => Some(text.as_str()),
        _ => None,
    })
}

fn says(live: &mut Live, words: &str, now: Instant) {
    live.input(Input::Words(words.into()), now);
}

#[test]
fn a_pause_sends_in_pause_mode() {
    let t = Instant::now();
    let (mut live, start) = Live::listening(EndMode::Pause, t);
    assert_eq!(start, vec![Effect::Transcribe]);
    says(&mut live, "What's the weather in Girona", at(t, 100));
    assert_eq!(
        live.input(Input::Tick, at(t, 500)),
        vec![Effect::Soon(Some(PAUSE_SEND - Duration::from_millis(400)))]
    );
    // Talking again takes the countdown away.
    says(&mut live, " this weekend", at(t, 700));
    let out = live.input(Input::Tick, at(t, 700) + PAUSE_SEND);
    assert_eq!(
        sends(&out),
        Some("What's the weather in Girona this weekend")
    );
    assert_eq!(live.phase(), Phase::Thinking);
}

#[test]
fn a_pause_never_sends_in_word_mode() {
    let t = Instant::now();
    let (mut live, _) = Live::listening(EndMode::Word, t);
    says(&mut live, "Remind me to call the plumber", at(t, 100));

    for ms in (200..10_000).step_by(100) {
        assert_eq!(sends(&live.input(Input::Tick, at(t, ms))), None);
    }

    says(&mut live, ", send.", at(t, 10_000));
    let out = live.input(Input::Tick, at(t, 10_000) + PHRASE_PAUSE);
    assert_eq!(sends(&out), Some("Remind me to call the plumber"));
}

#[test]
fn send_sends_at_once_in_pause_mode_too() {
    let t = Instant::now();
    let (mut live, _) = Live::listening(EndMode::Pause, t);
    says(&mut live, "Buy milk. Send.", at(t, 100));
    live.input(Input::Sound, at(t, 1000));
    let out = live.input(Input::Tick, at(t, 1000) + PHRASE_PAUSE);
    assert_eq!(sends(&out), Some("Buy milk."));
}

#[test]
fn speaking_done_goes_back_to_listening() {
    let t = Instant::now();
    let (mut live, _) = Live::listening(EndMode::Pause, t);
    says(&mut live, "Hi", at(t, 100));
    live.input(Input::Tick, at(t, 100) + PAUSE_SEND);
    assert_eq!(live.phase(), Phase::Thinking);
    assert_eq!(
        live.input(Input::ReplyReady, at(t, 4000)),
        vec![Effect::Speak, Effect::Transcribe]
    );
    assert_eq!(live.phase(), Phase::Speaking);
    assert_eq!(
        live.input(Input::SpeakDone, at(t, 9000)),
        vec![Effect::Transcribe]
    );
    assert_eq!(live.phase(), Phase::Listening);
}

#[test]
fn a_tap_interrupts_speech() {
    let t = Instant::now();
    let (mut live, _) = Live::speaking(EndMode::Pause, t);
    let out = live.input(Input::Tap, at(t, 500));
    assert_eq!(
        out,
        vec![
            Effect::StopSpeaking,
            Effect::CancelReply,
            Effect::Transcribe,
            Effect::Toast(Toast::Stopped)
        ]
    );
    assert_eq!(live.phase(), Phase::Listening);
}

#[test]
fn saying_stop_interrupts_speech_and_its_own_voice_does_not() {
    let t = Instant::now();
    let (mut live, _) = Live::speaking(EndMode::Pause, t);
    live.input(
        Input::Saying("You have two emails that need a reply.".into()),
        t,
    );
    // Thingy's own voice leaking through is ignored.
    says(&mut live, "two emails need a reply", at(t, 100));
    assert!(
        live.input(Input::Tick, at(t, 100) + PHRASE_PAUSE)
            .is_empty()
    );
    assert_eq!(live.phase(), Phase::Speaking);
    // So is a single word, such as a cough taken for one.
    says(&mut live, "Hm.", at(t, 2000));
    assert!(
        live.input(Input::Tick, at(t, 2000) + PHRASE_PAUSE)
            .is_empty()
    );
    // "Stop" stops at once, with no pause first.
    let out = live.input(Input::Words("Stop.".into()), at(t, 4000));
    assert!(out.contains(&Effect::StopSpeaking));
    assert_eq!(live.phase(), Phase::Listening);
    // What was heard while speaking is not part of the next message.
    assert_eq!(live.text(), "");
}

#[test]
fn talking_over_speech_steers_the_turn() {
    let t = Instant::now();
    let (mut live, _) = Live::listening(EndMode::Pause, t);
    says(&mut live, "Read my mail", at(t, 100));
    assert!(sends(&live.input(Input::Tick, at(t, 100) + PAUSE_SEND)).is_some());
    live.input(Input::ReplyReady, at(t, 3000));
    live.input(
        Input::Saying("The first one is from Anna.".into()),
        at(t, 3000),
    );
    says(&mut live, "No, open the one from Marc", at(t, 3500));
    let out = live.input(Input::Tick, at(t, 3500) + PHRASE_PAUSE);
    assert_eq!(
        out,
        vec![
            Effect::Steer {
                text: "No, open the one from Marc".into()
            },
            Effect::Toast(Toast::Noted)
        ]
    );
    // The turn goes on, thinking again on the new words.
    assert_eq!(live.phase(), Phase::Thinking);
    assert_eq!(live.text(), "");
}

#[test]
fn words_that_miss_the_turn_go_as_the_next_message() {
    let t = Instant::now();
    let mut live = acting(t);
    says(&mut live, "No, the other one", at(t, 2000));
    live.input(Input::Tick, closes(t, 2000));
    // The run ended before it took them: they are sent.
    let out = live.input(Input::NotSteered("No, the other one".into()), at(t, 4000));
    assert!(out.contains(&Effect::CancelReply));
    assert_eq!(sends(&out), Some("No, the other one"));
    assert_eq!(live.phase(), Phase::Thinking);
}

#[test]
fn words_that_miss_a_finished_turn_are_sent_from_listening() {
    let t = Instant::now();
    let mut live = acting(t);
    says(&mut live, "and the other one", at(t, 2000));
    live.input(Input::Tick, closes(t, 2000));
    live.input(Input::SpeakDone, at(t, 3000));
    assert_eq!(live.phase(), Phase::Listening);
    let out = live.input(Input::NotSteered("and the other one".into()), at(t, 3100));
    assert!(!out.contains(&Effect::CancelReply));
    assert_eq!(sends(&out), Some("and the other one"));
}

#[test]
fn a_reply_to_a_hold_can_be_talked_over() {
    let t = Instant::now();
    let (mut live, _) = Live::hold_to_talk(EndMode::Pause, t);
    says(&mut live, "Open Safari", at(t, 100));
    live.input(Input::HoldEnd, at(t, 600));
    live.input(Input::ReplyReady, at(t, 2000));
    says(&mut live, "something else entirely", at(t, 2500));
    let out = live.input(Input::Tick, at(t, 2500) + PHRASE_PAUSE);
    assert!(out.contains(&Effect::Steer {
        text: "something else entirely".into()
    }));
    assert_eq!(live.phase(), Phase::Thinking);
}

#[test]
fn tap_or_escape_leaves_and_keeps_a_draft() {
    let t = Instant::now();
    let (mut live, _) = Live::listening(EndMode::Word, t);
    assert_eq!(
        live.input(Input::Tap, at(t, 100)),
        vec![
            Effect::EndTranscription,
            Effect::Leave {
                draft: None,
                why: Leaving::Asked
            }
        ]
    );
    assert!(live.is_over());
    assert!(live.input(Input::Tap, at(t, 200)).is_empty());

    let (mut live, _) = Live::listening(EndMode::Word, t);
    says(&mut live, "Remind me at nine", at(t, 100));
    let out = live.input(Input::Escape, at(t, 300));
    assert!(out.contains(&Effect::Leave {
        draft: Some("Remind me at nine".into()),
        why: Leaving::Asked
    }));
}

#[test]
fn two_quiet_minutes_end_live_mode() {
    let t = Instant::now();
    let (mut live, _) = Live::listening(EndMode::Word, t);
    says(&mut live, "Something half", at(t, 100));
    assert!(live.input(Input::Tick, at(t, 60_000)).is_empty());
    let out = live.input(Input::Tick, at(t, 100) + QUIET_LIMIT);
    assert!(out.contains(&Effect::Leave {
        draft: Some("Something half".into()),
        why: Leaving::Quiet
    }));
}

#[test]
fn holding_sends_on_release_and_another_key_cancels() {
    let t = Instant::now();
    let (mut live, _) = Live::holding(EndMode::Word, t);
    says(&mut live, "What's on tomorrow", at(t, 300));
    // Pauses while holding never send, even in pause mode.
    live.set_mode(EndMode::Pause);
    assert!(live.input(Input::Tick, at(t, 5000)).is_empty());
    let out = live.input(Input::HoldEnd, at(t, 5100));
    assert_eq!(sends(&out), Some("What's on tomorrow"));

    let (mut live, _) = Live::holding(EndMode::Word, t);
    says(&mut live, "Never", at(t, 300));
    let out = live.input(Input::HoldCancel, at(t, 400));
    assert!(out.contains(&Effect::Toast(Toast::Cancelled)));
    assert_eq!(live.phase(), Phase::Listening);
}

#[test]
fn holding_while_speaking_interrupts_and_listens() {
    let t = Instant::now();
    let (mut live, _) = Live::speaking(EndMode::Pause, t);
    let out = live.input(Input::HoldStart, at(t, 100));
    assert_eq!(
        out,
        vec![
            Effect::StopSpeaking,
            Effect::CancelReply,
            Effect::Transcribe
        ]
    );
    assert_eq!(live.phase(), Phase::Holding);
}

#[test]
fn a_tap_while_thinking_cancels_the_reply() {
    let t = Instant::now();
    let (mut live, _) = Live::listening(EndMode::Word, t);
    says(&mut live, "Hi send", at(t, 100));
    live.input(Input::Tick, at(t, 100) + PHRASE_PAUSE);
    assert_eq!(live.phase(), Phase::Thinking);
    assert_eq!(
        live.input(Input::Tap, at(t, 2000)),
        vec![
            Effect::CancelReply,
            Effect::Transcribe,
            Effect::Toast(Toast::Stopped)
        ]
    );
    assert_eq!(live.phase(), Phase::Listening);
    assert!(live.input(Input::ReplyReady, at(t, 3000)).is_empty());
}

#[test]
fn a_reply_with_nothing_to_say_goes_back_to_listening() {
    let t = Instant::now();
    let (mut live, _) = Live::listening(EndMode::Word, t);
    live.input(Input::Words("what time is it send".into()), t);
    let out = live.input(Input::Tick, at(t, 1300));
    assert_eq!(sends(&out), Some("what time is it"));
    assert_eq!(live.phase(), Phase::Thinking);
    assert_eq!(
        live.input(Input::SpeakDone, at(t, 4000)),
        vec![Effect::Transcribe]
    );
    assert_eq!(live.phase(), Phase::Listening);
}

/// Sends "Hi" in word mode, leaving `live` thinking.
fn thinking(t: Instant) -> Live {
    let (mut live, _) = Live::listening(EndMode::Word, t);
    says(&mut live, "Hi send", at(t, 100));
    let out = live.input(Input::Tick, at(t, 100) + PHRASE_PAUSE);
    assert_eq!(sends(&out), Some("Hi"));
    // Still listening while Thingy thinks, for "stop".
    assert!(out.contains(&Effect::Transcribe));
    assert!(!out.contains(&Effect::EndTranscription));
    live
}

#[test]
fn saying_stop_while_thinking_cancels_the_reply() {
    let t = Instant::now();
    let mut live = thinking(t);
    // A stray word while thinking does nothing.
    says(&mut live, "hmm", at(t, 2000));
    assert!(
        live.input(Input::Tick, at(t, 2000) + PHRASE_PAUSE)
            .is_empty()
    );
    assert_eq!(live.phase(), Phase::Thinking);
    let out = live.input(Input::Words("Stop.".into()), at(t, 5000));
    assert_eq!(
        out,
        vec![
            Effect::CancelReply,
            Effect::Transcribe,
            Effect::Toast(Toast::Stopped)
        ]
    );
    assert_eq!(live.phase(), Phase::Listening);
    assert_eq!(live.text(), "");
}

#[test]
fn saying_stop_while_speaking_cancels_the_reply() {
    let t = Instant::now();
    let mut live = thinking(t);
    live.input(Input::ReplyReady, at(t, 3000));
    let out = live.input(Input::Words("Stop".into()), at(t, 4000));
    assert_eq!(
        out,
        vec![
            Effect::StopSpeaking,
            Effect::CancelReply,
            Effect::Transcribe,
            Effect::Toast(Toast::Stopped)
        ]
    );
}

#[test]
fn leaving_mid_reply_cancels_it_but_not_after() {
    let t = Instant::now();
    let mut live = thinking(t);
    live.input(Input::ReplyReady, at(t, 3000));
    let out = live.input(Input::Escape, at(t, 3500));
    assert_eq!(
        out,
        vec![
            Effect::EndTranscription,
            Effect::StopSpeaking,
            Effect::CancelReply,
            Effect::Leave {
                draft: None,
                why: Leaving::Asked
            }
        ]
    );

    let (mut live, _) = Live::listening(EndMode::Word, t);
    let out = live.input(Input::End(Leaving::Interrupted), at(t, 100));
    assert!(!out.contains(&Effect::CancelReply));
    assert!(out.contains(&Effect::Leave {
        draft: None,
        why: Leaving::Interrupted
    }));
}

#[test]
fn holding_while_thinking_cancels_and_listens() {
    let t = Instant::now();
    let mut live = thinking(t);
    let out = live.input(Input::HoldStart, at(t, 2000));
    assert_eq!(out, vec![Effect::CancelReply, Effect::Transcribe]);
    assert_eq!(live.phase(), Phase::Holding);
}

#[test]
fn a_reply_failing_while_speaking_goes_back_to_listening() {
    let t = Instant::now();
    let mut live = thinking(t);
    live.input(Input::ReplyReady, at(t, 3000));
    assert_eq!(
        live.input(Input::ReplyFailed, at(t, 4000)),
        vec![Effect::Transcribe]
    );
    assert_eq!(live.phase(), Phase::Listening);
    // The message is in the chat already.
    assert_eq!(live.text(), "");
}

#[test]
fn a_message_not_sent_comes_back_without_sending_again() {
    let t = Instant::now();
    let (mut live, _) = Live::listening(EndMode::Pause, t);
    says(&mut live, "Book the dentist", at(t, 100));
    let out = live.input(Input::Tick, at(t, 100) + PAUSE_SEND);
    assert_eq!(sends(&out), Some("Book the dentist"));
    assert_eq!(
        live.input(Input::NotSent, at(t, 3000)),
        vec![Effect::Transcribe, Effect::Show]
    );
    assert_eq!(live.text(), "Book the dentist");
    // A pause alone does not send it again.
    assert_eq!(sends(&live.input(Input::Tick, at(t, 9000))), None);
    says(&mut live, " for Friday", at(t, 9000));
    let out = live.input(Input::Tick, at(t, 9000) + PAUSE_SEND);
    assert_eq!(sends(&out), Some("Book the dentist for Friday"));
}

#[test]
fn cancel_stops_the_reply_and_puts_the_message_back() {
    let t = Instant::now();
    let mut live = thinking(t);
    live.input(Input::ReplyReady, at(t, 3000));
    assert_eq!(
        live.input(Input::Cancel, at(t, 3500)),
        vec![
            Effect::StopSpeaking,
            Effect::CancelReply,
            Effect::Transcribe,
            Effect::Toast(Toast::Cancelled),
            Effect::Show,
        ]
    );
    assert_eq!(live.phase(), Phase::Listening);
    assert_eq!(live.text(), "Hi");
    assert!(!live.is_over());

    // With no reply going on, Cancel leaves like Escape.
    let (mut live, _) = Live::listening(EndMode::Word, t);
    says(&mut live, "Half a thought", at(t, 100));
    assert!(
        live.input(Input::Cancel, at(t, 200))
            .contains(&Effect::Leave {
                draft: Some("Half a thought".into()),
                why: Leaving::Asked
            })
    );
}

#[test]
fn stop_while_talking_sends() {
    let t = Instant::now();
    let (mut live, _) = Live::listening(EndMode::Word, t);
    says(&mut live, "Book a table for four. Stop.", at(t, 100));
    let out = live.input(Input::Tick, at(t, 100) + PHRASE_PAUSE);
    assert_eq!(sends(&out), Some("Book a table for four."));

    // With nothing said, it sends nothing.
    let (mut live, _) = Live::listening(EndMode::Word, t);
    says(&mut live, "Stop.", at(t, 100));
    let out = live.input(Input::Tick, at(t, 100) + PHRASE_PAUSE);
    assert_eq!(sends(&out), None);
    assert_eq!(live.phase(), Phase::Listening);
}

#[test]
fn letting_go_after_stop_sends() {
    let t = Instant::now();
    let (mut live, _) = Live::listening(EndMode::Word, t);
    live.input(Input::HoldStart, at(t, 100));
    says(&mut live, "Book a table. Stop.", at(t, 200));
    let out = live.input(Input::HoldEnd, at(t, 300));
    assert_eq!(sends(&out), Some("Book a table."));
}

#[test]
fn an_empty_hold_sends_nothing_now_or_later() {
    let t = Instant::now();
    let (mut live, _) = Live::listening(EndMode::Pause, t);
    live.input(Input::HoldStart, at(t, 100));
    let out = live.input(Input::HoldEnd, at(t, 200));
    // A fresh transcription: late words of the hold do not count.
    assert_eq!(out, vec![Effect::Transcribe, Effect::Show]);
    assert_eq!(live.phase(), Phase::Listening);
}

#[test]
fn a_hold_starts_a_conversation_that_listens_after_every_reply() {
    let t = Instant::now();
    let (mut live, start) = Live::hold_to_talk(EndMode::Pause, t);
    assert_eq!(start, vec![Effect::Transcribe]);
    assert!(live.hold_only());
    says(&mut live, "What's on tomorrow", at(t, 300));
    let out = live.input(Input::HoldEnd, at(t, 600));
    assert_eq!(sends(&out), Some("What's on tomorrow"));
    assert!(out.contains(&Effect::Transcribe));
    assert!(!live.hold_only());

    for (reply, from) in [(0, 2000), (1, 20_000)] {
        live.input(Input::ReplyReady, at(t, from));
        // The reply ended: listening again, for the next thing said.
        assert_eq!(
            live.input(Input::SpeakDone, at(t, from + 3000)),
            vec![Effect::Transcribe],
            "reply {reply}"
        );
        assert_eq!(live.phase(), Phase::Listening);
        says(&mut live, "And the day after", at(t, from + 4000));
        let out = live.input(Input::Tick, at(t, from + 4000) + PAUSE_SEND);
        assert_eq!(sends(&out), Some("And the day after"));
    }

    // A reply that failed or had nothing to say listens again too.
    assert_eq!(
        live.input(Input::ReplyFailed, at(t, 40_000)),
        vec![Effect::Transcribe]
    );
    assert_eq!(live.phase(), Phase::Listening);
    // Only the user ends it.
    assert!(
        live.input(Input::Tap, at(t, 41_000))
            .contains(&Effect::Leave {
                draft: None,
                why: Leaving::Asked
            })
    );
}

#[test]
fn a_hold_let_go_of_without_a_message_stops_listening() {
    let t = Instant::now();
    let (mut live, _) = Live::hold_to_talk(EndMode::Pause, t);
    assert_eq!(
        live.input(Input::HoldEnd, at(t, 300)),
        vec![Effect::EndTranscription, Effect::Show]
    );
    assert_eq!(live.phase(), Phase::Listening);
    assert!(live.hold_only());
    assert_eq!(
        live.input(Input::HoldStart, at(t, 1000)),
        vec![Effect::Transcribe]
    );
    says(&mut live, "Never mind", at(t, 1200));
    assert_eq!(
        live.input(Input::HoldCancel, at(t, 1500)),
        vec![
            Effect::EndTranscription,
            Effect::Toast(Toast::Cancelled),
            Effect::Show
        ]
    );
}

#[test]
fn a_tap_mid_reply_to_a_hold_stops_thingy_and_listens() {
    let t = Instant::now();
    let (mut live, _) = Live::hold_to_talk(EndMode::Pause, t);
    says(&mut live, "Hi", at(t, 300));
    live.input(Input::HoldEnd, at(t, 600));
    assert_eq!(
        live.input(Input::Tap, at(t, 1000)),
        vec![
            Effect::CancelReply,
            Effect::Transcribe,
            Effect::Toast(Toast::Stopped)
        ]
    );
    assert_eq!(live.phase(), Phase::Listening);
}

#[test]
fn an_approval_waits_without_the_quiet_limit_then_goes_on() {
    let t = Instant::now();
    let mut live = thinking(t);
    live.input(Input::ReplyReady, at(t, 3000));
    assert_eq!(
        live.input(Input::Approval, at(t, 4000)),
        vec![Effect::Transcribe]
    );
    assert_eq!(live.phase(), Phase::Waiting);

    for s in (5..=600).step_by(5) {
        assert!(live.input(Input::Tick, at(t, s * 1000)).is_empty());
    }

    assert_eq!(live.phase(), Phase::Waiting);
    assert_eq!(
        live.input(Input::Answered, at(t, 601_000)),
        vec![Effect::Transcribe]
    );
    assert_eq!(live.phase(), Phase::Thinking);
    live.input(Input::SpeakDone, at(t, 605_000));
    assert_eq!(live.phase(), Phase::Listening);
    // Answered, the quiet limit counts again.
    let out = live.input(Input::Tick, at(t, 605_000) + QUIET_LIMIT);
    assert!(out.contains(&Effect::Leave {
        draft: None,
        why: Leaving::Quiet
    }));
}

#[test]
fn while_waiting_a_new_message_drops_the_approval() {
    let t = Instant::now();
    let mut live = thinking(t);
    live.input(Input::Approval, at(t, 3000));
    assert_eq!(live.phase(), Phase::Waiting);
    says(&mut live, "Actually do something else send", at(t, 9000));
    let out = live.input(Input::Tick, at(t, 9000) + PHRASE_PAUSE);
    assert_eq!(sends(&out), Some("Actually do something else"));
    assert!(live.input(Input::Answered, at(t, 12_000)).is_empty());
    live.input(Input::SpeakDone, at(t, 15_000));
    assert_eq!(live.phase(), Phase::Listening);
}

#[test]
fn the_pause_that_sends_is_a_setting() {
    let t = Instant::now();
    let (mut live, _) = Live::listening(EndMode::Pause, t);
    live.set_pause(Duration::from_millis(600));
    says(&mut live, "open the news", at(t, 100));

    assert!(sends(&live.input(Input::Tick, at(t, 650))).is_none());
    assert_eq!(
        sends(&live.input(Input::Tick, at(t, 700))),
        Some("open the news")
    );

    // A command said alone still counts before so short a pause sends it.
    let t = Instant::now();
    let (mut live, _) = Live::listening(EndMode::Pause, t);
    live.set_pause(Duration::from_millis(600));
    says(&mut live, "stop", at(t, 100));
    let out = live.input(Input::Tick, at(t, 700));
    assert!(sends(&out).is_none(), "{out:?}");

    // Out of range, it is kept within it.
    let (mut live, _) = Live::listening(EndMode::Pause, t);
    live.set_pause(Duration::from_secs(60));
    says(&mut live, "hello there", at(t, 100));
    assert!(sends(&live.input(Input::Tick, at(t, 3000))).is_none());
    assert!(sends(&live.input(Input::Tick, at(t, 3100))).is_some());
}

#[test]
fn another_engine_hearing_the_user_keeps_live_mode_on_without_a_turn() {
    let t = Instant::now();
    let (mut live, _) = Live::listening(EndMode::Pause, t);

    assert!(
        live.input(Input::Engaged, t + QUIET_LIMIT - Duration::from_secs(1))
            .is_empty()
    );
    let out = live.input(Input::Tick, t + QUIET_LIMIT + Duration::from_secs(1));
    assert!(sends(&out).is_none());
    assert!(!live.is_over());
    assert_eq!(live.text(), "");
}

/// Sends "Open Gmail" in pause mode, leaving `live` thinking while the
/// turn drives the Mac.
fn working(t: Instant) -> Live {
    let (mut live, _) = Live::listening(EndMode::Pause, t);
    says(&mut live, "Open Gmail", at(t, 100));
    let out = live.input(Input::Tick, at(t, 100) + PAUSE_SEND);
    assert_eq!(sends(&out), Some("Open Gmail"));
    live
}

/// `working`, once the turn took a step on the Mac.
fn acting(t: Instant) -> Live {
    let mut live = working(t);
    assert!(live.input(Input::Acted, at(t, 1500)).is_empty());
    live
}

/// When a phrase said over a turn closes: a whole pause, never less than a
/// phrase's.
fn closes(t: Instant, ms: u64) -> Instant {
    at(t, ms) + PHRASE_PAUSE.max(PAUSE_SEND)
}

#[test]
fn words_once_thingy_acted_steer_the_turn() {
    let t = Instant::now();
    let mut live = acting(t);
    says(&mut live, "No, the other one", at(t, 2000));
    // A breath mid-sentence does not cut the turn short.
    assert!(live.input(Input::Tick, at(t, 2000) + PAUSE_SEND).is_empty());
    assert!(live.input(Input::Tick, at(t, 2500)).is_empty());
    let out = live.input(Input::Tick, closes(t, 2000));
    assert_eq!(
        out,
        vec![
            Effect::Steer {
                text: "No, the other one".into()
            },
            Effect::Toast(Toast::Noted)
        ]
    );
    // Nothing is cancelled and nothing more is sent.
    assert_eq!(live.phase(), Phase::Thinking);
    assert_eq!(sends(&live.input(Input::Tick, closes(t, 2050))), None);
    // A second correction steers it again.
    says(&mut live, "Also open Slack", at(t, 6000));
    let out = live.input(Input::Tick, closes(t, 6000));
    assert!(out.contains(&Effect::Steer {
        text: "Also open Slack".into()
    }));
}

#[test]
fn words_before_thingy_acted_finish_the_same_request() {
    let t = Instant::now();
    let mut live = working(t);
    says(&mut live, "and search for flights to Lisbon", at(t, 1800));
    let out = live.input(Input::Tick, closes(t, 1800));
    // The turn on half the request stops, without a "Stopped".
    assert_eq!(
        out,
        vec![Effect::CancelReply, Effect::Transcribe, Effect::Show]
    );
    assert_eq!(live.text(), "Open Gmail and search for flights to Lisbon");
    let out = live.input(Input::Tick, closes(t, 1850));
    assert_eq!(
        sends(&out),
        Some("Open Gmail and search for flights to Lisbon")
    );
}

#[test]
fn one_request_said_in_pieces_goes_as_one() {
    let t = Instant::now();
    let mut live = working(t);
    says(&mut live, "in Chrome", at(t, 1800));
    let out = live.input(Input::Tick, closes(t, 1800));
    assert!(out.contains(&Effect::CancelReply));
    let out = live.input(Input::Tick, closes(t, 1850));
    assert_eq!(sends(&out), Some("Open Gmail in Chrome"));
    says(&mut live, "the work account", at(t, 4000));
    let out = live.input(Input::Tick, closes(t, 4000));
    assert!(out.contains(&Effect::CancelReply));
    let out = live.input(Input::Tick, closes(t, 4050));
    assert_eq!(sends(&out), Some("Open Gmail in Chrome the work account"));
}

#[test]
fn stop_words_only_stop_the_turn() {
    for word in [
        "stop",
        "Stop it.",
        "cancel",
        "Cancel that",
        "never mind",
        "para",
        "Para ya.",
        "cancela",
        "Cancélalo",
        "déjalo",
        "olvídalo",
        "basta",
        "detente",
    ] {
        for acted in [false, true] {
            let t = Instant::now();
            let mut live = if acted { acting(t) } else { working(t) };
            let heard = live.input(Input::Words(word.into()), at(t, 2000));
            let ticked = live.input(Input::Tick, closes(t, 2000));
            // Some stop as soon as heard, the rest once the phrase closes.
            let out = if heard.is_empty() { ticked } else { heard };
            assert_eq!(
                out,
                vec![
                    Effect::CancelReply,
                    Effect::Transcribe,
                    Effect::Toast(Toast::Stopped)
                ],
                "{word}"
            );
            assert_eq!(live.phase(), Phase::Listening, "{word}");
            assert_eq!(live.text(), "", "{word}");
            // Nothing is sent after the pause either.
            assert_eq!(sends(&live.input(Input::Tick, at(t, 9000))), None, "{word}");
        }
    }
}

#[test]
fn cancel_while_listening_is_still_a_message() {
    let t = Instant::now();
    let (mut live, _) = Live::listening(EndMode::Pause, t);
    says(&mut live, "Cancel", at(t, 100));
    let out = live.input(Input::Tick, at(t, 100) + PAUSE_SEND);
    assert_eq!(sends(&out), Some("Cancel"));
}

#[test]
fn the_turn_decides_from_the_closed_phrase() {
    assert_eq!(
        barge(Closed::Command(Command::Stop), "", false, false, false),
        Barge::Stop
    );
    assert_eq!(
        barge(Closed::Kept, "cancel", false, true, false),
        Barge::Stop
    );
    assert_eq!(
        barge(Closed::Kept, "cancela", true, false, false),
        Barge::Stop
    );
    assert_eq!(
        barge(Closed::Kept, "open Slack", false, true, false),
        Barge::Redirect
    );
    assert_eq!(
        barge(Closed::Kept, "open Slack", false, false, false),
        Barge::Merge
    );
    assert_eq!(
        barge(Closed::Kept, "cancel my meeting", false, true, false),
        Barge::Redirect
    );
    assert_eq!(
        barge(Closed::Kept, "open Slack", true, true, false),
        Barge::Nothing
    );
    assert_eq!(
        barge(Closed::Command(Command::Send), "", false, true, false),
        Barge::Nothing
    );
    assert_eq!(
        barge(Closed::Nothing, "", false, true, false),
        Barge::Nothing
    );
}

#[test]
fn words_open_when_the_reply_ends_start_the_next_message() {
    let t = Instant::now();
    let mut live = working(t);
    says(&mut live, "and then open Slack", at(t, 2000));
    let out = live.input(Input::SpeakDone, at(t, 2300));
    assert_eq!(out, vec![Effect::Transcribe, Effect::Show]);
    assert_eq!(live.phase(), Phase::Listening);
    assert_eq!(live.text(), "and then open Slack");
}

/// A live mode that sent "open my mail" and works on it at `t + 2 s`.
fn on_mail(t: Instant) -> Live {
    let (mut live, _) = Live::listening(EndMode::Pause, t);
    says(&mut live, "open my mail", at(t, 100));
    let out = live.input(Input::Tick, at(t, 100) + PAUSE_SEND);
    assert_eq!(sends(&out), Some("open my mail"));
    live.input(Input::Acted, at(t, 1500));
    live
}

#[test]
fn go_on_said_over_a_paused_task_lets_it_go_on() {
    let t = Instant::now();
    let mut live = on_mail(t);
    live.input(Input::Paused(true), at(t, 2000));

    says(&mut live, "OK, go on", at(t, 2500));
    let out = live.input(Input::Tick, at(t, 2500) + PHRASE_PAUSE);
    assert_eq!(out, vec![Effect::GoOn, Effect::Toast(Toast::GoingOn)]);
    assert_eq!(live.phase(), Phase::Thinking);

    // Not paused, the same words talk over the turn as before.
    says(&mut live, "go on", at(t, 5000));
    let out = live.input(Input::Tick, at(t, 5000) + PHRASE_PAUSE);
    assert!(!out.contains(&Effect::GoOn), "{out:?}");
}

#[test]
fn holding_option_over_a_paused_task_stops_it_only_for_other_words() {
    let t = Instant::now();
    let mut live = on_mail(t);
    live.input(Input::Paused(true), at(t, 2000));

    let out = live.input(Input::HoldStart, at(t, 2500));
    assert_eq!(out, vec![Effect::Transcribe]);
    assert_eq!(live.phase(), Phase::Holding);
    says(&mut live, "continue", at(t, 2700));
    let out = live.input(Input::HoldEnd, at(t, 3000));
    assert_eq!(
        out,
        vec![Effect::GoOn, Effect::Toast(Toast::GoingOn), Effect::Show]
    );
    assert_eq!(live.phase(), Phase::Thinking);

    live.input(Input::Paused(true), at(t, 4000));
    live.input(Input::HoldStart, at(t, 4500));
    says(&mut live, "open Safari instead", at(t, 4700));
    let out = live.input(Input::HoldEnd, at(t, 5000));
    assert_eq!(out.first(), Some(&Effect::CancelReply));
    assert_eq!(sends(&out), Some("open Safari instead"));
}

#[test]
fn go_on_counts_only_while_paused() {
    assert_eq!(barge(Closed::Kept, "go on", true, true, true), Barge::GoOn);
    assert_eq!(
        barge(Closed::Kept, "go on", true, true, false),
        Barge::Nothing
    );
    assert_eq!(barge(Closed::Kept, "stop", false, true, true), Barge::Stop);
}

#[test]
fn stop_said_over_a_turn_stops_it_at_once() {
    for word in ["stop", "Stop!", "cancel that", "abort", "freeze", "basta"] {
        let t = Instant::now();
        let mut live = acting(t);
        let out = live.input(Input::Words(word.into()), at(t, 2000));
        assert_eq!(
            out,
            vec![
                Effect::CancelReply,
                Effect::Transcribe,
                Effect::Toast(Toast::Stopped)
            ],
            "{word}"
        );
        assert_eq!(live.phase(), Phase::Listening, "{word}");
        // The pause that follows sends nothing.
        assert_eq!(sends(&live.input(Input::Tick, at(t, 9000))), None, "{word}");
    }
}

#[test]
fn para_waits_for_the_pause_since_it_starts_sentences() {
    let t = Instant::now();
    let mut live = acting(t);
    assert!(
        live.input(Input::Words("para".into()), at(t, 2000))
            .is_empty()
    );
    says(&mut live, " que lo abra", at(t, 2200));
    let out = live.input(Input::Tick, closes(t, 2200));
    // Not a stop: words that steer the turn.
    assert!(out.contains(&Effect::Steer {
        text: "para que lo abra".into()
    }));
}

#[test]
fn stop_in_thingys_own_voice_does_not_stop_it_at_once() {
    let t = Instant::now();
    let mut live = thinking(t);
    live.input(Input::ReplyReady, at(t, 1000));
    live.input(Input::Saying("Say stop to end.".into()), at(t, 1000));
    assert!(
        live.input(Input::Words("stop".into()), at(t, 1500))
            .is_empty()
    );
    assert_eq!(live.phase(), Phase::Speaking);
}

#[test]
fn a_kill_switch_stops_a_turn_and_does_nothing_otherwise() {
    let t = Instant::now();
    let mut live = acting(t);
    let out = live.input(Input::Stop, at(t, 2000));
    assert_eq!(
        out,
        vec![
            Effect::CancelReply,
            Effect::Transcribe,
            Effect::Toast(Toast::Stopped)
        ]
    );
    assert_eq!(live.phase(), Phase::Listening);
    // Listening, a second one changes nothing and does not leave.
    assert!(live.input(Input::Stop, at(t, 2100)).is_empty());
    assert!(!live.is_over());
}

fn dictated(effects: &[Effect]) -> Vec<(String, bool)> {
    effects
        .iter()
        .filter_map(|e| match e {
            Effect::Dictate { text, done } => Some((text.clone(), *done)),
            _ => None,
        })
        .collect()
}

#[test]
fn dictation_types_as_it_is_heard_and_sends_nothing() {
    let t = Instant::now();
    let (mut live, _) = Live::listening(EndMode::Pause, t);
    live.set_dictation(true);
    let out = live.input(Input::Words("Type hello".into()), at(t, 100));
    assert!(dictated(&out).is_empty());
    let out = live.input(Input::Words(" there, how are".into()), at(t, 400));
    assert_eq!(dictated(&out), vec![("hello there, how".to_owned(), false)]);
    let out = live.input(Input::Words(" you".into()), at(t, 700));
    assert_eq!(dictated(&out), vec![(" are".to_owned(), false)]);

    // The pause that would send types the rest instead.
    let out = live.input(Input::Tick, at(t, 700) + PAUSE_SEND);
    assert_eq!(dictated(&out), vec![(" you".to_owned(), true)]);
    assert!(out.contains(&Effect::Toast(Toast::Typed)));
    assert_eq!(sends(&out), None);
    assert_eq!(live.phase(), Phase::Listening);
    assert_eq!(live.text(), "");

    // The next phrase is a message again.
    says(&mut live, "What's on my calendar", at(t, 5000));
    let out = live.input(Input::Tick, at(t, 5000) + PAUSE_SEND);
    assert_eq!(sends(&out), Some("What's on my calendar"));
}

#[test]
fn dictation_needs_the_mac_and_skips_tasks() {
    let t = Instant::now();
    let (mut live, _) = Live::listening(EndMode::Pause, t);
    // Off: "type" goes as a message, for the assistant.
    says(&mut live, "type hello there friend", at(t, 100));
    let out = live.input(Input::Tick, at(t, 100) + PAUSE_SEND);
    assert_eq!(sends(&out), Some("type hello there friend"));

    let (mut live, _) = Live::listening(EndMode::Pause, t);
    live.set_dictation(true);
    let out = live.input(Input::Words("type a reply to Anna".into()), at(t, 100));
    assert!(dictated(&out).is_empty());
    let out = live.input(Input::Tick, at(t, 100) + PAUSE_SEND);
    assert_eq!(sends(&out), Some("type a reply to Anna"));
}

#[test]
fn words_that_miss_the_turn_wait_for_a_phrase_begun_after_them() {
    let t = Instant::now();
    let mut live = acting(t);
    says(&mut live, "and the other one", at(t, 2000));
    live.input(Input::Tick, closes(t, 2000));
    live.input(Input::SpeakDone, at(t, 3000));
    says(&mut live, "in blue", at(t, 3200));
    let out = live.input(Input::NotSteered("and the other one".into()), at(t, 3300));
    assert_eq!(sends(&out), None);
    assert_eq!(live.text(), "and the other one in blue");
    let out = live.input(Input::Tick, at(t, 3200) + PAUSE_SEND);
    assert_eq!(sends(&out), Some("and the other one in blue"));
}

fn aheads(effects: &[Effect]) -> Vec<&str> {
    effects
        .iter()
        .filter_map(|e| match e {
            Effect::Ahead { text } => Some(text.as_str()),
            _ => None,
        })
        .collect()
}

fn ahead_live(t: Instant) -> Live {
    let (mut live, _) = Live::listening(EndMode::Pause, t);
    live.set_ahead(true);
    live
}

#[test]
fn whole_clauses_run_while_the_user_still_talks() {
    let t = Instant::now();
    let mut live = ahead_live(t);
    // Steady words of the partial transcript, before any settle.
    let out = live.input(
        Input::Steady("open the calculator, then".into()),
        at(t, 100),
    );
    assert_eq!(aheads(&out), vec!["open the calculator"]);
    assert_eq!(live.phase(), Phase::Listening);

    let out = live.input(
        Input::Steady("open the calculator, then open Chess then".into()),
        at(t, 600),
    );
    assert_eq!(aheads(&out), vec!["open Chess"]);

    // The words settle as they were: nothing runs twice.
    let out = live.input(
        Input::Words("Open the calculator, then open Chess, then zoom in.".into()),
        at(t, 1200),
    );
    assert_eq!(aheads(&out), vec!["zoom in."]);

    // The pause still ends the turn as before, with all of it.
    let out = live.input(Input::Tick, at(t, 1200) + PAUSE_SEND);
    assert_eq!(
        sends(&out),
        Some("Open the calculator, then open Chess, then zoom in.")
    );
}

#[test]
fn a_correction_retracts_clauses_not_run_yet() {
    let t = Instant::now();
    let mut live = ahead_live(t);
    live.input(Input::Steady("open the calculator then".into()), at(t, 100));
    let out = live.input(
        Input::Steady("open the calculator then open chess no wait".into()),
        at(t, 300),
    );
    assert_eq!(out, vec![Effect::Retract(Correction::Replace)]);
    let out = live.input(
        Input::Words("Open the calculator, then open Chess, no wait, Notes instead, then".into()),
        at(t, 900),
    );
    assert!(aheads(&out).is_empty());
}

#[test]
fn nothing_runs_ahead_without_the_mac_or_while_waiting() {
    let t = Instant::now();
    let (mut live, _) = Live::listening(EndMode::Pause, t);
    let out = live.input(Input::Steady("open Safari, then".into()), at(t, 100));
    assert!(aheads(&out).is_empty());

    let mut live = ahead_live(t);
    says(&mut live, "Book the flight", at(t, 100));
    live.input(Input::Tick, at(t, 100) + PAUSE_SEND);
    live.input(Input::Approval, at(t, 2000));
    assert_eq!(live.phase(), Phase::Waiting);
    let out = live.input(Input::Steady("open Safari, then".into()), at(t, 2100));
    assert!(aheads(&out).is_empty());
}

#[test]
fn a_turn_that_carries_earlier_words_runs_nothing_ahead() {
    let t = Instant::now();
    let mut live = ahead_live(t);
    says(&mut live, "open Safari. then", at(t, 100));
    live.input(Input::Tick, at(t, 100) + PAUSE_SEND);
    // Cancelled: the message comes back into the words, already run once.
    live.input(Input::Cancel, at(t, 2000));
    let out = live.input(Input::Steady("open Notes, then".into()), at(t, 2100));
    assert!(aheads(&out).is_empty());
}

#[test]
fn each_turn_starts_clean() {
    let t = Instant::now();
    let mut live = ahead_live(t);
    let out = live.input(Input::Words("open Safari, then".into()), at(t, 100));
    assert_eq!(aheads(&out), vec!["open Safari"]);
    live.input(Input::Tick, at(t, 100) + PAUSE_SEND);
    live.input(Input::SpeakDone, at(t, 2000));
    let out = live.input(Input::Words("open Safari, then".into()), at(t, 2100));
    assert_eq!(aheads(&out), vec!["open Safari"]);
}
