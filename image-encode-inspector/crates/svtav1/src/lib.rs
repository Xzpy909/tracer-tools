//! SVT-AV1-HDR (built from source by build.rs), one still picture at a time: `--avif 1`, constant quality, full
//! range. The C side is src/shim.c.

use std::ffi::{c_char, c_int, c_uint, c_ushort, CStr, CString};
use std::sync::Mutex;

/// The tunes that work for still images (`--tune`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tune {
    Vq = 0,
    Psnr = 1,
    Ssim = 2,
    /// what its README recommends for still images
    Iq = 3,
    MsSsim = 4,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Params {
    pub width: u32,
    pub height: u32,
    /// 8 or 10
    pub depth: u8,
    /// 4:2:0 instead of 4:4:4
    pub i420: bool,
    /// 0..=70 in steps of 0.25, lower is better
    pub crf: f64,
    /// crf ignored
    pub lossless: bool,
    /// 0..=9 for still images, lower is slower and better
    pub preset: u8,
    pub tune: Tune,
    /// tag the stream as BT.709 primaries, sRGB transfer, BT.709 matrix
    pub color: bool,
}

const MIN_SIDE: usize = 16;

extern "C" {
    #[allow(clippy::too_many_arguments)]
    fn svt_shim_encode(
        width: c_uint, height: c_uint, depth: c_uint, yuv444: c_int, options: *const *const c_char, planes: *const *const c_ushort,
        out: *mut *mut u8, out_len: *mut usize, err: *mut c_char, err_len: usize,
    ) -> c_int;
    fn svt_shim_free(p: *mut u8);
    fn svt_shim_version() -> *const c_char;
}

/// The library's version, e.g. "4.3.2".
pub fn version() -> String {
    let text = unsafe { CStr::from_ptr(svt_shim_version()) }.to_string_lossy();
    text.trim_start_matches('v').split('-').next().unwrap_or_default().to_string()
}

/// Encodes one still picture: Y, Cb, Cr as tightly packed samples of `depth` bits. The AV1 OBU stream.
pub fn encode(p: &Params, planes: [&[u16]; 3]) -> Result<Vec<u8>, String> {
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    if !matches!(p.depth, 8 | 10) {
        return Err(format!("SVT-AV1-HDR: {}-bit not supported", p.depth));
    }
    let (w, h) = (p.width as usize, p.height as usize);
    // 4.3.2 writes past its buffers and takes the program down with images of up to 8 x 8 pixels
    if w < MIN_SIDE || h < MIN_SIDE {
        return Err(format!("SVT-AV1-HDR: {w} x {h} is too small, it needs at least {MIN_SIDE} x {MIN_SIDE} pixels"));
    }
    let (cw, ch) = if p.i420 { (w.div_ceil(2), h.div_ceil(2)) } else { (w, h) };
    for (plane, needed) in planes.iter().zip([w * h, cw * ch, cw * ch]) {
        if plane.len() != needed {
            return Err(format!("SVT-AV1-HDR: a plane has {} samples, {needed} needed", plane.len()));
        }
    }
    let mut options = vec![
        ("avif", "1".to_string()),
        ("preset", p.preset.to_string()),
        ("tune", (p.tune as u8).to_string()),
        ("color-range", "1".into()),
    ];
    if p.lossless {
        options.push(("lossless", "1".into()));
    } else {
        options.push(("crf", format!("{:.2}", p.crf)));
    }
    if p.color {
        options.extend([("color-primaries", "1".into()), ("transfer-characteristics", "13".into()), ("matrix-coefficients", "1".into())]);
    }
    let texts: Vec<CString> = options.into_iter().flat_map(|(k, v)| [CString::new(k).unwrap(), CString::new(v).unwrap()]).collect();
    let mut pointers: Vec<*const c_char> = texts.iter().map(|t| t.as_ptr()).collect();
    pointers.push(std::ptr::null());
    let planes = planes.map(|p| p.as_ptr());
    let (mut out, mut len) = (std::ptr::null_mut::<u8>(), 0usize);
    let mut err = [0 as c_char; 600];
    let _turn = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let failed = unsafe {
        svt_shim_encode(p.width, p.height, p.depth.into(), (!p.i420).into(), pointers.as_ptr(), planes.as_ptr(), &mut out, &mut len, err.as_mut_ptr(), err.len())
    };
    if failed != 0 {
        return Err(unsafe { CStr::from_ptr(err.as_ptr()) }.to_string_lossy().into_owned());
    }
    let stream = unsafe { std::slice::from_raw_parts(out, len) }.to_vec();
    unsafe { svt_shim_free(out) };
    Ok(stream)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_444_and_420() {
        for (w, h) in [(16u32, 16u32), (37, 21)] {
            for (i420, tune, lossless) in [(false, Tune::Iq, false), (true, Tune::Iq, false), (false, Tune::MsSsim, false), (true, Tune::Iq, true)] {
                let p = Params { width: w, height: h, depth: 10, i420, crf: 30.25, lossless, preset: 6, tune, color: true };
                let n = (w * h) as usize;
                let c = if i420 { (w.div_ceil(2) * h.div_ceil(2)) as usize } else { n };
                let y: Vec<u16> = (0..n).map(|i| (i * 7 % 1024) as u16).collect();
                let stream = encode(&p, [&y, &vec![512; c], &vec![512; c]]).unwrap();
                // temporal delimiter, then the sequence header: its first 3 bits are the profile, 1 is 4:4:4
                assert_eq!(stream[2] >> 3 & 15, 1);
                assert_eq!(stream[4] >> 5, if i420 { 0 } else { 1 });
                assert!(encode(&p, [&y, &y[1..], &y]).is_err());
            }
        }
        assert!(version().starts_with("4."), "{}", version());
    }

    #[test]
    fn says_what_is_wrong() {
        let p = Params { width: 8, height: 8, depth: 10, i420: false, crf: 30.0, lossless: false, preset: 4, tune: Tune::Iq, color: true };
        let flat = vec![512; 16 * 16];
        assert!(encode(&p, [&flat[..64]; 3]).unwrap_err().contains("too small"));
        let error = encode(&Params { width: 16, height: 16, crf: 90.0, ..p }, [&flat; 3]).unwrap_err();
        assert!(error.contains("CRF must be"), "{error}");
    }
}
