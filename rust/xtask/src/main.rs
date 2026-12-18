//! `cargo xtask check-throwing`: rejects non-throwing `#[uniffi::export]` fns.
//! `cargo xtask apple`: static lib, UniFFI Swift bindings, xcframework (macOS + Xcode).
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

fn run(cmd: &mut Command) {
    eprintln!("+ {cmd:?}");
    if !cmd.status().expect("spawn").success() { exit(1) }
}

/// S2: static lib -> UniFFI Swift bindings -> xcframework. Run from rust/ on macOS with Xcode.
fn apple() {
    let lib = "target/aarch64-apple-darwin/release/libdevdock_ffi.a";
    run(Command::new("cargo").args(["build", "-p", "devdock-ffi", "--release", "--target", "aarch64-apple-darwin"]));
    let gen_dir = "target/apple/gen";
    let _ = fs::remove_dir_all("target/apple");
    run(Command::new("cargo").args(["run", "-q", "-p", "devdock-ffi", "--features", "bindgen", "--bin", "uniffi-bindgen", "--",
        "generate", "--library", lib, "--language", "swift", "--out-dir", gen_dir]));
    let hdrs = "target/apple/headers";
    fs::create_dir_all(hdrs).unwrap();
    fs::copy(format!("{gen_dir}/devdock_ffiFFI.h"), format!("{hdrs}/devdock_ffiFFI.h")).unwrap();
    fs::copy(format!("{gen_dir}/devdock_ffiFFI.modulemap"), format!("{hdrs}/module.modulemap")).unwrap();
    run(Command::new("xcodebuild").args(["-create-xcframework", "-library", lib, "-headers", hdrs,
        "-output", "target/apple/DevDockRust.xcframework"]));
    let dst = "../swift/Sources/DevDockFFI";
    fs::create_dir_all(dst).unwrap();
    fs::copy(format!("{gen_dir}/devdock_ffi.swift"), format!("{dst}/devdock_ffi.swift")).unwrap();
    println!("ok: target/apple/DevDockRust.xcframework, {dst}/devdock_ffi.swift");
}
