//! What the page asks for: its files, pixels and thumbnails (GET), and the commands (`call`).

use crate::engine::{Engine, Request};
use crate::tracers::Tracers;
use crate::{failed, Error, ErrorKind};
use image::files::{collect, unquote};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;

/// The page, part of the program.
macro_rules! page {
    ($($name:literal: $mime:literal),* $(,)?) => {
        const PAGE: &[(&str, &str, &[u8])] = &[$(($name, $mime, include_bytes!(concat!("../ui/", $name)))),*];
    };
}
page! {
    "index.html": "text/html; charset=utf-8",
    "style.css": "text/css; charset=utf-8",
    "bridge.js": "text/javascript; charset=utf-8",
    "view.js": "text/javascript; charset=utf-8",
    "sides.js": "text/javascript; charset=utf-8",
    "app.js": "text/javascript; charset=utf-8",
    "logo.svg": "image/svg+xml",
    "fonts/open-sans-latin.woff2": "font/woff2",
    "fonts/open-sans-latin-ext.woff2": "font/woff2",
    "fonts/jetbrains-mono-latin.woff2": "font/woff2",
    "fonts/jetbrains-mono-latin-ext.woff2": "font/woff2",
}

pub struct Response {
    pub status: u16,
    pub mime: &'static str,
    /// may be kept for an hour
    pub cache: bool,
    pub body: Vec<u8>,
}

impl Response {
    pub fn text(status: u16, text: impl Into<String>) -> Response {
        Response { status, mime: "text/plain; charset=utf-8", cache: false, body: text.into().into_bytes() }
    }

    pub fn cache_control(&self) -> &'static str {
        if self.cache { "max-age=3600" } else { "no-store" }
    }
}

/// The program without its window.
pub struct App {
    pub engine: Engine,
    tracers: Tracers,
    settings: PathBuf,
    /// what was given on the command line
    initial: Vec<String>,
    /// "Process all": images done, and whether to stop
    done: AtomicUsize,
    stop: AtomicBool,
    thumbnails: Mutex<()>,
}

/// The folder of the program: the first one above `exe` with the tracers' source or the encoders, or `exe`'s own.
pub fn root(exe: &Path) -> PathBuf {
    let folder = exe.parent().unwrap_or(Path::new("."));
    folder.ancestors().find(|d| d.join("tracers/Cargo.toml").is_file() || d.join("encoders").is_dir()).unwrap_or(folder).to_path_buf()
}

impl App {
    pub fn new(root: &Path, files: &[String]) -> App {
        App {
            engine: Engine::new(root.join("encoders")),
            tracers: Tracers::new(root),
            settings: root.join("settings.json"),
            initial: collect(files),
            done: AtomicUsize::new(0),
            stop: AtomicBool::new(false),
            thumbnails: Mutex::new(()),
        }
    }

    pub fn get(&self, target: &str) -> Response {
        let (path, query) = target.split_once('?').unwrap_or((target, ""));
        let path = path.trim_start_matches('/');
        if let Some(token) = path.strip_prefix("pixels/") {
            return match self.engine.pixels(token) {
                Some(body) => Response { status: 200, mime: "application/octet-stream", cache: false, body },
                None => Response::text(404, "gone"),
            };
        }
        if path == "thumb" {
            let file = query.split('&').find_map(|kv| kv.strip_prefix("p=")).map(|v| unquote(v, true)).unwrap_or_default();
            return match self.thumbnail(&file) {
                Ok(body) => Response { status: 200, mime: "image/jpeg", cache: true, body },
                Err(e) => Response::text(500, e.message),
            };
        }
        let name = if path.is_empty() { "index.html" } else { path };
        match PAGE.iter().find(|(n, ..)| *n == name) {
            Some((_, mime, body)) => Response { status: 200, mime, cache: false, body: body.to_vec() },
            None => Response::text(404, "not found"),
        }
    }

    fn thumbnail(&self, path: &str) -> Result<Vec<u8>, Error> {
        const SIZE: u32 = 224;
        let data = std::fs::read(path).map_err(|e| Error::new(ErrorKind::Io, e.to_string()))?;
        let ext = Path::new(path).extension().unwrap_or_default().to_string_lossy();
        let _one_at_a_time = self.thumbnails.lock().unwrap_or_else(|e| e.into_inner());
        let image = image::decode::decode_draft(&data, &ext, Some((SIZE, SIZE)))?;
        image::thumb::encode_jpeg(&image::thumb::thumbnail(image.into(), (SIZE as usize, SIZE as usize)), 82)
    }

