use super::*;
use crate::{
    account::user::UserKey,
    documents::tests::pdf,
    memory::memories::embeddings::{
        Embedder, Embedders, EmbeddingModel, PageEmbedding, Side, Style,
    },
    protocol::Upload,
    store::{TestDb, WORDS, WORDS_32, WordEmbedder},
    tools::devices::{MacAccess, ServerAccess},
};
use flashmind::memory::EmbeddingProvider;
use std::sync::Mutex;
use tokio_util::sync::CancellationToken;

/// A model that reads PDF, as Gemini does.
static SEES: EmbeddingModel = EmbeddingModel {
    id: "test/sees",
    reads_pdf: true,
    ..WORDS
};

/// Embeds a page by its text, keeping each page it was given.
#[derive(Default)]
struct Pages(Mutex<Vec<Vec<String>>>);

#[async_trait]
impl PageEmbedding for Pages {
    async fn embed_page(&self, page: &[u8]) -> flashmind::memory::Result<Vec<f32>> {
        let texts = crate::documents::Kind::Pdf.pages(page).unwrap();

        if texts.iter().any(|text| text == "refused") {
            return Err(flashmind::memory::FlashmemError::Memory("no".to_owned()));
        }

        let vector = WordEmbedder { model: &SEES }.embed(&texts.join(" ")).await;
        self.0.lock().unwrap().push(texts);
        vector
    }
}

fn tools(user: &Arc<User>, workspace: &std::path::Path) -> ToolRegistry {
    let devices = Devices {
        server: ServerAccess::Runs,
        workspace: workspace.to_owned(),
        mac_name: None,
        mac: MacAccess::FilesOff,
    };
    let mut registry = ToolRegistry::new();
    let sent = Upload {
        name: "sent.pdf".to_owned(),
        mime: "application/pdf".to_owned(),
        data: pdf(&["warranty lasts two years"]),
    };
    register(
        &mut registry,
        user,
        Uuid::new_v4(),
        Arc::new(devices),
        None,
        vec![sent],
    );
    registry
}

async fn call(tools: &ToolRegistry, name: &str, args: Value) -> ToolResult {
    let cancel = CancellationToken::new();
    tools
        .get(name)
        .unwrap()
        .execute(ToolContext::new("call", args, None, &cancel))
        .await
        .unwrap()
}

/// The id in "… as document <id> (n pages)."
fn indexed_id(result: &ToolResult) -> String {
    assert!(result.is_success(), "{}", result.output());
    let output = result.output();
    let after = output.split(" as document ").nth(1).unwrap();
    after.split(' ').next().unwrap().to_owned()
}

#[tokio::test]
async fn notes_are_found_read_and_forgotten_and_survive_a_change_of_model() {
    let db = TestDb::new().await.unwrap();
    let store = db.store().await.unwrap();
    let user = User::for_test(store.clone(), "alice");
    let other = User::for_test(store.clone(), "bob");
    let workspace = tempfile::tempdir().unwrap();
    let mine = tools(&user, workspace.path());
    std::fs::write(
        workspace.path().join("lease.pdf"),
        pdf(&["pets", "parking fee"]),
    )
    .unwrap();

    let lease = indexed_id(&call(&mine, INDEX, json!({ "source": { "path": "lease.pdf" } })).await);
    call(
        &mine,
        INDEX,
        json!({ "name": "Garden notes", "text": "tomatoes need water" }),
    )
    .await;

    let found = call(&mine, SEARCH, json!({ "query": "parking fee", "limit": 1 })).await;
    assert!(
        found.output().contains("lease.pdf, page 2"),
        "{}",
        found.output()
    );

    let theirs = tools(&other, workspace.path());
    let none = call(&theirs, SEARCH, json!({ "query": "parking fee" })).await;
    assert!(
        none.output().starts_with("Nothing found"),
        "{}",
        none.output()
    );
    let denied = call(&theirs, READ, json!({ "document_id": lease, "page": 1 })).await;
    assert!(!denied.is_success());
    assert!(
        !call(&theirs, FORGET, json!({ "document_id": lease }))
            .await
            .is_success()
    );

    store
        .set_embedding_model(&UserKey::for_test("alice"), Some(WORDS_32.id))
        .await
        .unwrap();
    while store
        .move_step(&UserKey::for_test("alice"), 10)
        .await
        .unwrap()
        != crate::store::Moved::Done
    {}
    let found = call(
        &mine,
        SEARCH,
        json!({ "query": "tomatoes water", "limit": 1 }),
    )
    .await;
    assert!(
        found.output().contains("Garden notes"),
        "{}",
        found.output()
    );

    let page = call(&mine, READ, json!({ "document_id": lease, "page": 2 })).await;
    assert_eq!(page.output(), "parking fee");

    assert!(
        call(&mine, FORGET, json!({ "document_id": lease }))
            .await
            .is_success()
    );
    let left = call(&mine, SEARCH, json!({})).await;
    assert!(!left.output().contains("lease.pdf"), "{}", left.output());
}

