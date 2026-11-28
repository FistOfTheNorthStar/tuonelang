//! The JSON-RPC transport, driven over in-memory streams.
//!
//! The semantic answers are pinned in `features.rs`; this suite pins the
//! **transport**: `Content-Length` framing both ways, the LSP lifecycle, the
//! JSON-RPC error codes, and the advertised capabilities. Each test feeds the
//! server a byte buffer and parses the framed messages it wrote back.

use serde_json::{Value, json};
use tuo_lsp::server::{self, MAX_CONTENT_LENGTH};
use tuo_lsp::wire::SEMANTIC_TOKEN_TYPES;

/// Frame one JSON message.
fn frame(message: &Value) -> Vec<u8> {
    let body = message.to_string();
    format!("Content-Length: {}\r\n\r\n{body}", body.len()).into_bytes()
}

/// A request.
fn request(id: u64, method: &str, params: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params })
}

/// A notification.
fn notification(method: &str, params: Value) -> Value {
    json!({ "jsonrpc": "2.0", "method": method, "params": params })
}

/// Run the server over `input`, returning its exit status and every framed
/// message it wrote, parsed.
fn run(input: &[u8]) -> (u8, Vec<Value>) {
    let mut output = Vec::new();
    let status = server::serve(input, &mut output);
    (status, parse_frames(&output))
}

/// Run the server over a sequence of framed messages.
fn run_messages(messages: &[Value]) -> (u8, Vec<Value>) {
    let input: Vec<u8> = messages.iter().flat_map(frame).collect();
    run(&input)
}

/// Split the server's output into its framed messages, asserting the framing.
fn parse_frames(mut output: &[u8]) -> Vec<Value> {
    let mut messages = Vec::new();
    while !output.is_empty() {
        let text = std::str::from_utf8(output).expect("utf-8 output");
        let header_end = text.find("\r\n\r\n").expect("a header block");
        let header = &text[..header_end];
        let length: usize = header
            .strip_prefix("Content-Length: ")
            .expect("a Content-Length header")
            .parse()
            .expect("a numeric length");
        let body_start = header_end + 4;
        let body = &output[body_start..body_start + length];
        messages.push(serde_json::from_slice(body).expect("a JSON body"));
        output = &output[body_start + length..];
    }
    messages
}

/// The `initialize` request every session opens with.
fn initialize() -> Value {
    request(0, "initialize", json!({ "capabilities": {} }))
}

/// The error code of a response.
fn error_code(response: &Value) -> i64 {
    response["error"]["code"]
        .as_i64()
        .unwrap_or_else(|| panic!("an error response: {response}"))
}

#[test]
fn framing_round_trips_with_an_extra_content_type_header() {
    let body = initialize().to_string();
    let input = format!(
        "Content-Length: {}\r\nContent-Type: application/vscode-jsonrpc; charset=utf-8\r\n\r\n{body}",
        body.len()
    );
    let (_, messages) = run(input.as_bytes());
    assert_eq!(messages.len(), 1, "one response: {messages:?}");
    assert_eq!(messages[0]["jsonrpc"], "2.0");
    assert_eq!(messages[0]["id"], 0);
    assert_eq!(messages[0]["result"]["serverInfo"]["name"], "tuo-lsp");
    assert_eq!(
        messages[0]["result"]["serverInfo"]["version"],
        env!("CARGO_PKG_VERSION")
    );
}

#[test]
fn a_request_before_initialize_is_refused() {
    let (_, messages) = run_messages(&[request(
        1,
        "textDocument/hover",
        json!({ "textDocument": { "uri": "a.tuo" }, "position": { "line": 0, "character": 0 } }),
    )]);
    assert_eq!(messages.len(), 1);
    assert_eq!(messages[0]["id"], 1);
    assert_eq!(error_code(&messages[0]), -32002);
}

#[test]
fn a_notification_before_initialize_is_dropped() {
    let (_, messages) = run_messages(&[notification(
        "textDocument/didOpen",
        json!({ "textDocument": { "uri": "a.tuo", "languageId": "tuo", "version": 1, "text": "fn" } }),
    )]);
    assert!(messages.is_empty(), "nothing published: {messages:?}");
}

#[test]
fn a_request_after_shutdown_is_invalid() {
    let (_, messages) = run_messages(&[
        initialize(),
        request(1, "shutdown", Value::Null),
        request(
            2,
            "textDocument/documentSymbol",
            json!({ "textDocument": { "uri": "a.tuo" } }),
        ),
    ]);
    assert_eq!(messages.len(), 3);
    assert_eq!(messages[1]["id"], 1);
    assert_eq!(messages[1]["result"], Value::Null);
    assert!(messages[1].get("result").is_some(), "shutdown returns null");
    assert_eq!(messages[2]["id"], 2);
    assert_eq!(error_code(&messages[2]), -32600);
}

#[test]
fn exit_after_shutdown_is_status_zero() {
    let (status, messages) = run_messages(&[
        initialize(),
        request(1, "shutdown", Value::Null),
        notification("exit", Value::Null),
        // Never read: `exit` ends the loop.
        request(2, "shutdown", Value::Null),
    ]);
    assert_eq!(status, 0);
    assert_eq!(messages.len(), 2, "nothing after exit: {messages:?}");
}

#[test]
fn exit_without_shutdown_is_status_one() {
    let (status, _) = run_messages(&[initialize(), notification("exit", Value::Null)]);
    assert_eq!(status, 1);
}

