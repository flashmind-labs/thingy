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
