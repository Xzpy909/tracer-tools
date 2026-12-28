//! The encoders everybody uses, built into the program.

use crate::{failed, Encoder, Error, Job, Origin};
use image::encode::{encode_png, encode_webp, flatten_rgb, AvifOpts};
use serde_json::{json, Value};

fn quality(min: u32, default: u32) -> Value {
    json!({"key": "q", "label": "Quality", "type": "number", "min": min, "max": 100, "step": 1, "default": default})
}

fn number(key: &str, label: &str, min: u32, max: u32, default: u32) -> Value {
    json!({"key": key, "label": label, "type": "number", "min": min, "max": max, "step": 1, "default": default})
}

fn choice(key: &str, label: &str, default: &str, options: &[[&str; 2]]) -> Value {
    json!({"key": key, "label": label, "type": "choice", "default": default, "options": options})
}

/// `param`, shown only while the setting `key` is `value`.
fn when(mut param: Value, key: &str, value: &str) -> Value {
    param["when"] = json!({ key: value });
    param
}

const CHROMA: &[[&str; 2]] = &[["444", "4:4:4"], ["420", "4:2:0"]];

pub fn list() -> Vec<Encoder> {
    let encoder = |id: &str, version: &str, format: &str, params: Value| Encoder {
        id: id.into(),
        name: id.into(),
        version: version.into(),
        format: format.into(),
        params,
        note: String::new(),
        origin: Origin::Standard,
        stamp: String::new(),
    };
    vec![
        encoder("libwebp", "1.6", "WEBP", json!([
            choice("mode", "Mode", "lossy", &[["lossy", "Lossy"], ["lossless", "Lossless"]]),
            when(quality(0, 80), "mode", "lossy"),
            number("method", "Method", 0, 6, 6),
            when(choice("sharp", "Sharp YUV", "off", &[["off", "Off"], ["on", "On"]]), "mode", "lossy"),
        ])),
        encoder("jpegli", "", "JPEG", json!([
            choice("mode", "Mode", "quality", &[["quality", "Quality"], ["distance", "Distance"]]),
            when(quality(1, 85), "mode", "quality"),
            when(json!({"key": "d", "label": "Distance", "type": "number", "min": 0, "max": 10, "step": 0.05, "default": 1}), "mode", "distance"),
            choice("chroma", "Chroma", "444", CHROMA),
        ])),
        encoder("mozjpeg", "", "JPEG", json!([
            quality(1, 85),
            choice("chroma", "Chroma", "444", CHROMA),
        ])),
        encoder("zlib PNG", "level 9", "PNG", json!([])),
        encoder("oxipng", "10", "PNG", json!([number("level", "Level", 0, 6, 4)])),
        encoder("aom", image::aom::version().trim_start_matches('v'), "AVIF", json!([
            quality(0, 80),
            number("speed", "Speed", 0, 9, 6),
            choice("chroma", "Chroma", "444", CHROMA),
            choice("tune", "Tune", "iq", &[["iq", "IQ"], ["ssim", "SSIM"], ["psnr", "PSNR"]]),
            choice("depth", "Bit depth", "10", &[["8", "8-bit"], ["10", "10-bit"]]),
        ])),
        // The defaults are its README's for still images: --tune 3 --crf 30 --preset 4 --avif 1 (quality 57 is CRF 30)
        encoder("SVT-AV1-HDR", &image::svtav1::version(), "AVIF", json!([
            quality(0, 57),
            number("preset", "Preset", 0, 9, 4),
            choice("chroma", "Chroma", "444", CHROMA),
            choice("tune", "Tune", "iq", &[["iq", "IQ"], ["ms-ssim", "MS-SSIM"], ["ssim", "SSIM"], ["vq", "VQ"], ["psnr", "PSNR"]]),
            choice("depth", "Bit depth", "10", &[["8", "8-bit"], ["10", "10-bit"]]),
        ])),
        encoder("gif crate", "NeuQuant", "GIF", json!([number("speed", "Speed", 1, 30, 10)])),
    ]
}

