use super::*;
use crate::{apps::email::Mailboxes, tools::files::McpFile};
use anyhow::{Result, bail};
use serde_json::{Map, Value, json};
use std::sync::Mutex;

/// A mailbox that answers from memory and keeps the reads it was asked for.
#[derive(Default)]
struct FakeMailbox {
    /// What each read tool answers.
    answers: Vec<(&'static str, Value)>,
    /// What the download of any URL gives.
    file: Vec<u8>,
    /// What Fastmail gives, when it gives a file.
    fastmail: Option<McpFile>,
    reads: Mutex<Vec<(String, Value)>>,
    downloads: Mutex<Vec<String>>,
}

impl Mailboxes for FakeMailbox {
    async fn read(&self, read: &str, _: Option<&str>, args: Map<String, Value>) -> Result<Value> {
        self.reads
            .lock()
            .expect("reads lock")
            .push((read.to_owned(), Value::Object(args)));
        match self.answers.iter().find(|(name, _)| *name == read) {
            Some((_, answer)) => Ok(answer.clone()),
            None => bail!("{read} failed"),
        }
    }

    async fn download(&self, url: &str) -> Result<Vec<u8>> {
        self.downloads
            .lock()
            .expect("downloads lock")
            .push(url.to_owned());
        Ok(self.file.clone())
    }

    async fn fastmail_file(&self, _: Option<&str>, _: &str, _: &str) -> Result<Option<McpFile>> {
        Ok(self.fastmail.as_ref().map(|file| McpFile {
            name: file.name.clone(),
            mime: file.mime.clone(),
            data: file.data.clone(),
        }))
    }
}

fn request(app: MailApp, attachment: &str) -> GetEmailAttachment {
    GetEmailAttachment {
        email: EmailRef {
            app,
            id: "m1".to_owned(),
            account: None,
        },
        attachment: attachment.to_owned(),
        name: "../invoice.pdf".to_owned(),
    }
}

#[tokio::test]
async fn a_gmail_file_downloads_from_the_url_its_read_gives() {
    let mailbox = FakeMailbox {
        answers: vec![(
            "GMAIL_GET_ATTACHMENT",
            json!({"file": {"name": "invoice.pdf", "mimetype": "application/pdf", "s3url": "https://files.example.com/a"}}),
        )],
        file: b"%PDF-1".to_vec(),
        ..FakeMailbox::default()
    };
    let file = email_attachment(&mailbox, request(MailApp::Gmail, "ANGj"))
        .await
        .expect("the file");
    assert_eq!(file.name, "invoice.pdf");
    assert_eq!(file.mime.as_deref(), Some("application/pdf"));
    assert_eq!(file.data, b"%PDF-1");
    assert_eq!(
        *mailbox.downloads.lock().expect("downloads lock"),
        ["https://files.example.com/a"]
    );

    let reads = mailbox.reads.lock().expect("reads lock");
    assert_eq!(reads[0].1["message_id"], "m1");
    assert_eq!(reads[0].1["attachment_id"], "ANGj");
    assert_eq!(reads[0].1["file_name"], "invoice.pdf");
}

#[tokio::test]
async fn a_file_gmail_sent_inside_the_message_is_decoded_from_its_part() {
    let mailbox = FakeMailbox {
        answers: vec![(
            "GMAIL_FETCH_MESSAGE_BY_MESSAGE_ID",
            json!({"payload": {"parts": [{"partId": "0"}, {"partId": "1", "body": {"data": "dGlueQ"}}]}}),
        )],
        ..FakeMailbox::default()
    };
    let file = email_attachment(&mailbox, request(MailApp::Gmail, "part:1"))
        .await
        .expect("the file");
    assert_eq!(file.data, b"tiny");
    assert!(mailbox.downloads.lock().expect("downloads lock").is_empty());
}

#[tokio::test]
async fn an_outlook_file_downloads_with_its_attachment_id() {
    let mailbox = FakeMailbox {
        answers: vec![(
            "OUTLOOK_DOWNLOAD_OUTLOOK_ATTACHMENT",
            json!({"data": {"file": {"name": "x", "mimetype": "text/csv", "s3url": "https://files.example.com/b"}}}),
        )],
        file: b"a,b".to_vec(),
        ..FakeMailbox::default()
    };
    let file = email_attachment(&mailbox, request(MailApp::Outlook, "AAMk="))
        .await
        .expect("the file");
    assert_eq!(file.data, b"a,b");
    assert_eq!(
        mailbox.reads.lock().expect("reads lock")[0].1["attachment_id"],
        "AAMk="
    );
}

#[tokio::test]
async fn fastmail_gives_a_file_or_says_it_gives_only_pdfs_and_pictures() {
    let mut mailbox = FakeMailbox {
        fastmail: Some(McpFile {
            name: None,
            mime: Some("image/png".to_owned()),
            data: vec![1, 2, 3],
        }),
        ..FakeMailbox::default()
    };
    let file = email_attachment(&mailbox, request(MailApp::Fastmail, "B1"))
        .await
        .expect("the file");
    assert_eq!(
        (file.mime.as_deref(), file.data),
        (Some("image/png"), vec![1, 2, 3])
    );

    mailbox.fastmail = None;
    let refused = email_attachment(&mailbox, request(MailApp::Fastmail, "B1")).await;
    assert!(matches!(refused, Err(ApiError::Conflict { message }) if message.contains("PDFs")));
}

#[tokio::test]
async fn a_file_past_the_most_sent_is_refused_as_too_large() {
    let mailbox = FakeMailbox {
        fastmail: Some(McpFile {
            name: None,
            mime: None,
            data: vec![0; usize::try_from(MAX_EMAIL_ATTACHMENT).expect("fits") + 1],
        }),
        ..FakeMailbox::default()
    };
    let refused = email_attachment(&mailbox, request(MailApp::Fastmail, "B1")).await;
    assert!(
        matches!(refused, Err(ApiError::BadRequest { message }) if message.contains("larger than 6 MB"))
    );
}

#[tokio::test]
async fn a_request_that_names_no_file_reaches_no_mailbox() {
    let mailbox = FakeMailbox::default();

    for refused in [
        email_attachment(&mailbox, request(MailApp::Unknown, "a")).await,
        email_attachment(&mailbox, request(MailApp::Gmail, "  ")).await,
        email_attachment(&mailbox, request(MailApp::Gmail, &"a".repeat(5000))).await,
    ] {
        assert!(matches!(refused, Err(ApiError::BadRequest { .. })));
    }

    assert!(mailbox.reads.lock().expect("reads lock").is_empty());
}

#[tokio::test]
async fn a_failed_read_is_a_conflict_without_the_mailbox_answer() {
    let refused = email_attachment(&FakeMailbox::default(), request(MailApp::Gmail, "ANGj")).await;
    assert!(
        matches!(refused, Err(ApiError::Conflict { message }) if message == "Could not download this file")
    );
}
