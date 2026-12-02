//! The JSON-RPC 2.0 transport: a language server over any byte stream.
//!
//! [`serve`] reads `Content-Length`-framed JSON-RPC messages from a reader,
//! answers them from one long-lived [`Analysis`], and writes framed responses
//! and notifications to a writer. It is generic over [`BufRead`] and [`Write`],
//! so `tuo lsp --stdio` wires it to the process's standard streams and the tests
//! drive it over in-memory buffers.
//!
//! The transport is only marshalling: it turns JSON params into [`wire`] values,
//! calls the matching [`Analysis`] method, and serializes the answer. It does no
//! span or position arithmetic (that is [`crate::convert`]'s) and reimplements
//! no compiler stage. Requests are answered one at a time, in the order they
//! arrive.
//!
//! # Lifecycle
//!
//! Before `initialize`, every other request is refused with
//! `ServerNotInitialized` and notifications are dropped. After `shutdown`,
//! every request is refused with `InvalidRequest` and only `exit` is honoured.
//! `exit` (or the end of input) ends the loop with status `0` if `shutdown` was
//! received and `1` otherwise.
//!
//! # Extensions
//!
//! Two requests outside LSP, advertised under `experimental`, expose the
//! colocated-spec navigation: `tuonelang/specsForFunction` and
//! `tuonelang/targetOfSpec`, both taking `TextDocumentPositionParams`.

use std::io::{BufRead, Write};

use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::Analysis;
use crate::wire::{self, Position, Range};

/// The largest `Content-Length` the server accepts: 64 MiB. A larger message
/// ends the session, since its body cannot be skipped safely.
pub const MAX_CONTENT_LENGTH: usize = 64 * 1024 * 1024;

/// JSON-RPC: the body is not valid JSON, or a header block has no
/// `Content-Length`.
const PARSE_ERROR: i64 = -32700;
/// JSON-RPC: the message is not a valid request, or arrives after `shutdown`.
const INVALID_REQUEST: i64 = -32600;
/// JSON-RPC: the method is unknown.
const METHOD_NOT_FOUND: i64 = -32601;
/// JSON-RPC: the params do not deserialize.
const INVALID_PARAMS: i64 = -32602;
/// LSP: a request other than `initialize` arrived before `initialize`.
const SERVER_NOT_INITIALIZED: i64 = -32002;

/// LSP `TextDocumentSyncKind.Full`: every change carries the whole text.
const TEXT_DOCUMENT_SYNC_FULL: u8 = 1;

/// Serve the language server protocol: read framed messages from `reader` until
/// `exit` or the end of input, answering on `writer`. Returns the process exit
/// status — `0` after a `shutdown`, `1` otherwise (including when a write
/// fails or a message exceeds [`MAX_CONTENT_LENGTH`]).
pub fn serve<R: BufRead, W: Write>(reader: R, writer: W) -> u8 {
    Server {
        reader,
        writer,
        analysis: Analysis::new(),
        state: State::Uninitialized,
    }
    .run()
}

/// The capabilities `initialize` advertises: exactly the features
/// [`Analysis`] implements.
#[must_use]
pub fn capabilities() -> Value {
    json!({
        "textDocumentSync": TEXT_DOCUMENT_SYNC_FULL,
        "hoverProvider": true,
        "definitionProvider": true,
        "referencesProvider": true,
        "renameProvider": true,
        "documentSymbolProvider": true,
        "completionProvider": {},
        "signatureHelpProvider": { "triggerCharacters": ["(", ","] },
        "semanticTokensProvider": {
            "legend": {
                "tokenTypes": wire::SEMANTIC_TOKEN_TYPES,
                "tokenModifiers": [],
            },
            "full": true,
        },
        "codeActionProvider": { "codeActionKinds": ["quickfix"] },
        "experimental": {
            "tuonelang/specsForFunction": true,
            "tuonelang/targetOfSpec": true,
        },
    })
}

/// Where the session is in the LSP lifecycle.
#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    /// No `initialize` yet.
    Uninitialized,
    /// Initialized and serving.
    Running,
    /// `shutdown` received; waiting for `exit`.
    ShutDown,
}

/// What reading one framed message produced.
enum Frame {
    /// A complete body.
    Body(Vec<u8>),
    /// A header block without a parseable `Content-Length`.
    MissingLength,
    /// A `Content-Length` above [`MAX_CONTENT_LENGTH`].
    TooLong,
    /// The input ended (or failed).
    Eof,
}