#[tokio::test]
async fn a_model_that_reads_pdf_is_given_each_page_as_it_is() {
    let db = TestDb::new().await.unwrap();
    let pages = Arc::new(Pages::default());
    let embedders = Embedders {
        models: vec![Embedder {
            model: &SEES,
            provider: Arc::new(WordEmbedder { model: &SEES }),
            direct: false,
            pages: Some(pages.clone()),
        }],
        default: &SEES,
        legacy: &SEES,
    };
    let user = User::for_test(db.store_with(embedders).await.unwrap(), "alice");
    let workspace = tempfile::tempdir().unwrap();
    let mine = tools(&user, workspace.path());
    std::fs::write(workspace.path().join("scan.pdf"), pdf(&["total due", ""])).unwrap();

    let scan = indexed_id(&call(&mine, INDEX, json!({ "source": { "path": "scan.pdf" } })).await);

    let mut given = pages.0.lock().unwrap().clone();
    given.sort();
    assert_eq!(given, [vec![String::new()], vec!["total due".to_owned()]]);
    let blank = call(&mine, READ, json!({ "document_id": scan, "page": 2 })).await;
    assert!(blank.output().ends_with("attached."), "{}", blank.output());
}

#[tokio::test]
async fn a_page_that_fails_leaves_the_rest_searchable() {
    let db = TestDb::new().await.unwrap();
    let embedders = Embedders {
        models: vec![Embedder {
            model: &SEES,
            provider: Arc::new(WordEmbedder { model: &SEES }),
            direct: false,
            pages: Some(Arc::new(Pages::default())),
        }],
        default: &SEES,
        legacy: &SEES,
    };
    let user = User::for_test(db.store_with(embedders).await.unwrap(), "alice");
    let workspace = tempfile::tempdir().unwrap();
    let mine = tools(&user, workspace.path());
    std::fs::write(
        workspace.path().join("a.pdf"),
        pdf(&["refused", "total due"]),
    )
    .unwrap();

    let indexed = call(&mine, INDEX, json!({ "source": { "path": "a.pdf" } })).await;
    assert!(
        indexed.output().contains("1 pages could not"),
        "{}",
        indexed.output()
    );

    let found = call(&mine, SEARCH, json!({ "query": "total due" })).await;
    assert!(
        found.output().contains("a.pdf, page 2"),
        "{}",
        found.output()
    );
}

#[tokio::test]
async fn a_file_sent_with_the_message_is_indexed_by_name() {
    let db = TestDb::new().await.unwrap();
    let user = User::for_test(db.store().await.unwrap(), "alice");
    let workspace = tempfile::tempdir().unwrap();
    let mine = tools(&user, workspace.path());

    indexed_id(
        &call(
            &mine,
            INDEX,
            json!({ "source": { "attached": "sent.pdf" } }),
        )
        .await,
    );
    let found = call(&mine, SEARCH, json!({ "query": "warranty years" })).await;
    assert!(
        found.output().contains("sent.pdf, page 1"),
        "{}",
        found.output()
    );

    let gone = call(
        &mine,
        INDEX,
        json!({ "source": { "attached": "other.pdf" } }),
    )
    .await;
    assert!(!gone.is_success(), "{}", gone.output());
}

#[test]
fn each_model_gets_its_own_instructions() {
    assert_eq!(
        Style::Gemini.query("rent"),
        "task: search result | query: rent"
    );
    assert_eq!(
        Style::Gemini.document("Lease", "rent"),
        "title: Lease | text: rent"
    );
    assert!(Style::Qwen.query("rent").starts_with("Instruct: "));
    assert!(
        Style::Voyage
            .document("Lease", "rent")
            .starts_with("Represent the document")
    );
    assert_eq!(Style::Cohere.input_type(Side::Query), Some("search_query"));
    assert_eq!(Style::Plain.query("rent"), "rent");
}
