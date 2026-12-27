//! The image code taken from Fae (core/backend/fae-backend), without the editing parts: opening images,
//! file-list thumbnails, and the libwebp / jpegli / libaom / PNG writers.

pub mod avif;
pub mod avifdec;
pub mod decode;
pub mod encode;
pub mod files;
pub mod heif;
pub mod px;
pub mod resample;
pub mod run;
pub mod thumb;
pub use aom;
pub use svtav1;
pub use jpegli;

use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ErrorKind {
    /// a format that isn't opened
    Unknown,
    BadArgs,
    /// reading / writing a file
    Io,
    /// the request was replaced or cancelled
    Cancelled,
    /// anything else
    Failed,
}

#[derive(Debug, Clone)]
pub struct Error {
    pub kind: ErrorKind,
    pub message: String,
}

impl Error {
    pub fn new(kind: ErrorKind, message: impl Into<String>) -> Error {
        Error { kind, message: message.into() }
    }

    pub fn failed(message: impl Into<String>) -> Error {
        Error::new(ErrorKind::Failed, message)
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for Error {}