/// What handling one message decided about the loop.
enum Flow {
    /// Keep serving.
    Continue,
    /// End the loop with this status.
    Exit(u8),
}

/// One server session: the streams, the analysis host, and the lifecycle state.
struct Server<R, W> {
    reader: R,
    writer: W,
    analysis: Analysis,
    state: State,
}

impl<R: BufRead, W: Write> Server<R, W> {
    /// Run the loop until `exit`, the end of input, or a fatal framing error.
    fn run(mut self) -> u8 {
        loop {
            let flow = match self.read_frame() {
                Frame::Eof => return self.exit_status(),
                Frame::MissingLength => self.reply_error(
                    Value::Null,
                    PARSE_ERROR,
                    "header block has no valid Content-Length",
                ),
                Frame::TooLong => {
                    let message = format!("Content-Length exceeds {MAX_CONTENT_LENGTH} bytes");
                    let _ = self.reply_error(Value::Null, INVALID_REQUEST, &message);
                    return 1;
                }
                Frame::Body(body) => self.handle_body(&body),
            };
            if let Flow::Exit(status) = flow {
                return status;
            }
        }
    }

    /// The status the loop ends with on `exit` or end of input.
    fn exit_status(&self) -> u8 {
        if self.state == State::ShutDown { 0 } else { 1 }
    }

    // ------------------------------------------------------------------
    // Framing.
    // ------------------------------------------------------------------

    /// Read one header block and, if it names a valid length, its body.
    fn read_frame(&mut self) -> Frame {
        let mut length: Option<usize> = None;
        let mut malformed = false;
        let mut seen_header = false;
        loop {
            let mut line = Vec::new();
            match self.reader.read_until(b'\n', &mut line) {
                Ok(0) | Err(_) => return Frame::Eof,
                Ok(_) => {}
            }
            let line = String::from_utf8_lossy(&line);
            let line = line.trim_end_matches(['\r', '\n']);
            if line.is_empty() {
                if !seen_header {
                    // Stray blank lines between messages carry nothing.
                    continue;
                }
                break;
            }
            seen_header = true;
            let Some((name, value)) = line.split_once(':') else {
                continue;
            };
            if name.trim().eq_ignore_ascii_case("content-length") {
                match value.trim().parse::<usize>() {
                    Ok(n) => length = Some(n),
                    Err(_) => malformed = true,
                }
            }
        }
        let length = match length {
            Some(n) if !malformed => n,
            _ => return Frame::MissingLength,
        };
        if length > MAX_CONTENT_LENGTH {
            return Frame::TooLong;
        }
        let mut body = vec![0; length];
        match self.reader.read_exact(&mut body) {
            Ok(()) => Frame::Body(body),
            Err(_) => Frame::Eof,
        }
    }

    /// Write one framed message. A failed write ends the session.
    fn send(&mut self, message: &Value) -> Flow {
        let body = message.to_string();
        let written = write!(self.writer, "Content-Length: {}\r\n\r\n{body}", body.len())
            .and_then(|()| self.writer.flush());
        match written {
            Ok(()) => Flow::Continue,
            Err(_) => Flow::Exit(1),
        }
    }

    /// Answer request `id` with `result`.
    fn reply(&mut self, id: Value, result: Value) -> Flow {
        self.send(&json!({ "jsonrpc": "2.0", "id": id, "result": result }))
    }

