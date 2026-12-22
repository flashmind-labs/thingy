use super::*;

#[test]
fn a_server_too_old_for_a_request_is_told_from_one_that_refuses_it() {
    let refused = |message: &str| {
        DesktopError::Api(ApiError::BadRequest {
            message: message.to_owned(),
        })
    };
    assert!(unknown_op(&refused("SteerRunWith is not a request")));
    assert!(unknown_op(&refused("unknown op 516")));
    assert!(!unknown_op(&refused("message must be 1-32768 bytes")));
}
