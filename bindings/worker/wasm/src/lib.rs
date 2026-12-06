//! WebAssembly binding for the Cloudflare Worker trial: the same single entry
//! point the Node binding uses (`xle_agent::call_json`), nothing else.

use std::cell::RefCell;
use wasm_bindgen::prelude::*;

thread_local! {
    static LAST_PANIC: RefCell<String> = const { RefCell::new(String::new()) };
}

/// A panic aborts (traps) on wasm32. Keep its message so the host can report
/// it to the caller; it is returned in the tool error, never logged.
#[wasm_bindgen(start)]
pub fn start() {
    std::panic::set_hook(Box::new(|info| {
        let msg = info.to_string();
        LAST_PANIC.with(|p| *p.borrow_mut() = msg);
    }));
}

/// The message of the panic that trapped the last call ("" if none).
#[wasm_bindgen]
pub fn last_panic() -> String {
    LAST_PANIC.with(|p| p.borrow().clone())
}

#[wasm_bindgen(getter_with_clone)]
pub struct AgentResult {
    /// JSON-encoded result.
    pub json: String,
    /// Compact text / markdown rendering.
    pub text: String,
    /// New file bytes, when the op produces a file.
    pub bytes: Option<Vec<u8>>,
}

/// `op`, the input files concatenated, their lengths, and the args as JSON.
#[wasm_bindgen]
pub fn agent_call(op: &str, data: &[u8], lens: &[u32], args: &str) -> Result<AgentResult, JsError> {
    let mut inputs = Vec::with_capacity(lens.len());
    let mut at = 0usize;
    for &n in lens {
        let n = n as usize;
        if at + n > data.len() {
            return Err(JsError::new("input lengths exceed data"));
        }
        inputs.push(&data[at..at + n]);
        at += n;
    }
    let r = xle_agent::call_json(op, &inputs, args).map_err(|e| JsError::new(&e.0))?;
    Ok(AgentResult { json: r.json.to_string(), text: r.text, bytes: r.bytes })
}
