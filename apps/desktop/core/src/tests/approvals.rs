use super::*;
use thingy_proto::MailApp;

#[test]
fn a_field_keeps_the_email_it_names_so_the_reader_can_open_it() {
    let email = EmailRef {
        app: MailApp::Gmail,
        id: "msg-1".to_owned(),
        account: None,
    };
    let field = Field::from(ApprovalField {
        label: "Subject".to_owned(),
        value: "Lunch on Friday".to_owned(),
        item: Some(1),
        email: Some(email.clone()),
    });

    assert_eq!(field.email, Some(email));
    let json = serde_json::to_value(&field).expect("a field serializes");
    assert_eq!(json["email"]["app"], "gmail");
    assert_eq!(json["email"]["id"], "msg-1");
}
