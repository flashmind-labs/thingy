use super::*;

#[test]
fn rejects_unbounded_labels_and_invalid_durations() {
    let mut sample = Timing {
        kind: "page".into(),
        name: "chat".into(),
        outcome: "ok".into(),
        ms: 25.0,
    };
    assert_eq!(labels(&sample), Some(("page_mount_painted", "chat", "ok")));
    sample.name = "a private page argument".into();
    assert_eq!(labels(&sample), None);
    sample.name = "chat".into();
    sample.ms = f64::NAN;
    assert_eq!(labels(&sample), None);
    sample.ms = 600_001.0;
    assert_eq!(labels(&sample), None);
}

#[test]
fn rejects_ui_labels_outside_the_fixed_sets() {
    let batch = serde_json::json!({
        "window": "main",
        "histograms": [{ "kind": "open", "view": "a private project", "input": null,
            "counts": [1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0], "sum_ms": 1.0, "max_ms": 1.0 }],
        "shown_ms": [], "hidden_ms": 0.0, "slow": [], "supported": [], "overhead_ms": 0.0,
    });
    assert!(serde_json::from_value::<UiBatch>(batch).is_err());

    let mut histogram = UiHistogram {
        kind: UiKind::Open,
        view: UiView::List,
        input: None,
        counts: vec![0; 11],
        sum_ms: f64::NAN,
        max_ms: 0.0,
    };
    assert!(!histogram.valid());
    histogram.sum_ms = 1.0;
    histogram.counts.push(1);
    assert!(!histogram.valid());
}
