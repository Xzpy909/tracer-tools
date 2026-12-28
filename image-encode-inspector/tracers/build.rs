//! Which commit of each tracer is built in, for the inspector to show: TRACER_WEBP="5b92098", or
//! "local 5b92098*" for a checkout on this computer (* = uncommitted changes).
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=Cargo.lock");
    println!("cargo:rerun-if-changed=Cargo.toml");
    let lock = std::fs::read_to_string("Cargo.lock").unwrap_or_default();
    let manifest = std::fs::read_to_string("Cargo.toml").unwrap_or_default();
    for name in ["webp", "jpeg", "png", "av1", "av2", "gif"] {
        let krate = format!("{name}-tracer");
        // a local folder:  webp-tracer = { path = '…' }
        let local = manifest.lines().find_map(|l| l.strip_prefix(&format!("{krate} = {{ path = '"))?.split('\'').next());
        let version = match local {
            Some(path) => {
                for p in ["src", "Cargo.toml", ".git/HEAD", ".git/index"] {
                    println!("cargo:rerun-if-changed={path}/{p}");
                }
                let git = Command::new("git").args(["-C", path, "describe", "--always", "--exclude=*", "--abbrev=7", "--dirty=*"]).output();
                let commit = git.ok().filter(|o| o.status.success()).map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string());
                format!("local {}", commit.unwrap_or_default()).trim_end().to_string()
            }
            // Cargo.lock: name = "webp-tracer" … source = "git+https://…#<commit>"
            None => lock
                .split("[[package]]")
                .find(|p| p.contains(&format!("name = \"{krate}\"")))
                .and_then(|p| p.split_once('#'))
                .map(|(_, c)| c.chars().take(7).collect())
                .unwrap_or_default(),
        };
        println!("cargo:rustc-env=TRACER_{}={version}", name.to_uppercase());
    }
}
