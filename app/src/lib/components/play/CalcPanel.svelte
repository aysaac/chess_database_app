<script lang="ts">
  // Calculating (TRN-08): the pieces stand still, the moves come here.
  import { play } from "../../stores/play.svelte";
  import Icon from "../Icon.svelte";
  import RibbonCheck from "../RibbonCheck.svelte";
  import CalcLines from "./CalcLines.svelte";

  const calc = $derived(play.calc!);
  let list = $state<HTMLElement>();
  let options = $state(false);
  $effect(() => {
    void calc.at;
    list?.querySelector("[aria-current]")?.scrollIntoView({ block: "nearest" });
  });
  const hold = (e: KeyboardEvent, on: boolean) => {
    if (e.key !== " " && e.key !== "Enter") return;
    e.preventDefault();
    play.peek(on);
  };
</script>

<section class="calc" aria-label="Assisted calculation">
  <h2>
    <Icon name="brain" size={18} /><span>Assisted calculation</span>
    <button class="small" title="Put it away without scoring it, to go on with later" onclick={() => play.calcDone(true)}>Minimize</button>
    <button class="small gear" aria-label="Calculation options" title="Options" aria-expanded={options} onclick={() => (options = !options)}><Icon name="settings-2" size={16} /></button>
  </h2>
  {#if options}
    <div class="options" role="group" aria-label="Calculation options">
      <RibbonCheck label="Look at the position" title="Hold the right mouse button, or Look, to see the position your line leads to" checked={play.calcLook} onchange={(on) => (play.calcLook = on)} />
      <RibbonCheck label="Score during the game" title="Offer Score now before the game is over; it shows the best moves" checked={play.calcScoreInGame} onchange={(on) => (play.calcScoreInGame = on)} />
    </div>
  {/if}
  <p>
    {#if calc.steps.length}
      Enter the next move, or click a move to branch off from it.
    {:else}
      The pieces stand still. Enter moves for both sides by their two squares.
    {/if}
    {#if play.calcLook}Hold the right mouse button to see the position.{/if}
  </p>
  <div class="scroll" bind:this={list}>
    {#if calc.steps.length}
      <button class="start" aria-current={calc.at === 0 ? "true" : undefined} onclick={() => play.calcGoto(0)}>Start</button>
      <CalcLines {calc} />
    {/if}
  </div>
  {#if play.calcMessage}<p class="hint" aria-live="polite">{play.calcMessage}</p>{/if}
  <div class="actions">
    <button disabled={!calc.at} title="Take this move out, with what follows it (Backspace)" onclick={() => play.calcUndo()}>Undo</button>
    <button disabled={play.asking} title="A good move you haven't entered here: first the piece, then the move" onclick={() => play.calcHint()}>Hint</button>
    {#if play.calcLook}
      <button
        disabled={!calc.at}
        title="Hold to see the position your line leads to (or the right mouse button on the board)"
        onpointerdown={() => play.peek(true)}
        onpointerup={() => play.peek(false)}
        onpointerleave={() => play.peek(false)}
        onkeydown={(e) => hold(e, true)}
        onkeyup={(e) => hold(e, false)}
        onblur={() => play.peek(false)}>Look</button
      >
    {/if}
    <button class="primary" title="Keep these lines with the game" onclick={() => play.calcDone()}>Done</button>
  </div>
</section>

<style>
  .calc {
    display: flex;
    flex: 1 1 0;
    flex-direction: column;
    gap: 9px;
    min-height: 190px;
    padding: 12px 14px;
  }

  h2,
  p {
    margin: 0;
  }

  h2 {
    display: flex;
    align-items: center;
    gap: 8px;
    font-size: 16px;
  }

  h2 span {
    flex: 1;
  }

  .small {
    padding: 3px 9px;
    border-color: var(--rule);
    font-size: 13px;
    font-weight: 400;
  }

  .gear {
    display: grid;
    place-items: center;
    padding: 3px 6px;
  }

  .gear[aria-expanded="true"] {
    background: var(--felt-soft);
  }

  .options {
    display: grid;
    justify-items: start;
    padding: 4px;
    border: 1px solid var(--rule);
    border-radius: 6px;
  }

  p {
    color: var(--ink-soft);
    font-size: 13px;
  }

  .hint {
    padding: 8px 12px;
    border-radius: 6px;
    background: var(--felt-soft);
    color: var(--ink);
    font-size: 14px;
  }

  .scroll {
    flex: 1;
    min-height: 40px;
    overflow-y: auto;
  }

  .start {
    margin-bottom: 3px;
    padding: 2px 5px;
    border-radius: 4px;
    color: var(--ink-soft);
    font-size: 13px;
  }

  .start[aria-current] {
    background: var(--felt);
    color: var(--paper);
  }

  .actions {
    display: grid;
    grid-auto-flow: column;
    grid-auto-columns: 1fr;
    gap: 6px;
  }

  .actions button {
    padding: 7px 4px;
    border-color: var(--rule);
    touch-action: none;
  }
</style>
