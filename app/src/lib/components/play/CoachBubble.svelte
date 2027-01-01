<script lang="ts">
  // What the coach asks or says, and how the game ended: the same in both styles.
  import { signed, SPEED_NAMES } from "../../play";
  import { play } from "../../stores/play.svelte";

  const g = $derived(play.game!);
  /** Asked for more about this very question. */
  let why = $state.raw<object | null>(null);
</script>

{#if g.ask && play.style === "modern"}
  <div class="bubble" role="alert">
    <b>Coach</b>
    {#if why === g.ask}
      <p>{g.ask.replySan ? `They answer ${g.ask.replySan}. ` : "It ends the game. "}{g.ask.betterSan} was better.</p>
    {:else}
      <p>
        I think you’re in trouble after {g.ask.san}.{g.ask.replyPiece ? ` Watch their ${g.ask.replyPiece}.` : ""}
      </p>
    {/if}
    <div class="actions">
      <button class="primary" onclick={() => play.answer(false)}>Take it back</button>
      <button class="btn" onclick={() => play.answer(true)}>Play it anyway</button>
      <button class="btn" disabled={why === g.ask} onclick={() => (why = g.ask)}>Why?</button>
    </div>
  </div>
{:else if g.outcome && !g.loaded && play.mode === "play"}
  <div class="bubble end">
    <h2>{g.outcome.won === null ? "Draw" : g.outcome.won ? "You won" : "You lost"}</h2>
    <p>
      {g.outcome.result}, {g.outcome.how}.
      {#if g.savedIn}Saved to {g.savedIn}.{:else if g.saveError}Not saved: {g.saveError}{:else}Saving…{/if}
    </p>
    {#if g.rated && g.rated.after !== null}
      <p>Your {SPEED_NAMES[g.rated.speed].toLowerCase()} rating: <b>{g.rated.after}</b> ({signed(g.rated.after - g.rated.rating)})</p>
      {#if g.rated.error}<p role="alert">It isn’t saved yet: {g.rated.error}. It’s tried again with your next game.</p>{/if}
    {:else if g.rated}
      <p>It didn’t count for your rating: both sides have to move first.</p>
    {/if}
    <div class="actions">
      <button class="primary" onclick={() => play.analyse()}>Analyse in the database app</button>
      {#if play.theme}
        <button class="btn" onclick={() => play.another()}>Start again</button>
        <button class="btn" onclick={() => play.openTheme()}>Another position</button>
      {:else}
        <button class="btn" onclick={() => play.rematch()}>Rematch</button>
        <button class="btn" onclick={() => play.another()}>New game</button>
      {/if}
    </div>
  </div>
{:else if g.error}
  <div class="bubble" role="alert">
    <b>The engine stopped</b>
    <p>{g.error}. The clocks wait.</p>
    <div class="actions"><button class="primary" onclick={() => play.moveNow()}>Try again</button></div>
  </div>
{:else if play.message}
  <div class="bubble" aria-live="polite"><b>Coach</b><p>{play.message}</p></div>
{:else if g.saveError}
  <div class="bubble" role="alert"><p>{g.saveError}</p></div>
{/if}

<style>
  .bubble {
    display: grid;
    gap: 7px;
    margin: 10px 12px;
    padding: 11px 14px;
    border-radius: 8px;
    background: var(--felt-soft);
  }

  .end {
    text-align: center;
  }

  h2,
  p {
    margin: 0;
  }

  h2 {
    font-size: 20px;
  }

  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: 7px;
  }

  .end .actions button {
    flex: 1;
  }

  .end .primary {
    flex-basis: 100%;
  }

  .btn {
    border-color: var(--rule);
    background: var(--paper);
  }
</style>
