use super::*;
use serde_json::json;

#[test]
fn a_request_says_its_models_its_effort_and_every_counter() {
    let line = json!({ "requestId": "q1", "requestedModel": "m-2", "effort": "high",
        "message": { "id": "r1", "model": "m-1", "usage": { "input_tokens": 1200,
            "output_tokens": 30, "output_tokens_details": { "thinking_tokens": 9 },
            "service_tier": "standard" } } });
    let said = Asked::of(&line).unwrap().said(|name| format!("<{name}>"));
    let tokens = "1,200 in · 30 out · 9 of them thinking · {\"service_tier\":\"standard\"}";
    let whole = format!("request <q1> · <m-1> (asked for <m-2>) · effort high · tokens: {tokens}");
    assert_eq!(said, whole);
    assert_eq!(Asked::of(&json!({ "type": "user", "message": {} })), None);
}

#[test]
fn how_a_call_was_allowed_is_said_with_all_that_is_known_of_it() {
    let line = json!({ "toolDenialKind": "user-rejected",
        "permissionDecision": { "decision": "deny", "reasonType": "rule", "n": 2 } });
    let said = Beside::of(&line).permission.unwrap();
    assert_eq!(
        said,
        "deny · n 2 · reason type rule · denied as user-rejected"
    );
    assert_eq!(Beside::of(&json!({})), Beside::default());
}
