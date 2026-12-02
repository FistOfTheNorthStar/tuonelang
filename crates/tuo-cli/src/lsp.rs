//! The `tuo lsp --stdio` transport: the language server over the process's
//! standard streams.
//!
//! This module only wires stdin and stdout to [`tuo_lsp::server::serve`]; the
//! JSON-RPC loop, the lifecycle, and every feature live in `tuo-lsp`, which is
//! directly testable over in-memory streams.
//!
//! **stdout carries only framed protocol messages.** The server writes nothing
//! else to it, and any log text goes to stderr under `--log`.

use std::io;
use std::process::ExitCode;

use crate::output::OutputMode;

/// Serve the language server over stdio until `exit` or EOF. The exit status
/// is success only after a `shutdown`, as LSP prescribes.
pub(crate) fn run(mode: OutputMode) -> ExitCode {
    let status = tuo_lsp::server::serve(io::stdin().lock(), io::stdout().lock());
    if status != 0 {
        mode.log("lsp: session ended without a shutdown request");
    }
    ExitCode::from(status)
}
