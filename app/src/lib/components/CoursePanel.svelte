<script lang="ts">
  // The course beside the board (TRN-07): its sections, their texts, and
  // links that open its games, databases and positions in this window. The
  // videos themselves play in ChessBase: here they're a title and links.
  import type { CourseBlockDto } from "../bindings/CourseBlockDto";
  import type { CourseLinkDto } from "../bindings/CourseLinkDto";
  import type { IconName } from "../icons/lucide";
  import { course } from "../stores/course.svelte";
  import Icon from "./Icon.svelte";

  const ICONS: Record<CourseLinkDto["target"]["kind"], IconName> = {
    game: "chess-knight",
    database: "database",
    position: "grid-3x3",
    web: "external-link",
  };

  const HINTS: Record<CourseLinkDto["target"]["kind"], string> = {
    game: "Open this game with its comments",
    database: "Show this database in the game list",
    position: "Set up this position on the board",
    web: "Open this page in the browser",
  };

  const info = $derived(course.info);
</script>

{#snippet button(link: CourseLinkDto, title: string)}
  <button
    class="link"
    class:opened={course.opened === link}
    aria-current={course.opened === link ? "true" : undefined}
    title={HINTS[link.target.kind]}
    aria-disabled={course.busy}
    onclick={() => course.follow(link)}
  >
    <Icon name={ICONS[link.target.kind]} size={14} />
    <span>{title}</span>
  </button>
{/snippet}

{#snippet spans(block: CourseBlockDto)}
  {#each block.spans as s, i (i)}<span class:bold={s.bold} class:italic={s.italic}>{s.text}</span
    >{/each}
{/snippet}

{#if info}
  <aside class="course" id="course-panel" aria-label="Course">
    <header>
      <div class="titles">
        <h2>{info.title}</h2>
        {#if info.authors.length}<p class="soft">{info.authors.join(", ")}</p>{/if}
      </div>
      <button
        class="close"
        aria-label="Close the course"
        title="Close the course"
        onclick={() => course.close()}
      >
        <Icon name="x" size={14} />
      </button>
    </header>

    <div class="sections">
      {#each info.sections as section, s (s)}
        {@const open = course.section === s}
        <h3>
          <button
            class="section"
            aria-expanded={open}
            aria-controls="course-section-{s}"
            onclick={() => (course.section = open ? null : s)}
          >
            <span class="chevron" class:open><Icon name="chevron-down" size={14} /></span>
            <span>{section.title}</span>
          </button>
        </h3>
        {#if open}
          <div class="items" id="course-section-{s}">
            {#each section.items as item, i (i)}
              <article class:text={item.kind === "text"}>
                {#if item.kind === "link" && item.links.length === 1}
                  {@render button(item.links[0], item.title)}
                {:else}
                  <!-- Texts are all called "Description". -->
                  {#if item.kind !== "text"}<h4>{item.title}</h4>{/if}
                  {#each item.text as block, b (b)}
                    <p class:bullet={block.level > 0} style:--level={block.level}>
                      {@render spans(block)}
                    </p>
                  {/each}
                  {#if item.kind === "video"}
                    <p class="soft">Video lesson: watch it in ChessBase.</p>
                  {:else if item.kind === "exercise"}
                    <p class="soft">Video exercise: solve it in ChessBase.</p>
                  {/if}
                  {#if item.links.length}
                    <div class="links">
                      {#each item.links as link, l (l)}{@render button(link, link.title)}{/each}
                    </div>
                  {/if}
                {/if}
              </article>
            {/each}
          </div>
        {/if}
      {/each}
    </div>
  </aside>
{/if}

<style>
  .course {
    display: flex;
    flex-direction: column;
    height: 100%;
    min-width: 0;
    background: var(--paper);
  }

  header {
    display: flex;
    align-items: flex-start;
    gap: 8px;
    padding: 10px 8px 10px 14px;
    background: var(--panel);
    border-bottom: 1px solid var(--rule);
  }

  .titles {
    flex: 1;
    min-width: 0;
  }

  h2,
  h3,
  h4,
  p {
    margin: 0;
    overflow-wrap: anywhere;
  }

  h2 {
    font-family: var(--font-book);
    font-size: 16px;
    line-height: 1.25;
  }

  .close {
    display: grid;
    place-items: center;
    width: 24px;
    height: 24px;
    padding: 0;
    border-color: transparent;
    color: var(--ink-soft);
  }

  .close:hover {
    color: var(--ink);
  }

  .soft {
    color: var(--ink-soft);
    font-size: 13px;
  }

  .sections {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
  }

  .section {
    display: flex;
    align-items: center;
    gap: 6px;
    width: 100%;
    padding: 8px 12px 8px 8px;
    border: 0;
    border-bottom: 1px solid var(--rule);
    border-radius: 0;
    font-size: 14px;
    font-weight: 600;
    text-align: left;
  }

  .section:hover {
    background: var(--panel);
  }

  /* Inside the list's edge, which would clip it. */
  .section:focus-visible {
    outline-offset: -2px;
  }

  .chevron {
    display: grid;
    flex: none;
    color: var(--ink-soft);
    transform: rotate(-90deg);
  }

  .chevron.open {
    transform: none;
  }

  .items {
    display: grid;
    gap: 14px;
    padding: 12px 14px 18px;
    border-bottom: 1px solid var(--rule);
  }

  article {
    display: grid;
    gap: 6px;
    min-width: 0;
  }

  article.text {
    font-family: var(--font-book);
    font-size: 15px;
    line-height: 1.45;
  }

  h4 {
    font-size: 14px;
    font-weight: 600;
  }

  .bullet {
    position: relative;
    margin-left: calc(var(--level) * 16px);
  }

  .bullet::before {
    content: "•";
    position: absolute;
    left: -12px;
    color: var(--ink-soft);
  }

  .bold {
    font-weight: 600;
  }

  .italic {
    font-style: italic;
  }

  .links {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }

  .link {
    display: inline-flex;
    align-items: center;
    justify-self: start;
    gap: 6px;
    max-width: 100%;
    padding: 4px 10px;
    border-color: var(--rule);
    color: var(--ink);
    font-size: 13px;
    text-align: left;
  }

  .link:hover:not([aria-disabled="true"]) {
    border-color: var(--felt);
  }

  .link[aria-disabled="true"] {
    cursor: progress;
  }

  .link.opened {
    border-color: var(--felt);
    background: var(--felt-soft);
  }
</style>
