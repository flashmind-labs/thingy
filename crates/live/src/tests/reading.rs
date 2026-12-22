use super::*;

fn read(parts: &[&str]) -> Vec<String> {
    let mut r = Reading::default();
    let mut out: Vec<String> = parts.iter().flat_map(|p| r.push(p)).collect();
    out.extend(r.finish());
    out
}

#[test]
fn sentences_come_out_as_they_finish() {
    let mut r = Reading::default();
    assert!(r.push("Let me check").is_empty());
    assert_eq!(
        r.push(" build-box. The disk"),
        vec!["Let me check build-box."]
    );
    assert!(r.push(" is 91.5% full").is_empty());
    assert_eq!(r.finish(), vec!["The disk is 91.5% full"]);
}

#[test]
fn code_and_tables_are_skipped() {
    assert_eq!(
        read(&["Run this:\n```\ndf -h. Then\n```\n| a | b |\n|---|---|\nDone."]),
        vec!["Run this:", "Done."]
    );
}

#[test]
fn a_quiet_tool_step_gets_one_line_then_still_on_it() {
    let t = Instant::now();
    let mut f = Fillers::new(t);
    f.tool("Running df -h on build-box");
    assert_eq!(
        f.due(t + STEP_QUIET),
        Some(Filler {
            step: "Running df -h on build-box".into(),
            still: false
        })
    );
    f.speaking(true, t + STEP_QUIET);
    f.speaking(false, t + Duration::from_secs(3));
    assert_eq!(f.due(t + Duration::from_secs(8)), None);
    assert_eq!(
        f.due(t + Duration::from_secs(13)).map(|f| f.still),
        Some(true)
    );
    f.tool("Running docker image prune on build-box");
    assert_eq!(f.due(t + Duration::from_secs(60)), None);
}
