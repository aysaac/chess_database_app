//! App updates (INF-05): what the library window shows of them.

use serde::Serialize;
use ts_rs::TS;

/// What a check for a newer version found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AppUpdateDto {
    /// The version running.
    pub current: String,
    /// Whether this copy can update itself: one from an installer, built
    /// with the update key. One built from source can't.
    pub supported: bool,
    /// The newer version there is, if any.
    pub available: Option<String>,
}

/// How far the download of a new version is (the `app-update` event).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AppUpdateProgressDto {
    #[ts(type = "number")]
    pub done: u64,
    /// In bytes; 0 while the server hasn't said.
    #[ts(type = "number")]
    pub total: u64,
}
