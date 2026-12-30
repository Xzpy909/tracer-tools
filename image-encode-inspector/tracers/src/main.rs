//! The tracer encoders behind a tiny protocol, one process per encode.
//!
//! - `tracers list` prints a JSON array of encoders: `id`, `name`, `version`, `format` (WEBP, PNG, JPEG, AVIF or
//!   GIF) and `params`, the settings. The inspector builds its controls from `params`, so a new setting only
//!   needs a line here. A `note` is shown below the name.
//! - `tracers encode <id>` reads a JSON line `{"w","h","c","icc","opts"}` from stdin (`c`: 3 or 4 channels, `icc`:
//!   the color profile's length), then the profile, then the pixels (8 bits per channel). It answers with a JSON
//!   line, `{"ok":true,"ms":…}` followed by the encoded file, or `{"ok":false,"error":…}`.
//!
//! Any program that does the same can go into the tracers folder.

use serde_json::{json, Value};
use std::io::{BufRead, Read, Write};
use std::time::Instant;

type Failure = Box<dyn std::error::Error>;

struct Input {
    w: u32,
    h: u32,
    /// 3 (RGB) or 4 (RGBA)
    c: usize,
    icc: Vec<u8>,
    pixels: Vec<u8>,
    opts: Value,
}

impl Input {
    fn text(&self, key: &str) -> &str {
        self.opts[key].as_str().unwrap_or_default()
    }

    fn number(&self, key: &str, default: f64) -> f64 {
        self.opts[key].as_f64().unwrap_or(default)
    }

    fn icc(&self) -> Option<Vec<u8>> {
        Some(self.icc.clone()).filter(|p| !p.is_empty())
    }

    /// RGB, transparent images onto white.
    fn on_white(&self) -> Vec<u8> {
        if self.c == 3 {
            return self.pixels.clone();
        }
        let blend = |v: u8, a: u8| ((v as u32 * a as u32 + 255 * (255 - a as u32) + 127) / 255) as u8;
        self.pixels.chunks_exact(4).flat_map(|p| [blend(p[0], p[3]), blend(p[1], p[3]), blend(p[2], p[3])]).collect()
    }
}

fn list() -> Value {
    let quality = |default: u8| json!({"key": "q", "label": "Quality", "type": "number", "min": 0, "max": 100, "step": 1, "default": default});
    let choice = |key: &str, label: &str, default: &str, options: &[[&str; 2]]| {
        json!({"key": key, "label": label, "type": "choice", "default": default, "options": options})
    };
    let mut webp_quality = quality(80);
    webp_quality["when"] = json!({"mode": "lossy"});
    json!([
        {"id": "webp-tracer", "name": "webp-tracer", "version": env!("TRACER_WEBP"), "format": "WEBP", "params": [
            choice("mode", "Mode", "lossy", &[["lossy", "Lossy"], ["lossless", "Lossless"]]),
            webp_quality,
            choice("effort", "Effort", "default", &[["fast", "Fast"], ["default", "Default"], ["best", "Best"]]),
        ]},
        {"id": "jpeg-tracer", "name": "jpeg-tracer", "version": env!("TRACER_JPEG"), "format": "JPEG", "params": [
            {"key": "q", "label": "Quality", "type": "number", "min": 1, "max": 100, "step": 1, "default": 85},
            choice("chroma", "Chroma", "444", &[["444", "4:4:4"], ["422", "4:2:2"], ["420", "4:2:0"], ["auto", "Auto"]]),
            choice("scan", "Scans", "progressive", &[["progressive", "Progressive"], ["baseline", "Baseline"]]),
        ]},
        {"id": "png-tracer", "name": "png-tracer", "version": env!("TRACER_PNG"), "format": "PNG", "params": [
            choice("effort", "Effort", "balanced", &[["fast", "Fast"], ["balanced", "Balanced"], ["best", "Best"]]),
            choice("reduce", "Reduce format", "on", &[["on", "On"], ["off", "Off"]]),
        ]},
        {"id": "av1-tracer", "name": "av1-tracer", "version": env!("TRACER_AV1"), "format": "AVIF", "params": [
            quality(80),
            {"key": "speed", "label": "Speed", "type": "number", "min": 0, "max": av1_tracer::EncoderSettings::MAX_SPEED, "step": 1, "default": 2},
            choice("chroma", "Chroma", "444", &[["444", "4:4:4"], ["422", "4:2:2"], ["420", "4:2:0"]]),
            choice("depth", "Bit depth", "10", &[["8", "8-bit"], ["10", "10-bit"], ["12", "12-bit"]]),
        ]},
        {"id": "av2-tracer", "name": "av2-tracer (experimental)", "version": env!("TRACER_AV2"), "format": "AVIF",
            "note": "AVIF with AV2 isn't standardized yet. Most programs can't open these files, and later versions may not either.",
            "params": [
                quality(80),
                {"key": "speed", "label": "Speed", "type": "number", "min": 0, "max": av2_tracer::EncoderSettings::MAX_SPEED, "step": 1, "default": 2},
                choice("chroma", "Chroma", "444", &[["444", "4:4:4"], ["422", "4:2:2"], ["420", "4:2:0"]]),
                choice("depth", "Bit depth", "10", &[["8", "8-bit"], ["10", "10-bit"]]),
            ]},
        {"id": "gif-tracer", "name": "gif-tracer", "version": env!("TRACER_GIF"), "format": "GIF", "params": [
            choice("dither", "Dithering", "diffusion", &[["diffusion", "Diffusion"], ["none", "None"]]),
        ]},
    ])
}

