//! ChessBase's cloud (NET-15): the login, and the databases to copy.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// The login to ChessBase.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ChessBaseAccountDto {
    /// `None`: not logged in.
    pub user: Option<String>,
    /// The token is in the OS's credential store, so the login lasts after
    /// the app closes.
    pub kept: bool,
}

/// A database in ChessBase's cloud.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CloudDbDto {
    /// A number, as text: too large for the page to hold exactly.
    pub id: String,
    pub name: String,
    pub games: u32,
    /// Whose it is, when it's shared by someone else.
    pub shared_by: Option<String>,
    /// The database here that has it, whole, already.
    pub here: Option<String>,
}

/// Games of a copy that aren't in ChessBase as they are here.
#[derive(Debug, Clone, Default, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ChessBaseUnsentDto {
    /// `None` for a copy of several cloud databases: a new game could be
    /// for any of them, so none is sent.
    pub new: Option<u32>,
    pub edited: u32,
}

/// A cloud database to download.
#[derive(Debug, Clone, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CloudPickDto {
    pub id: String,
    pub name: String,
}
