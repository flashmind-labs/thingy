use super::*;

fn record(calls: usize, line: &str) -> Record {
    Record {
        task: "Build a server".to_owned(),
        title: "Build a server".to_owned(),
        model: "openai:test".to_owned(),
        ms: Some(1),
        status: Status::Done,
        summary: "Built it.".to_owned(),
        steps: (0..calls)
            .map(|call| Step {
                call_id: format!("agent/{call}"),
                name: "run_command".to_owned(),
                description: line.to_owned(),
                output: "ok".to_owned(),
                state: StepState::Done,
            })
            .collect(),
        dropped: 0,
    }
}

/// The calls a saved record keeps, and how many it says it left out.
fn kept(record: &Record) -> (usize, usize) {
    let shown = record.shown();
    assert!(shown.len() <= MAX_TOOL_OUTPUT);
    let shown: Value = serde_json::from_str(&shown).unwrap();
    let dropped = shown["dropped"].as_u64().unwrap();
    (
        shown["steps"].as_array().unwrap().len(),
        usize::try_from(dropped).unwrap(),
    )
}

#[test]
fn a_long_script_costs_no_calls_and_every_call_is_counted() {
    assert_eq!(kept(&record(12, &"x".repeat(9_000))), (12, 0));

    let (steps, dropped) = kept(&record(500, "Running ls"));
    assert!(dropped > 0);
    assert_eq!(steps + dropped, 500);
}