fn webp(i: &Input) -> Result<Vec<u8>, Failure> {
    use webp_tracer::{encode, encode_lossy, write_metadata, ColorType, Effort, Metadata};
    let color = if i.c == 4 { ColorType::Rgba8 } else { ColorType::Rgb8 };
    let effort = match i.text("effort") {
        "fast" => Effort::Fast,
        "best" => Effort::Best,
        _ => Effort::Default,
    };
    let file = match i.text("mode") {
        "lossless" => encode(&i.pixels, i.w, i.h, color, effort)?,
        _ => encode_lossy(&i.pixels, i.w, i.h, color, i.number("q", 80.0) as f32, effort)?,
    };
    match i.icc() {
        Some(icc) => Ok(write_metadata(&file, &Metadata { icc_profile: Some(icc), ..Metadata::default() })?),
        None => Ok(file),
    }
}

fn jpeg(i: &Input) -> Result<Vec<u8>, Failure> {
    use jpeg_tracer::{Encoder, PixelFormat, Subsampling};
    let encoder = Encoder::new(i.w, i.h, PixelFormat::Rgb8)
        .quality(i.number("q", 85.0) as u8)
        .progressive(i.text("scan") != "baseline")
        .icc_profile(&i.icc);
    let encoder = match i.text("chroma") {
        "444" => encoder.subsampling(Subsampling::Yuv444),
        "422" => encoder.subsampling(Subsampling::Yuv422),
        "420" => encoder.subsampling(Subsampling::Yuv420),
        _ => encoder,
    };
    Ok(encoder.encode(&i.on_white())?)
}

fn png(i: &Input) -> Result<Vec<u8>, Failure> {
    use png_tracer::{ColorType, Effort, Encoder, IccProfile, Info};
    let mut info = Info::new(i.w, i.h, if i.c == 4 { ColorType::Rgba } else { ColorType::Rgb }, 8);
    info.metadata.icc_profile = i.icc().map(|data| IccProfile { name: "ICC Profile".into(), data });
    let effort = match i.text("effort") {
        "fast" => Effort::Fast,
        "best" => Effort::Best,
        _ => Effort::Balanced,
    };
    Ok(Encoder::new(info).effort(effort).optimize_format(i.text("reduce") != "off").encode(&i.pixels)?)
}

