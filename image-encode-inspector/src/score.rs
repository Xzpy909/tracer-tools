//! How close an encoded image is to its source, on the graphics card when Vship is there and otherwise with fast-ssim2.
//! Transparent images are compared on white.

use crate::vship::{Planar, Vship};
use crate::{failed, Error, ErrorKind};
use enough::{Stop, StopReason};
use fast_ssim2::{compute_ssimulacra2_with_config, PixelFormat, PixelView, Ssimulacra2Config, StripConfig};
use image::encode::flatten_rgb;
use image::px::Px;
use rayon::prelude::*;

/// Images with more pixels are scored in overlapping strips, because the whole image takes about 100 bytes per pixel.
/// The score then differs by a few tenths.
const LARGE: usize = 40_000_000;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Score {
    /// 100: the same; 90: hard to tell apart; 70: good; below 50: visibly worse. None: the image is too small
    pub ssimulacra2: Option<f64>,
    /// decibels over all three colors; None: every pixel is the same
    pub psnr: Option<f64>,
    /// only with Vship: the 3-norm; 0: the same, about 1: where differences become visible
    pub butteraugli: Option<f64>,
    /// only with Vship, in JOD; 10: the same
    pub cvvdp: Option<f64>,
    /// what computed the scores: those of different programs are not comparable. Empty when nothing was needed
    pub scorer: String,
    /// why Vship did not do it
    pub problem: Option<String>,
}

struct StopWhen<'a>(&'a (dyn Fn() -> bool + Sync));

impl Stop for StopWhen<'_> {
    fn check(&self) -> Result<(), StopReason> {
        if (self.0)() { Err(StopReason::Cancelled) } else { Ok(()) }
    }
}

fn strips() -> StripConfig {
    StripConfig::new(1024).with_halo_rows(320).with_parallel_strips(true)
}

pub fn score(source: &Px, encoded: &Px, vship: Result<&Vship, &str>, cancelled: &(dyn Fn() -> bool + Sync)) -> Result<Score, Error> {
    let (a, b) = (flatten_rgb(source.view()), flatten_rgb(encoded.view()));
    let squares = |(a, b): (&[u8], &[u8])| a.iter().zip(b).map(|(&a, &b)| (a.abs_diff(b) as u64).pow(2)).sum::<u64>();
    let sum: u64 = a.par_chunks(1 << 16).zip(b.par_chunks(1 << 16)).map(squares).sum();
    if sum == 0 {
        return Ok(Score { ssimulacra2: Some(100.0), butteraugli: Some(0.0), cvvdp: Some(10.0), ..Default::default() });
    }
    let psnr = Some(10.0 * (255.0 * 255.0 * a.len() as f64 / sum as f64).log10());
    let (w, h) = (source.w, source.h);
    if w < 8 || h < 8 {
        return Ok(Score { psnr, ..Default::default() });
    }
    let on_card = vship.map_err(str::to_string).and_then(|v| {
        let s = v.score(&Planar::new(&a, w, h), &Planar::new(&b, w, h), cancelled).map_err(|e| e.message)?;
        Ok(Score { ssimulacra2: Some(s.ssimulacra2), psnr, butteraugli: s.butteraugli, cvvdp: s.cvvdp, scorer: v.name.clone(), problem: None })
    });
    if cancelled() {
        return Err(Error::new(ErrorKind::Cancelled, "cancelled"));
    }
    let problem = match on_card {
        Ok(score) => return Ok(score),
        Err(problem) => problem,
    };
    let stop = StopWhen(cancelled);
    let mut config = Ssimulacra2Config::default().with_stop(&stop);
    if w * h > LARGE {
        config = config.with_strip(strips());
    }
    let error = |e: &dyn std::fmt::Display| if cancelled() { Error::new(ErrorKind::Cancelled, "cancelled") } else { failed(format!("SSIMULACRA 2: {e}")) };
    let a = PixelView::new(&a, w as u32, h as u32, w * 3, PixelFormat::RGB8_SRGB).map_err(|e| error(&e))?;
    let b = PixelView::new(&b, w as u32, h as u32, w * 3, PixelFormat::RGB8_SRGB).map_err(|e| error(&e))?;
    let ssimulacra2 = compute_ssimulacra2_with_config(&a, &b, &config).map_err(|e| error(&e))?;
    Ok(Score { ssimulacra2: Some(ssimulacra2), psnr, scorer: "fast-ssim2 on the CPU".into(), problem: Some(problem), ..Default::default() })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn score(a: &Px, b: &Px) -> Score {
        super::score(a, b, Err("none"), &|| false).unwrap()
    }

    #[test]
    fn scores() {
        let (w, h) = (64, 48);
        let a = Px::from_vec(w, h, 3, (0..w * h * 3).map(|i| (i * 7 % 251) as u8).collect());
        assert_eq!((score(&a, &a).ssimulacra2, score(&a, &a).psnr), (Some(100.0), None));
        let slightly = Px { data: a.data.iter().map(|v| v ^ 1).collect(), ..a.clone() };
        let badly = Px { data: a.data.iter().map(|v| v / 2).collect(), ..a.clone() };
        let (s, b) = (score(&a, &slightly), score(&a, &badly));
        assert!((s.psnr.unwrap() - 48.13).abs() < 0.01);
        assert!(s.ssimulacra2 > b.ssimulacra2 && s.psnr > b.psnr);
        // too small for SSIMULACRA 2, and transparent pixels don't count
        let c = Px::from_vec(1, 2, 4, vec![9, 9, 9, 0, 1, 2, 3, 255]);
        let d = Px::from_vec(1, 2, 4, vec![200, 0, 9, 0, 1, 2, 3, 255]);
        assert_eq!(score(&c, &d).psnr, None);
        let e = Px::from_vec(1, 2, 4, vec![9, 9, 9, 255, 1, 2, 3, 255]);
        assert_eq!(score(&c, &e).ssimulacra2, None);
    }

    #[test]
    fn strips_give_almost_the_same_score() {
        let (w, h) = (900, 2600);
        let a: Vec<u8> = (0..w * h * 3).map(|i| ((i / 3 % w * 7 / 50) ^ (i / 3 / w * 3 / 20) ^ (i * 2654435761 >> 13) % 9) as u8).collect();
        let b: Vec<u8> = a.iter().enumerate().map(|(i, v)| v / 6 * 6 + (i / 4000 % 4) as u8).collect();
        let view = |px| PixelView::new(px, w as u32, h as u32, w * 3, PixelFormat::RGB8_SRGB).unwrap();
        let get = |config| compute_ssimulacra2_with_config(&view(&a), &view(&b), &config).unwrap();
        let (in_strips, at_once) = (get(Ssimulacra2Config::default().with_strip(strips())), get(Ssimulacra2Config::default()));
        assert!((in_strips - at_once).abs() < 0.5, "{in_strips} {at_once}");
        let px = |v: &[u8]| Px::from_vec(w, h, 3, v.to_vec());
        assert_eq!(score(&px(&a), &px(&b)).ssimulacra2, Some(at_once));
        assert_eq!(super::score(&px(&a), &px(&b), Err("none"), &|| true).unwrap_err().kind, ErrorKind::Cancelled);
    }
}