pub fn encode(id: &str, job: &Job) -> Result<Vec<u8>, Error> {
    let (image, icc, opts) = (job.image, job.icc.filter(|p| !p.is_empty()), job.opts);
    let text = |key: &str| opts[key].as_str().unwrap_or_default();
    let number = |key: &str, default: f64| opts[key].as_f64().unwrap_or(default);
    match id {
        "libwebp" => {
            let method = number("method", 6.0) as i32;
            match text("mode") {
                // the usual "-q 100 -m <method> -exact": the pixels stay as they are, transparent ones included
                "lossless" => encode_webp(image, true, 100.0, method, true, false, icc),
                _ => encode_webp(image, false, number("q", 80.0) as f32, method, false, text("sharp") == "on", icc),
            }
        }
        "jpegli" => {
            use image::jpegli::{encode, Params};
            let mut params = match text("mode") {
                "distance" => Params::distance(number("d", 1.0) as f32),
                _ => Params::quality(number("q", 85.0) as u8),
            };
            params.subsample420 = text("chroma") == "420";
            encode(&flatten_rgb(image), image.w, image.h, 3, &params, icc).map_err(failed)
        }
        "mozjpeg" => mozjpeg(job, number("q", 85.0) as f32, text("chroma") == "420"),
        "zlib PNG" => encode_png(image, icc),
        "oxipng" => {
            let color = if image.c == 4 { oxipng::ColorType::RGBA } else { oxipng::ColorType::RGB { transparent_color: None } };
            let png = |e: oxipng::PngError| failed(format!("oxipng: {e}"));
            let mut raw = oxipng::RawImage::new(image.w as u32, image.h as u32, color, oxipng::BitDepth::Eight, image.data.to_vec()).map_err(png)?;
            if let Some(icc) = icc {
                raw.add_icc_profile(icc);
            }
            raw.create_optimized_png(&oxipng::Options::from_preset(number("level", 4.0) as u8)).map_err(png)
        }
        "aom" => {
            let mut opts = opts.clone();
            opts["depth"] = json!(text("depth").parse::<u8>().unwrap_or(10));
            image::avif::encode_aom(image.data, image.w, image.h, image.c, &AvifOpts::from(Some(&opts))?, icc)
        }
        "SVT-AV1-HDR" => {
            use image::svtav1::Tune;
            let tune = match text("tune") {
                "ms-ssim" => Tune::MsSsim,
                "ssim" => Tune::Ssim,
                "vq" => Tune::Vq,
                "psnr" => Tune::Psnr,
                _ => Tune::Iq,
            };
            let depth = text("depth").parse().unwrap_or(10);
            image::avif::encode_svt(image.data, image.w, image.h, image.c, number("q", 57.0), number("preset", 4.0) as u8, tune, text("chroma") == "420", depth, icc)
        }
        "gif crate" => gif(job, number("speed", 10.0) as i32),
        _ => Err(failed(format!("no encoder {id:?}"))),
    }
}

fn mozjpeg(job: &Job, quality: f32, i420: bool) -> Result<Vec<u8>, Error> {
    let (w, h) = (job.image.w, job.image.h);
    if w > 65500 || h > 65500 {
        return Err(failed(format!("mozjpeg: {w} x {h} is too large for a JPEG")));
    }
    let (rgb, icc) = (flatten_rgb(job.image), job.icc.filter(|p| !p.is_empty()));
    // mozjpeg reports errors by unwinding
    let encoded = std::panic::catch_unwind(|| -> std::io::Result<Vec<u8>> {
        let mut c = mozjpeg::Compress::new(mozjpeg::ColorSpace::JCS_RGB);
        c.set_size(w, h);
        c.set_quality(quality);
        c.set_progressive_mode();
        c.set_optimize_scans(true);
        let chroma = if i420 { (2, 2) } else { (1, 1) };
        c.set_chroma_sampling_pixel_sizes(chroma, chroma);
        let mut c = c.start_compress(Vec::new())?;
        if let Some(icc) = icc {
            c.write_icc_profile(icc);
        }
        c.write_scanlines(&rgb)?;
        c.finish()
    });
    match encoded {
        Ok(result) => result.map_err(|e| failed(format!("mozjpeg: {e}"))),
        Err(reason) => Err(failed(format!("mozjpeg: {}", reason.downcast_ref::<String>().map_or("could not encode this image", |r| r)))),
    }
}

fn gif(job: &Job, speed: i32) -> Result<Vec<u8>, Error> {
    let image = job.image;
    let (Ok(w), Ok(h)) = (u16::try_from(image.w), u16::try_from(image.h)) else {
        return Err(failed(format!("gif: {} x {} is too large for a GIF", image.w, image.h)));
    };
    let mut pixels = image.data.to_vec();
    let frame = if image.c == 4 { gif::Frame::from_rgba_speed(w, h, &mut pixels, speed) } else { gif::Frame::from_rgb_speed(w, h, &pixels, speed) };
    let error = |e: gif::EncodingError| failed(format!("gif: {e}"));
    let mut out = Vec::new();
    let mut encoder = gif::Encoder::new(&mut out, w, h, &[]).map_err(error)?;
    encoder.write_frame(&frame).map_err(error)?;
    drop(encoder);
    Ok(out)
}