fn avif(i: &Input) -> Result<Vec<u8>, Failure> {
    use av1_tracer::avif::{encode, EncodeOptions, Image};
    use av1_tracer::ChromaLayout;
    let mut image = Image::srgb(i.w, i.h, i.c as u32, i.pixels.clone());
    image.icc_profile = i.icc();
    let mut options = EncodeOptions::default();
    options.quality = i.number("q", 80.0) as u8;
    options.speed = i.number("speed", 2.0) as u8;
    options.layout = Some(match i.text("chroma") {
        "420" => ChromaLayout::Yuv420,
        "422" => ChromaLayout::Yuv422,
        _ => ChromaLayout::Yuv444,
    });
    options.bit_depth = Some(i.text("depth").parse().unwrap_or(10));
    Ok(encode(&image, &options)?)
}

/// AVIF with AV2 instead of AV1.
fn avif2(i: &Input) -> Result<Vec<u8>, Failure> {
    use av2_tracer::avif::{encode, EncodeOptions, Image};
    use av2_tracer::ChromaLayout;
    let mut image = Image::srgb(i.w, i.h, i.c as u32, i.pixels.clone());
    image.icc_profile = i.icc();
    let mut options = EncodeOptions::default();
    options.quality = i.number("q", 80.0) as u8;
    options.speed = i.number("speed", 2.0) as u8;
    options.layout = Some(match i.text("chroma") {
        "420" => ChromaLayout::Yuv420,
        "422" => ChromaLayout::Yuv422,
        _ => ChromaLayout::Yuv444,
    });
    options.bit_depth = Some(i.text("depth").parse().unwrap_or(10));
    Ok(encode(&image, &options)?)
}

fn gif(i: &Input) -> Result<Vec<u8>, Failure> {
    use gif_tracer::{encode, ColorType, Dithering};
    let color = if i.c == 4 { ColorType::Rgba8 } else { ColorType::Rgb8 };
    let dithering = if i.text("dither") == "none" { Dithering::None } else { Dithering::Diffusion };
    Ok(encode(&i.pixels, i.w, i.h, color, dithering)?)
}

fn read_input() -> Result<Input, Failure> {
    let mut stdin = std::io::stdin().lock();
    let mut line = String::new();
    stdin.read_line(&mut line)?;
    let head: Value = serde_json::from_str(&line)?;
    let size = |key: &str| head[key].as_u64().ok_or_else(|| format!("no {key:?} in the request"));
    let (w, h, c) = (size("w")?, size("h")?, size("c")?);
    if !matches!(c, 3 | 4) {
        return Err(format!("{c} channels").into());
    }
    let mut icc = vec![0; size("icc")? as usize];
    stdin.read_exact(&mut icc)?;
    let mut pixels = vec![0; (w * h * c) as usize];
    stdin.read_exact(&mut pixels)?;
    Ok(Input { w: w.try_into()?, h: h.try_into()?, c: c as usize, icc, pixels, opts: head["opts"].clone() })
}

fn run(id: &str) -> Result<(Vec<u8>, f64), Failure> {
    let input = read_input()?;
    let start = Instant::now();
    let file = match id {
        "webp-tracer" => webp(&input),
        "jpeg-tracer" => jpeg(&input),
        "png-tracer" => png(&input),
        "av1-tracer" => avif(&input),
        "av2-tracer" => avif2(&input),
        "gif-tracer" => gif(&input),
        _ => Err(format!("no encoder {id:?}").into()),
    }?;
    Ok((file, start.elapsed().as_secs_f64() * 1000.0))
}

fn main() -> std::io::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut out = std::io::stdout().lock();
    match args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["list"] => writeln!(out, "{}", list()),
        ["encode", id] => {
            match run(id) {
                Ok((file, ms)) => {
                    writeln!(out, "{}", json!({"ok": true, "ms": ms}))?;
                    out.write_all(&file)?;
                }
                Err(e) => writeln!(out, "{}", json!({"ok": false, "error": e.to_string()}))?,
            }
            out.flush()
        }
        _ => {
            eprintln!("usage: tracers list | tracers encode <id>");
            std::process::exit(2);
        }
    }
}
