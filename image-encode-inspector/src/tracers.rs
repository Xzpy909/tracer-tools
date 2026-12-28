//! Builds the tracer encoders (the tracers folder) into the encoders folder: from GitHub, any branch or commit, or
//! from a folder on this computer. Older builds can be kept under a name, to compare with the next one.

use crate::engine::Engine;
use crate::{failed, plugins, Error};
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};
use std::process::Stdio;

pub const NAMES: [&str; 6] = ["webp-tracer", "jpeg-tracer", "png-tracer", "av1-tracer", "av2-tracer", "gif-tracer"];
const GITHUB: &str = "https://github.com/Xzpy909/";

/// Where a tracer comes from, as one text: a branch ("main"), a commit ("5b92098") or a folder ("D:\…").
fn to_line(name: &str, source: &str) -> Result<String, Error> {
    let source = source.trim();
    let source = if source.is_empty() { "main" } else { source };
    if source.contains(['\'', '"', '\n']) {
        return Err(failed(format!("{name}: quotes don't work here: {source}")));
    }
    if Path::new(source).is_absolute() {
        if !Path::new(source).join("Cargo.toml").is_file() {
            return Err(failed(format!("{name}: there is no Cargo.toml in {source}")));
        }
        return Ok(format!("{name} = {{ path = '{source}' }}"));
    }
    let is_commit = (7..=40).contains(&source.len()) && source.chars().all(|c| c.is_ascii_hexdigit());
    let kind = if is_commit { "rev" } else { "branch" };
    Ok(format!("{name} = {{ git = \"{GITHUB}{name}\", {kind} = \"{source}\" }}"))
}

fn from_line(line: &str) -> Option<&str> {
    let after = |key: &str, quote: char| line.split_once(&format!("{key} = {quote}"))?.1.split(quote).next();
    after("path", '\'').or_else(|| after("rev", '"')).or_else(|| after("branch", '"'))
}

/// The manifest with the tracers' lines replaced.
fn with_sources(manifest: &str, sources: &Map<String, Value>) -> Result<String, Error> {
    let mut out = String::new();
    for line in manifest.lines() {
        let name = NAMES.iter().find(|n| line.starts_with(&format!("{n} = ")));
        match name.and_then(|n| Some((n, sources.get(*n)?.as_str()?))) {
            Some((name, source)) => out += &to_line(name, source)?,
            None => out += line,
        }
        out.push('\n');
    }
    Ok(out)
}

/// The tracers folder below `root`, and what the page shows about it.
pub struct Tracers {
    dir: PathBuf,
}

impl Tracers {
    pub fn new(root: &Path) -> Tracers {
        Tracers { dir: root.join("tracers") }
    }

    pub fn info(&self, engine: &Engine) -> Value {
        let manifest = std::fs::read_to_string(self.dir.join("Cargo.toml")).unwrap_or_default();
        let sources: Map<String, Value> = NAMES
            .iter()
            .filter_map(|n| Some((n.to_string(), json!(from_line(manifest.lines().find(|l| l.starts_with(&format!("{n} = ")))?)?))))
            .collect();
        let builds: Vec<String> = plugins::programs(engine.encoders_dir()).iter().map(|(p, _)| plugins::build_name(p)).collect();
        json!({"can_build": !sources.is_empty(), "sources": sources, "builds": builds, "folder": engine.encoders_dir()})
    }

    /// Gets the newest commits, builds, and replaces the current build. Takes from seconds to a minute.
    pub fn update(&self, engine: &Engine, sources: &Value) -> Result<(), Error> {
        let path = self.dir.join("Cargo.toml");
        let read = std::fs::read_to_string(&path).map_err(|e| failed(format!("{}: {e}", path.display())))?;
        let manifest = with_sources(&read, sources.as_object().unwrap_or(&Map::new()))?;
        if manifest != read {
            std::fs::write(&path, manifest).map_err(|e| failed(format!("{}: {e}", path.display())))?;
        }
        self.cargo(&["update"])?;
        self.cargo(&["build", "--release"])?;
        let exe = |name: &str| format!("{name}{}", std::env::consts::EXE_SUFFIX);
        let built = self.dir.join("target").join("release").join(exe("tracers"));
        let current = engine.encoders_dir().join(exe(plugins::CURRENT));
        std::fs::create_dir_all(engine.encoders_dir()).map_err(|e| failed(e.to_string()))?;
        engine.while_idle(|| std::fs::copy(&built, &current)).map_err(|e| failed(format!("{}: {e}", current.display())))?;
        Ok(())
    }

    fn cargo(&self, args: &[&str]) -> Result<(), Error> {
        let mut command = plugins::command("cargo");
        command.args(args).args(["--color", "never"]).current_dir(&self.dir).stdin(Stdio::null());
        // the build must end up in tracers/target, also when the inspector itself was started by cargo
        command.env_remove("CARGO_TARGET_DIR").env_remove("CARGO_BUILD_TARGET").env_remove("RUSTFLAGS");
        let out = command.output().map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => failed("Rust is needed to build the tracers: https://rustup.rs"),
            _ => failed(format!("cargo: {e}")),
        })?;
        if out.status.success() {
            return Ok(());
        }
        let log = String::from_utf8_lossy(&out.stderr);
        let start = log.find("error").unwrap_or(log.len().saturating_sub(1500));
        Err(failed(log.get(start..).unwrap_or(&log).chars().take(1500).collect::<String>()))
    }

    /// Copies the current build to `name`, so that it stays in the list next to newer ones.
    pub fn keep(&self, engine: &Engine, name: &str) -> Result<(), Error> {
        let name: String = name.trim().chars().map(|c| if c.is_alphanumeric() || " .-_".contains(c) { c } else { '-' }).collect();
        if name.trim_matches([' ', '.']).is_empty() {
            return Err(failed("The build needs a name"));
        }
        let exe = |name: &str| engine.encoders_dir().join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
        if exe(&name).exists() {
            return Err(failed(format!("There is already a build named {name}")));
        }
        std::fs::copy(exe(plugins::CURRENT), exe(&name)).map(|_| ()).map_err(|e| failed(format!("Keeping the build: {e}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sources() {
        let manifest = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/tracers/Cargo.toml")).unwrap();
        for name in NAMES {
            assert!(manifest.lines().any(|l| l.starts_with(&format!("{name} = "))), "{name}");
        }
        let given = json!({"webp-tracer": "wip/new-rate-control", "png-tracer": "5b92098", "gif-tracer": ""});
        let new = with_sources(&manifest, given.as_object().unwrap()).unwrap();
        let line = |name: &str| new.lines().find(|l| l.starts_with(name)).unwrap();
        assert_eq!(line("webp-tracer"), r#"webp-tracer = { git = "https://github.com/Xzpy909/webp-tracer", branch = "wip/new-rate-control" }"#);
        assert_eq!(from_line(line("webp-tracer")), Some("wip/new-rate-control"));
        assert_eq!((from_line(line("png-tracer")), line("png-tracer").contains("rev")), (Some("5b92098"), true));
        assert_eq!(from_line(line("gif-tracer")), Some("main"));
        assert_eq!(from_line(r"av1-tracer = { path = 'D:\code\av1-tracer' }"), Some(r"D:\code\av1-tracer"));
        assert!(to_line("webp-tracer", "a\"b").is_err());
        assert!(to_line("webp-tracer", &std::env::temp_dir().to_string_lossy()).is_err());
    }
}
