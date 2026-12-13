use super::routes;
use crate::{api::router::Router, protocol::Op};
use std::collections::HashSet;

/// The apps answer for themselves what `Op::retired` names, so it has to name exactly what is routed here.
#[test]
fn the_retired_ops_are_the_ones_routed_here() {
    let routed: HashSet<Op> = routes(Router::default()).ops().collect();
    let named: HashSet<Op> = Op::ALL
        .iter()
        .copied()
        .filter(|op| op.retired().is_some())
        .collect();

    assert_eq!(routed, named);
}
