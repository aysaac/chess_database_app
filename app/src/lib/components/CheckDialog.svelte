<script lang="ts">
  // Check a database for damage and repair it (DB-12): opened from the
  // ribbon for the open database and from the database manager for any, also
  // one that doesn't open any more. The check starts with the dialog and
  // changes nothing; Repair does what the findings say it would, checks
  // again and lists what it changed.
  import { onMount } from "svelte";
  import { api, errorMessage } from "../api";
  import type { CheckFindingDto } from "../bindings/CheckFindingDto";
  import type { CheckResultDto } from "../bindings/CheckResultDto";
  import { formatBytes, formatCount } from "../format";
  import { db } from "../stores/db.svelte";
  import { jobs } from "../stores/jobs.svelte";
  import Modal from "./Modal.svelte";

  let { path, onClose, onRepaired }: { path: string; onClose: () => void; onRepaired?: () => void } =
    $props();

  let result = $state<CheckResultDto | null>(null);
  let working = $state<"check" | "repair" | null>(null);
  let jobId = $state<number | null>(null);
  /** Why the check or repair couldn't run, or that it was stopped. */
  let problem = $state<string | null>(null);

  const name = $derived(path.replace(/[\\/]+$/, "").split(/[\\/]/).pop()?.replace(/\.chessdb$/, "") ?? path);
  const report = $derived(result?.report ?? null);
  const percent = $derived.by(() => {
    const job = jobs.running.find((j) => j.id === jobId);
    return job && job.total > 0 ? Math.min(100, Math.round((job.done / job.total) * 100)) : 0;
  });

  onMount(() => void run(false));

  function count(n: number, one: string, many: string) {
    return `${formatCount(n)} ${n === 1 ? one : many}`;
  }

  async function run(repair: boolean) {
    if (working) return;
    // Props are gone once the dialog closes; the job goes on.
    const [folder, repaired] = [path, onRepaired];
    working = repair ? "repair" : "check";
    problem = null;
    if (!repair) result = null;
    try {
      const id = await api.checkDatabase(folder, repair);
      jobId = id;
      const job = await jobs.waitFor(id);
      const got = job.state === "done" ? await api.checkResult(id) : null;
      if (got) result = got;
      else if (job.state === "cancelled") {
        problem = repair ? "The repair was stopped before it changed anything." : "The check was stopped.";
      } else problem = job.error ?? "The outcome of the check is gone. Check again.";
      if (got?.repaired) {
        if (db.info?.path === folder) await db.refresh();
        repaired?.();
      }
    } catch (e) {
      problem = errorMessage(e);
    } finally {
      working = null;
      jobId = null;
    }
  }
</script>