    /// Answer request `id` with an error.
    fn reply_error(&mut self, id: Value, code: i64, message: &str) -> Flow {
        self.send(&json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": { "code": code, "message": message },
        }))
    }

    /// Send a notification from the server.
    fn notify(&mut self, method: &str, params: Value) -> Flow {
        self.send(&json!({ "jsonrpc": "2.0", "method": method, "params": params }))
    }

    // ------------------------------------------------------------------
    // Dispatch.
    // ------------------------------------------------------------------

    /// Decode one body as a JSON-RPC message and handle it.
    fn handle_body(&mut self, body: &[u8]) -> Flow {
        let Ok(message) = serde_json::from_slice::<Value>(body) else {
            return self.reply_error(Value::Null, PARSE_ERROR, "body is not valid JSON");
        };
        let Some(object) = message.as_object() else {
            return self.reply_error(Value::Null, INVALID_REQUEST, "not a JSON-RPC 2.0 message");
        };
        let id = object.get("id").cloned();
        let valid_id = id
            .as_ref()
            .is_none_or(|id| id.is_number() || id.is_string());
        let method = object.get("method").and_then(Value::as_str);
        if object.get("jsonrpc").and_then(Value::as_str) != Some("2.0") || !valid_id {
            let id = if valid_id { id } else { None };
            return self.reply_error(
                id.unwrap_or(Value::Null),
                INVALID_REQUEST,
                "not a JSON-RPC 2.0 message",
            );
        }
        let Some(method) = method else {
            // A response to a request the server never sends: nothing to do.
            if id.is_some() && (object.contains_key("result") || object.contains_key("error")) {
                return Flow::Continue;
            }
            return self.reply_error(
                id.unwrap_or(Value::Null),
                INVALID_REQUEST,
                "not a JSON-RPC 2.0 message",
            );
        };
        let params = object.get("params").cloned().unwrap_or(Value::Null);
        match id {
            Some(id) => self.handle_request(id, method, params),
            None => self.handle_notification(method, params),
        }
    }

    /// Handle a request in the current lifecycle state.
    fn handle_request(&mut self, id: Value, method: &str, params: Value) -> Flow {
        match self.state {
            State::Uninitialized => {
                if method != "initialize" {
                    return self.reply_error(id, SERVER_NOT_INITIALIZED, "server not initialized");
                }
                self.state = State::Running;
                let result = json!({
                    "capabilities": capabilities(),
                    "serverInfo": { "name": "tuo-lsp", "version": env!("CARGO_PKG_VERSION") },
                });
                self.reply(id, result)
            }
            State::ShutDown => self.reply_error(
                id,
                INVALID_REQUEST,
                "server is shut down; only exit remains",
            ),
            State::Running => match self.answer(method, params) {
                Ok(result) => self.reply(id, result),
                Err((code, message)) => self.reply_error(id, code, &message),
            },
        }
    }

    /// Answer a request on an initialized server.
    fn answer(&mut self, method: &str, params: Value) -> Result<Value, (i64, String)> {
        let analysis = &self.analysis;
        let result = match method {
            "initialize" => {
                return Err((
                    INVALID_REQUEST,
                    "initialize was already received".to_owned(),
                ));
            }
            "shutdown" => {
                self.state = State::ShutDown;
                Value::Null
            }
            "textDocument/hover" => {
                let p: TextDocumentPositionParams = decode(params)?;
                to_json(&analysis.hover(&p.text_document.uri, p.position))
            }
            "textDocument/definition" => {
                let p: TextDocumentPositionParams = decode(params)?;
                to_json(&analysis.goto_definition(&p.text_document.uri, p.position))
            }
            "textDocument/references" => {
                let p: ReferenceParams = decode(params)?;
                to_json(&analysis.references(
                    &p.text_document.uri,
                    p.position,
                    p.context.include_declaration,
                ))
            }
            "textDocument/rename" => {
                let p: RenameParams = decode(params)?;
                to_json(&analysis.rename(&p.text_document.uri, p.position, &p.new_name))
            }
            "textDocument/documentSymbol" => {
                let p: TextDocumentParams = decode(params)?;
                to_json(&analysis.document_symbols(&p.text_document.uri))
            }
            "textDocument/completion" => {
                let p: TextDocumentPositionParams = decode(params)?;
                to_json(&analysis.completion(&p.text_document.uri, p.position))
            }
            "textDocument/signatureHelp" => {
                let p: TextDocumentPositionParams = decode(params)?;
                to_json(&analysis.signature_help(&p.text_document.uri, p.position))
            }
            "textDocument/semanticTokens/full" => {
                let p: TextDocumentParams = decode(params)?;
                to_json(&analysis.semantic_tokens(&p.text_document.uri))
            }
            "textDocument/codeAction" => {
                let p: CodeActionParams = decode(params)?;
                to_json(&analysis.code_actions(&p.text_document.uri, p.range))
            }
            "tuonelang/specsForFunction" => {
                let p: TextDocumentPositionParams = decode(params)?;
                to_json(&analysis.specs_for_function(&p.text_document.uri, p.position))
            }
            "tuonelang/targetOfSpec" => {
                let p: TextDocumentPositionParams = decode(params)?;
                to_json(&analysis.target_of_spec(&p.text_document.uri, p.position))
            }
            other => return Err((METHOD_NOT_FOUND, format!("unknown method `{other}`"))),
        };
        Ok(result)
    }

    /// Handle a notification in the current lifecycle state. Notifications get
    /// no answer, so ones whose params do not decode are dropped.
    fn handle_notification(&mut self, method: &str, params: Value) -> Flow {
        if method == "exit" {
            return Flow::Exit(self.exit_status());
        }
        if self.state != State::Running {
            return Flow::Continue;
        }
        match method {
            "textDocument/didOpen" => {
                let Ok(p) = serde_json::from_value::<DidOpenParams>(params) else {
                    return Flow::Continue;
                };
                self.analysis
                    .set_document(&p.text_document.uri, &p.text_document.text);
                self.publish_open_documents()
            }
            "textDocument/didChange" => {
                let Ok(p) = serde_json::from_value::<DidChangeParams>(params) else {
                    return Flow::Continue;
                };
                let Some(change) = p.content_changes.last() else {
                    return Flow::Continue;
                };
                self.analysis
                    .set_document(&p.text_document.uri, &change.text);
                self.publish_open_documents()
            }
            "textDocument/didClose" => {
                let Ok(p) = serde_json::from_value::<TextDocumentParams>(params) else {
                    return Flow::Continue;
                };
                self.analysis.close_document(&p.text_document.uri);
                let cleared = json!({ "uri": p.text_document.uri, "diagnostics": [] });
                if let Flow::Exit(status) = self.notify("textDocument/publishDiagnostics", cleared)
                {
                    return Flow::Exit(status);
                }
                self.publish_open_documents()
            }
            // `initialized`, `$/…`, and every other notification are ignored.
            _ => Flow::Continue,
        }
    }

    /// Publish the diagnostics of every open document (never a library file).
    fn publish_open_documents(&mut self) -> Flow {
        let uris: Vec<String> = self.analysis.documents().map(str::to_owned).collect();
        for uri in uris {
            let diagnostics = to_json(&self.analysis.diagnostics(&uri));
            let params = json!({ "uri": uri, "diagnostics": diagnostics });
            if let Flow::Exit(status) = self.notify("textDocument/publishDiagnostics", params) {
                return Flow::Exit(status);
            }
        }
        Flow::Continue
    }
}

