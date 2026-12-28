use super::*;

#[test]
fn relaxed_json_keeps_urls_and_strips_comments_and_trailing_commas() {
    let input = r#"{
            // line comment
            "url": "https://example.com/a//b", /* block */
            "name": "a,b",
        }"#;
    assert_eq!(
        relaxed_json(input),
        "{\n            \n            \"url\": \"https://example.com/a//b\", \n            \"name\": \"a,b\"\n        }"
    );
}

#[test]
fn case_insensitive_lookup_reads_trimmed_strings() {
    let value: Value = serde_json::from_str(r#"{"Name":"  Nord  ","n":7}"#).unwrap();
    assert_eq!(string_ci(&value, "NAME"), "Nord");
    assert_eq!(json_get_ci(&value, "n").and_then(Value::as_i64), Some(7));
    assert_eq!(string_ci(&value, "missing"), "");
}

#[test]
fn relaxed_json_parses_after_transformation() {
    let text = "{/*c*/\"Name\":\"x\",}";
    let value: Value = serde_json::from_str(&relaxed_json(text)).unwrap();
    assert_eq!(string_ci(&value, "name"), "x");
}

#[test]
fn lenient_scanners_end_line_comments_at_cr_and_reject_unterminated_blocks() {
    let cr_only = "{\r// comment\r\"a\":1\r}";
    assert_eq!(parse_json_lenient(cr_only).unwrap()["a"], 1);
    assert_eq!(parse_json_lenient("{\r// c\r\"a\":1}").unwrap()["a"], 1);
    assert_eq!(
        parse_json_lenient("{\"a\":1 /* unfinished").unwrap_err(),
        "unterminated block comment"
    );
    let transformed = relaxed_json("{\"a\":1 /* unfinished");
    assert!(
        serde_json::from_str::<Value>(&transformed).is_err(),
        "relaxed_json must not silently swallow an unterminated block comment"
    );
    // Properly terminated block comments still parse.
    assert_eq!(parse_json_lenient("{/* ok */\"a\":2}").unwrap()["a"], 2);
}
