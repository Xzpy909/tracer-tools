//! Opens images, runs encoders one at a time (so that their times are fair), decodes what they wrote with one and
//! the same decoder per format, and keeps the results: what the page shows is what gets saved.

use crate::score::{score, Score};
use crate::vship::{self, Vship};
use crate::{failed, plugins, standard, Encoder, Error, ErrorKind, Job, Origin};
use image::decode;
use image::px::Px;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Instant, SystemTime};

/// Results are kept until they take this much memory.
const KEEP_BYTES: usize = 1 << 30;
const KEEP_SOURCES: usize = 3;

pub struct Source {
    pub image: Px,
    pub icc: Option<Vec<u8>>,
    pub format: &'static str,
    pub bytes: usize,
    pub token: String,
}

pub struct Encoded {
    pub file: Vec<u8>,
    pub ms: f64,
    /// the file decoded again
    pub image: Px,
    pub token: String,
    score: Mutex<Option<Score>>,
}

/// What to encode and who waits for it.
pub struct Request<'a> {
    pub path: &'a str,
    pub encoder: &'a str,
    pub opts: &'a Value,
    /// "a", "b" or "save": a newer request of the same slot cancels the older one
    pub slot: &'a str,
    pub id: i64,
}

pub struct Engine {
    /// the folder with encoder programs
    encoders_dir: PathBuf,
    encoders: Mutex<HashMap<PathBuf, (String, Result<Vec<Encoder>, String>)>>,
    sources: Mutex<Vec<(String, Arc<Source>)>>,
    results: Mutex<Vec<(String, Arc<Encoded>)>>,
    /// the newest request of each slot
    newest: [AtomicI64; 3],
    /// loaded with the first score; or why it can't be used
    vship: OnceLock<Result<Vship, String>>,
    /// one encode or score at a time
    work: Mutex<()>,
    tokens: AtomicU64,
}

fn slot(name: &str) -> usize {
    ["a", "b"].iter().position(|s| *s == name).unwrap_or(2)
}

fn modified(path: &str) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

/// The settings that count: what `params` lists and shows, with defaults filled in and numbers in range.
pub fn normalize(params: &Value, opts: &Value) -> Value {
    let mut out = json!({});
    for p in params.as_array().into_iter().flatten() {
        let Some(key) = p["key"].as_str() else { continue };
        let hidden = p["when"].as_object().is_some_and(|w| w.iter().any(|(k, v)| out[k] != *v));
        if hidden {
            continue;
        }
        let given = &opts[key];
        out[key] = if p["type"] == "number" {
            let v = given.as_f64().or(p["default"].as_f64()).unwrap_or_default();
            let v = v.max(p["min"].as_f64().unwrap_or(f64::MIN)).min(p["max"].as_f64().unwrap_or(f64::MAX));
            if v.fract() == 0.0 { json!(v as i64) } else { json!((v * 1000.0).round() / 1000.0) }
        } else {
            let known = p["options"].as_array().is_some_and(|o| o.iter().any(|o| o[0] == *given));
            if known { given.clone() } else { p["default"].clone() }
        };
    }
    out
}

/// The settings as part of a file name: the quality always, the others when they aren't the default.
fn summary(params: &Value, opts: &Value) -> String {
    let mut parts = vec![];
    for p in params.as_array().into_iter().flatten() {
        let key = p["key"].as_str().unwrap_or_default();
        let value = match &opts[key] {
            Value::Null => continue,
            Value::String(s) => s.clone(),
            v => v.to_string(),
        };
        if p["type"] == "number" && (key.len() == 1 || opts[key] != p["default"]) {
            parts.push(format!("{key}{value}"));
        } else if p["type"] != "number" && opts[key] != p["default"] {
            parts.push(if matches!(value.as_str(), "on" | "off") { format!("{key}-{value}") } else { value });
        }
    }
    parts.join("_")
}

