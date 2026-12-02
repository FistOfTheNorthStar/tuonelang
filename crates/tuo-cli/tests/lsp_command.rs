//! The `tuo lsp --stdio` transport, run against the real binary.
//!
//! The server's framing, lifecycle, and errors are pinned in `tuo-lsp`'s own
//! `tests/server.rs`; this suite pins the **process**: that `tuo lsp --stdio`
//! speaks `Content-Length`-framed JSON-RPC over the standard streams, carries
//! only protocol messages on stdout, serves an editor's session from open to
//! applied quick fix, and exits 0 after `shutdown` and `exit` — and that
//! `--stdio` is required.

use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use serde_json::{Value, json};

/// A live `tuo lsp --stdio` process an editor-like test talks to message by
/// message, so a later message can depend on an earlier answer.
struct Session {
    child: Child,
    stdin: Option<ChildStdin>,
    stdout: BufReader<ChildStdout>,
}

impl Session {
    fn start() -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_tuo"))
            .args(["lsp", "--stdio"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("the tuo binary spawns");
        let stdin = child.stdin.take().expect("stdin is piped");
        let stdout = BufReader::new(child.stdout.take().expect("stdout is piped"));
        Self {
            child,
            stdin: Some(stdin),
            stdout,
        }
    }

    /// Write one framed message.
    fn send(&mut self, message: &Value) {
        let body = message.to_string();
        let stdin = self.stdin.as_mut().expect("stdin is open");
        write!(stdin, "Content-Length: {}\r\n\r\n{body}", body.len()).expect("write a message");
        stdin.flush().expect("flush stdin");
    }

    /// Read one framed message. Panics on anything that is not a well-framed
    /// JSON message, so stdout provably carries protocol output only.
    fn read(&mut self) -> Value {
        let mut length = None;
        loop {
            let mut line = String::new();
            let read = self.stdout.read_line(&mut line).expect("read a header");
            assert!(read > 0, "stdout ended mid-session");
            let line = line.trim_end_matches("\r\n");
            if line.is_empty() {
                break;
            }
            let value = line
                .strip_prefix("Content-Length: ")
                .unwrap_or_else(|| panic!("a non-protocol header line on stdout: {line:?}"));
            length = Some(value.parse::<usize>().expect("a numeric length"));
        }
        let mut body = vec![0; length.expect("a Content-Length header")];
        self.stdout.read_exact(&mut body).expect("read a body");
        serde_json::from_slice(&body).expect("a JSON body")
    }

    /// Send request `id` and read until its response arrives.
    fn call(&mut self, id: u64, method: &str, params: Value) -> Value {
        self.send(&request(id, method, params));
        loop {
            let message = self.read();
            if message["id"] == id && message.get("method").is_none() {
                return message;
            }
        }
    }

    /// Send a notification and read the `publishDiagnostics` for `uri` it
    /// causes.
    fn notify_and_publish(&mut self, method: &str, params: Value, uri: &str) -> Value {
        self.send(&notification(method, params));
        loop {
            let message = self.read();
            if message["method"] == "textDocument/publishDiagnostics"
                && message["params"]["uri"] == uri
            {
                return message["params"]["diagnostics"].clone();
            }
        }
    }

    /// Close stdin and wait for the process, returning its exit status and
    /// asserting nothing more was written.
    fn finish(mut self) -> std::process::ExitStatus {
        drop(self.stdin.take());
        let mut rest = Vec::new();
        self.stdout.read_to_end(&mut rest).expect("drain stdout");
        assert!(
            rest.is_empty(),
            "nothing after exit: {:?}",
            String::from_utf8_lossy(&rest)
        );
        self.child.wait().expect("the process completes")
    }
}

fn request(id: u64, method: &str, params: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params })
}

fn notification(method: &str, params: Value) -> Value {
    json!({ "jsonrpc": "2.0", "method": method, "params": params })
}

/// The zero-based LSP position of the first `needle` in `text` (ASCII source).
fn position_of(text: &str, needle: &str) -> Value {
    let byte = text.find(needle).expect("needle present in source");
    let before = &text[..byte];
    let line = before.matches('\n').count();
    let character = byte - before.rfind('\n').map_or(0, |i| i + 1);
    json!({ "line": line, "character": character })
}

