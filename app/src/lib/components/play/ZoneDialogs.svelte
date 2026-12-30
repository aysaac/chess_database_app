<script lang="ts">
  import { untrack } from "svelte";
  // The Play zone's dialogs, by `play.dialog`; the database app's own where it has one.
  import { getVersion } from "@tauri-apps/api/app";
  import { analysis } from "../../stores/analysis.svelte";
  import { book } from "../../stores/book.svelte";
  import { play } from "../../stores/play.svelte";
  import { prefs } from "../../stores/prefs.svelte";
  import BuildBookDialog from "../BuildBookDialog.svelte";
  import CommentDialog from "../CommentDialog.svelte";
  import EngineDialog from "../EngineDialog.svelte";
  import Modal from "../Modal.svelte";
  import SettingsDialog from "../SettingsDialog.svelte";
  import SetupEditor from "../SetupEditor.svelte";
  import HintDialog from "./HintDialog.svelte";
  import LevelDialog from "./LevelDialog.svelte";
  import NewGameForm from "./NewGameForm.svelte";
  import PreviewBoard from "./PreviewBoard.svelte";

  const close = () => (play.dialog = null);
  let change = $state(false);
  let details = $state({ event: "", site: "", round: "" });
  $effect(() => {
    if (play.dialog !== "details") return;
    // Not again when the engine moves while they're being typed.
    untrack(() => play.game && (details = { ...play.game.details }));
  });
  // Not in the template: loading sets state.
  let engines = $state<"" | "engines" | "add-engine">("");
  $effect(() => {
    const d = play.dialog;
    if (d !== "engines" && d !== "add-engine") return void (engines = "");
    void untrack(() => analysis.loadEngines()).then(() => play.dialog === d && (engines = d));
  });
</script>

{#if play.dialog === "new"}
  <Modal title="New game" onClose={() => play.back()}>
    <NewGameForm />
    {#snippet actions()}
      <button onclick={() => play.back()}>Cancel</button>
      <button class="primary" disabled={play.starting || !play.engine} onclick={() => play.begin()}>Start game</button>
    {/snippet}
  </Modal>
{:else if play.dialog === "resign"}
  <Modal title="Resign" onClose={close}>
    <p>Give up this game?</p>
    {#snippet actions()}
      <button onclick={close}>Keep playing</button>
      <button
        class="primary"
        onclick={() => {
          close();
          void play.resign();
        }}>Resign</button
      >
    {/snippet}
  </Modal>
{:else if play.dialog === "blitz" || play.dialog === "long" || play.dialog === "time" || play.dialog === "depth"}
  {#key play.dialog}<LevelDialog kind={play.dialog} />{/key}
{:else if play.dialog === "hint"}
  <HintDialog onClose={close} />
{:else if play.dialog === "position"}
  <SetupEditor from={play.fen} onClose={close} onStart={(fen) => void play.prepareAt(fen)} />
{:else if play.dialog === "theme"}
  <Modal title="Theme blitz" onClose={close} width="560px">
    <div class="theme">
      <div>
        <p>Every new game starts from this position, until you set up another one.</p>
        <label class="check"><input type="checkbox" bind:checked={change} /> Change sides</label>
      </div>
      <PreviewBoard fen={play.fen} />
    </div>
    {#snippet actions()}
      <button onclick={close}>Cancel</button>
      <button class="primary" disabled={play.starting || !play.engine} onclick={() => play.beginTheme(change)}>Start game</button>
    {/snippet}
  </Modal>
{:else if play.dialog === "details"}
  <Modal title="Edit game data" onClose={close}>
    <div class="fields">
      <label>Event <input type="text" maxlength="200" bind:value={details.event} /></label>
      <label>Site <input type="text" maxlength="200" bind:value={details.site} /></label>
      <label>Round <input type="text" maxlength="30" bind:value={details.round} /></label>
    </div>
    {#snippet actions()}
      <button onclick={close}>Cancel</button>
      <button
        class="primary"
        onclick={() => {
          close();
          void play.setDetails(details);
        }}>Save</button
      >
    {/snippet}
  </Modal>
{:else if play.dialog === "book"}
  <Modal title="Book options" onClose={close}>
    <div class="fields">
      <div class="row">
        <span>Opening book: <b>{book.name ?? "none"}</b></span>
        <button class="btn" onclick={() => book.openDialog()}>Load book…</button>
      </div>
      <label class="check">
        <input type="checkbox" checked={play.engineUsesBook} disabled={!play.book} onchange={(e) => prefs.set("playBook", e.currentTarget.checked)} />
        The engine plays from the book
      </label>
      <label>
        Up to move
        <input
          type="number"
          min="1"
          max="60"
          value={play.bookUntil}
          disabled={!play.book || !play.engineUsesBook}
          onchange={(e) => prefs.set("playBookUntil", Math.max(1, Math.min(60, e.currentTarget.valueAsNumber || 12)))}
        />
      </label>
    </div>
    {#snippet actions()}<button class="primary" onclick={close}>Close</button>{/snippet}
  </Modal>
{:else if play.dialog === "build-book"}
  <BuildBookDialog onClose={close} />
{:else if play.dialog === "text-before" || play.dialog === "text-after"}
  {@const slot = play.dialog === "text-before" ? "before" : "after"}
  <CommentDialog
    {slot}
    initial={slot === "before" ? play.textBefore : play.note.text}
    onCancel={close}
    onSave={(text) => {
      close();
      void play.setText(slot, text);
    }}
  />
{:else if play.dialog === "engines" || play.dialog === "add-engine"}
  {#if engines === play.dialog}
    <EngineDialog
      adding={play.dialog === "add-engine"}
      onClose={() => {
        close();
        void play.loadEngine();
      }}
    />
  {/if}
{:else if play.dialog === "options"}
  <SettingsDialog onClose={close} />
{:else if play.dialog === "about"}
  <Modal title="About the Play zone" onClose={close}>
    <p>
      The Play zone of Chess Database{#await getVersion() then v}, version {v}{/await}. Free software under the GNU GPL,
      version 3 or later.
    </p>
    <p>You can take either side at any moment: move the other side’s piece, or press Move now on your turn.</p>
    <p>
      The puzzles are from <span class="nowrap">database.lichess.org</span> (CC0). The robot is from Noto Emoji (Apache 2.0).
    </p>
    {#snippet actions()}<button class="primary" onclick={close}>Close</button>{/snippet}
  </Modal>
{/if}

<style>
  p {
    margin: 0 0 10px;
  }

  .theme {
    display: flex;
    justify-content: space-between;
    gap: 18px;
  }

  .fields {
    display: grid;
    gap: 10px;
  }

  label,
  .row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 14px;
  }

  .check {
    justify-content: flex-start;
    gap: 7px;
  }

  input[type="text"] {
    width: 260px;
  }

  input[type="number"] {
    width: 74px;
    text-align: right;
  }

  .btn {
    border-color: var(--rule);
  }

  .nowrap {
    white-space: nowrap;
  }
</style>
