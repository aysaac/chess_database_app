<script lang="ts">
  // "New database, From ChessBase cloud" (NET-15): log in, pick the account's
  // databases, and download them: a database here for each, or all in one.
  // This sends nothing to ChessBase. Afterwards they update like the other
  // online databases (the ribbon's Update, or on opening).
  import { api, errorMessage } from "../api";
  import type { ChessBaseAccountDto } from "../bindings/ChessBaseAccountDto";
  import type { CloudDbDto } from "../bindings/CloudDbDto";
  import type { JobDto } from "../bindings/JobDto";
  import { cloudTotal, startsPicked } from "../chessbase";
  import { formatCount } from "../format";
  import { db, inDocuments } from "../stores/db.svelte";
  import { jobs } from "../stores/jobs.svelte";
  import ChessBaseAccount from "./ChessBaseAccount.svelte";
  import Modal from "./Modal.svelte";

  let { onClose, onBack }: { onClose: () => void; onBack: () => void } = $props();

  let account = $state<ChessBaseAccountDto | null>(null);
  let list = $state<CloudDbDto[] | null>(null);
  let picked = $state<string[]>([]);
  let together = $state(false);
  let name = $state("ChessBase cloud");
  let auto = $state(true);
  let error = $state("");
  let job = $state<number | null>(null);
  /** Asked for, and not yet a job. */
  let starting = $state(false);
  let done = $state<JobDto | null>(null);
  let folder = $state("");

  const busy = $derived(starting || job !== null);
  const running = $derived(jobs.running.find((j) => j.id === job) ?? null);
  const total = $derived(cloudTotal(list ?? [], picked));

  void inDocuments("ChessBase cloud").then((f) => (folder = f ?? ""));

  // Listed on logging in, and again for another account.
  let listedFor: string | null = null;
  $effect(() => {
    const user = account?.user ?? null;
    if (user === listedFor) return;
    listedFor = user;
    asked++;
    list = null;
    error = "";
    if (user) void load();
  });

  /** The latest list asked for: an earlier one may be another account's. */
  let asked = 0;

  async function load() {
    const ask = ++asked;
    error = "";
    try {
      const got = await api.chessbaseDatabases();
      if (ask !== asked) return;
      list = got;
      picked = got.filter(startsPicked).map((d) => d.id);
    } catch (e) {
      if (ask !== asked) return;
      error = errorMessage(e);
      // A login ChessBase no longer takes is forgotten: back to the form.
      const now = await api.chessbaseAccount().catch(() => account);
      if (!now?.user) listedFor = null;
      account = now;
    }
  }

  function toggle(id: string, on: boolean) {
    picked = on ? [...picked, id] : picked.filter((p) => p !== id);
  }

  async function download() {
    if (!list || !picked.length || busy) return;
    if (together && !name.trim()) {
      error = "Type a name for the database.";
      return;
    }
    error = "";
    done = null;
    starting = true;
    try {
      const picks = list.filter((d) => picked.includes(d.id)).map((d) => ({ id: d.id, name: d.name }));
      job = await api.chessbaseDownload(picks, folder, together ? name.trim() : null, auto);
      done = await jobs.waitFor(job);
    } catch (e) {
      error = errorMessage(e);
    } finally {
      job = null;
      starting = false;
      void db.loadRecent();
    }
    if (done && done.state !== "done") {
      account = await api.chessbaseAccount().catch(() => account);
      if (account?.user) void refresh();
    }
  }

  /** What is here changed: the list says so, and the picks left stay. */
  async function refresh() {
    const ask = ++asked;
    try {
      const got = await api.chessbaseDatabases();
      if (ask !== asked) return;
      list = got;
      picked = picked.filter((id) => got.some((d) => d.id === id && !d.here));
    } catch {
      // The error of the download itself is what to show.
    }
  }

  const close = () => {
    // The download goes on until it's cancelled, so its progress stays up.
    if (!busy) onClose();
  };
</script>