/// The byte offset of an LSP position in ASCII `text`.
fn offset_of(text: &str, position: &Value) -> usize {
    let line = position["line"].as_u64().expect("a line") as usize;
    let character = position["character"].as_u64().expect("a character") as usize;
    let line_start: usize = text.split_inclusive('\n').take(line).map(str::len).sum();
    line_start + character
}

/// A program with one O0004 error (assigning to a `let`) and a call to jump
/// from.
const PROGRAM: &str = "\
fn helper() -> Int {
    1
}

fn main() -> Int {
    let x = 12;
    x = 13;
    x + helper()
}
";

const URI: &str = "file:///work/main.tuo";

#[test]
fn an_editor_session_from_open_to_applied_quick_fix() {
    let doc = json!({ "uri": URI });
    let mut session = Session::start();

    let initialized = session.call(1, "initialize", json!({ "capabilities": {} }));
    let capabilities = &initialized["result"]["capabilities"];
    assert_eq!(capabilities["textDocumentSync"], 1);
    assert_eq!(capabilities["hoverProvider"], true);
    assert_eq!(capabilities["definitionProvider"], true);
    assert_eq!(
        capabilities["codeActionProvider"],
        json!({ "codeActionKinds": ["quickfix"] })
    );
    session.send(&notification("initialized", json!({})));

    let diagnostics = session.notify_and_publish(
        "textDocument/didOpen",
        json!({ "textDocument": { "uri": URI, "languageId": "tuo", "version": 1, "text": PROGRAM } }),
        URI,
    );
    let o0004 = diagnostics
        .as_array()
        .expect("a diagnostic list")
        .iter()
        .find(|d| d["code"] == "O0004")
        .unwrap_or_else(|| panic!("an O0004 diagnostic: {diagnostics}"))
        .clone();

    let hover = session.call(
        2,
        "textDocument/hover",
        json!({ "textDocument": doc, "position": position_of(PROGRAM, "helper") }),
    );
    assert!(
        hover["result"]["contents"]
            .as_str()
            .is_some_and(|c| !c.is_empty()),
        "hover has contents: {hover}"
    );

    let definition = session.call(
        3,
        "textDocument/definition",
        json!({ "textDocument": doc, "position": position_of(PROGRAM, "helper()") }),
    );
    assert_eq!(definition["result"]["uri"], URI);
    assert_eq!(
        definition["result"]["range"]["start"],
        position_of(PROGRAM, "helper"),
        "definition lands on helper's declaration"
    );

    let actions = session.call(
        4,
        "textDocument/codeAction",
        json!({ "textDocument": doc, "range": o0004["range"], "context": { "diagnostics": [o0004] } }),
    );
    let action = actions["result"]
        .as_array()
        .expect("a code-action list")
        .iter()
        .find(|a| a["kind"] == "quickfix")
        .unwrap_or_else(|| panic!("a quickfix: {actions}"))
        .clone();
    let change = &action["edit"]["documentChanges"][0];
    assert_eq!(change["textDocument"]["uri"], URI);
    let edit = &change["edits"][0];
    assert_eq!(edit["newText"], "var");

    let start = offset_of(PROGRAM, &edit["range"]["start"]);
    let end = offset_of(PROGRAM, &edit["range"]["end"]);
    let fixed = format!("{}var{}", &PROGRAM[..start], &PROGRAM[end..]);
    assert!(
        fixed.contains("var x = 12;"),
        "the fix makes x mutable: {fixed}"
    );
    let diagnostics = session.notify_and_publish(
        "textDocument/didChange",
        json!({
            "textDocument": { "uri": URI, "version": 2 },
            "contentChanges": [{ "text": fixed }],
        }),
        URI,
    );
    assert_eq!(
        diagnostics,
        json!([]),
        "the applied fix clears every diagnostic"
    );

    let shutdown = session.call(5, "shutdown", Value::Null);
    assert!(shutdown.get("result").is_some() && shutdown["result"].is_null());
    session.send(&notification("exit", Value::Null));
    let status = session.finish();
    assert!(
        status.success(),
        "exit after shutdown is status 0: {status:?}"
    );
}

#[test]
fn lsp_requires_stdio() {
    let output = Command::new(env!("CARGO_BIN_EXE_tuo"))
        .arg("lsp")
        .output()
        .expect("the tuo binary runs");
    assert!(!output.status.success(), "`tuo lsp` without --stdio fails");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("--stdio"),
        "clap names the missing flag: {stderr}"
    );
}
