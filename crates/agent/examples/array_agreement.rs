//! Measure the array evaluator against Excel's saved values on real files:
//!   cargo run --release -p xle-agent --example array_agreement -- FILE.xlsx...
//! Prints one JSON line per file with the cells it computed, agreed on, disagreed on and declined.
fn main() {
    for p in std::env::args().skip(1) {
        let Ok(b) = std::fs::read(&p) else { continue };
        let r = std::panic::catch_unwind(|| xle_agent::calc::array_agreement(&b));
        let v = match r {
            Ok(Ok(v)) => v,
            Ok(Err(e)) => serde_json::json!({"error": e.to_string()}),
            Err(_) => serde_json::json!({"error": "panic"}),
        };
        println!("{}", serde_json::json!({"file": p, "cells": v}));
    }
}