<Modal title="New databases from ChessBase cloud" onClose={close} width="560px">
  {#if done?.state === "done"}
    <p class="lead">Downloaded. {together ? "It's" : "They're"} in {folder}.</p>
    <ul class="results">
      {#each done.message.split("; ") as line, i (i)}<li>{line}</li>{/each}
    </ul>
    <p class="soft">
      Update in the ribbon brings in what changes in ChessBase. What you change here stays here until you send it, in
      Keep up to date….
    </p>
  {:else}
    <ChessBaseAccount bind:account disabled={busy} />
    {#if account?.user}
      {#if list === null && !error}
        <p class="soft">Looking at your databases…</p>
      {:else if list?.length === 0}
        <p class="soft">This account has no cloud databases.</p>
      {:else if list}
        <ul class="databases" aria-label="Cloud databases">
          {#each list as d (d.id)}
            <li>
              <label>
                <input
                  type="checkbox"
                  checked={picked.includes(d.id)}
                  disabled={busy || d.here !== null}
                  onchange={(e) => toggle(d.id, e.currentTarget.checked)}
                />
                <span class="name">{d.name}</span>
                <span class="soft">
                  {#if d.here}
                    <span title={d.here}>Already here</span>
                  {:else}
                    {d.sharedBy ? `Shared by ${d.sharedBy} · ` : ""}{formatCount(d.games)}
                    {d.games === 1 ? "game" : "games"}
                  {/if}
                </span>
              </label>
            </li>
          {/each}
        </ul>
        <fieldset disabled={busy}>
          <label class="check">
            <input type="radio" name="cloud-into" checked={!together} onchange={() => (together = false)} />
            One database here for each
          </label>
          <label class="check">
            <input type="radio" name="cloud-into" checked={together} onchange={() => (together = true)} />
            All in one database
            <input class="into" aria-label="The database's name" bind:value={name} disabled={!together} />
          </label>
          <label class="check"><input type="checkbox" bind:checked={auto} /> Update when opened</label>
        </fieldset>
        <p class="soft">Saved in {folder}. Nothing is changed in ChessBase.</p>
      {/if}
    {/if}
    {#if busy}
      <div class="progress" role="status">
        <progress max="1" value={running && running.total ? running.done / running.total : 0}></progress>
        <span>Downloading…</span>
      </div>
    {:else if done}
      <p class="error" role="alert">
        {done.state === "cancelled"
          ? "Cancelled. What was downloaded is kept, and Download goes on from there."
          : done.error}
      </p>
    {/if}
    {#if error}
      <p class="error" role="alert">{error}</p>
      {#if account?.user && list === null}<button type="button" onclick={load}>Try again</button>{/if}
    {/if}
  {/if}

  {#snippet actions()}
    {#if done?.state === "done"}
      <button class="primary" onclick={onClose}>Close</button>
    {:else if busy}
      <button disabled={!running} onclick={() => job !== null && jobs.cancel(job)}>Cancel download</button>
    {:else}
      <button onclick={onBack}>Back</button>
      <button onclick={onClose}>Cancel</button>
      {#if account?.user}
        <button class="primary" disabled={!picked.length} onclick={download}
          >Download {formatCount(total)} {total === 1 ? "game" : "games"}</button
        >
      {/if}
    {/if}
  {/snippet}
</Modal>

<style>
  p {
    margin: 0;
  }

  .lead {
    overflow-wrap: anywhere;
  }

  .soft {
    color: var(--ink-soft);
    font-size: 0.92em;
    overflow-wrap: anywhere;
  }

  ul {
    list-style: none;
    margin: 10px 0;
    padding: 0;
    max-height: 300px;
    overflow: auto;
    border: 1px solid var(--rule);
    border-radius: 6px;
  }

  li + li {
    border-top: 1px solid var(--rule);
  }

  .results li {
    padding: 7px 10px;
    overflow-wrap: anywhere;
  }

  .databases label {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 7px 10px;
  }

  .name {
    flex: 1;
    min-width: 0;
    overflow-wrap: anywhere;
  }

  fieldset {
    border: 0;
    margin: 0 0 10px;
    padding: 0;
    display: grid;
    gap: 8px;
  }

  .check {
    display: flex;
    align-items: center;
    gap: 6px;
  }

  .into {
    flex: 1;
    min-width: 0;
  }

  .progress {
    display: flex;
    align-items: center;
    gap: 10px;
    margin-top: 10px;
  }

  progress {
    flex: 1;
    accent-color: var(--felt);
  }

  .error {
    color: var(--danger);
    margin-top: 10px;
    overflow-wrap: anywhere;
  }
</style>
