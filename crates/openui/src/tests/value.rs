use super::*;

#[test]
fn numbers_print_as_javascript_prints_them() {
    let cases = [
        (0.0, "0"),
        (-0.0, "0"),
        (245.0, "245"),
        (0.1 + 0.2, "0.30000000000000004"),
        (1e21, "1e+21"),
        (123_456_789_012.0, "123456789012"),
        (1e-7, "1e-7"),
        (0.000_001, "0.000001"),
        (-2.5, "-2.5"),
        (1.5e300, "1.5e+300"),
        (f64::NAN, "NaN"),
        (f64::NEG_INFINITY, "-Infinity"),
    ];

    for (n, text) in cases {
        assert_eq!(js_number_to_string(n), text, "{n}");
    }
}

#[test]
fn text_reads_as_a_number_the_way_number_does() {
    assert_eq!(js_parse_number(" 12 "), 12.0);
    assert_eq!(js_parse_number(""), 0.0);
    assert_eq!(js_parse_number("0x10"), 16.0);
    assert_eq!(js_parse_number(".5"), 0.5);
    assert!(js_parse_number("inf").is_nan());
    assert!(js_parse_number("12px").is_nan());
    assert_eq!(Value::from("abc").to_number(), 0.0);
    assert_eq!(Value::from(true).to_number(), 1.0);
}

#[test]
fn loose_equality_converts_like_javascript() {
    assert!(Value::Num(7.0).loose_eq(&Value::from("7")));
    assert!(Value::Bool(true).loose_eq(&Value::Num(1.0)));
    assert!(Value::List(vec![Value::Num(1.0), Value::Num(2.0)]).loose_eq(&Value::from("1,2")));
    assert!(!Value::Null.loose_eq(&Value::Num(0.0)));
    assert!(!Value::List(Vec::new()).loose_eq(&Value::List(Vec::new())));
}

#[test]
fn truthiness_follows_javascript() {
    assert!(!Value::from("").truthy());
    assert!(!Value::Num(f64::NAN).truthy());
    assert!(Value::List(Vec::new()).truthy());
    assert!(Value::from("0").truthy());
}
