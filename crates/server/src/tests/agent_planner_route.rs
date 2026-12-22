use super::*;
use std::collections::BTreeMap;

fn judged(apps: f64, why: &str) -> Judged {
    Judged {
        chances: BTreeMap::from([(APPS.to_owned(), apps)]),
        why: why.to_owned(),
    }
}

#[test]
fn words_that_ask_for_the_tools_route_at_once() {
    assert_eq!(names_tools("just use the mcp tools"), Some("mcp"));
    assert_eq!(names_tools("Do it over M.C.P."), Some("mcp"));
    assert_eq!(
        names_tools("can you use your tools for that"),
        Some("tools")
    );
    assert_eq!(names_tools("do it through the API"), Some("api"));
    assert_eq!(names_tools("use the Fastmail connector"), Some("connector"));
}

#[test]
fn the_screen_and_app_names_alone_do_not_route() {
    assert_eq!(names_tools("open the tools menu"), None);
    assert_eq!(names_tools("open the API docs"), None);
    assert_eq!(names_tools("open Fastmail"), None);
    assert_eq!(names_tools("use the toolbar on the left"), None);
    assert_eq!(names_tools("close the window with the API docs"), None);
    assert_eq!(names_tools("the tab with the tools icon"), None);
    assert_eq!(names_tools(""), None);
}

#[test]
fn a_judgment_routes_to_the_apps_from_its_threshold() {
    assert_eq!(
        Route::from(judged(0.6, "a Fastmail job")),
        Route::Apps {
            chance: 0.6,
            why: "a Fastmail job".into()
        }
    );
    assert_eq!(
        Route::from(judged(0.59, "a button")),
        Route::Screen {
            chance: 0.59,
            why: "a button".into()
        }
    );
}
