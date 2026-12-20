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

#[test]
fn a_drop_and_recovery_are_announced_once_and_sign_out_clears_the_warning() {
    let state = Connection::default();
    assert!(!state.changed(Reachability::Online));
    assert!(state.changed(Reachability::Offline));
    assert!(!state.changed(Reachability::Offline));
    assert!(state.changed(Reachability::Online));
    assert!(!state.changed(Reachability::Online));
    assert!(state.changed(Reachability::Offline));
    assert!(state.changed(Reachability::Inactive));
    assert!(!state.changed(Reachability::Online));
}
