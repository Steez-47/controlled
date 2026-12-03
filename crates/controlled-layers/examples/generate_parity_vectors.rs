//! Deterministically regenerates `docs/parity-vectors.json` from `controlled-math`.

use std::path::PathBuf;

use controlled_layers::build_parity_vectors;

fn main() {
    let vectors = build_parity_vectors();
    let json = serde_json::to_string_pretty(&vectors).expect("serialize parity vectors");
    let out_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("docs")
        .join("parity-vectors.json");

    std::fs::write(&out_path, format!("{json}\n"))
        .unwrap_or_else(|e| panic!("failed to write {}: {e}", out_path.display()));
    println!("Wrote {} parity vectors to {}", vectors.len(), out_path.display());
}
