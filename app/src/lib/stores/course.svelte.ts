// The course this window shows (TRN-07): its chapters beside the board, and
// what their links open here. Its databases are ordinary ones, opened in the
// list like any other.
import { api } from "../api";
import type { CourseDto } from "../bindings/CourseDto";
import type { CourseLinkDto } from "../bindings/CourseLinkDto";
import { isCoursePath } from "../course";
import { db } from "./db.svelte";
import { game } from "./game.svelte";
import { notices } from "./notify.svelte";

class CourseStore {
  info = $state.raw<CourseDto | null>(null);
  /** The section whose chapters show, or null when all are folded. */
  section = $state<number | null>(0);
  /** The link opened last, to mark it. */
  opened = $state.raw<CourseLinkDto | null>(null);
  /** A link is being followed; others wait, so two never open at once. */
  busy = $state(false);

  /**
   * Opens what an editor window was made for: a course, with the database
   * its first lesson uses, or just a database.
   */
  async openTarget(path: string) {
    if (!isCoursePath(path)) return db.openAt(path);
    // Its links wait for its database, or that would replace what they open.
    this.busy = true;
    try {
      const info = await api.readCourse(path);
      this.info = info;
      this.section = 0;
      this.opened = null;
      const links = info.sections.flatMap((s) => s.items).flatMap((i) => i.links);
      const first = links.map((l) => l.target).find((t) => t.kind === "game");
      const start = info.databases[first?.database ?? 0];
      if (start) await db.open(start.path);
    } catch (e) {
      notices.error(e);
    } finally {
      this.busy = false;
    }
  }

  async follow(link: CourseLinkDto) {
    const { info } = this;
    if (!info || this.busy) return;
    this.busy = true;
    try {
      const target = link.target;
      if (target.kind === "web") {
        await api.openCoursePage(target.url);
      } else if (target.kind === "position") {
        if (!(await game.newGame(target.fen))) return;
      } else {
        const handle = await this.#use(info.databases[target.database].path);
        if (target.kind === "game") {
          const id = await api.courseGame(handle, target.uid);
          await game.open(handle, id);
          // It shows its own error if it didn't open.
          const source = game.view?.source;
          if (source?.db !== handle || source.game !== id) return;
        }
      }
      this.opened = link;
    } catch (e) {
      notices.error(e);
    } finally {
      this.busy = false;
    }
  }

  /** Shows a database of the course in the list, unless it's there already. */
  async #use(path: string): Promise<number> {
    return db.info?.path === path ? db.info.handle : db.open(path);
  }

  /** Puts the course away; its database and games stay open. */
  close() {
    this.info = null;
    this.opened = null;
  }
}

export const course = new CourseStore();
