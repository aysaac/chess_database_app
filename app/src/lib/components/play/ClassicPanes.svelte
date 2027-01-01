<script lang="ts">
  // The panes beside the board in the Classic style, as Fritz has them: the
  // clocks, the notation with the openings book, and the engine.
  import type { BookDto } from "../../bindings/BookDto";
  import { api, errorMessage } from "../../api";
  import { isMoveNag, nagSymbol } from "../../format";
  import { clockDifference, clockText, moveRows, paceLabel, spentText, type Side } from "../../play";
  import { book } from "../../stores/book.svelte";
  import { play, type NotationTab, type Shown } from "../../stores/play.svelte";
  import Icon from "../Icon.svelte";
  import MedalMarks from "../MedalMarks.svelte";
  import RibbonDropdown from "../RibbonDropdown.svelte";
  import CalcPanel from "./CalcPanel.svelte";
  import CalcResults from "./CalcResults.svelte";
  import CoachBubble from "./CoachBubble.svelte";
  import EngineLines from "./EngineLines.svelte";
  import EvalProfile from "./EvalProfile.svelte";
  import StartPicker from "./StartPicker.svelte";

  const g = $derived(play.game);
  const rows = $derived(g ? moveRows(g.moves, g.whiteFirst, g.firstNumber) : []);
  const clocks = $derived(play.shows("clocks") && !play.clocksAtBoard);
  const [white, black] = $derived([play.clock("white"), play.clock("black")]);
  const SIDES: Side[] = ["white", "black"];
  const TABS: [NotationTab, string][] = [
    ["notation", "Notation"],
    ["training", "Training"],
    ["score", "Score sheet"],
    ["book", "Openings book"],
  ];
  const PANES: [Shown, string][] = [
    ["clocks", "Clocks"],
    ["notation", "Notation + Openings book"],
    ["engine", "Engine"],
    ["profile", "Evaluation profile"],
  ];
  const tab = $derived(play.notationTab);
  let list = $state<HTMLElement>();

  $effect(() => {
    void [rows, tab];
    if (play.at === null) list?.scrollTo({ top: list.scrollHeight });
    else list?.querySelector("[aria-current]")?.scrollIntoView({ block: "nearest" });
  });

  // The book's moves for the position shown.
  let found = $state.raw<BookDto | null>(null);
  let bookError = $state("");
  $effect(() => {
    const [path, fen] = [play.book, play.fen];
    if (tab !== "book" || !path || play.serious) return;
    let gone = false;
    api.bookMovesAt(path, fen).then(
      (b) => !gone && ((found = b), (bookError = "")),
      (e) => !gone && (bookError = errorMessage(e)),
    );
    return () => (gone = true);
  });
  const PROMOTED: Record<string, string> = { q: "queen", r: "rook", b: "bishop", n: "knight" };
  const canPlay = (uci: string) => !!play.dests[uci.slice(0, 2)]?.includes(uci.slice(2, 4));
</script>

