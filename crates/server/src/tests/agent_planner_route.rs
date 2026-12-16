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

#[test]
fn only_an_apps_route_says_why_it_goes_to_the_assistant() {
    assert_eq!(
        Route::Named("mcp").apps_why().as_deref(),
        Some("the user asked for the tools (\"mcp\")")
    );
    assert_eq!(
        Route::from(judged(0.9, "")).apps_why().as_deref(),
        Some("the connected apps can do it")
    );
    assert_eq!(Route::from(judged(0.2, "a button")).apps_why(), None);
    assert_eq!(Route::Unknown("no JSON".into()).apps_why(), None);
}

#[test]
fn the_log_line_names_the_route_and_why() {
    assert_eq!(
        Route::from(judged(0.82, "moving mail")).to_string(),
        "apps 0.82 (moving mail)"
    );
    assert_eq!(
        Route::from(judged(0.1, "a button")).to_string(),
        "screen, apps 0.10 (a button)"
    );
    assert_eq!(
        Route::Named("api").to_string(),
        "apps, the user said \"api\""
    );
}

#[test]
fn a_judgment_reply_parses_into_a_route() {
    let questions = [(APPS, APPS_QUESTION)];
    let reply = "{\"apps\": 0.91, \"why\": \"mail goes to Fastmail\"}";
    let route: Route = crate::agent::planner::decide::parse(reply, &questions)
        .unwrap()
        .into();
    assert_eq!(route.apps_why().as_deref(), Some("mail goes to Fastmail"));
}

#[test]
fn the_apps_line_lists_them_and_is_left_out_without_any() {
    assert_eq!(apps_line(&[]), None);
    assert_eq!(
        apps_line(&["Fastmail".to_owned(), "Gmail".to_owned()]).unwrap(),
        "Connected apps: Fastmail, Gmail. Anything they can do goes to task, even when that app \
         is open on the screen."
    );
}

#[test]
fn the_judgment_reads_the_apps_the_chat_and_the_request() {
    let earlier = ["User: the folder is named ether.fi".to_owned()];
    assert_eq!(
        state("use fastmail", &earlier, &["Fastmail".to_owned()]),
        "Connected apps: Fastmail.\nEarlier in this chat:\nUser: the folder is named ether.fi\n\
         The user said now: use fastmail"
    );
    assert_eq!(
        state("click it", &[], &[]),
        "Connected apps: none.\nThe user said now: click it"
    );
}

#[tokio::test]
async fn a_route_that_lands_on_the_apps_stops_waiting_for_a_line() {
    let mut routing = Routing::new(async { Route::from(judged(0.9, "mail")) });
    let waited = routing.until_apps(std::future::pending::<()>()).await;
    assert_eq!(waited, Err("mail".to_owned()));
}

#[tokio::test]
async fn a_route_closes_once_the_first_line_settles_it() {
    let mut routing = Routing::new(async { Route::from(judged(0.1, "a button")) });
    assert_eq!(
        routing.settle(ROUTE_WAIT).await,
        Some(Route::from(judged(0.1, "a button")))
    );
    assert_eq!(routing.settle(ROUTE_WAIT).await, None);
    assert_eq!(routing.landed(), None);
    assert_eq!(routing.until_apps(async { 7 }).await, Ok(7));
}
