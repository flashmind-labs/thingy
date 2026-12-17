use super::*;

const SCREEN: &str = "Frontmost app: Mail\nElements:\nwindow \"Inbox\"\n  [1] button \"Compose\" @20,40\n  [2] button \"Archive\" @60,40\n  [3] link \"Settings\" @90,40\n  [4] tab \"Settings\" @120,40\n  [5] radio button \"Ajustes\" @150,40";

fn click(n: u32) -> Option<Line> {
    Some(Line::Click {
        at: Spot::Element(n),
        button: MouseButton::Left,
        count: 1,
    })
}

#[test]
fn a_name_only_one_element_has_is_clicked_without_a_model() {
    assert_eq!(by_name("Click Compose.", SCREEN), click(1));
    assert_eq!(
        by_name("please click on the archive button", SCREEN),
        click(2)
    );
    assert_eq!(by_name("pulsa Ajustes", SCREEN), click(5));
    assert_eq!(by_name("selecciona el botón ajustes", SCREEN), click(5));
}

#[test]
fn a_name_shared_or_missing_goes_to_the_model() {
    // Two elements are called Settings.
    assert_eq!(by_name("open settings", SCREEN), None);
    assert_eq!(by_name("click send", SCREEN), None);
    assert_eq!(by_name("archive the email from Anna", SCREEN), None);
    assert_eq!(by_name("click", SCREEN), None);
}

#[test]
fn a_pick_reads_the_models_json() {
    let pick = parse(r#"{"do": "click", "element": 3, "keys": "", "sure": 0.93}"#).unwrap();
    assert_eq!(pick.line, click(3));
    assert_eq!(pick.clone().sure_line(), click(3));

    let pick = parse(r#"Here: {"do":"press","keys":"cmd+l","sure":1}"#).unwrap();
    assert_eq!(pick.line, Some(Line::Press("cmd+l".parse().unwrap())));
}

#[test]
fn an_unsure_or_empty_pick_runs_nothing() {
    let pick = parse(r#"{"do": "click", "element": 3, "sure": 0.6}"#).unwrap();
    assert_eq!(pick.sure_line(), None);

    let pick = parse(r#"{"do": "none", "element": 0, "sure": 0.9}"#).unwrap();
    assert_eq!(pick.sure_line(), None);

    let pick = parse(r#"{"do": "click", "element": 0, "sure": 0.95}"#).unwrap();
    assert_eq!(pick.sure_line(), None);

    assert!(parse("no idea").is_err());
}
