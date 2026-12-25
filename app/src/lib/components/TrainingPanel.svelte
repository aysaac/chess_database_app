<script lang="ts">
  import type { GuessDto } from "../bindings/GuessDto";
  import type { JudgedMoveDto } from "../bindings/JudgedMoveDto";
  import type { TrainingModeDto } from "../bindings/TrainingModeDto";
  import { figurine, formatEval, isMoveNag, nagSymbol, playerLabel, resultLabel } from "../format";
  import type { IconName } from "../icons/lucide";
  import { whiteChance } from "../stores/analysis.svelte";
  import { game } from "../stores/game.svelte";
  import { training } from "../stores/training.svelte";
  import { guessText, numbered, percent, tone } from "../trainingText";
  import Icon from "./Icon.svelte";
  import RadarBoard from "./RadarBoard.svelte";
  import TrainingLines from "./TrainingLines.svelte";

  // The Replay training tab (TRN-03): guess the game's moves on the main
  // board, with ChessBase's help: hints, a preview of a later position (the
  // radar board), analysis on the board or in the head, and a score.
  training.run();

  const view = $derived(game.view);
  const h = $derived(view?.headers);
  const s = $derived(training.state);
  const options = $derived(training.options);
  const hasMoves = $derived(!!game.notation?.moves.length);
  const f = $derived(s?.feedback ?? null);
  const score = $derived(s ? percent(s.score) : null);
  const missed = $derived(s?.guesses.filter((g) => tone(g) !== "good" && g.verdict !== "unjudged") ?? []);

  const details = $derived.by(() => {
    if (!h || !view) return "";
    const round = h.round && h.round !== "?" ? `(${h.round})` : "";
    return [h.eco || view.opening?.eco, h.event, round, h.date?.replace(/(\.\?\?)+$/, "")].filter((v) => v && !v.startsWith("?")).join(" ");
  });

  /** The line over the message: a hint, or what to do. */
  const prompt = $derived.by(() => {
    if (!s) return "";
    if (s.mode === "analysis") return "Analysis: try out moves on the board";
    if (s.mode === "calculation") return "Calculation: the board stands still while you enter moves";
    if (s.mode === "read") return "Reading: step through the game with its comments";
    if (s.finished) return options.repertoire ? "End of this line" : "End of the game";
    if (!s.yourTurn) return "The other side moves…";
    if (s.hints.length) return s.hints.at(-1)!;
    if (s.tacticalMoment && options.hints) return "No hint here: check the tactics";
    if (s.inTheory) return "Opening: find the way to the radar board's position";
    return options.hints && s.engine && !s.eval ? "Wait for a hint…" : "Your move";
  });

  const HELP: { mode: TrainingModeDto; icon: IconName; label: string; title: string }[] = [
    {
      mode: "analysis",
      icon: "cog",
      label: "Analyse",
      title: "Try out moves on the board, then come back to this position",
    },
    {
      mode: "calculation",
      icon: "brain",
      label: "Calculate",
      title: "Enter moves by clicking their squares while the pieces stay put, as at a real board",
    },
    { mode: "read", icon: "glasses", label: "Read", title: "Step through the game with its comments, without guessing" },
  ];

  const at = (g: GuessDto, m: JudgedMoveDto | null) => (m ? numbered(g, m.san) : "–");
  const evalOf = (m: JudgedMoveDto | null) => (m?.eval ? formatEval(m.eval) : "");
</script>

