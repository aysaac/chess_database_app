// Courses (TRN-07): what doesn't need the app running.

/** The extension of an added course's folder (`chess_db::course`). */
const COURSE_EXTENSION = ".chesscourse";

/** Whether an editor window's target is a course rather than a database. */
export function isCoursePath(path: string): boolean {
  return path
    .replace(/[\\/]+$/, "")
    .toLowerCase()
    .endsWith(COURSE_EXTENSION);
}
