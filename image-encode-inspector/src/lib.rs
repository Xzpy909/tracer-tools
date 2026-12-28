//! The inspector without its window: the encoders, the results (encoded, decoded again, scored) and the commands
//! the page calls. src/main.rs is the window, examples/serve.rs a small web server for testing the page.

pub mod engine;
pub mod plugins;
pub mod score;
pub mod standard;
pub mod tracers;
pub mod vship;
pub mod web;

use serde_json::Value;
use std::path::PathBuf;

pub use image::{Error, ErrorKind};

/// Where an encoder comes from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Origin {
    /// built into this program
    Standard,
    /// a program in the encoders folder
    Program(PathBuf),
}

/// An encoder as the page sees it.
#[derive(Clone, Debug)]
pub struct Encoder {
    /// unique; what the page sends back
    pub id: String,
    pub name: String,
    pub version: String,
    /// WEBP, PNG, JPEG, AVIF or GIF
    pub format: String,
    /// The settings: a JSON array of `{"key","label","type","default"}` with `min`, `max` and `step` (type
    /// `number`) or `options` (type `choice`: `[[value, label], …]`). `when`: shown only while another setting
    /// has this value. The setting `q` is the quality: higher is better, and "match" searches it.
    pub params: Value,
    /// what to know before using it, or empty
    pub note: String,
    pub origin: Origin,
    /// changes when the program was built again, so older results no longer count
    pub stamp: String,
}

impl Encoder {
    pub fn extension(&self) -> &'static str {
        match self.format.as_str() {
            "PNG" => ".png",
            "JPEG" => ".jpg",
            "AVIF" => ".avif",
            "GIF" => ".gif",
            _ => ".webp",
        }
    }
}

/// The pixels to encode.
#[derive(Clone, Copy)]
pub struct Job<'a> {
    pub image: image::px::View<'a>,
    pub icc: Option<&'a [u8]>,
    pub opts: &'a Value,
    /// true once nobody waits for the result any more
    pub cancelled: &'a (dyn Fn() -> bool + Sync),
}

pub(crate) fn failed(message: impl Into<String>) -> Error {
    Error::failed(message)
}