{#snippet finding(f: CheckFindingDto)}
  <li class="finding" class:error={f.error}>
    <p class="what"><span class="tag">{f.error ? "Error" : "Warning"}</span> {f.what}.</p>
    <p class="remedy">
      {#if f.remedyKind === "repair"}<strong>Repair:</strong>{/if}
      {f.remedy}
    </p>
    {#if f.examples.length}
      <details>
        <summary>
          {f.examples.length < f.count
            ? `The first ${f.examples.length} of ${formatCount(f.count)}`
            : f.count === 1
              ? "Which one"
              : "Which ones"}
        </summary>
        <ul>
          {#each f.examples as example, i (i)}<li>{example}</li>{/each}
        </ul>
      </details>
    {/if}
  </li>
{/snippet}

<Modal title="Check database" {onClose} width="660px">
  <div class="result" aria-live="polite">
    {#if working}
      <p>
        {#if working === "check"}
          Reading every game of <strong>{name}</strong> and comparing its files…
        {:else}
          Repairing <strong>{name}</strong>, checking it before and after…
        {/if}
      </p>
      <div class="progress">
        <progress max="100" value={percent}></progress>
        <span>{percent}%</span>
      </div>
    {:else}
      {#if problem}
        <p class="bad">{problem}</p>
      {/if}
      {#if result?.repaired}
        <div class="done">
          {#if result.changes.length}
            <p>What the repair changed:</p>
            <ul>
              {#each result.changes as change, i (i)}
                <li>
                  {#if change.details.length}
                    <details>
                      <summary>{change.what}</summary>
                      <ul>
                        {#each change.details as detail, j (j)}<li>{detail}</li>{/each}
                      </ul>
                    </details>
                  {:else}
                    {change.what}
                  {/if}
                </li>
              {/each}
            </ul>
          {:else}
            <p>The repair changed nothing.</p>
          {/if}
        </div>
        {#if result.failed}
          <p class="bad">The repair stopped there: {result.failed}. Check the database again.</p>
        {/if}
      {/if}
      {#if report}
        <p class="summary">
          {#if !report.complete}
            <strong>{name}</strong> is damaged
          {:else if report.errors}
            <strong>{name}</strong> has {count(report.errors, "problem", "problems")}
          {:else if report.warnings}
            <strong>{name}</strong> has no errors, but {count(report.warnings, "warning", "warnings")}
          {:else}
            <strong>{name}</strong> is sound
          {/if}
        </p>
        <p class="soft">
          {#if report.complete}
            Read {count(report.games, "game", "games")}{report.deleted
              ? `, ${formatCount(report.deleted)} of them marked as deleted`
              : ""}.
            {#if report.unusedBytes >= 1e6}
              Compacting would free {formatBytes(report.unusedBytes)} of earlier versions of edited games.
            {/if}
            {#if report.indexSkipped}
              The database changed meanwhile, so its position index wasn't compared: check again for that.
            {/if}
          {:else}
            Only its files were checked. Its games can be read once these are repaired; nothing was
            changed.
          {/if}
        </p>
        {#if report.findings.length}
          <ul class="findings">
            {#each report.findings as f, i (i)}{@render finding(f)}{/each}
          </ul>
        {/if}
      {/if}
    {/if}
  </div>

  {#snippet actions()}
    {#if working}
      <button disabled={jobId === null} onclick={() => jobId !== null && void jobs.cancel(jobId)}>Stop</button>
      <button onclick={onClose}>Close</button>
    {:else}
      <button onclick={onClose}>Close</button>
      <button onclick={() => run(false)}>Check again</button>
      {#if report?.repairable}
        <button class="primary" title="Do what the findings say under Repair, then check again" onclick={() => run(true)}
          >Repair</button
        >
      {/if}
    {/if}
  {/snippet}
</Modal>

<style>
  p {
    margin: 0 0 10px;
  }

  .result {
    min-height: 80px;
  }

  .progress {
    display: flex;
    align-items: center;
    gap: 10px;
  }

  progress {
    flex: 1;
    height: 6px;
    accent-color: var(--felt);
  }

  .summary {
    margin-bottom: 2px;
    font-family: var(--font-book);
    font-size: 17px;
  }

  .soft,
  .remedy {
    color: var(--ink-soft);
    font-size: 13px;
  }

  .bad {
    color: var(--danger);
  }

  .done {
    margin-bottom: 12px;
    padding: 8px 10px;
    border-radius: var(--radius);
    background: var(--brass-soft);
  }

  .done p {
    margin-bottom: 4px;
  }

  ul {
    margin: 0;
    padding-left: 18px;
  }

  /* The arrow of what unfolds is its bullet. */
  .done li:has(> details) {
    margin-left: -14px;
    list-style: none;
  }

  details ul {
    max-height: 160px;
    overflow: auto;
    color: var(--ink-soft);
    font-size: 13px;
  }

  summary {
    cursor: pointer;
  }

  .findings {
    padding: 0;
    list-style: none;
  }

  .finding {
    padding: 10px 0;
    border-top: 1px solid var(--rule);
  }

  .finding p {
    margin-bottom: 4px;
  }

  .finding summary {
    font-size: 13px;
  }

  .tag {
    margin-right: 4px;
    padding: 0 6px;
    border-radius: 8px;
    background: var(--brass-soft);
    color: var(--brass);
    font-size: 11px;
    font-weight: 600;
  }

  .error .tag {
    background: var(--danger);
    color: var(--paper);
  }
</style>
