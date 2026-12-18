//! `cargo xtask check-throwing`: rejects non-throwing `#[uniffi::export]` fns.
//! `cargo xtask apple`: S2 stub; xcframework assembly needs macOS.
use std::{fs, process::{Command, exit}};

fn main() {
    match std::env::args().nth(1).as_deref() {
        Some("check-throwing") => check_throwing(),
        Some("apple") => apple(),
        _ => { eprintln!("usage: cargo xtask <apple|check-throwing>"); exit(2) }
    }
}

fn check_throwing() {
    let src = fs::read_to_string("crates/devdock-ffi/src/lib.rs").expect("run from rust/");
    let mut in_export = false; let mut bad = vec![];
    for (i, l) in src.lines().enumerate() {
        let t = l.trim();
        if t.starts_with("#[uniffi::export") { in_export = true; continue; }
        if in_export && t.starts_with("pub ") && t.contains("fn ") && !t.contains("Result<") && !t.contains("fn new(") {
            bad.push((i + 1, t.to_string()));
        }
    }
    if bad.is_empty() { println!("ok: all exports throw"); } else { for b in bad { eprintln!("non-throwing export, line {}: {}", b.0, b.1); } exit(1) }
}

fn apple() {
    let s = Command::new("cargo").args(["build", "-p", "devdock-ffi", "--release", "--target", "aarch64-apple-darwin"]).status().expect("cargo");
    if !s.success() { exit(1) }
    eprintln!("TODO(S2, macOS only): uniffi-bindgen swift + xcodebuild -create-xcframework");
}
