use super::*;

fn label(name: &str, description: &str) -> String {
    step(name, description).label
}

#[test]
fn a_composio_call_says_what_it_does_without_its_arguments() {
    let shown = step(
        "outlook_query_emails",
        "[composio:outlook] outlook_query_emails (folder=\"inbox\", orderby=\"receivedDateTime desc\", select=[6 items], top=10)",
    );
    assert_eq!(
        shown,
        Step {
            label: "Checking your Outlook inbox".into(),
            app: Some("outlook".into()),
        }
    );
}

#[test]
fn the_verb_in_the_tool_name_picks_the_line() {
    let cases = [
        ("GMAIL_FETCH_EMAILS", "Checking your Gmail inbox"),
        ("GMAIL_FETCH_MESSAGE_BY_MESSAGE_ID", "Reading a message"),
        ("GMAIL_SEND_EMAIL", "Sending an email"),
        ("GMAIL_REPLY_TO_THREAD", "Replying in Gmail"),
        (
            "GMAIL_CREATE_EMAIL_DRAFT",
            "Creating an email draft in Gmail",
        ),
        ("GMAIL_DELETE_MESSAGE", "Deleting a message in Gmail"),
        ("GMAIL_SEARCH_PEOPLE", "Searching Gmail"),
        ("GOOGLEDRIVE_FIND_FILES", "Searching Google Drive for files"),
        (
            "GOOGLECALENDAR_EVENTS_LIST",
            "Checking your Google Calendar",
        ),
        ("GOOGLECALENDAR_FIND_EVENT", "Searching Google Calendar"),
        (
            "GOOGLECALENDAR_UPDATE_EVENT",
            "Updating an event in Google Calendar",
        ),
        (
            "GOOGLECALENDAR_GET_CURRENT_DATE_TIME",
            "Checking Google Calendar",
        ),
        (
            "GITHUB_LIST_NOTIFICATIONS",
            "Checking your GitHub notifications",
        ),
        ("NOTION_FOO_BAR", "Using Notion"),
    ];

    for (name, want) in cases {
        assert_eq!(label(name, "anything"), want, "{name}");
    }
}

#[test]
fn thingys_own_tools_keep_the_servers_words() {
    assert_eq!(
        step("web_search", "Searching the web"),
        Step {
            label: "Searching the web".into(),
            app: None,
        }
    );
}
