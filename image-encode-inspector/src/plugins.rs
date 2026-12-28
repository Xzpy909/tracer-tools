//! Encoders in programs of their own: every program in the encoders folder. tracers/src/main.rs describes how they
//! talk. Programs can be added, replaced and removed while the inspector runs.

use crate::{failed, Encoder, Error, ErrorKind, Job, Origin};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

/// The build that the Tracers menu makes; its encoders have no build name behind theirs.
pub const CURRENT: &str = "tracers";

/// A command that opens no console window.
pub fn command(program: impl AsRef<std::ffi::OsStr>) -> Command {
    #[allow(unused_mut)]
    let mut command = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    command
}

/// The programs in `dir` with a stamp that changes when one is replaced, the current build first.
pub fn programs(dir: &Path) -> Vec<(PathBuf, String)> {
    let Ok(entries) = std::fs::read_dir(dir) else { return vec![] };
    let mut found: Vec<_> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file() && p.extension().unwrap_or_default() == std::env::consts::EXE_EXTENSION)
        .filter_map(|p| {
            let meta = p.metadata().ok()?;
            let time = meta.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?;
            Some((p, format!("{}-{}", time.as_millis(), meta.len())))
        })
        .collect();
    found.sort_by_key(|(p, _)| (build_name(p) != CURRENT, p.clone()));
    found
}

pub fn build_name(program: &Path) -> String {
    program.file_stem().unwrap_or_default().to_string_lossy().into_owned()
}

/// The encoders of one program.
pub fn list(program: &Path, stamp: &str) -> Result<Vec<Encoder>, Error> {
    let bad = |e: &dyn std::fmt::Display| failed(format!("{}: {e}", program.display()));
    let out = command(program).arg("list").stdin(Stdio::null()).output().map_err(|e| bad(&e))?;
    let list: Vec<Value> = serde_json::from_slice(&out.stdout).map_err(|e| bad(&e))?;
    let build = build_name(program);
    Ok(list
        .into_iter()
        .filter_map(|e| {
            let text = |key: &str| e[key].as_str().map(str::to_string);
            let (id, name) = (text("id")?, text("name")?);
            let current = build == CURRENT;
            Some(Encoder {
                id: if current { id } else { format!("{id}@{build}") },
                name: if current { name } else { format!("{name} ({build})") },
                version: text("version").unwrap_or_default(),
                format: text("format")?,
                params: e["params"].clone(),
                note: text("note").unwrap_or_default(),
                origin: Origin::Program(program.to_path_buf()),
                stamp: stamp.to_string(),
            })
        })
        .collect())
}

/// Encodes with a program; the file and the milliseconds that the encoder itself took.
pub fn encode(program: &Path, id: &str, job: &Job) -> Result<(Vec<u8>, f64), Error> {
    let id = id.split_once('@').map_or(id, |(id, _)| id);
    let bad = |e: &dyn std::fmt::Display| failed(format!("{id}: {e}"));
    let mut child = command(program)
        .args(["encode", id])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| bad(&e))?;
    let (mut stdin, stdout, mut stderr) = (child.stdin.take().unwrap(), child.stdout.take().unwrap(), child.stderr.take().unwrap());
    let icc = job.icc.unwrap_or_default();
    let image = job.image;
    let head = json!({"w": image.w, "h": image.h, "c": image.c, "icc": icc.len(), "opts": job.opts});

    std::thread::scope(|s| {
        s.spawn(move || {
            // A program that stops early closes the pipe; its answer says why.
            let _ = writeln!(stdin, "{head}").and_then(|_| stdin.write_all(icc)).and_then(|_| stdin.write_all(image.data));
        });
        let answer = s.spawn(move || {
            let (mut line, mut file) = (String::new(), Vec::new());
            let mut out = BufReader::new(stdout);
            out.read_line(&mut line).and_then(|_| out.read_to_end(&mut file)).map(|_| (line, file))
        });
        let messages = s.spawn(move || {
            let mut text = String::new();
            let _ = stderr.read_to_string(&mut text);
            text
        });
        while !answer.is_finished() {
            if (job.cancelled)() {
                let _ = child.kill();
                let _ = child.wait();
                return Err(Error::new(ErrorKind::Cancelled, "cancelled"));
            }
            std::thread::sleep(Duration::from_millis(3));
        }
        let status = child.wait().map_err(|e| bad(&e))?;
        let messages = messages.join().unwrap_or_default();
        let (line, file) = answer.join().map_err(|_| bad(&"no answer"))?.map_err(|e| bad(&e))?;
        let Ok(head) = serde_json::from_str::<Value>(&line) else {
            // a panic: its first lines say where
            let why = messages.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with("note:")).take(2).collect::<Vec<_>>().join(" ");
            return Err(bad(&if why.is_empty() { format!("the encoder stopped ({status})") } else { why }));
        };
        if head["ok"] != json!(true) {
            return Err(bad(&head["error"].as_str().unwrap_or("the encoder failed")));
        }
        Ok((file, head["ms"].as_f64().unwrap_or_default()))
    })
}
