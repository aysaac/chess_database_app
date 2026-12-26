import { api, onJob } from "../api";
import type { JobDto } from "../bindings/JobDto";
import { notices } from "./notify.svelte";

type Listener = (job: JobDto) => void;

class Jobs {
  /** Running jobs, in start order. */
  running = $state<JobDto[]>([]);
  #finished = new Map<number, JobDto>();
  #waiters = new Map<number, ((job: JobDto) => void)[]>();
  #progressListeners = new Set<Listener>();
  #doneListeners = new Set<Listener>();

  constructor() {
    onJob((job) => this.#update(job));
  }

  #update(job: JobDto) {
    if (job.state === "running") {
      const i = this.running.findIndex((j) => j.id === job.id);
      if (i >= 0) this.running[i] = job;
      else this.running.push(job);
      this.#progressListeners.forEach((l) => l(job));
      return;
    }
    this.running = this.running.filter((j) => j.id !== job.id);
    this.#finished.set(job.id, job);
    // The Reference tab's lines (OPEN-14) and the plans (OPEN-16) are
    // counted, and cancelled, as the board moves; the tab shows how that
    // went. So does a player's dossier (REF-01), whose job goes when it's
    // closed.
    const silent = ["reference", "plans", "dossier"].includes(job.kind);
    if (job.state === "failed" && job.kind !== "dossier") notices.show(`${job.label} failed: ${job.error}`, "error");
    // A batch analysis (ANL-03) says what it kept.
    else if (job.state === "cancelled" && job.kind === "batch") notices.show(`${job.label} was cancelled: ${job.message || "no game was finished"}`);
    else if (job.state === "cancelled" && !silent) notices.show(`${job.label} was cancelled`);
    // Sorting and indexing happen on their own; only their failures are news.
    else if (job.message && !silent && !["sort", "index", "filter"].includes(job.kind)) notices.show(job.message);
    this.#waiters.get(job.id)?.forEach((resolve) => resolve(job));
    this.#waiters.delete(job.id);
    if (job.state === "done") this.#doneListeners.forEach((l) => l(job));
  }

  /** Calls `listener` when any job is done, whichever window started it. */
  onDone(listener: Listener): () => void {
    this.#doneListeners.add(listener);
    return () => this.#doneListeners.delete(listener);
  }

  /** Resolves with the job's final status. */
  waitFor(id: number): Promise<JobDto> {
    const done = this.#finished.get(id);
    if (done) return Promise.resolve(done);
    return new Promise((resolve) => {
      this.#waiters.set(id, [...(this.#waiters.get(id) ?? []), resolve]);
    });
  }

  /** Calls `listener` on every progress update of any job. */
  onProgress(listener: Listener): () => void {
    this.#progressListeners.add(listener);
    return () => this.#progressListeners.delete(listener);
  }

  /**
   * Gives up waiting for a job that counts for the board's position, which
   * another window may still wait for: once per answer that named the job.
   */
  async leave(id: number) {
    try {
      await api.leaveJob(id);
    } catch (e) {
      notices.error(e);
    }
  }

  async cancel(id: number) {
    try {
      await api.cancelJob(id);
    } catch (e) {
      notices.error(e);
    }
  }
}

export const jobs = new Jobs();
