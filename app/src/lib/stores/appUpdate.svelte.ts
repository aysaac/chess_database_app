import { api, errorMessage, onAppUpdateProgress } from "../api";
import { prefs } from "./prefs.svelte";

/** How often the wait for the other windows to close looks again. */
const WAIT_MS = 400;

/**
 * App updates (INF-05), in the library's window. A newer version is offered,
 * never installed by itself: it's downloaded while the app goes on working,
 * then the other windows are asked to close (one with unsaved games asks
 * about them first) and the app restarts as the new version.
 */
class AppUpdate {
  /** The version running; empty until the first check. */
  current = $state("");
  /** Whether this copy can update itself (one built from source can't). */
  supported = $state<boolean | null>(null);
  /** The newer version, if there is one. */
  available = $state<string | null>(null);
  step = $state<"idle" | "checking" | "downloading" | "waiting" | "installing">("idle");
  /** The download so far, from 0 to 1; null while its size isn't known. */
  progress = $state<number | null>(null);
  error = $state<string | null>(null);
  /** "Later" on this version, until the app starts again. */
  dismissed = $state<string | null>(null);

  get busy(): boolean {
    return this.step !== "idle";
  }

  /** Whether the app looks for a new version when it starts. */
  get automatic(): boolean {
    return prefs.get<boolean>("checkForUpdates", true);
  }
  set automatic(on: boolean) {
    prefs.set("checkForUpdates", on);
  }

  /** The check at start-up. Being offline isn't news then. */
  async start() {
    if (this.automatic) await this.check(true);
  }

  async check(quiet = false) {
    if (this.busy) return;
    this.step = "checking";
    this.error = null;
    try {
      const found = await api.appUpdateCheck();
      this.current = found.current;
      this.supported = found.supported;
      this.available = found.available;
      if (!quiet) this.dismissed = null;
    } catch (e) {
      console.error(e);
      if (!quiet) this.error = errorMessage(e);
    } finally {
      this.step = "idle";
    }
  }

  /** Downloads the new version, waits for the other windows to close and restarts the app as it. */
  async update() {
    if (this.busy || !this.available) return;
    this.error = null;
    this.progress = null;
    this.step = "downloading";
    let stop: (() => void) | undefined;
    try {
      stop = await onAppUpdateProgress((p) => (this.progress = p.total ? p.done / p.total : null));
      await api.appUpdateDownload();
      this.step = "waiting";
      if (!(await this.#othersClosed())) return;
      this.step = "installing";
      // The app ends without this window being closed.
      await prefs.flush();
      await api.appUpdateInstall();
    } catch (e) {
      console.error(e);
      this.error = errorMessage(e);
    } finally {
      stop?.();
      this.step = "idle";
    }
  }

  /** The wait for the other windows was cancelled; `update` sees it at its next look. */
  #stopped = false;

  /** Asks the other windows to close and waits for it; false when stopped. */
  async #othersClosed(): Promise<boolean> {
    this.#stopped = false;
    const others = async () => (await api.listWindows()).length > 1;
    if (await others()) await api.appUpdateCloseWindows();
    while (await others()) {
      await new Promise((r) => setTimeout(r, WAIT_MS));
      if (this.#stopped) return false;
    }
    return !this.#stopped;
  }

  /** Stops waiting for the other windows. The download is kept. */
  stop() {
    this.#stopped = true;
  }

  later() {
    this.dismissed = this.available;
    this.error = null;
  }

  async openPage() {
    try {
      await api.appUpdateOpenPage();
    } catch (e) {
      this.error = errorMessage(e);
    }
  }
}

export const appUpdate = new AppUpdate();
