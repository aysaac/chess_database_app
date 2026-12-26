//! Checking and repairing a database (DB-12).

use serde::Serialize;
use ts_rs::TS;

/// What can be done about a finding.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum RemedyKindDto {
    /// Repair does what the text says.
    Repair,
    /// Opening the database for the check did it.
    Done,
    /// Only the user can.
    Manual,
}

/// One kind of problem a check found.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CheckFindingDto {
    /// Damage, not only something left over or not up to date.
    pub error: bool,
    #[ts(type = "number")]
    pub count: u64,
    pub what: String,
    pub remedy: String,
    pub remedy_kind: RemedyKindDto,
    /// The first ones.
    pub examples: Vec<String>,
}

impl From<chess_db::Finding> for CheckFindingDto {
    fn from(f: chess_db::Finding) -> CheckFindingDto {
        let (remedy, remedy_kind) = match f.remedy {
            chess_db::Remedy::Repair(text) => (text, RemedyKindDto::Repair),
            chess_db::Remedy::Done(text) => (text, RemedyKindDto::Done),
            chess_db::Remedy::Manual(text) => (text, RemedyKindDto::Manual),
        };
        CheckFindingDto {
            error: f.severity == chess_db::Severity::Error,
            count: f.count,
            what: f.what,
            remedy,
            remedy_kind,
            examples: f.examples,
        }
    }
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CheckReportDto {
    /// Errors first; empty for a sound database.
    pub findings: Vec<CheckFindingDto>,
    pub errors: u32,
    pub warnings: u32,
    /// The games were read, not only the files (which stop that when
    /// opening the database would lose something).
    pub complete: bool,
    /// Repair would change something.
    pub repairable: bool,
    pub games: u32,
    /// Those of them marked as deleted.
    pub deleted: u32,
    /// The database changed during the check, so its position index
    /// couldn't be compared.
    pub index_skipped: bool,
    /// What a compaction would free of earlier versions of edited games.
    #[ts(type = "number")]
    pub unused_bytes: u64,
}

impl From<chess_db::CheckReport> for CheckReportDto {
    fn from(r: chess_db::CheckReport) -> CheckReportDto {
        CheckReportDto {
            errors: r.errors() as u32,
            warnings: r.warnings() as u32,
            repairable: r.repairable(),
            complete: r.complete,
            games: r.games,
            deleted: r.deleted,
            index_skipped: r.index_skipped,
            unused_bytes: r.unused_bytes,
            findings: r.findings.into_iter().map(CheckFindingDto::from).collect(),
        }
    }
}

/// Something a repair changed.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct RepairChangeDto {
    pub what: String,
    /// The games it's about, one by one (the first 1,000).
    pub details: Vec<String>,
}

/// How a check or a repair went.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CheckResultDto {
    /// It was a repair; `report` is the check after it.
    pub repaired: bool,
    pub changes: Vec<RepairChangeDto>,
    /// Why the repair stopped partway, after making `changes`.
    pub failed: Option<String>,
    pub report: Option<CheckReportDto>,
}

impl From<chess_db::CheckReport> for CheckResultDto {
    fn from(r: chess_db::CheckReport) -> CheckResultDto {
        CheckResultDto { repaired: false, changes: Vec::new(), failed: None, report: Some(r.into()) }
    }
}

impl From<chess_db::RepairOutcome> for CheckResultDto {
    fn from(o: chess_db::RepairOutcome) -> CheckResultDto {
        CheckResultDto {
            repaired: true,
            changes: o
                .changes
                .into_iter()
                .map(|c| RepairChangeDto { what: c.what, details: c.details })
                .collect(),
            failed: o.failed,
            report: o.report.map(CheckReportDto::from),
        }
    }
}
