//! The error every `app` command returns: a code the desktop app has a screen for
//! (`docs/gui/spec/errors.json`, or `E_OTHER`) and what happened in words.

use serde::{Deserialize, Serialize};

pub const OTHER: &str = "E_OTHER";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AppError {
    pub code: String,
    pub detail: String,
}

impl AppError {
    pub fn new(code: &str, detail: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            detail: detail.into(),
        }
    }

    pub fn other(detail: impl std::fmt::Display) -> Self {
        Self::new(OTHER, detail.to_string())
    }
}

impl std::fmt::Display for AppError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code, self.detail)
    }
}

impl std::error::Error for AppError {}

impl From<String> for AppError {
    fn from(e: String) -> Self {
        Self::other(e)
    }
}

impl From<&str> for AppError {
    fn from(e: &str) -> Self {
        Self::other(e)
    }
}
