use super::*;

#[test]
fn a_tool_result_hides_a_secret_and_its_encodings() {
    let secret = SecretString::from("hunter22");
    let scrub = Scrubber::new([&secret]);
    let mut result = ToolResult::success("call", "token hunter22 and aHVudGVyMjI=")
        .with_full_output("full hunter22".to_owned());

    hide(&mut result, &scrub);

    assert_eq!(result.output(), "token [secret] and [secret]");
    let ToolResult::Success { full_output, .. } = &result else {
        panic!("still a success");
    };
    assert_eq!(full_output.as_deref(), Some("full [secret]"));
}