#[test]
fn end_of_input_counts_as_exit() {
    let (status, _) = run_messages(&[initialize(), request(1, "shutdown", Value::Null)]);
    assert_eq!(status, 0, "EOF after shutdown");
    let (status, _) = run_messages(&[initialize()]);
    assert_eq!(status, 1, "EOF without shutdown");
}

#[test]
fn malformed_json_is_a_parse_error() {
    let body = "{not json";
    let input = format!("Content-Length: {}\r\n\r\n{body}", body.len());
    let (_, messages) = run(input.as_bytes());
    assert_eq!(messages.len(), 1);
    assert_eq!(messages[0]["id"], Value::Null);
    assert_eq!(error_code(&messages[0]), -32700);
}

#[test]
fn json_that_is_not_json_rpc_is_an_invalid_request() {
    let (_, messages) = run_messages(&[json!([1, 2, 3]), json!({ "id": 4, "method": "shutdown" })]);
    assert_eq!(messages.len(), 2);
    assert!(messages.iter().all(|m| error_code(m) == -32600));
}

#[test]
fn a_missing_content_length_is_a_parse_error_and_the_server_recovers() {
    let mut input = b"Content-Type: application/vscode-jsonrpc\r\n\r\n".to_vec();
    input.extend(frame(&initialize()));
    let (_, messages) = run(&input);
    assert_eq!(messages.len(), 2, "{messages:?}");
    assert_eq!(messages[0]["id"], Value::Null);
    assert_eq!(error_code(&messages[0]), -32700);
    assert_eq!(messages[1]["id"], 0);
    assert!(messages[1]["result"]["capabilities"].is_object());
}

#[test]
fn an_over_limit_content_length_ends_the_session() {
    let mut input = format!("Content-Length: {}\r\n\r\n", MAX_CONTENT_LENGTH + 1).into_bytes();
    // A message after it is never reached.
    input.extend(frame(&initialize()));
    let (status, messages) = run(&input);
    assert_eq!(status, 1);
    assert_eq!(messages.len(), 1, "{messages:?}");
    assert_eq!(messages[0]["id"], Value::Null);
    assert_eq!(error_code(&messages[0]), -32600);
}

#[test]
fn an_unknown_method_is_not_found() {
    let (_, messages) = run_messages(&[
        initialize(),
        request(1, "textDocument/frobnicate", json!({})),
    ]);
    assert_eq!(messages.len(), 2);
    assert_eq!(messages[1]["id"], 1);
    assert_eq!(error_code(&messages[1]), -32601);
}

#[test]
fn bad_params_are_invalid_params() {
    let (_, messages) = run_messages(&[
        initialize(),
        request(1, "textDocument/hover", json!({ "textDocument": 7 })),
    ]);
    assert_eq!(messages.len(), 2);
    assert_eq!(messages[1]["id"], 1);
    assert_eq!(error_code(&messages[1]), -32602);
}

#[test]
fn an_unknown_notification_produces_no_output() {
    let (_, messages) = run_messages(&[
        initialize(),
        notification("initialized", json!({})),
        notification("$/setTrace", json!({ "value": "off" })),
        notification(
            "workspace/didChangeConfiguration",
            json!({ "settings": {} }),
        ),
    ]);
    assert_eq!(
        messages.len(),
        1,
        "only the initialize response: {messages:?}"
    );
}

#[test]
fn the_advertised_capabilities_are_exactly_what_analysis_implements() {
    let (_, messages) = run_messages(&[initialize()]);
    let capabilities = &messages[0]["result"]["capabilities"];
    assert_eq!(
        *capabilities,
        json!({
            "textDocumentSync": 1,
            "hoverProvider": true,
            "definitionProvider": true,
            "referencesProvider": true,
            "renameProvider": true,
            "documentSymbolProvider": true,
            "completionProvider": {},
            "signatureHelpProvider": { "triggerCharacters": ["(", ","] },
            "semanticTokensProvider": {
                "legend": { "tokenTypes": SEMANTIC_TOKEN_TYPES, "tokenModifiers": [] },
                "full": true,
            },
            "codeActionProvider": { "codeActionKinds": ["quickfix"] },
            "experimental": {
                "tuonelang/specsForFunction": true,
                "tuonelang/targetOfSpec": true,
            },
        })
    );
    let legend: Vec<&str> = capabilities["semanticTokensProvider"]["legend"]["tokenTypes"]
        .as_array()
        .expect("a token-type array")
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert_eq!(legend, SEMANTIC_TOKEN_TYPES);
}

#[test]
fn document_sync_publishes_diagnostics_for_open_documents_only() {
    let (_, messages) = run_messages(&[
        initialize(),
        notification(
            "textDocument/didOpen",
            json!({ "textDocument": {
                "uri": "abs.tuo", "languageId": "tuo", "version": 1,
                "text": "fn main() -> Int {\n    std::core::abs(0 - 3)\n}\n",
            } }),
        ),
        notification(
            "textDocument/didClose",
            json!({ "textDocument": { "uri": "abs.tuo" } }),
        ),
    ]);
    let published: Vec<&Value> = messages
        .iter()
        .filter(|m| m["method"] == "textDocument/publishDiagnostics")
        .collect();
    // didOpen publishes the one open document (not the loaded `std::core`);
    // didClose clears it and has no other document to republish.
    assert_eq!(published.len(), 2, "{published:?}");
    assert!(published.iter().all(|m| m["params"]["uri"] == "abs.tuo"));
    assert!(
        published
            .iter()
            .all(|m| m["params"]["diagnostics"] == json!([]))
    );
}
