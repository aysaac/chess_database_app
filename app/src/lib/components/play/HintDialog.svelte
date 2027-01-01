<script lang="ts">
  // Classic's Hint: what the opponent plans, a piece to look at, or the move.
  import { api, errorMessage } from "../../api";
  import type { PlayHintDto } from "../../bindings/PlayHintDto";
  import { play } from "../../stores/play.svelte";
  import Modal from "../Modal.svelte";

  let { onClose }: { onClose: () => void } = $props();
  let plan = $state("…");
  let suggestion = $state("…");
  let busy = $state(false);
  let known: PlayHintDto | null = null;

  async function ask(f: () => Promise<void>) {
    busy = true;
    try {
      await f();
    } catch (e) {
      suggestion = errorMessage(e);
    } finally {
      busy = false;
    }
  }
  const theirs = () =>
    ask(async () => {
      const t = await api.playThreat();
      plan = t ? `${t.san}, with the ${t.piece}` : "Nothing to show here";
    });
  const mine = (move: boolean) =>
    ask(async () => {
      known ??= await api.playHint();
      suggestion = move ? known.san : `Look at your ${known.piece}`;
    });
</script>

<Modal title="Hint" {onClose}>
  <dl aria-live="polite">
    <dt>Their plan</dt>
    <dd>{plan}</dd>
    <dt>Suggestion</dt>
    <dd>{suggestion}</dd>
  </dl>
  <div class="stack">
    <button disabled={busy || !play.myTurn} onclick={theirs}>What are they up to?</button>
    <button disabled={busy || !play.myTurn} onclick={() => mine(false)}>Give me a hint</button>
    <button disabled={busy || !play.myTurn} onclick={() => mine(true)}>Show the move</button>
  </div>
  {#snippet actions()}<button class="primary" onclick={onClose}>Close</button>{/snippet}
</Modal>

<style>
  dl {
    display: grid;
    grid-template-columns: auto 1fr;
    gap: 6px 20px;
    margin: 0 0 16px;
  }

  dt {
    color: var(--ink-soft);
  }

  dd {
    margin: 0;
    font-weight: 600;
    text-align: right;
  }

  .stack {
    display: grid;
    justify-items: center;
    gap: 7px;
  }

  .stack button {
    width: 230px;
    border-color: var(--rule);
  }
</style>
