use super::*;
use serde_json::json;

#[test]
fn option_distances_are_bounded_and_keep_positional_targets_stable() {
    let original = signature(true, "lookup /known/file --limit=10", &Value::Null).unwrap();
    let corrected = signature(true, "lookup /known/file --limit=99", &Value::Null).unwrap();
    assert!(original.same_target(&corrected));
    assert!(original.options_are_close(&corrected));
    assert!(!original.options_are_close(&original));
    let different_file = signature(true, "lookup /other/file --limit=10", &Value::Null).unwrap();
    assert!(!original.same_target(&different_file));

    let distant = signature(true, "lookup /known/file --timeout=5000", &Value::Null).unwrap();
    assert!(!original.options_are_close(&distant));
    assert!(signature(true, "lookup /known/file --limit=10 | format", &Value::Null).is_none());
}

#[test]
fn structured_options_reject_large_values_and_preserve_non_option_fields() {
    let long = signature(
        false,
        "",
        &json!({"path":"/known/file", "format":"x".repeat(161)}),
    )
    .unwrap();
    let changed = signature(
        false,
        "",
        &json!({"path":"/known/file", "format":format!("{}y", "x".repeat(160))}),
    )
    .unwrap();
    assert!(long.same_target(&changed));
    assert!(!long.options_are_close(&changed));
}
