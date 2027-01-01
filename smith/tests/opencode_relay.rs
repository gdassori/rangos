// SPDX-License-Identifier: Apache-2.0
//! Exercise the real child process and pipe framing with synthetic responses only.
use rangos_smith::opencode_relay::run_harness;
use std::path::Path;

const RESPONSES: [&str; 4] = [
    r#"{"model":"test-model","choices":[{"finish_reason":"tool_calls","message":{"role":"assistant","content":null,"tool_calls":[{"id":"one","type":"function","function":{"name":"create_file","arguments":"{\"path\":\"hello.txt\",\"content\":\"hi\\n\"}"}}]}}]}"#,
    r#"{"model":"test-model","choices":[{"finish_reason":"tool_calls","message":{"role":"assistant","content":null,"tool_calls":[{"id":"two","type":"function","function":{"name":"read_file","arguments":"{\"path\":\"hello.txt\"}"}}]}}]}"#,
    r#"{"model":"test-model","choices":[{"finish_reason":"tool_calls","message":{"role":"assistant","content":null,"tool_calls":[{"id":"three","type":"function","function":{"name":"replace_file","arguments":"{\"path\":\"hello.txt\",\"content\":\"hello from Smith\\n\"}"}}]}}]}"#,
    r#"{"model":"test-model","choices":[{"finish_reason":"stop","message":{"role":"assistant","content":"done"}}]}"#,
];

#[test]
fn real_smith_binary_with_offline_responses() {
    let smith = Path::new(env!("CARGO_BIN_EXE_smith"));
    let mut calls = 0;
    let mut reports = 0;
    run_harness(
        smith,
        "test-model",
        |request| {
            if calls > 0 {
                assert!(request.contains("tool_call_id"));
            }
            let response = format!("{}\n200", RESPONSES[calls]);
            calls += 1;
            Ok(response.into_bytes())
        },
        |_, _, _| reports += 1,
    )
    .unwrap();
    assert_eq!((calls, reports), (4, 4));
}

#[test]
fn real_smith_binary_rejects_inconsistent_provider_model() {
    let smith = Path::new(env!("CARGO_BIN_EXE_smith"));
    let mut calls = 0;
    let outcome = run_harness(
        smith,
        "test-model",
        |_| {
            calls += 1;
            Ok(format!("{}\n200", RESPONSES[0].replace("test-model", "other-model")).into_bytes())
        },
        |_, _, _| panic!("An invalid response must not be reported as accepted"),
    );
    // The relay checks scratch is empty before returning the original error.
    assert_eq!(
        outcome,
        Err("Provider model was absent, inconsistent or ambiguous")
    );
    assert_eq!(calls, 1);
}
