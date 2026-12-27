//! Paths → the image files in them (folders walked in sorted order), and URL unquoting.

use std::path::Path;

/// The files the file list takes.
pub const IMAGE_EXTS: &[&str] = &[
    ".jpg", ".jpeg", ".png", ".webp", ".bmp", ".gif", ".tif", ".tiff", ".avif", ".heic", ".heif", ".hif", ".jxl",
    ".ico", ".ppm", ".pgm", ".tga",
];

fn is_image(name: &str) -> bool {
    // os.path.splitext: the extension starts at the last dot that isn't leading
    let stem = name.trim_start_matches('.');
    match stem.rfind('.') {
        Some(i) => {
            let ext = stem[i..].to_lowercase();
            IMAGE_EXTS.contains(&ext.as_str())
        }
        None => false,
    }
}

/// os.path.join(root, name)
fn join(root: &str, name: &str) -> String {
    let seps: &[char] = if cfg!(windows) { &['/', '\\'] } else { &['/'] };
    if root.is_empty() || root.ends_with(seps) || (cfg!(windows) && root.len() == 2 && root.ends_with(':')) {
        format!("{root}{name}")
    } else {
        format!("{root}{}{name}", std::path::MAIN_SEPARATOR)
    }
}

/// os.walk(top) in sorted order (dirs.sort(), sorted(names)), without following links to folders.
fn walk(top: &str, out: &mut Vec<String>) {
    let Ok(rd) = std::fs::read_dir(top) else { return };
    let (mut dirs, mut files) = (vec![], vec![]);
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        // os.walk: a folder (or a link to one) goes to dirs, everything else to names
        let is_dir = std::fs::metadata(e.path()).map(|m| m.is_dir()).unwrap_or(false);
        let is_link = e.file_type().map(|t| t.is_symlink()).unwrap_or(false);
        if is_dir {
            if !is_link {
                dirs.push(name);
            }
        } else {
            files.push(name);
        }
    }
    files.sort();
    dirs.sort();
    for n in files {
        if is_image(&n) {
            out.push(join(top, &n));
        }
    }
    for d in dirs {
        walk(&join(top, &d), out);
    }
}

/// Files → themselves when they are images, folders → the images in them (all
/// levels, sorted), anything else left out.
pub fn collect(paths: &[String]) -> Vec<String> {
    let mut files = vec![];
    for p in paths {
        if p.is_empty() {
            continue;
        }
        let m = std::fs::metadata(p);
        if m.as_ref().is_ok_and(|m| m.is_dir()) {
            walk(p, &mut files);
        } else if m.is_ok_and(|m| m.is_file()) && is_image(Path::new(p).file_name().map(|n| n.to_string_lossy().into_owned()).as_deref().unwrap_or("")) {
            files.push(p.clone());
        }
    }
    files
}

/// urllib's unquote (UTF-8, bad bytes replaced); `plus`: "+" is a space too (parse_qs).
pub fn unquote(s: &str, plus: bool) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = |c: u8| (c as char).to_digit(16);
        if b[i] == b'%' && i + 2 < b.len() {
            if let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2])) {
                out.push((h * 16 + l) as u8);
                i += 3;
                continue;
            }
        }
        out.push(if plus && b[i] == b'+' { b' ' } else { b[i] });
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}