    /// Runs a command with the page's arguments. Failures come back as `{"error": …}`, a request that was
    /// replaced by a newer one as `{"cancelled": true}`.
    pub fn call(&self, name: &str, args: &[Value]) -> Value {
        self.run(name, args).unwrap_or_else(|e| match e.kind {
            ErrorKind::Cancelled => json!({"cancelled": true}),
            _ => json!({"error": e.message}),
        })
    }

    fn run(&self, name: &str, args: &[Value]) -> Result<Value, Error> {
        let arg = |i: usize| args.get(i).unwrap_or(&Value::Null);
        let text = |i: usize| arg(i).as_str().unwrap_or_default();
        // {path, encoder, opts, slot, id}
        let request = || {
            let r = arg(0);
            let text = |key: &str| r[key].as_str().unwrap_or_default();
            Request { path: text("path"), encoder: text("encoder"), opts: &r["opts"], slot: text("slot"), id: r["id"].as_i64().unwrap_or_default() }
        };
        Ok(match name {
            "settings" => std::fs::read(&self.settings).ok().and_then(|s| serde_json::from_slice(&s).ok()).unwrap_or(json!({})),
            "save_settings" => json!(std::fs::write(&self.settings, format!("{:#}\n", arg(0))).is_ok()),
            "initial_files" => json!(self.initial),
            "expand" => {
                let paths: Vec<String> = arg(0).as_array().into_iter().flatten().filter_map(|p| p.as_str().map(str::to_string)).collect();
                json!(collect(&paths))
            }
            "encoders_stamp" => json!(self.engine.encoders_stamp()),
            "encoders" => {
                let (list, problems) = self.engine.encoders();
                let list: Vec<Value> = list
                    .iter()
                    .map(|e| json!({"id": e.id, "name": e.name, "version": e.version, "format": e.format, "params": e.params, "note": e.note, "standard": e.origin == crate::Origin::Standard}))
                    .collect();
                json!({"list": list, "problems": problems, "stamp": self.engine.encoders_stamp()})
            }
            "open" => {
                let s = self.engine.source(text(0))?;
                json!({"token": s.token, "w": s.image.w, "h": s.image.h, "alpha": s.image.alpha(), "bytes": s.bytes, "format": s.format, "icc": s.icc.is_some()})
            }
            "encode" => {
                let (_, opts, e) = self.engine.encode(&request())?;
                json!({"token": e.token, "w": e.image.w, "h": e.image.h, "bytes": e.file.len(), "ms": e.ms, "opts": opts})
            }
            "score" => {
                let s = self.engine.score(&request())?;
                json!({"ssimulacra2": s.ssimulacra2, "psnr": s.psnr, "butteraugli": s.butteraugli, "cvvdp": s.cvvdp, "scorer": s.scorer, "problem": s.problem})
            }
            // (request, "bytes" | "score", target)
            "match" => json!({"q": self.engine.match_quality(&request(), text(1) == "score", arg(2).as_f64().unwrap_or_default())?}),
            "cancel" => {
                self.engine.begin(text(0), arg(1).as_i64().unwrap_or_default());
                Value::Null
            }
            "save" => {
                let (path, bytes) = self.engine.save(&request())?;
                json!({"path": path, "bytes": bytes})
            }
            // ([requests]): saves all of them; `progress` says how far it is
            "save_all" => {
                self.done.store(0, Ordering::SeqCst);
                self.stop.store(false, Ordering::SeqCst);
                let mut results = vec![];
                for r in arg(0).as_array().into_iter().flatten() {
                    if self.stop.load(Ordering::SeqCst) {
                        break;
                    }
                    results.push(self.call("save", std::slice::from_ref(r)));
                    self.done.fetch_add(1, Ordering::SeqCst);
                }
                json!(results)
            }
            "progress" => json!(self.done.load(Ordering::SeqCst)),
            "stop" => {
                self.stop.store(true, Ordering::SeqCst);
                Value::Null
            }
            "tracers" => self.tracers.info(&self.engine),
            "update_tracers" => self.tracers.update(&self.engine, arg(0)).map(|_| self.tracers.info(&self.engine))?,
            "keep_tracers" => self.tracers.keep(&self.engine, text(0)).map(|_| self.tracers.info(&self.engine))?,
            _ => return Err(failed(format!("no command {name:?}"))),
        })
    }
}
