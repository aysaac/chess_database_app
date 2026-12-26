//! What a file dropped on a window (IO-09) is.

use serde::Serialize;
use ts_rs::TS;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum DroppedKind {
    /// Games as PGN text, whatever the file is called.
    Pgn,
    /// A ChessBase database's `.cbh` file (IO-03).
    Cbh,
    /// A database folder of this app.
    Database,
    /// Something the app can't open; `problem` says why.
    Unsupported,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct DroppedFileDto {
    pub path: String,
    /// The file's name, for messages.
    pub name: String,
    pub kind: DroppedKind,
    /// Why it can't be opened, as a sentence.
    pub problem: Option<String>,
}
