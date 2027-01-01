<script lang="ts">
  // The coach's window in the Classic style, with Fritz's four answers.
  import { play } from "../../stores/play.svelte";
  import Modal from "../Modal.svelte";

  const ask = $derived(play.game?.ask);
  let said = $state<"" | "subtle" | "broad">("");
  const quote = $derived.by(() => {
    if (!ask) return "";
    if (said === "subtle") return ask.replyPiece ? `Watch their ${ask.replyPiece}.` : "It ends the game at once.";
    if (said === "broad") return `${ask.replySan ? `They answer ${ask.replySan}.` : "It ends the game."} ${ask.betterSan} was better.`;
    return `I think you’re in trouble after ${ask.san}.`;
  });
</script>

{#if ask}
  <Modal title="The coach" onClose={() => play.answer(false)}>
    <p class="quote" aria-live="polite">“{quote}”</p>
    <div class="stack">
      <button onclick={() => (said = "subtle")}>Give me a subtle hint</button>
      <button onclick={() => (said = "broad")}>Give me a broad hint</button>
      <button onclick={() => play.answer(true)}>I don’t believe that</button>
    </div>
    <label>
      <input type="checkbox" checked={play.coach} onchange={(e) => void play.setCoach(e.currentTarget.checked)} />
      Coach is watching
    </label>
    {#snippet actions()}
      <button class="primary" onclick={() => play.answer(false)}>OK, I take that back</button>
    {/snippet}
  </Modal>
{/if}

<style>
  .quote {
    margin: 4px 0 14px;
    font: italic 18px/1.4 var(--font-book);
    text-align: center;
  }

  .stack {
    display: grid;
    justify-items: center;
    gap: 7px;
    margin-bottom: 12px;
  }

  .stack button {
    width: 230px;
    border-color: var(--rule);
  }

  label {
    display: flex;
    align-items: center;
    gap: 7px;
  }
</style>