/// `<source>_<encoder>_<settings><ext>` next to the source, with a number when that is taken.
fn output_path(source: &str, encoder: &Encoder, opts: &Value) -> PathBuf {
    let source = Path::new(source);
    let stem = source.file_stem().unwrap_or_default().to_string_lossy();
    let settings = summary(&encoder.params, opts);
    let name: String = [stem.as_ref(), &encoder.id, &settings].iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join("_");
    let name: String = name.chars().map(|c| if matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') { '-' } else { c }).collect();
    let mut path = source.with_file_name(format!("{name}{}", encoder.extension()));
    let mut n = 2;
    while path.exists() {
        path = source.with_file_name(format!("{name} ({n}){}", encoder.extension()));
        n += 1;
    }
    path
}

impl Engine {
    pub fn new(encoders_dir: PathBuf) -> Engine {
        Engine {
            encoders_dir,
            encoders: Mutex::default(),
            sources: Mutex::default(),
            results: Mutex::default(),
            newest: Default::default(),
            vship: OnceLock::new(),
            work: Mutex::new(()),
            tokens: AtomicU64::new(0),
        }
    }

    pub fn encoders_dir(&self) -> &Path {
        &self.encoders_dir
    }

    /// Runs `f` while no encoder program is running (Windows can't replace one that is).
    pub fn while_idle<T>(&self, f: impl FnOnce() -> T) -> T {
        let _turn = self.work.lock().unwrap_or_else(|e| e.into_inner());
        f()
    }

    fn token(&self) -> String {
        self.tokens.fetch_add(1, Ordering::Relaxed).to_string()
    }

    // ---- the encoders ----

    /// Changes when a program is added, replaced or removed.
    pub fn encoders_stamp(&self) -> String {
        plugins::programs(&self.encoders_dir).iter().map(|(p, stamp)| format!("{} {stamp};", plugins::build_name(p))).collect()
    }

    /// The tracers' current build, the standard encoders, then the kept builds; and the programs that don't work.
    pub fn encoders(&self) -> (Vec<Encoder>, Vec<String>) {
        let mut known = self.encoders.lock().unwrap();
        let programs = plugins::programs(&self.encoders_dir);
        known.retain(|p, _| programs.iter().any(|(q, _)| p == q));
        let (mut current, mut kept, mut problems) = (vec![], vec![], vec![]);
        for (program, stamp) in programs {
            let entry = known.entry(program.clone()).or_insert_with(|| (String::new(), Ok(vec![])));
            if entry.0 != stamp {
                *entry = (stamp.clone(), plugins::list(&program, &stamp).map_err(|e| e.message));
            }
            match &entry.1 {
                Ok(list) if plugins::build_name(&program) == plugins::CURRENT => current.extend(list.iter().cloned()),
                Ok(list) => kept.extend(list.iter().cloned()),
                Err(e) => problems.push(e.clone()),
            }
        }
        current.extend(standard::list());
        current.extend(kept);
        (current, problems)
    }

    fn encoder(&self, id: &str) -> Result<Encoder, Error> {
        self.encoders().0.into_iter().find(|e| e.id == id).ok_or_else(|| failed(format!("The encoder {id} is not there any more")))
    }

    // ---- images ----

    pub fn source(&self, path: &str) -> Result<Arc<Source>, Error> {
        let key = format!("{path}|{:?}", modified(path));
        let mut sources = self.sources.lock().unwrap();
        if let Some(i) = sources.iter().position(|(k, _)| *k == key) {
            let entry = sources.remove(i);
            sources.push(entry);
            return Ok(sources.last().unwrap().1.clone());
        }
        let data = std::fs::read(path).map_err(|e| Error::new(ErrorKind::Io, e.to_string()))?;
        let ext = Path::new(path).extension().unwrap_or_default().to_string_lossy();
        let mut opened = decode::decode(&data, &ext)?;
        // An alpha channel that is opaque everywhere would only cost the formats that store it.
        if opened.channels == 4 && opened.px.chunks_exact(4).all(|p| p[3] == 255) {
            opened.px = opened.px.chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]]).collect();
            opened.channels = 3;
        }
        let (icc, format) = (opened.icc.take(), opened.format);
        let source = Arc::new(Source { image: opened.into(), icc, format, bytes: data.len(), token: self.token() });
        if sources.len() >= KEEP_SOURCES {
            sources.remove(0);
        }
        sources.push((key, source.clone()));
        Ok(source)
    }

    /// The pixels behind a token, as RGBA.
    pub fn pixels(&self, token: &str) -> Option<Vec<u8>> {
        let rgba = |image: &Px| match image.c {
            4 => image.data.clone(),
            _ => image.data.chunks_exact(3).flat_map(|p| [p[0], p[1], p[2], 255]).collect(),
        };
        let source = self.sources.lock().unwrap().iter().find(|(_, s)| s.token == token).map(|(_, s)| s.clone());
        if let Some(source) = source {
            return Some(rgba(&source.image));
        }
        let result = self.results.lock().unwrap().iter().find(|(_, r)| r.token == token).map(|(_, r)| r.clone());
        result.map(|r| rgba(&r.image))
    }

    // ---- encoding ----

    /// Makes older requests of the slot stop.
    pub fn begin(&self, slot_name: &str, id: i64) {
        self.newest[slot(slot_name)].fetch_max(id, Ordering::SeqCst);
    }

    fn cancelled(&self, r: &Request) -> bool {
        self.newest[slot(r.slot)].load(Ordering::SeqCst) > r.id
    }

    fn check(&self, r: &Request) -> Result<(), Error> {
        if self.cancelled(r) { Err(Error::new(ErrorKind::Cancelled, "cancelled")) } else { Ok(()) }
    }

    /// The encoded image of a request, from memory when it was made before.
    pub fn encode(&self, r: &Request) -> Result<(Encoder, Value, Arc<Encoded>), Error> {
        self.begin(r.slot, r.id);
        let encoder = self.encoder(r.encoder)?;
        let opts = normalize(&encoder.params, r.opts);
        let key = format!("{}|{:?}|{}|{}|{opts}", r.path, modified(r.path), encoder.id, encoder.stamp);
        if let Some(found) = self.find(&key) {
            return Ok((encoder, opts, found));
        }
        let _turn = self.work.lock().unwrap_or_else(|e| e.into_inner());
        self.check(r)?;
        if let Some(found) = self.find(&key) {
            return Ok((encoder, opts, found)); // both slots wanted the same
        }
        let source = self.source(r.path)?;
        let cancelled = || self.cancelled(r);
        let job = Job { image: source.image.view(), icc: source.icc.as_deref(), opts: &opts, cancelled: &cancelled };
        let (file, ms) = match &encoder.origin {
            Origin::Program(program) => plugins::encode(program, &encoder.id, &job)?,
            Origin::Standard => {
                let start = Instant::now();
                let file = standard::encode(&encoder.id, &job)?;
                (file, start.elapsed().as_secs_f64() * 1000.0)
            }
        };
        self.check(r)?;
        let back = decode::decode(&file, encoder.extension().trim_start_matches('.'))
            .map_err(|e| failed(format!("{} wrote a file that can't be opened: {}", encoder.name, e.message)))?;
        let image: Px = back.into();
        if (image.w, image.h) != (source.image.w, source.image.h) {
            return Err(failed(format!("{} wrote {} x {} pixels instead of {} x {}", encoder.name, image.w, image.h, source.image.w, source.image.h)));
        }
        let result = Arc::new(Encoded { file, ms, image, token: self.token(), score: Mutex::new(None) });
        let mut results = self.results.lock().unwrap();
        results.push((key, result.clone()));
        let mut size: usize = results.iter().map(|(_, r)| r.image.data.len() + r.file.len()).sum();
        while size > KEEP_BYTES && results.len() > 2 {
            let (_, old) = results.remove(0);
            size -= old.image.data.len() + old.file.len();
        }
        Ok((encoder, opts, result))
    }

    fn find(&self, key: &str) -> Option<Arc<Encoded>> {
        let mut results = self.results.lock().unwrap();
        let i = results.iter().position(|(k, _)| k == key)?;
        let entry = results.remove(i);
        results.push(entry);
        results.last().map(|(_, r)| r.clone())
    }

    pub fn score(&self, r: &Request) -> Result<Score, Error> {
        let (_, _, encoded) = self.encode(r)?;
        let mut known = encoded.score.lock().unwrap();
        if let Some(s) = &*known {
            return Ok(s.clone());
        }
        let source = self.source(r.path)?;
        let _turn = self.work.lock().unwrap_or_else(|e| e.into_inner());
        self.check(r)?;
        let vship = self.vship.get_or_init(|| {
            let path = self.encoders_dir.parent().and_then(vship::find).ok_or("There is no FFVship folder next to the inspector's")?;
            Vship::load(&path).map_err(|e| format!("{}: {e}", path.display()))
        });
        Ok(known.insert(score(&source.image, &encoded.image, vship.as_ref().map_err(String::as_str), &|| self.cancelled(r))?).clone())
    }

    /// The quality whose result comes closest to `target`: a file size in bytes, or a SSIMULACRA 2 score.
    pub fn match_quality(&self, r: &Request, by_score: bool, target: f64) -> Result<f64, Error> {
        let encoder = self.encoder(r.encoder)?;
        let shown = normalize(&encoder.params, r.opts);
        let param = encoder.params.as_array().into_iter().flatten().find(|p| p["key"] == "q" && !shown["q"].is_null());
        let param = param.ok_or_else(|| failed(format!("{} has no quality setting to search", encoder.name)))?;
        let bound = |key: &str, default: f64| param[key].as_f64().unwrap_or(default);
        let (min, step) = (bound("min", 0.0), bound("step", 1.0));
        let measure = |i: i64| -> Result<f64, Error> {
            let mut opts = shown.clone();
            opts["q"] = json!(min + i as f64 * step);
            let r = Request { opts: &opts, ..*r };
            if by_score {
                self.score(&r)?.ssimulacra2.ok_or_else(|| failed("This image is too small for SSIMULACRA 2"))
            } else {
                Ok(self.encode(&r)?.2.file.len() as f64)
            }
        };
        // Both grow with the quality (nearly always), so halve the range, and keep the closest seen.
        let (mut low, mut high) = (0, ((bound("max", 100.0) - min) / step).round() as i64);
        let mut best = (f64::MAX, low);
        while low <= high {
            let middle = (low + high) / 2;
            let value = measure(middle)?;
            let distance = if by_score { (value - target).abs() } else { (value / target).ln().abs() };
            if distance < best.0 {
                best = (distance, middle);
            }
            match value.total_cmp(&target) {
                std::cmp::Ordering::Less => low = middle + 1,
                std::cmp::Ordering::Greater => high = middle - 1,
                std::cmp::Ordering::Equal => break,
            }
        }
        Ok(min + best.1 as f64 * step)
    }

    /// Writes the encoded file next to its source; its path and size.
    pub fn save(&self, r: &Request) -> Result<(PathBuf, usize), Error> {
        let (encoder, opts, encoded) = self.encode(r)?;
        let path = output_path(r.path, &encoder, &opts);
        std::fs::write(&path, &encoded.file).map_err(|e| Error::new(ErrorKind::Io, format!("{}: {e}", path.display())))?;
        Ok((path, encoded.file.len()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("encode-inspector-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Soft shapes with an edge and a little texture; transparent at the right when `c` is 4.
    fn picture(dir: &Path, c: usize) -> String {
        let (w, h) = (120, 88);
        let data = (0..w * h)
            .flat_map(|i| {
                let (x, y) = (i % w, i / w);
                let edge = if x + y > 100 { 60 } else { 0 };
                [(x * 2) as u8, (y + edge) as u8, ((x * y / 40 + (x ^ y) % 7) % 256) as u8, if x > 90 { 0 } else { 255 }][..c].to_vec()
            })
            .collect();
        let path = dir.join(format!("Moonforge.{c}.png"));
        std::fs::write(&path, image::encode::encode_png(Px::from_vec(w, h, c, data).view(), None).unwrap()).unwrap();
        path.to_string_lossy().into_owned()
    }

    fn request<'a>(path: &'a str, encoder: &'a str, opts: &'a Value) -> Request<'a> {
        Request { path, encoder, opts, slot: "a", id: 1 }
    }

    /// Every encoder there is, tracers included when they are built, on opaque and transparent images.
    #[test]
    fn every_encoder_round_trips() {
        let dir = folder("all");
        let engine = Engine::new(Path::new(env!("CARGO_MANIFEST_DIR")).join("encoders"));
        let (encoders, problems) = engine.encoders();
        assert!(problems.is_empty(), "{problems:?}");
        for path in [picture(&dir, 3), picture(&dir, 4)] {
            for e in &encoders {
                let mut variants = vec![json!({})];
                for p in e.params.as_array().unwrap() {
                    let key = p["key"].as_str().unwrap();
                    match p["options"].as_array() {
                        Some(options) => variants.extend(options.iter().map(|o| json!({ key: o[0] }))),
                        None => variants.extend([json!({ key: p["min"] }), json!({ key: p["max"] })]),
                    }
                }
                for opts in variants {
                    let r = request(&path, &e.id, &opts);
                    let (_, _, out) = engine.encode(&r).unwrap_or_else(|x| panic!("{} {opts}: {x}", e.id));
                    let lossless = e.format == "PNG" || opts["mode"] == "lossless";
                    let score = engine.score(&r).unwrap();
                    // at quality 100 an encoder may lose nothing: av1-tracer does since 0ea06fe
                    let may_be = lossless || opts["q"] == 100;
                    assert!(if score.psnr.is_none() { may_be } else { !lossless }, "{} {opts}: {score:?}", e.id);
                    let worst = [("q", "min"), ("d", "max")].iter().any(|(k, end)| e.params.as_array().unwrap().iter().any(|p| p["key"] == *k && opts[*k] == p[*end]));
                    assert!(worst || score.psnr.is_none_or(|p| p > 24.0), "{} {opts}: {score:?}", e.id);
                    if e.format != "JPEG" && path.contains(".4.") {
                        assert_eq!(out.image.c, 4, "{} lost the transparency", e.id);
                    }
                }
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn settings() {
        let params = json!([
            {"key": "mode", "type": "choice", "default": "lossy", "options": [["lossy", ""], ["lossless", ""]]},
            {"key": "q", "type": "number", "min": 0, "max": 100, "default": 80, "when": {"mode": "lossy"}},
            {"key": "speed", "type": "number", "min": 0, "max": 9, "default": 6},
        ]);
        assert_eq!(normalize(&params, &json!({"q": 300, "x": 1})), json!({"mode": "lossy", "q": 100, "speed": 6}));
        assert_eq!(normalize(&params, &json!({"mode": "lossless", "q": 3})), json!({"mode": "lossless", "speed": 6}));
        assert_eq!(normalize(&params, &json!({"mode": "?", "q": 72.5})), json!({"mode": "lossy", "q": 72.5, "speed": 6}));
        assert_eq!(summary(&params, &json!({"mode": "lossy", "q": 80, "speed": 6})), "q80");
        assert_eq!(summary(&params, &json!({"mode": "lossless", "speed": 2})), "lossless_speed2");
    }

    #[test]
    fn matching_saving_and_cancelling() {
        let dir = folder("match");
        let engine = Engine::new(dir.join("none"));
        let path = picture(&dir, 3);
        let q = |q: i32| json!({ "q": q });
        let (seventy, other) = (q(70), q(5));
        let size = engine.encode(&request(&path, "jpegli", &seventy)).unwrap().2.file.len() as f64;
        let found = engine.match_quality(&request(&path, "jpegli", &other), false, size).unwrap();
        let got = engine.encode(&request(&path, "jpegli", &q(found as i32))).unwrap().2.file.len() as f64;
        assert!((got / size - 1.0).abs() < 0.02, "{got} for {size}");
        let target = engine.score(&request(&path, "libwebp", &seventy)).unwrap().ssimulacra2.unwrap();
        let found = engine.match_quality(&request(&path, "mozjpeg", &other), true, target).unwrap();
        let got = engine.score(&request(&path, "mozjpeg", &q(found as i32))).unwrap().ssimulacra2.unwrap();
        assert!((got - target).abs() < 4.0, "{got} for {target}");
        assert!(engine.match_quality(&request(&path, "oxipng", &other), false, size).is_err());

        // the file has the bytes that were shown, and nothing is overwritten
        let shown = engine.encode(&request(&path, "jpegli", &seventy)).unwrap().2;
        let first = engine.save(&request(&path, "jpegli", &seventy)).unwrap().0;
        let second = engine.save(&request(&path, "jpegli", &seventy)).unwrap().0;
        assert!(first.ends_with("Moonforge.3_jpegli_q70.jpg") && second.ends_with("Moonforge.3_jpegli_q70 (2).jpg"));
        assert_eq!(std::fs::read(first).unwrap(), shown.file);

        // an older request stops, the other slot goes on
        engine.begin("a", 5);
        assert_eq!(engine.encode(&request(&path, "aom", &other)).err().unwrap().kind, ErrorKind::Cancelled);
        assert!(engine.encode(&Request { slot: "b", ..request(&path, "aom", &other) }).is_ok());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