<div class="training">
  {#if view && h}
    <header>
      <!-- Not the result: it says who the moves to find are good for. -->
      <h2>{playerLabel(h.white, h.whiteElo)} <span class="vs">vs</span> {playerLabel(h.black, h.blackElo)}</h2>
      {#if details}<p>{details}</p>{/if}
    </header>
  {/if}

  <div class="options" role="group" aria-label="Training options">
    <label title="Guess White's moves">
      <input
        type="checkbox"
        checked={options.white}
        disabled={options.white && !options.black}
        onchange={(e) => training.setOptions({ white: e.currentTarget.checked })}
      /> Play White
    </label>
    <label title="Guess Black's moves">
      <input
        type="checkbox"
        checked={options.black}
        disabled={options.black && !options.white}
        onchange={(e) => training.setOptions({ black: e.currentTarget.checked })}
      /> Play Black
    </label>
    <label title="Give a hint for every move after the opening">
      <input
        type="checkbox"
        checked={options.hints}
        onchange={(e) => training.setOptions({ hints: e.currentTarget.checked })}
      /> Hints
    </label>
    <label title="Count the game's variations as right too, and train every line">
      <input
        type="checkbox"
        checked={options.repertoire}
        onchange={(e) => training.setOptions({ repertoire: e.currentTarget.checked })}
      /> Repertoire
    </label>
  </div>

  {#if !s}
    <div class="start">
      {#if hasMoves}
        <p>Find the moves of this game yourself. Each guess is compared with the game's move and the engine's.</p>
        <button class="primary" disabled={training.starting} onclick={() => training.start()}>
          {training.starting ? "Starting…" : "Start training"}
        </button>
      {:else}
        <p>Open a game to guess its moves.</p>
      {/if}
    </div>
  {:else if training.paused}
    <div class="start">
      <p>Training is paused while you look at the moves.</p>
      <button class="primary" onclick={() => (training.paused = false)}>Resume training</button>
    </div>
  {:else}
    <div class="body">
      <div class="main">
        <div class="prompt" aria-live="polite">{prompt}</div>

        <div class="message {f && s.mode === 'guess' ? tone(f) : 'none'}" aria-live="polite">
          {#if s.mode === "analysis" || s.mode === "calculation"}
            {#if s.lines.length}
              <div class="lines"><TrainingLines moves={s.lines} /></div>
            {:else}
              No moves yet.
            {/if}
            <div class="actions">
              <button disabled={s.lineCursor === 0} onclick={() => training.step("back")}>Back</button>
              <button disabled={s.lineCursor === 0} onclick={() => training.deleteLine()}>Delete from here</button>
              {#if s.mode === "calculation"}
                <button
                  title="Or hold the right mouse button on the board"
                  aria-pressed={training.peek}
                  onclick={() => (training.peek = !training.peek)}
                >
                  {training.peek ? "Hide the position" : "Show the position"}
                </button>
              {/if}
              <button class="primary" onclick={() => training.toggleMode(s.mode)}>Back to training</button>
            </div>
          {:else if s.mode === "read"}
            {#if s.reading}
              {@const r = s.reading}
              <p>
                {#if r.commentBefore}{r.commentBefore}{" "}{/if}<b
                  >{numbered(r, r.san)}{r.nags.filter(isMoveNag).map(nagSymbol).join("")}</b
                >
                {r.nags.filter((n) => !isMoveNag(n)).map(nagSymbol).join(" ")}
                {r.commentAfter || "No comment."}
              </p>
            {:else}
              <p>{game.notation?.rootComment || "The start of the game."}</p>
            {/if}
            <div class="actions">
              <button onclick={() => training.step("back")}>Previous move</button>
              <button onclick={() => training.step("forward")}>Next move</button>
              <button class="primary" onclick={() => training.toggleMode("read")}>Back to training</button>
            </div>
          {:else}
            <p>
              {#if training.busy && !f}Comparing your move…{:else if f}{guessText(f, options.repertoire)}{:else}
                Play your move on the board.{/if}
              {#if s.retry}Try again.{/if}
            </p>
            {#if s.finished}
              <p>
                {#if !options.repertoire}Finished: {resultLabel(h?.result ?? "*") || "no result"}.{/if}
                You found {s.score.found} of {s.score.moves}
                {s.score.moves === 1 ? "move" : "moves"} at the first try.
              </p>
              <div class="actions">
                {#if options.repertoire}
                  <button class="primary" onclick={() => training.nextLine()}>Next line</button>
                {/if}
                <button onclick={() => training.restart()}>Start again</button>
              </div>
            {:else if s.yourTurn}
              <div class="actions">
                <button
                  title={s.retry ? "Go on with the game's move" : "Go on without guessing: no points for this move"}
                  disabled={training.busy}
                  onclick={() => training.showMove()}>Show the move</button
                >
              </div>
            {/if}
          {/if}
        </div>

        <div
          class="eval"
          role="meter"
          aria-label="Evaluation"
          aria-valuemin={0}
          aria-valuemax={100}
          aria-valuenow={Math.round((s.eval ? whiteChance(s.eval) : 0.5) * 100)}
          aria-valuetext={s.eval ? formatEval(s.eval) : "No evaluation"}
        >
          {#if s.eval}<div class="white" style:width="{whiteChance(s.eval) * 100}%"></div>{/if}
          <span>{s.eval ? `${formatEval(s.eval)} · depth ${s.depth}` : "–"}</span>
        </div>

        {#if training.radarOn && s.radar && s.mode === "guess"}<RadarBoard fen={s.radar} />{/if}

        <table class="compare">
          <tbody>
            <tr><th scope="row">Your move</th><td>{f ? at(f, f.yours) : "–"}</td><td>{f ? evalOf(f.yours) : ""}</td></tr>
            <tr
              ><th scope="row">{options.repertoire ? "Repertoire" : "Game move"}</th><td
                >{f ? (s.retry ? "Still to find" : at(f, f.game)) : "–"}</td
              ><td>{f ? evalOf(f.game) : ""}</td></tr
            >
            <tr
              ><th scope="row">Engine move</th><td>{f ? at(f, f.best) : "–"}</td><td>{f ? evalOf(f.best) : ""}</td></tr
            >
          </tbody>
          <tbody>
            <tr
              ><th scope="row">Total score</th><td><b>{s.score.points}/{s.score.max}</b></td><td
                >{score === null ? "" : `${score}%`}</td
              ></tr
            >
            <tr
              ><th scope="row" title="Moments where one move was far better than any other">Tactical moves</th><td
                ><b>{s.score.tacticalFound}/{s.score.tactical}</b></td
              ><td></td></tr
            >
            <tr
              ><th scope="row" title="Guesses that would have lost the game">Losing mistakes</th><td
                ><b>{s.score.losing}</b></td
              ><td></td></tr
            >
            {#if s.progress}
              <tr
                ><th scope="row">Repertoire trained</th><td><b>{s.progress.seen}/{s.progress.total}</b> moves</td><td
                ></td></tr
              >
            {/if}
          </tbody>
        </table>

        {#if s.engineError}
          <p class="note">The engine stopped ({s.engineError}): moves are only compared with the game's.</p>
        {:else if !s.engine}
          <p class="note">No engine is set up, so moves are only compared with the game's. Add one under Engines.</p>
        {/if}

        {#if s.finished && missed.length}
          <section class="missed" aria-label="Moves to look at again">
            <h3>Look at again</h3>
            <ul>
              {#each missed as g (g.node)}
                <li>
                  <button onclick={() => training.goto(g.node)} title="Go back to this position">
                    <span class="dot {tone(g)}"></span>
                    {g.yours ? `${at(g, g.yours)}, instead of ${figurine(g.game?.san ?? "")}` : `${at(g, g.game)}, shown`}
                    <span class="points">{g.points}</span>
                  </button>
                </li>
              {/each}
            </ul>
          </section>
        {/if}
      </div>

      <div class="tools" role="toolbar" aria-label="Training help" aria-orientation="vertical">
        <button
          aria-label="Hint"
          title="Get a hint, or a clearer one (costs no points)"
          disabled={!s.yourTurn || !s.moreHints || training.busy}
          onclick={() => training.hint()}><Icon name="life-buoy" size={20} /></button
        >
        {#each HELP as tool (tool.mode)}
          <button
            aria-label={tool.label}
            title={tool.title}
            aria-pressed={s.mode === tool.mode}
            disabled={training.busy}
            onclick={() => training.toggleMode(tool.mode)}><Icon name={tool.icon} size={20} /></button
          >
        {/each}
        <button
          aria-label="Radar board"
          title="Show the position three moves later, to guess how the game got there"
          aria-pressed={training.radarOn}
          onclick={() => training.toggleRadar()}><Icon name="radar" size={20} /></button
        >
        <button
          aria-label="Put guesses in the notation"
          title="Add your other guesses and lines to the notation as variations. The game's comments stay; Undo takes them out"
          disabled={!s.canSave || training.busy}
          onclick={() => training.save()}><Icon name="save" size={20} /></button
        >
        <button aria-label="Stop training" title="Stop training" onclick={() => training.stop()}
          ><Icon name="x" size={20} /></button
        >
      </div>
    </div>
  {/if}
</div>

<style>
  .training {
    display: flex;
    flex-direction: column;
    gap: 10px;
    padding: 12px 16px;
  }

  header {
    text-align: center;
  }

  h2,
  h3,
  p {
    margin: 0;
  }

  h2 {
    font-family: var(--font-book);
    font-size: 18px;
    font-weight: 600;
    line-height: 1.25;
  }

  .vs {
    font-weight: 400;
    font-style: italic;
    color: var(--ink-soft);
  }

  header p,
  .note {
    color: var(--ink-soft);
  }

  .options {
    display: flex;
    flex-wrap: wrap;
    gap: 4px 18px;
    padding: 6px 0;
    border-block: 1px solid var(--rule);
  }

  input {
    accent-color: var(--felt);
  }

  label {
    display: flex;
    align-items: center;
    gap: 5px;
    white-space: nowrap;
  }

  .start {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 10px;
  }

  .body {
    display: flex;
    gap: 10px;
  }

  .main {
    flex: 1;
    display: flex;
    flex-direction: column;
    gap: 10px;
    min-width: 0;
  }

  .tools {
    display: flex;
    flex-direction: column;
    flex: none;
    gap: 6px;
  }

  .tools button {
    display: grid;
    place-items: center;
    width: 36px;
    height: 34px;
    padding: 0;
    border-color: var(--rule);
  }

  button[aria-pressed="true"] {
    background: var(--felt-soft);
    border-color: var(--felt);
  }

  .prompt {
    padding: 7px 10px;
    border: 1px solid var(--rule);
    border-radius: var(--radius);
    background: var(--panel);
    font-weight: 600;
    text-align: center;
  }

  /* Room for the longest usual message, so the rest doesn't jump. */
  .message {
    min-height: 84px;
    padding: 6px 10px;
    border-left: 3px solid var(--rule);
  }

  .message.good {
    border-color: var(--felt);
  }

  .message.fair {
    border-color: var(--brass);
  }

  .message.bad {
    border-color: var(--danger);
  }

  .message p,
  .lines {
    font-family: var(--font-book), var(--font-figurine);
    font-size: 15px;
  }

  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
    margin-top: 8px;
  }

  .actions button {
    padding-block: 2px;
    border-color: var(--rule);
  }

  .eval {
    position: relative;
    height: 22px;
    overflow: hidden;
    border: 1px solid var(--rule);
    border-radius: var(--radius);
    background: var(--eval-black);
  }

  .eval .white {
    height: 100%;
    background: var(--eval-white);
    transition: width 0.25s ease-out;
  }

  /* Readable over either side's part. */
  .eval span {
    position: absolute;
    inset: 2px auto auto 50%;
    padding: 0 8px;
    transform: translateX(-50%);
    border-radius: 8px;
    background: var(--panel);
    font-size: 12px;
    line-height: 16px;
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
  }

  .compare {
    width: 100%;
    border-collapse: collapse;
    background: var(--panel);
    border: 1px solid var(--rule);
  }

  .compare :is(th, td) {
    padding: 3px 10px;
    text-align: left;
    font-weight: 400;
  }

  .compare th {
    width: 40%;
    color: var(--ink-soft);
  }

  .compare td {
    font-family: var(--font-ui), var(--font-figurine);
    font-variant-numeric: tabular-nums;
  }

  .compare td:last-child {
    text-align: right;
  }

  .compare tbody + tbody {
    border-top: 1px solid var(--rule);
  }

  h3 {
    font-size: 14px;
  }

  ul {
    margin: 4px 0 0;
    padding: 0;
    list-style: none;
  }

  li button {
    display: flex;
    align-items: center;
    gap: 8px;
    width: 100%;
    text-align: left;
    font-family: var(--font-ui), var(--font-figurine);
  }

  .dot {
    width: 8px;
    height: 8px;
    flex: none;
    border-radius: 50%;
    background: var(--ink-soft);
  }

  .dot.fair {
    background: var(--brass);
  }

  .dot.bad {
    background: var(--danger);
  }

  .points {
    margin-left: auto;
    color: var(--ink-soft);
  }
</style>
