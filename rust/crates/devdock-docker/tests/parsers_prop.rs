//! DD-082: property tests for every parser that reads outside input (lsof, git, compose config,
//! log streams). Each must accept arbitrary input without panicking, and keep its invariants.
//! The fixed corpus in tests/corpus/<parser>/ is replayed on every run (regressions stay fixed).
use devdock_docker::{detect, engine, ports, workspace};
use proptest::prelude::*;
use std::{fs, path::Path};

fn corpus(name: &str) -> Vec<Vec<u8>> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/corpus").join(name);
    let mut v: Vec<_> = fs::read_dir(&dir).unwrap_or_else(|_| panic!("missing corpus {}", dir.display()))
        .flatten().map(|e| fs::read(e.path()).unwrap()).collect();
    assert!(!v.is_empty());
    v.sort();
    v
}

fn lossy(b: &[u8]) -> String { String::from_utf8_lossy(b).into_owned() }

#[test]
fn corpus_replays() {
    for b in corpus("lsof") { ports::parse_lsof(&lossy(&b)); }
    for b in corpus("git_status") { workspace::parse_status(&lossy(&b)); }
    for b in corpus("compose_config") { let _ = detect::parse_config(&b); }
    for b in corpus("timestamps") {
        let s = lossy(&b);
        for l in s.lines() { let _ = engine::rfc3339_to_unix(l); engine::split_timestamp(l); }
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 2000, ..ProptestConfig::default() })]

    #[test]
    fn lsof_never_panics(s in "(?s).{0,400}", lines in prop::collection::vec("[pcnPLf][ -~]{0,30}", 0..30)) {
        ports::parse_lsof(&s);
        let l = ports::parse_lsof(&lines.join("\n"));
        for x in l { prop_assert!(x.port > 0); }
    }

    #[test]
    fn git_status_never_panics(s in "(?s).{0,400}", lines in prop::collection::vec("(# branch\\.[a-z]{1,8} |[12u?!] )[ -~]{0,40}", 0..20)) {
        workspace::parse_status(&s);
        workspace::parse_status(&lines.join("\n"));
    }

    #[test]
    fn compose_config_never_panics(b in prop::collection::vec(any::<u8>(), 0..300), j in "\\{\"name\":\"[a-z]{0,8}\",\"services\":\\{(\"[a-z]{1,5}\":\\{[ -~]{0,30}\\})?\\}\\}") {
        let _ = detect::parse_config(&b);
        let _ = detect::parse_config(j.as_bytes());
    }

    #[test]
    fn timestamp_parsers_never_panic(s in "(?s).{0,60}", n in prop::collection::vec(any::<i64>(), 7)) {
        let _ = engine::rfc3339_to_unix(&s);
        engine::split_timestamp(&s);
        let t = format!("{}-{}-{}T{}:{}:{}.{}Z", n[0], n[1], n[2], n[3], n[4], n[5], n[6].unsigned_abs());
        let _ = engine::rfc3339_to_unix(&t);
    }

    #[test]
    fn rfc3339_is_monotonic(a in 0i64..4_000_000_000, b in 0i64..4_000_000_000, fa in 0u32..1_000_000_000) {
        let f = |s: i64, n: u32| { let d = time_fmt(s); format!("{d}.{n:09}Z") };
        let (x, y) = (engine::rfc3339_to_unix(&f(a, fa)).unwrap(), engine::rfc3339_to_unix(&f(b, 0)).unwrap());
        prop_assert!((x - a as f64 - fa as f64 / 1e9).abs() < 1e-3);
        if a < b { prop_assert!(x < y) } else if a > b { prop_assert!(x > y) }
        prop_assert_eq!(y, b as f64);
    }

    /// Splitting a stream into lines does not depend on how it was chunked.
    #[test]
    fn split_lines_is_chunking_invariant(text in "(?s)[a-z\r\n]{0,200}", cuts in prop::collection::vec(0usize..200, 0..10)) {
        let mut whole = (String::new(), vec![]);
        engine::split_lines(&mut whole.0, &text, &mut whole.1);
        let mut cuts: Vec<usize> = cuts.into_iter().map(|c| c.min(text.len())).collect();
        cuts.sort();
        let mut parts = (String::new(), vec![]);
        let mut prev = 0;
        for c in cuts.into_iter().chain([text.len()]) {
            engine::split_lines(&mut parts.0, &text[prev..c], &mut parts.1);
            prev = c;
        }
        prop_assert_eq!(whole, parts);
    }

    /// Quoting survives any string as one word (checked without a shell: the only quote is closed).
    #[test]
    fn shell_quote_shape(s in "(?s).{0,80}") {
        let q = engine::shell_quote(&s);
        prop_assert!(q.starts_with('\'') && q.ends_with('\''));
        prop_assert_eq!(q[1..q.len() - 1].replace("'\\''", "'"), s);
    }
}

/// Days-from-civil inverse, only for building test timestamps.
fn time_fmt(secs: i64) -> String {
    let (days, rem) = (secs.div_euclid(86400), secs.rem_euclid(86400));
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}", rem / 3600, rem / 60 % 60, rem % 60)
}
