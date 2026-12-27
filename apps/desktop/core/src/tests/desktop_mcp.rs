use super::*;
use std::collections::BTreeMap;

pub(crate) fn fake_env() -> StdioEnv {
    StdioEnv(BTreeMap::from([(
        "GREETING".to_owned(),
        "from the Mac".to_owned(),
    )]))
}

#[test]
fn the_env_never_shows_its_values() {
    assert_eq!(format!("{:?}", fake_env()), "[\"GREETING\"]");
}