/// Deserialize request params, mapping failure to `InvalidParams`.
fn decode<T: DeserializeOwned>(params: Value) -> Result<T, (i64, String)> {
    serde_json::from_value(params).map_err(|error| (INVALID_PARAMS, error.to_string()))
}

/// Serialize a wire value. The wire types are plain data, so this cannot fail;
/// `null` stands in if it somehow did.
fn to_json<T: serde::Serialize>(value: &T) -> Value {
    serde_json::to_value(value).unwrap_or(Value::Null)
}

// ----------------------------------------------------------------------
// Request and notification params (the subset of each LSP shape the server
// reads; unknown fields are ignored).
// ----------------------------------------------------------------------

/// LSP `TextDocumentIdentifier`.
#[derive(Deserialize)]
struct TextDocumentIdentifier {
    uri: String,
}

/// Params naming only a document (`documentSymbol`, `semanticTokens/full`,
/// `didClose`).
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TextDocumentParams {
    text_document: TextDocumentIdentifier,
}

/// LSP `TextDocumentPositionParams`.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TextDocumentPositionParams {
    text_document: TextDocumentIdentifier,
    position: Position,
}

/// LSP `ReferenceContext`.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReferenceContext {
    include_declaration: bool,
}

/// LSP `ReferenceParams`.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReferenceParams {
    text_document: TextDocumentIdentifier,
    position: Position,
    context: ReferenceContext,
}

/// LSP `RenameParams`.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RenameParams {
    text_document: TextDocumentIdentifier,
    position: Position,
    new_name: String,
}

/// LSP `CodeActionParams` (the `context` is not read).
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CodeActionParams {
    text_document: TextDocumentIdentifier,
    range: Range,
}

/// LSP `TextDocumentItem` (language id and version are not read).
#[derive(Deserialize)]
struct TextDocumentItem {
    uri: String,
    text: String,
}

/// LSP `DidOpenTextDocumentParams`.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DidOpenParams {
    text_document: TextDocumentItem,
}

/// One full-text change (the server advertises full sync only).
#[derive(Deserialize)]
struct ContentChange {
    text: String,
}

/// LSP `DidChangeTextDocumentParams`.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DidChangeParams {
    text_document: TextDocumentIdentifier,
    content_changes: Vec<ContentChange>,
}
