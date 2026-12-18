//! `cargo xtask check-throwing`: rejects non-throwing `#[uniffi::export]` fns.
//! `cargo xtask apple`: static lib, UniFFI Swift bindings, xcframework (macOS + Xcode).
use std::{fs, process::{Command, exit}};

fn main() {
    match std::env::args().nth(1).as_deref() {
        Some("check-throwing") => check_throwing(),
        Some("apple") => apple(),
        Some("app") => { apple(); app() }
        _ => { eprintln!("usage: cargo xtask <apple|app|check-throwing>"); exit(2) }
    }
}

/// Parses lib.rs with syn: every `pub fn` in an `#[uniffi::export]` impl, and every
/// exported free fn, must return `Result<..>`. Constructors are exempt.
fn check_throwing() {
    let src = fs::read_to_string("crates/devdock-ffi/src/lib.rs").expect("run from rust/");
    let file = syn::parse_file(&src).expect("parse lib.rs");
    let is_export = |attrs: &[syn::Attribute]| attrs.iter().any(|a| {
        let p = a.path(); p.segments.len() == 2 && p.segments[0].ident == "uniffi" && p.segments[1].ident == "export"
    });
    let is_ctor = |attrs: &[syn::Attribute]| attrs.iter().any(|a| a.path().segments.last().is_some_and(|s| s.ident == "constructor"));
    let returns_result = |sig: &syn::Signature| match &sig.output {
        syn::ReturnType::Type(_, t) => matches!(&**t, syn::Type::Path(p) if p.path.segments.last().is_some_and(|s| s.ident == "Result")),
        syn::ReturnType::Default => false,
    };
    let mut bad = vec![];
    let mut stack: Vec<&syn::Item> = file.items.iter().collect();
    while let Some(item) = stack.pop() {
        match item {
            syn::Item::Impl(i) if is_export(&i.attrs) => for it in &i.items {
                if let syn::ImplItem::Fn(f) = it {
                    if matches!(f.vis, syn::Visibility::Public(_)) && !is_ctor(&f.attrs) && !returns_result(&f.sig) {
                        bad.push(f.sig.ident.to_string());
                    }
                }
            },
            syn::Item::Fn(f) if is_export(&f.attrs) && !returns_result(&f.sig) => bad.push(f.sig.ident.to_string()),
            syn::Item::Mod(m) => if let Some((_, items)) = &m.content { stack.extend(items.iter()) },
            _ => {}
        }
    }
    if bad.is_empty() { println!("ok: all exports throw"); } else { for b in bad { eprintln!("non-throwing export: {b}"); } exit(1) }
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

/// M1: `cargo xtask app` builds the SwiftPM executable in release and wraps it in
/// target/apple/DevDock.app (Info.plist, ad-hoc signature). Not notarized.
fn app() {
    run(Command::new("swift").args(["build", "-c", "release", "--product", "DevDockApp", "--package-path", "../swift"]));
    let app = "target/apple/DevDock.app";
    let _ = fs::remove_dir_all(app);
    fs::create_dir_all(format!("{app}/Contents/MacOS")).unwrap();
    fs::copy("../swift/.build/release/DevDockApp", format!("{app}/Contents/MacOS/DevDock")).unwrap();
    fs::write(format!("{app}/Contents/Info.plist"), r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleExecutable</key><string>DevDock</string>
  <key>CFBundleIdentifier</key><string>dev.devdock.DevDock</string>
  <key>CFBundleName</key><string>DevDock</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>0.1.0</string>
  <key>CFBundleVersion</key><string>1</string>
  <key>LSMinimumSystemVersion</key><string>14.0</string>
  <key>NSPrincipalClass</key><string>NSApplication</string>
  <key>NSHighResolutionCapable</key><true/>
</dict></plist>
"#).unwrap();
    run(Command::new("codesign").args(["--force", "--sign", "-", app]));
    println!("ok: {app}");
}
