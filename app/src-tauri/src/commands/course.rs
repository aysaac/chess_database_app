//! Courses (TRN-07): ChessBase's video courses without the video. The work
//! is `chess_db::course`'s; the courses added are in Documents › Chess
//! courses, each a folder with its texts and databases.

use std::path::PathBuf;

use chess_db::GameUid;
use chess_db::course;
use tauri::{AppHandle, Manager, State};

use crate::commands::db::to_job_error;
use crate::dto::course::{AddedCourseDto, CourseDto, CourseInfoDto};
use crate::error::{AppError, AppResult, ErrorCode};
use crate::state::AppState;

/// Where the courses are kept. Test runs (`CHESSDB_CONFIG_DIR`) keep them in
/// their own folder, never in the user's.
fn courses_dir(app: &AppHandle) -> AppResult<PathBuf> {
    if std::env::var_os("CHESSDB_CONFIG_DIR").is_some() {
        return Ok(app.state::<AppState>().data_dir()?.join("Chess courses"));
    }
    let documents = app
        .path()
        .document_dir()
        .or_else(|_| app.path().home_dir())
        .map_err(|e| AppError::new(ErrorCode::NotFound, format!("no Documents folder: {e}")))?;
    Ok(documents.join("Chess courses"))
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> AppResult<T> + Send + 'static) -> AppResult<T> {
    tauri::async_runtime::spawn_blocking(f)
        .await
        .map_err(|e| AppError::new(ErrorCode::Internal, e.to_string()))?
}

/// Adds the course in the folder `path` (ChessBase's), importing its
/// databases as a job. One that was added before is only found again, with
/// what the user changed in it.
#[tauri::command]
pub async fn add_course(app: AppHandle, path: PathBuf) -> AppResult<AddedCourseDto> {
    blocking(move || {
        // A course of ours, picked in its own folder.
        if path.extension().is_some_and(|e| e == course::COURSE_EXTENSION) {
            let title = course::read(&path)?.title;
            return Ok(AddedCourseDto { path: path.to_string_lossy().into_owned(), title, job: None });
        }
        let (title, dest, there) = course::locate(&path, &courses_dir(&app)?)?;
        let shown = dest.to_string_lossy().into_owned();
        let job = (!there).then(|| {
            let label = format!("Adding {title}");
            app.state::<AppState>().jobs.spawn("course", label, move |ctx| {
                let added = course::add(&path, &dest, ctx).map_err(to_job_error)?;
                Ok(format!("Added {}", added.title))
            })
        });
        Ok(AddedCourseDto { path: shown, title, job })
    })
    .await
}

/// The courses added, by title.
#[tauri::command]
pub async fn list_courses(app: AppHandle) -> AppResult<Vec<CourseInfoDto>> {
    blocking(move || {
        Ok(course::list_courses(&courses_dir(&app)?)
            .into_iter()
            .map(|(path, c)| CourseInfoDto {
                path: path.to_string_lossy().into_owned(),
                title: c.title,
                authors: c.authors,
            })
            .collect())
    })
    .await
}

#[tauri::command]
pub async fn read_course(path: PathBuf) -> AppResult<CourseDto> {
    blocking(move || {
        let course = course::read(&path)?;
        // Canonical, as an open database's path is, to tell which one is shown.
        let path = dunce::canonicalize(&path).unwrap_or(path);
        Ok(CourseDto::new(&path, course))
    })
    .await
}

/// The current id of the game a course links to in the open database
/// `handle` (ids change on compaction, the permanent id in the course doesn't).
#[tauri::command]
pub async fn course_game(state: State<'_, AppState>, handle: u32, uid: String) -> AppResult<u32> {
    let uid: GameUid = uid.parse()?;
    let db = state.db(handle)?;
    let id = db.lock().expect("db lock").game_by_uid(uid)?;
    id.ok_or_else(|| AppError::new(ErrorCode::NotFound, "this game isn't in the course's database any more"))
}

/// Opens a web page a course links to in the browser.
#[tauri::command]
pub async fn open_course_page(url: String) -> AppResult<()> {
    if !course::is_web(&url) {
        return Err(AppError::invalid("this link isn't a web page"));
    }
    crate::lichess::open_browser(&url)
        .map_err(|e| AppError::invalid(format!("the browser didn't open ({e})")))
}
