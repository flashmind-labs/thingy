use super::state::{
    ISSUE_HINT, ReportEvent, ReportState, Step, answer_label, redactions, size_label,
};
use thingy_report::{
    Answer, DeviceKind, Draft, DraftFile, FileEntry, MachineEntry, Manifest, Period,
};

/// A real endpoint id, so it parses.
const ID: &str = "3b6a27bcceb6a42d62a3a8d02a6f0d73653215771de243a63ac048a18b59da29";

fn draft(files: bool) -> Draft {
    let id = ID.parse().expect("an endpoint id");
    let manifest = Manifest {
        version: 1,
        sender: id,
        mesh: None,
        app: "desktop".into(),
        app_version: "0.2.0".into(),
        text: String::new(),
        period: Period::Today,
        since: 0,
        made_at: 0,
        machines: vec![MachineEntry {
            id,
            name: "build-box".into(),
            kind: DeviceKind::Node,
            answer: Answer::Answered,
            version: "0.4.1".into(),
            os: "linux".into(),
            os_version: "6.8".into(),
        }],
        files: vec![FileEntry {
            path: "build-box/log.txt".into(),
            bytes: 421_888,
        }],
    };
    let files = match files {
        true => vec![DraftFile {
            path: "build-box/log.txt".into(),
            text: "INFO node started".into(),
        }],
        false => Vec::new(),
    };

    Draft { manifest, files }
}

fn run(events: impl IntoIterator<Item = ReportEvent>) -> ReportState {
    events
        .into_iter()
        .fold(ReportState::default(), ReportState::next)
}

fn collected() -> Vec<ReportEvent> {
    vec![
        ReportEvent::Collect,
        ReportEvent::Collected(Box::new(draft(true))),
    ]
}

fn sent(gh: bool) -> Vec<ReportEvent> {
    let mut events = collected();
    events.push(ReportEvent::Send);
    events.push(ReportEvent::Sent {
        reference: "R-AB".into(),
        gh,
    });
    events
}

#[test]
fn it_starts_on_the_form_for_today() {
    let start = ReportState::default();
    assert_eq!(start.period, Period::Today);
    assert_eq!(start.step, Step::Form);
    assert_eq!(start.title(), "Report a problem");
    assert_eq!(
        start.next(ReportEvent::Period(Period::Hour)).period,
        Period::Hour
    );
}

#[test]
fn the_period_is_fixed_once_collecting() {
    let s = run([ReportEvent::Collect, ReportEvent::Period(Period::Day)]);
    assert_eq!(s.period, Period::Today);
    assert!(s.busy());
}

#[test]
fn collect_then_send_then_sent_offers_github_only_with_gh() {
    for gh in [false, true] {
        let mut events = vec![ReportEvent::Text("The sync stalls".into())];
        events.extend(sent(gh));
        let s = run(events);
        assert_eq!(s.step, Step::Sent);
        assert_eq!(s.gh, gh);
        assert_eq!(s.reference.as_deref(), Some("R-AB"));
        assert_eq!(s.text, "The sync stalls");
        assert_eq!(s.title(), "Sent");
    }

    let s = run(collected());
    assert_eq!(s.step, Step::Files);
    assert!(s.draft.is_some());
    assert_eq!(s.next(ReportEvent::Send).step, Step::Sending);

    let issued = run(sent(true)).next(ReportEvent::Issued(
        "https://github.com/x/y/issues/1".into(),
    ));
    assert_eq!(issued.step, Step::Issue);
    assert_eq!(
        issued.issue_url.as_deref(),
        Some("https://github.com/x/y/issues/1")
    );
}

#[test]
fn a_refusal_shows_the_servers_words_and_back_keeps_the_draft() {
    let words = "This computer's clock is off by 12 minutes; set it right and send again.";
    let mut events = collected();
    events.push(ReportEvent::Send);
    events.push(ReportEvent::Failed(words.into()));
    let s = run(events);
    assert_eq!(s.step, Step::Failed);
    assert_eq!(s.error.as_deref(), Some(words));

    let back = s.clone().next(ReportEvent::Back);
    assert_eq!(back.step, Step::Files);
    assert!(back.draft.is_some());
    assert_eq!(back.error, None);
    // Try again sends once more.
    assert_eq!(s.next(ReportEvent::Send).step, Step::Sending);

    let failed = run([ReportEvent::Collect, ReportEvent::Failed("offline".into())]);
    assert_eq!(failed.next(ReportEvent::Back).step, Step::Form);
}

#[test]
fn an_issue_that_timed_out_says_to_check_github_first() {
    let timed_out = run(sent(true)).next(ReportEvent::Failed(
        "the report was sent, but the GitHub issue did not open: gh did not finish in time".into(),
    ));
    assert_eq!(timed_out.issue_hint(), Some(ISSUE_HINT));
    assert_eq!(timed_out.next(ReportEvent::Back).step, Step::Sent);

    let refused = run(sent(true)).next(ReportEvent::Failed("gh failed: auth required".into()));
    assert_eq!(refused.issue_hint(), None);

    // A send that timed out has no issue to check.
    let mut events = collected();
    events.push(ReportEvent::Send);
    events.push(ReportEvent::Failed("did not finish in time".into()));
    assert_eq!(run(events).issue_hint(), None);
}

#[test]
fn labels_read_as_the_web_sheet_does() {
    assert_eq!(answer_label(&Answer::Answered), "answered");
    assert_eq!(answer_label(&Answer::Silent), "did not answer");
    assert_eq!(
        answer_label(&Answer::Offline {
            reason: "offline".into()
        }),
        "offline"
    );
    assert_eq!(answer_label(&Answer::OlderNode), "older node");
    assert_eq!(
        answer_label(&Answer::Failed {
            reason: "no log".into()
        }),
        "failed: no log"
    );
    assert_eq!(size_label(421_888), "412 KB");
    assert_eq!(size_label(1_258_291), "1.2 MB");
    assert_eq!(size_label(12_582_912), "12 MB");
    assert_eq!(size_label(512), "512 B");
}

#[test]
fn an_empty_draft_cannot_be_sent() {
    let empty = run([
        ReportEvent::Collect,
        ReportEvent::Collected(Box::new(draft(false))),
    ]);
    assert!(!empty.can_send());
    assert_eq!(empty.next(ReportEvent::Send).step, Step::Files);
    assert!(run(collected()).can_send());
    assert!(!ReportState::default().can_send());
}

#[test]
fn each_redaction_is_marked() {
    let text = "token [redacted] and [redacted]";
    let marks = redactions(text);
    assert_eq!(marks, vec![6..16, 21..31]);
    assert!(marks.iter().all(|at| &text[at.clone()] == "[redacted]"));
}
