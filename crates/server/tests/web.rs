//! Public API tests for static web app serving (`thingy_server::api::web::routes`).

use reqwest::{StatusCode, header};
use std::{fs, net::Ipv4Addr};
use tempfile::tempdir;
use thingy_server::api::web::routes;
use tokio::net::TcpListener;

#[tokio::test]
async fn serves_web_index_assets_spa_fallback_and_blocks_traversal() {
    let dir = tempdir().expect("tempdir");
    fs::write(dir.path().join("web.html"), "<html>thingy-web</html>").expect("write web.html");
    fs::write(dir.path().join("center.js"), "console.log('ok');").expect("write center.js");

    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .await
        .expect("bind");
    let base = format!("http://{}", listener.local_addr().expect("addr"));
    let app = routes(dir.path().to_path_buf());
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let client = thingy_proto::https::client().build().unwrap();

    // Root serves web.html with no-cache.
    let res = client.get(format!("{base}/")).send().await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(
        res.headers().get(header::CACHE_CONTROL).unwrap(),
        "no-cache"
    );
    assert_eq!(res.text().await.unwrap(), "<html>thingy-web</html>");

    // JS asset serves with JS content type.
    let res = client
        .get(format!("{base}/center.js"))
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let ct = res
        .headers()
        .get(header::CONTENT_TYPE)
        .unwrap()
        .to_str()
        .unwrap();
    assert!(ct.contains("javascript"), "unexpected content-type: {ct}");

    // Extensionless SPA route falls back to web.html.
    let res = client
        .get(format!("{base}/chat/1234"))
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(res.text().await.unwrap(), "<html>thingy-web</html>");

    // Missing asset with extension returns 404.
    let res = client
        .get(format!("{base}/missing.js"))
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::NOT_FOUND);

    // Path traversal returns 404.
    let res = client
        .get(format!("{base}/%2e%2e/Cargo.toml"))
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::NOT_FOUND);

    server.abort();
}
