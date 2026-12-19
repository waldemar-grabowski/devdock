//! Project detector (DD-016): which files make up a compose project and what they define.
//! Compose itself resolves everything (`include`, overrides, interpolation, `.env`) through
//! `compose config`; this module picks the files the way the CLI does and reads the result.
use crate::engine::{COMPOSE_FILE_NAMES, ComposeFile, EngineError, compose_cli, resolve_compose_file};
use std::path::{Path, PathBuf};

/// Override files the CLI loads next to a default-named main file, in its order of preference.
pub const OVERRIDE_FILE_NAMES: [&str; 4] = ["compose.override.yaml", "compose.override.yml", "docker-compose.override.yaml", "docker-compose.override.yml"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Service {
    pub name: String,
    /// Empty: started by a plain `up`.
    pub profiles: Vec<String>,
    pub image: Option<String>,
    /// Has a `build:` section.
    pub builds: bool,
}

/// The files `docker compose` would use for `path`: the main file, plus the override next to it
/// when the main file has a default name (an explicitly named file gets no override, like `-f`).
pub fn files_for(path: &Path) -> Result<Vec<PathBuf>, EngineError> {
    let main = resolve_compose_file(path)?.canonicalize().map_err(EngineError::Io)?;
    let mut v = vec![main.clone()];
    let default_named = main.file_name().and_then(|n| n.to_str()).is_some_and(|n| COMPOSE_FILE_NAMES.contains(&n));
    if default_named && let Some(dir) = main.parent() && let Some(o) = OVERRIDE_FILE_NAMES.iter().map(|n| dir.join(n)).find(|p| p.is_file()) {
        v.push(o);
    }
    Ok(v)
}

/// Paths listed under a top-level `include:` (short form `- path`, long form `- path: x` or
/// `path: [a, b]`). Text-level, so it does not need a YAML parser; compose does the real resolving.
pub fn include_paths(yaml: &str) -> Vec<String> {
    let mut out = vec![];
    let mut in_include = false;
    let unq = |s: &str| s.trim().trim_matches(|c| c == '"' || c == '\'').to_string();
    for line in yaml.lines() {
        let t = line.trim_end();
        if t.trim_start().starts_with('#') || t.trim().is_empty() { continue; }
        let top = !t.starts_with(' ') && !t.starts_with('-') && !t.starts_with('\t');
        if top { in_include = t.starts_with("include:"); continue; }
        if !in_include { continue; }
        let body = t.trim_start();
        let item = body.strip_prefix("- ").unwrap_or(body).trim_start();
        if let Some(rest) = item.strip_prefix("path:") {
            let rest = rest.trim();
            if let Some(list) = rest.strip_prefix('[').and_then(|r| r.strip_suffix(']')) {
                out.extend(list.split(',').map(unq).filter(|x| !x.is_empty()));
            } else if !rest.is_empty() { out.push(unq(rest)); }
        } else if body.starts_with("- ") && !item.contains(':') {
            out.push(unq(item));
        }
    }
    out
}

/// Includes of `files`, followed recursively, absolute and without duplicates.
pub fn includes(files: &[PathBuf]) -> Vec<String> {
    let mut seen: Vec<PathBuf> = files.to_vec();
    let mut out = vec![];
    let mut queue: Vec<PathBuf> = files.to_vec();
    while let Some(f) = queue.pop() {
        let Ok(text) = std::fs::read_to_string(&f) else { continue };
        let dir = f.parent().unwrap_or(Path::new("/"));
        for p in include_paths(&text) {
            // only compose files are opened; anything else (../../etc/passwd) is listed, never read
            let yaml = p.ends_with(".yaml") || p.ends_with(".yml");
            let abs = dir.join(&p);
            let abs = abs.canonicalize().unwrap_or(abs);
            if seen.contains(&abs) { continue; }
            seen.push(abs.clone());
            out.push(abs.to_string_lossy().into_owned());
            if yaml { queue.push(abs); }
        }
    }
    out
}

/// Parses `compose config --format json` (run with every profile enabled).
pub fn parse_config(json: &[u8]) -> Result<(String, Vec<Service>), EngineError> {
    let v: serde_json::Value = serde_json::from_slice(json)
        .map_err(|e| EngineError::Compose { code: None, stderr: format!("unexpected compose config output: {e}") })?;
    let name = v["name"].as_str().unwrap_or_default().to_string();
    let mut services: Vec<Service> = v["services"].as_object().map(|m| m.iter().map(|(k, s)| {
        let mut profiles: Vec<String> = s["profiles"].as_array().map(|a| a.iter().filter_map(|p| p.as_str().map(String::from)).collect()).unwrap_or_default();
        profiles.sort();
        Service { name: k.clone(), profiles, image: s["image"].as_str().map(String::from), builds: s.get("build").is_some_and(|b| !b.is_null()) }
    }).collect()).unwrap_or_default();
    services.sort_by(|a, b| a.name.cmp(&b.name));
    Ok((name, services))
}

/// Runs `compose -f .. --profile '*' config --format json` in the main file's folder.
pub async fn inspect(sock: &Path, files: &[PathBuf]) -> Result<ComposeFile, EngineError> {
    let main = files.first().ok_or_else(|| EngineError::NoComposeFile(String::new()))?;
    let dir = main.parent().unwrap_or(Path::new("/"));
    let fs: Vec<String> = files.iter().map(|f| f.to_string_lossy().into_owned()).collect();
    let mut args: Vec<&str> = fs.iter().flat_map(|f| ["-f", f.as_str()]).collect();
    args.extend(["--profile", "*", "config", "--format", "json"]);
    let out = compose_cli(sock, Some(dir), &args).await?;
    let (name, service_details) = parse_config(&out.stdout)?;
    let mut profiles: Vec<String> = service_details.iter().flat_map(|s| s.profiles.clone()).collect();
    profiles.sort(); profiles.dedup();
    Ok(ComposeFile {
        path: fs[0].clone(), name,
        services: service_details.iter().filter(|s| s.profiles.is_empty()).map(|s| s.name.clone()).collect(),
        includes: includes(files), files: fs, profiles, service_details,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn include_forms() {
        let y = "name: x\ninclude:\n  - sub/db.yaml\n  - 'other.yml'\n  - path: ../shared/cache.yaml\n    project_directory: ..\n  - path: [a.yaml, \"b.yaml\"]\n# comment\nservices:\n  web:\n    image: busybox\n    volumes:\n      - ./x.yaml:/x\n";
        assert_eq!(include_paths(y), vec!["sub/db.yaml", "other.yml", "../shared/cache.yaml", "a.yaml", "b.yaml"]);
        assert!(include_paths("services:\n  a:\n    image: b\n").is_empty());
        assert_eq!(include_paths("include:\n- one.yaml\nservices: {}\n"), vec!["one.yaml"]);
    }

    #[test]
    fn files_and_overrides() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path();
        std::fs::write(p.join("compose.yaml"), "services: {}").unwrap();
        assert_eq!(files_for(p).unwrap().len(), 1);
        std::fs::write(p.join("compose.override.yaml"), "services: {}").unwrap();
        let f = files_for(p).unwrap();
        assert_eq!(f.iter().map(|x| x.file_name().unwrap().to_str().unwrap()).collect::<Vec<_>>(), vec!["compose.yaml", "compose.override.yaml"]);
        assert_eq!(files_for(&p.join("compose.yaml")).unwrap().len(), 2);
        // an explicitly named file gets no override, like `-f`
        std::fs::write(p.join("stack.yaml"), "services: {}").unwrap();
        assert_eq!(files_for(&p.join("stack.yaml")).unwrap().len(), 1);
    }

    #[test]
    fn recursive_includes_without_loops() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().canonicalize().unwrap();
        std::fs::create_dir(p.join("sub")).unwrap();
        std::fs::write(p.join("compose.yaml"), "include:\n  - sub/a.yaml\n").unwrap();
        std::fs::write(p.join("sub/a.yaml"), "include:\n  - b.yaml\n  - ../compose.yaml\n").unwrap();
        std::fs::write(p.join("sub/b.yaml"), "services: {}\n").unwrap();
        let mut inc = includes(&[p.join("compose.yaml")]);
        inc.sort();
        assert_eq!(inc, vec![p.join("sub/a.yaml").to_string_lossy().to_string(), p.join("sub/b.yaml").to_string_lossy().to_string()]);
    }

    #[test]
    fn parses_profiles_and_builds() {
        let j = br#"{"name":"x","services":{"web":{"image":"nginx"},"debug":{"image":"busybox","profiles":["dev","test"]},"api":{"build":{"context":"."}}}}"#;
        let (n, s) = parse_config(j).unwrap();
        assert_eq!(n, "x");
        assert_eq!(s.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), vec!["api", "debug", "web"]);
        assert!(s[0].builds && s[0].image.is_none());
        assert_eq!(s[1].profiles, vec!["dev", "test"]);
        assert!(parse_config(b"nope").is_err());
    }
}
