use super::unique_facts;

#[test]
fn facts_that_are_no_object_are_named_as_such() {
    let mut document = serde_json::Deserializer::from_str("[1]");
    let why = unique_facts(&mut document).expect_err("an array");
    let why = why.to_string();
    assert!(why.contains("a JSON object of facts"), "{why}");
}
