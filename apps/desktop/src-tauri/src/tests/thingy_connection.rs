use super::*;
use thingy_proto::ApiError;

#[test]
fn only_transport_errors_and_deadlines_show_reconnecting() {
    let failures = [
        DesktopError::Other(anyhow::anyhow!("offline")),
        DesktopError::BadRequest("timeout".into()),
    ];

    for error in failures {
        assert_eq!(Reachability::from(Err(error)), Reachability::Offline);
    }

    let response = Err(DesktopError::Api(ApiError::Internal {}));
    assert_eq!(Reachability::from(response), Reachability::Online);
    assert_eq!(Reachability::from(Ok(())), Reachability::Online);

    for error in [
        DesktopError::NoServer,
        DesktopError::Unlinked,
        DesktopError::Revoked,
    ] {
        assert_eq!(Reachability::from(Err(error)), Reachability::Inactive);
    }
}

#[tokio::test]
async fn only_a_return_from_the_background_readies_the_connection() {
    use tokio::time::timeout;

    let connection = Connection::default();
    connection.resumed();
    assert!(
        timeout(Duration::ZERO, connection.returned.notified())
            .await
            .is_err(),
        "the first start is not a return"
    );

    connection.suspended();
    connection.resumed();
    assert!(
        timeout(Duration::ZERO, connection.returned.notified())
            .await
            .is_ok()
    );
}
