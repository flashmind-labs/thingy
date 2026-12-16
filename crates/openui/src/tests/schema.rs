use super::*;

#[test]
fn bound_props_are_the_field_values() {
    assert!(Component::Input.is_reactive("value"));
    assert!(Component::Toggle.is_reactive("on"));
    assert!(!Component::Toggle.is_reactive("label"));
    assert!(!Component::Text.is_reactive("text"));
}

#[test]
fn names_convert_both_ways() {
    assert_eq!("KV".parse::<Component>(), Ok(Component::Kv));
    assert_eq!(Component::Kv.to_string(), "KV");
    assert!("Kv".parse::<Component>().is_err());
    assert_eq!(Builtin::find("ToAssistant"), Some(Builtin::ToAssistant));
    assert_eq!(Builtin::find("Query"), None);
}
