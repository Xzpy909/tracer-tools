//! The page in an ordinary browser, for working on it and testing it without the window:
//! `cargo run --release --no-default-features --example serve -- [PORT] [IMAGE or FOLDER ...]`
//! Only this computer can reach it. Dialogs, dropping files and the clipboard need the real window.

use inspector::web::App;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::sync::Arc;

fn main() -> std::io::Result<()> {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let port = args.first().and_then(|a| a.parse().ok()).unwrap_or(8765);
    args.retain(|a| a.parse::<u16>().is_err());
    let app = Arc::new(App::new(Path::new(env!("CARGO_MANIFEST_DIR")), &args));
    let listener = TcpListener::bind(("127.0.0.1", port))?;
    println!("http://127.0.0.1:{port}/");
    for stream in listener.incoming().flatten() {
        let app = app.clone();
        std::thread::spawn(move || answer(&app, stream));
    }
    Ok(())
}

fn answer(app: &App, mut stream: TcpStream) -> std::io::Result<()> {
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut line = String::new();
    reader.read_line(&mut line)?;
    let target = line.split(' ').nth(1).unwrap_or("/").to_string();
    let mut length = 0;
    loop {
        let mut header = String::new();
        if reader.read_line(&mut header)? <= 2 {
            break;
        }
        if let Some(value) = header.to_ascii_lowercase().strip_prefix("content-length:") {
            length = value.trim().parse().unwrap_or(0);
        }
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body)?;
    let (status, mime, cache, body) = if line.starts_with("POST /call") {
        let request: Value = serde_json::from_slice(&body).unwrap_or(json!({}));
        let args = request["args"].as_array().cloned().unwrap_or_default();
        let result = app.call(request["name"].as_str().unwrap_or_default(), &args);
        (200, "application/json", "no-store", result.to_string().into_bytes())
    } else {
        let r = app.get(&target);
        (r.status, r.mime, r.cache_control(), r.body)
    };
    write!(stream, "HTTP/1.1 {status} -\r\nContent-Type: {mime}\r\nCache-Control: {cache}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len())?;
    stream.write_all(&body)
}
