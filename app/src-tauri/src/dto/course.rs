//! Courses (TRN-07): their chapters, texts and links.

use chess_db::course::{Block, Course, Item, ItemKind, Link, Target};
use serde::Serialize;
use ts_rs::TS;

/// A course that was, or is being, added to the app.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AddedCourseDto {
    /// The course's folder; it's there once `job` is done.
    pub path: String,
    pub title: String,
    /// The import, or null when the course was there already.
    #[ts(type = "number | null")]
    pub job: Option<u64>,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CourseInfoDto {
    pub path: String,
    pub title: String,
    pub authors: Vec<String>,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CourseDto {
    pub path: String,
    pub title: String,
    pub authors: Vec<String>,
    pub databases: Vec<CourseDatabaseDto>,
    pub sections: Vec<CourseSectionDto>,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CourseDatabaseDto {
    pub title: String,
    pub path: String,
    pub games: u32,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CourseSectionDto {
    pub title: String,
    pub items: Vec<CourseItemDto>,
}

#[derive(Debug, Clone, Copy, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum CourseItemKindDto {
    Text,
    Video,
    Exercise,
    Link,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CourseItemDto {
    pub kind: CourseItemKindDto,
    pub title: String,
    pub text: Vec<CourseBlockDto>,
    pub links: Vec<CourseLinkDto>,
}

/// A paragraph (level 0) or an item of a list `level` deep.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CourseBlockDto {
    pub level: u8,
    pub spans: Vec<CourseSpanDto>,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CourseSpanDto {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CourseLinkDto {
    pub title: String,
    pub target: CourseTargetDto,
}

/// Where a link goes; `database` is an index into the course's databases.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export)]
pub enum CourseTargetDto {
    Game { database: u32, uid: String },
    Database { database: u32 },
    Position { fen: String },
    Web { url: String },
}

impl CourseDto {
    pub fn new(dir: &std::path::Path, course: Course) -> CourseDto {
        CourseDto {
            path: dir.to_string_lossy().into_owned(),
            title: course.title,
            authors: course.authors,
            databases: course
                .databases
                .into_iter()
                .map(|d| CourseDatabaseDto {
                    path: dir.join(d.file).to_string_lossy().into_owned(),
                    title: d.title,
                    games: d.games,
                })
                .collect(),
            sections: course
                .sections
                .into_iter()
                .map(|s| CourseSectionDto {
                    title: s.title,
                    items: s.items.into_iter().map(CourseItemDto::from).collect(),
                })
                .collect(),
        }
    }
}

impl From<Item> for CourseItemDto {
    fn from(i: Item) -> CourseItemDto {
        CourseItemDto {
            kind: match i.kind {
                ItemKind::Text => CourseItemKindDto::Text,
                ItemKind::Video => CourseItemKindDto::Video,
                ItemKind::Exercise => CourseItemKindDto::Exercise,
                ItemKind::Link => CourseItemKindDto::Link,
            },
            title: i.title,
            text: i.text.into_iter().map(CourseBlockDto::from).collect(),
            links: i.links.into_iter().map(CourseLinkDto::from).collect(),
        }
    }
}

impl From<Block> for CourseBlockDto {
    fn from(b: Block) -> CourseBlockDto {
        let spans = b
            .spans
            .into_iter()
            .map(|s| CourseSpanDto { text: s.text, bold: s.bold, italic: s.italic })
            .collect();
        CourseBlockDto { level: b.level, spans }
    }
}

impl From<Link> for CourseLinkDto {
    fn from(l: Link) -> CourseLinkDto {
        let target = match l.target {
            Target::Game { database, uid } => CourseTargetDto::Game { database: database as u32, uid },
            Target::Database { database } => CourseTargetDto::Database { database: database as u32 },
            Target::Position { fen } => CourseTargetDto::Position { fen },
            Target::Web { url } => CourseTargetDto::Web { url },
        };
        CourseLinkDto { title: l.title, target }
    }
}