{#snippet head(pane: Shown, title: string)}
  <header>
    <span>{title}</span>
    <div class="choose">
      <RibbonDropdown icon="layout-dashboard" label="Show or hide panes" compact>
        {#each PANES as [id, label] (id)}
          <button role="menuitemcheckbox" aria-checked={play.shows(id)} onclick={() => play.show(id, !play.shows(id))}>
            <span class="tick">{#if play.shows(id)}<Icon name="check" size={14} />{/if}</span>{label}
          </button>
        {/each}
      </RibbonDropdown>
    </div>
    <button aria-label="Close {title}" title="Close" onclick={() => play.show(pane, false)}><Icon name="x" size={14} /></button>
  </header>
{/snippet}

{#snippet move(m: { ply: number; san: string })}
  {@const note = g!.moves[m.ply - 1].note}
  <button aria-current={play.ply === m.ply ? "true" : undefined} onclick={() => play.goTo(m.ply)}
    >{m.san}{#each note.nags as n (n)}{isMoveNag(n) ? "" : " "}{nagSymbol(n)}{/each}</button
  >{#if note.text}<span class="text">{" "}{note.text}{" "}</span>{/if}
{/snippet}

<div class="panes layout-{play.layout}">
  {#if clocks}
    <section class="pane" aria-label="Clocks">
      {@render head("clocks", `Clocks: ${paceLabel(play.inGame ? g!.pace : play.pace)}${play.inGame && g!.clocks.stopped ? " (stopped)" : ""}`)}
      <div class="clocks" class:stopped={g?.clocks.stopped}>
        {#each SIDES as side (side)}
          {@const ms = play.clock(side)}
          {@const on = play.playing && play.inGame && g?.turn === side}
          <div class="face" class:on class:low={on && ms !== null && ms < 20_000}>
            <span class="who"><i class={side}></i>{play.who(side)}</span>
            {#if ms === null}<time class="none">No limit</time>{:else}<time>{clockText(ms)}</time>{/if}
            {#if play.shows("double")}<span class="used">This move {on ? spentText(play.thinking) : "0:00"}</span>{/if}
          </div>
        {/each}
        {#if play.shows("difference") && white !== null && black !== null}
          <div class="difference">{clockDifference(white, black)}</div>
        {/if}
      </div>
    </section>
  {/if}
  {#if play.shows("notation")}
    <section class="pane notation" aria-label="Notation and openings book">
      {@render head("notation", "Notation + Openings book")}
      <div class="tabs" role="tablist" aria-label="Notation pane">
        {#each TABS as [id, label] (id)}
          <button role="tab" aria-selected={tab === id} onclick={() => (play.notationTab = id)}>{label}</button>
        {/each}
      </div>
      <div class="in" bind:this={list}>
        {#if tab === "training"}
          {#if play.theme}
            <p><b>Theme blitz</b></p>
            <p class="soft">Every new game starts from the same position{play.theme.change ? ", and you change sides" : ""}. New game starts it again.</p>
            <button class="btn" onclick={() => ((play.theme = null), (play.notationTab = "notation"))}>Stop Theme blitz</button>
          {:else}
            <p class="soft">Choose something on the Training page.</p>
          {/if}
        {:else if tab === "book"}
          {#if play.serious}
            <p class="soft">The book is closed during a rated game.</p>
          {:else if !play.book}
            <p class="soft">No opening book is open.</p>
            <button class="btn" onclick={() => book.openDialog()}>Load book…</button>
          {:else if bookError}
            <p role="alert">{bookError}</p>
          {:else if found?.moves.length}
            <table>
              <thead><tr><th>Move</th><th class="n">Weight</th><th class="n">Share</th></tr></thead>
              <tbody>
                {#each found.moves as m (m.uci)}
                  <tr>
                    <td><button disabled={!canPlay(m.uci)} onclick={() => play.move(m.uci.slice(0, 2), m.uci.slice(2, 4), PROMOTED[m.uci[4]] ?? null)}>{m.san}</button></td>
                    <td class="n">{m.weight}</td>
                    <td class="n">{Math.round(m.share * 100)}%</td>
                  </tr>
                {/each}
              </tbody>
            </table>
          {:else}
            <p class="soft">No book moves here.</p>
          {/if}
        {:else if !g}
          <StartPicker />
          <button class="btn" disabled={!play.canBegin} onclick={() => play.begin()}>Start game</button>
        {:else if tab === "score"}
          <table>
            <thead><tr><th class="n">#</th><th>White</th><th>Black</th></tr></thead>
            <tbody>
              {#each rows as r (r.number)}
                <tr>
                  <td class="n">{r.number}</td>
                  {#each [r.white, r.black] as m, i (i)}
                    <td>{#if m}<button aria-current={play.ply === m.ply ? "true" : undefined} onclick={() => play.goTo(m.ply)}>{m.san}</button>{:else if i === 0}…{/if}</td>
                  {/each}
                </tr>
              {/each}
            </tbody>
          </table>
        {:else}
          <div class="title">{play.title}{g.result ? ` ${g.result}` : ""} <MedalMarks medals={g.medals} /></div>
          <div class="sub">{g.loaded ? [g.details.event, g.details.site].filter((x) => x && x !== "?").join(", ") : `${paceLabel(g.pace)}${g.rated ? ", rated" : ""}`}</div>
          <div class="moves">
            {#if g.intro}<span class="text">{g.intro}{" "}</span>{/if}
            {#each rows as r (r.number)}
              <span><b>{r.number}.{r.white ? "" : "…"}</b>{#if r.white}{@render move(r.white)}{/if}{" "}{#if r.black}{@render move(r.black)}{/if}</span>{" "}
            {/each}
          </div>
        {/if}
      </div>
    </section>
  {/if}
  <!-- How the game ended, or why it stopped, whichever panes are open. -->
  {#if play.calc}<CalcPanel />{:else if g && play.inGame}<CoachBubble /><CalcResults />{/if}
  <!-- What the engine thinks would help too much. -->
  {#if play.shows("engine") && !play.calc}
    <section class="pane engine" aria-label="Engine">
      {@render head("engine", `Engine: ${(play.analysing ? g?.helper : g?.engine) ?? play.engine?.name ?? "none"}${g?.opponent && play.mode === "play" ? `, ${play.foe}` : ""}`)}
      <div class="in"><EngineLines /></div>
    </section>
  {/if}
  {#if play.shows("profile")}
    <section class="pane" aria-label="Evaluation profile">
      {@render head("profile", "Evaluation profile")}
      <div class="in"><EvalProfile /></div>
    </section>
  {/if}
</div>

<style>
  .panes {
    display: flex;
    flex-direction: column;
    min-width: 0;
    min-height: 0;
    border-left: 1px solid var(--rule);
    background: var(--paper);
  }

  .pane {
    display: flex;
    flex-direction: column;
    min-height: 0;
    border-bottom: 1px solid var(--rule);
  }

  .notation {
    flex: 3 1 0;
  }

  .engine {
    flex: 2 1 0;
  }

  .layout-engine .engine {
    flex: 5 1 0;
  }

  header {
    display: flex;
    align-items: center;
    padding: 1px 4px 1px 8px;
    background: var(--felt-soft);
    font-size: 13px;
  }

  header span {
    flex: 1;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  header > button {
    padding: 4px 5px;
  }

  .choose :global(.rb) {
    height: 22px;
    padding: 0 3px;
  }

  .tick {
    display: inline-block;
    width: 18px;
  }

  .tabs {
    display: flex;
    gap: 2px;
    padding: 3px 4px 0;
    overflow: hidden;
    border-bottom: 1px solid var(--rule);
    background: var(--panel);
  }

  .tabs button {
    padding: 2px 10px;
    border-radius: 3px 3px 0 0;
    color: var(--ink-soft);
    font-size: 13px;
    white-space: nowrap;
  }

  .tabs [aria-selected="true"] {
    margin-bottom: -1px;
    border-color: var(--rule);
    border-bottom-color: var(--paper);
    background: var(--paper);
    color: var(--ink);
    font-weight: 600;
  }

  .difference {
    grid-column: 1 / -1;
    color: var(--ink-soft);
    font-size: 13px;
    text-align: center;
  }

  .sub {
    color: var(--ink-soft);
    font-size: 13px;
    text-align: center;
  }

  .btn {
    border-color: var(--rule);
  }

  table {
    width: 100%;
    border-collapse: collapse;
  }

  th,
  td {
    padding: 1px 14px 1px 0;
    border-bottom: 1px solid var(--rule);
    text-align: left;
  }

  th {
    color: var(--ink-soft);
    font-weight: 500;
  }

  td button {
    padding: 1px 4px;
  }

  td [aria-current] {
    background: var(--felt);
    color: var(--paper);
  }

  .n {
    width: 1%;
    text-align: right;
    font-variant-numeric: tabular-nums;
  }

  .text {
    overflow-wrap: anywhere;
  }

  .clocks {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 8px;
    padding: 10px 12px;
  }

  .face {
    display: grid;
    justify-items: center;
    min-width: 0;
    padding: 7px 10px 8px;
    border-radius: 8px;
    background: var(--panel);
    color: var(--ink-soft);
  }

  .face.on {
    background: var(--felt);
    color: var(--paper);
  }

  .face.on.low {
    background: var(--danger);
  }

  .stopped .face.on {
    background: var(--felt-soft);
    color: var(--ink);
  }

  .face time {
    font-size: 42px;
    font-weight: 500;
    line-height: 1.15;
    font-variant-numeric: tabular-nums;
  }

  .face time.none {
    font-size: 24px;
    line-height: 2;
  }

  .who,
  .used {
    max-width: 100%;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: 13px;
    font-variant-numeric: tabular-nums;
  }

  .who i {
    display: inline-block;
    width: 10px;
    height: 10px;
    margin-right: 7px;
    border: 1px solid var(--ink-soft);
    border-radius: 50%;
    background: var(--eval-white);
  }

  .who i.black {
    background: var(--eval-black);
  }

  .in {
    flex: 1;
    min-height: 0;
    overflow: auto;
    padding: 8px 12px;
  }

  .title {
    text-align: center;
    font-weight: 600;
  }

  .moves {
    margin-top: 6px;
    font: 16px/1.7 var(--font-book);
  }

  .moves b {
    margin-right: 2px;
    color: var(--ink-soft);
    font-weight: 400;
  }

  .moves button {
    padding: 0 3px;
  }

  .moves [aria-current] {
    background: var(--felt);
    color: var(--paper);
  }

  p {
    margin: 0 0 8px;
  }

  .soft {
    color: var(--ink-soft);
  }
</style>
