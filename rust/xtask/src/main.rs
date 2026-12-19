#![allow(clippy::disallowed_methods)] // security-allow: build tool run by developers, not part of the app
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
    // M2: universal (arm64 + x86_64) static lib, joined with lipo.
    for t in ["aarch64-apple-darwin", "x86_64-apple-darwin"] {
        run(Command::new("cargo").args(["build", "-p", "devdock-ffi", "--release", "--target", t]));
    }
    let gen_dir = "target/apple/gen";
    let _ = fs::remove_dir_all("target/apple");
    fs::create_dir_all("target/apple/universal").unwrap();
    let lib = "target/apple/universal/libdevdock_ffi.a";
    run(Command::new("lipo").args(["-create", "target/aarch64-apple-darwin/release/libdevdock_ffi.a",
        "target/x86_64-apple-darwin/release/libdevdock_ffi.a", "-output", lib]));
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
    let swift_args = ["build", "-c", "release", "--arch", "arm64", "--arch", "x86_64", "--product", "DevDockApp", "--package-path", "../swift"];
    run(Command::new("swift").args(swift_args));
    let bin_dir = Command::new("swift").args(swift_args).arg("--show-bin-path").output().expect("swift");
    let bin = format!("{}/DevDockApp", String::from_utf8_lossy(&bin_dir.stdout).trim());
    let app = "target/apple/DevDock.app";
    let _ = fs::remove_dir_all(app);
    fs::create_dir_all(format!("{app}/Contents/MacOS")).unwrap();
    fs::copy(&bin, format!("{app}/Contents/MacOS/DevDock")).unwrap();
    fs::create_dir_all(format!("{app}/Contents/Resources")).unwrap();
    make_icon(&format!("{app}/Contents/Resources/DevDock.icns"));
    fs::write(format!("{app}/Contents/Info.plist"), r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleExecutable</key><string>DevDock</string>
  <key>CFBundleIdentifier</key><string>dev.devdock.DevDock</string>
  <key>CFBundleName</key><string>DevDock</string>
  <key>CFBundleIconFile</key><string>DevDock</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>0.2.0</string>
  <key>CFBundleVersion</key><string>1</string>
  <key>LSMinimumSystemVersion</key><string>14.0</string>
  <key>NSPrincipalClass</key><string>NSApplication</string>
  <key>CFBundleDocumentTypes</key><array>
    <dict><key>CFBundleTypeName</key><string>Compose project folder</string><key>CFBundleTypeRole</key><string>Viewer</string>
      <key>LSHandlerRank</key><string>Alternate</string><key>LSItemContentTypes</key><array><string>public.folder</string></array></dict>
    <dict><key>CFBundleTypeName</key><string>Compose file</string><key>CFBundleTypeRole</key><string>Viewer</string>
      <key>LSHandlerRank</key><string>Alternate</string><key>LSItemContentTypes</key><array><string>public.yaml</string></array></dict>
  </array>
  <key>NSHighResolutionCapable</key><true/>
</dict></plist>
"#).unwrap();
    run(Command::new("codesign").args(["--force", "--sign", "-", app]));
    println!("ok: {app}");
}

/// Renders the app icon from assets/icon.swift (AppKit drawing) into an .icns via iconutil.
fn make_icon(out: &str) {
    let set = "target/apple/DevDock.iconset";
    let _ = fs::remove_dir_all(set);
    fs::create_dir_all(set).unwrap();
    run(Command::new("swift").args(["../assets/icon.swift", set]));
    run(Command::new("iconutil").args(["-c", "icns", set, "-o", out]));
}
