//! Scores an image on the graphics card and on the CPU, to compare them: score LIBVSHIP SOURCE ENCODED...

use image::decode::decode;
use image::px::Px;
use inspector::score::score;
use inspector::vship::Vship;
use std::path::Path;
use std::time::Instant;

fn open(path: &str) -> Px {
    let ext = Path::new(path).extension().unwrap_or_default().to_string_lossy().into_owned();
    decode(&std::fs::read(path).unwrap_or_else(|e| panic!("{path}: {e}")), &ext).unwrap_or_else(|e| panic!("{path}: {e}")).into()
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [library, source, encoded @ ..] = &args[..] else { panic!("score LIBVSHIP SOURCE ENCODED...") };
    let t = Instant::now();
    let vship = Vship::load(Path::new(library));
    println!("{} loaded in {:.0?}", vship.as_ref().map_or_else(|e| e.as_str(), |v| &v.name), t.elapsed());
    let source = open(source);
    for path in encoded {
        let encoded = open(path);
        println!("{path}: {} x {}", encoded.w, encoded.h);
        for vship in [vship.as_ref().map_err(String::as_str), vship.as_ref().map_err(String::as_str), Err("the CPU was asked for")] {
            let t = Instant::now();
            println!("  {:?} in {:.0?}", score(&source, &encoded, vship, &|| false).unwrap(), t.elapsed());
        }
    }
}
