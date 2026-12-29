//! Papercraft: turns a low-poly mesh into flat pieces with numbered glue tabs, laid out on
//! sheets for a printer or a laser cutter.
//!
//! Pure computation (no I/O), so that the same code runs in the MCP tools, in the desktop
//! application and, through WebAssembly, in a web page. The stages:
//! [`import`] → [`mesh`] (clean-up) → [`simplify`] → [`unfold`] → [`tabs`] → [`pack`]
//! → [`layout`] (the result) → [`export`].

pub mod api;
pub mod export;
pub mod geom;
pub mod import;
pub mod layout;
pub mod mesh;
pub mod pack;
pub mod simplify;
pub mod stroke;
pub mod tabs;
pub mod unfold;

pub use layout::{Layout, Options, TabMode, build};
pub use mesh::{PaperFace, PaperMesh};

/// An error with a stable code, which interfaces translate.
#[derive(Debug, Clone, PartialEq)]
pub struct PaperError {
    pub code: &'static str,
    pub message: String,
}

impl PaperError {
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        PaperError {
            code,
            message: message.into(),
        }
    }
}

impl std::fmt::Display for PaperError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for PaperError {}

pub type Result<T> = std::result::Result<T, PaperError>;
