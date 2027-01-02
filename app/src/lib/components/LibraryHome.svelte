<script lang="ts">
  // The app's main window (DB-07): the database manager, shown first
  // instead of an editor. Opening or creating a database spawns a separate
  // editor window for it (main.ts picks this shell for the "main" window,
  // App.svelte for every "editor-…" one it opens).
  import { onMount } from "svelte";
  import { open as openDialog, save } from "@tauri-apps/plugin-dialog";
  import { api } from "../api";
  import type { CourseInfoDto } from "../bindings/CourseInfoDto";
  import { db, inDocuments } from "../stores/db.svelte";
  import { jobs } from "../stores/jobs.svelte";
  import { notices } from "../stores/notify.svelte";
  import { appUpdate } from "../stores/appUpdate.svelte";
  import AppUpdateBar from "./AppUpdateBar.svelte";
  import FileDrop from "./FileDrop.svelte";
  import Icon from "./Icon.svelte";
  import LibraryBrowser from "./LibraryBrowser.svelte";
  import ChessBaseDialog from "./ChessBaseDialog.svelte";
  import SettingsDialog from "./SettingsDialog.svelte";
  import NewDatabaseDialog, { type NewSource } from "./NewDatabaseDialog.svelte";
  import SyncDialog from "./SyncDialog.svelte";

  let showSettings = $state(false);
  /** The new-database chooser, and the source it led to (not scratch). */
  let choosing = $state(false);
  let source = $state<Exclude<NewSource, "scratch" | "chessbase"> | null>(null);
  /** Copies from ChessBase's cloud (NET-15). */
  let chessbase = $state(false);
  let busy = $state(false);
  /** A course is being added: this window shows no jobs. */
  let adding = $state(false);
  /** The courses added (TRN-07). */
  let courses = $state<CourseInfoDto[]>([]);

  onMount(() => {
    void loadCourses();
    void appUpdate.start();
  });

  async function loadCourses() {
    try {
      courses = await api.listCourses();
    } catch (e) {
      notices.error(e);
    }
  }

  async function open(path: string) {
    try {
      await api.openEditorWindow(path);
      await db.loadRecent();
    } catch (e) {
      notices.error(e);
    }
  }

  /** A board with no database: games are saved into one afterwards (DB-01). */
  async function openBoard() {
    try {
      await api.openEditorWindow(null);
    } catch (e) {
      notices.error(e);
    }
  }

  async function openPlay() {
    try {
      await api.openPlayWindow();
    } catch (e) {
      notices.error(e);
    }
  }

  async function newDatabase() {
    const path = await save({
      title: "Create a database",
      defaultPath: await inDocuments("My games.chessdb"),
    });
    if (!path || busy) return;
    busy = true;
    try {
      await api.createDb(path);
      await open(path);
    } finally {
      busy = false;
    }
  }

  async function openExisting() {
    const path = await openDialog({
      directory: true,
      title: "Open a database (.chessdb folder)",
      defaultPath: await inDocuments(),
    });
    if (typeof path === "string") await open(path);
  }

  /** Adds a ChessBase course (TRN-07) from its folder, or finds it again, and opens it. */
  async function addCourse() {
    const path = await openDialog({
      directory: true,
      title: "Open a ChessBase course (its folder, in ChessBase's Shop folder)",
      defaultPath: await inDocuments(),
    });
    if (typeof path !== "string" || busy) return;
    busy = adding = true;
    try {
      const added = await api.addCourse(path);
      // A failure is shown by the job's notice.
      if (added.job !== null && (await jobs.waitFor(added.job)).state !== "done") return;
      await loadCourses();
      await open(added.path);
    } catch (e) {
      notices.error(e);
    } finally {
      busy = adding = false;
    }
  }
</script>

<FileDrop library />

<div class="home">
  <header>
    <div class="row title">
      <Icon name="database" size={18} />
      <span>Database manager</span>
    </div>
    <div class="spacer"></div>
    <button class="btn play" title="Play against the engine, in a window of its own" onclick={openPlay}
      ><Icon name="swords" size={16} />Play zone</button
    >
    <button
      class="btn"
      title="Open a board with no database; save the game into one afterwards"
      onclick={openBoard}>Open board</button
    >
    <button class="btn" disabled={busy} onclick={openExisting}>Open database…</button>
    <button
      class="btn"
      disabled={busy}
      title="Read a ChessBase video course's texts and games (the videos play in ChessBase)"
      onclick={addCourse}>{adding ? "Adding the course…" : "Open course…"}</button
    >
    <button class="btn primary" disabled={busy} onclick={() => (choosing = true)}>+ New database</button>
  </header>

  <AppUpdateBar />

  <LibraryBrowser {courses} onOpen={open} onSettings={() => (showSettings = true)} />
</div>

{#if choosing}
  <NewDatabaseDialog
    onClose={() => (choosing = false)}
    onPick={(pick) => {
      choosing = false;
      if (pick === "scratch") void newDatabase();
      else if (pick === "chessbase") chessbase = true;
      else source = pick;
    }}
  />
{/if}

{#if source}
  <SyncDialog
    mode="new"
    only={source}
    onClose={() => (source = null)}
    onBack={() => {
      source = null;
      choosing = true;
    }}
  />
{/if}

{#if chessbase}
  <ChessBaseDialog
    onClose={() => (chessbase = false)}
    onBack={() => {
      chessbase = false;
      choosing = true;
    }}
  />
{/if}

{#if showSettings}
  <SettingsDialog onClose={() => (showSettings = false)} />
{/if}

<style>
  .home {
    height: 100%;
    display: flex;
    flex-direction: column;
    background: var(--paper);
    color: var(--ink);
  }

  .row {
    display: flex;
    align-items: center;
  }

  header {
    justify-content: space-between;
    flex-wrap: wrap;
    gap: 8px 10px;
    min-height: 48px;
    flex: none;
    padding: 8px 14px;
    background: var(--panel);
    border-bottom: 1px solid var(--rule);
  }

  .title {
    gap: 8px;
    font-family: var(--font-book);
    font-weight: 700;
    font-size: 16px;
  }

  .spacer {
    flex: 1;
  }

  .btn {
    height: 30px;
    padding: 0 12px;
    border-radius: 6px;
    border: 1px solid var(--rule);
    background: var(--paper);
    color: var(--ink);
    font-size: 13px;
  }

  .btn.play {
    display: flex;
    align-items: center;
    gap: 6px;
  }

  .btn.primary {
    border-color: var(--action);
    background: var(--action);
    color: var(--action-ink);
    font-weight: 600;
  }
</style>
