<script lang="ts">
  // App settings: appearance, the board's look and the database manager; more
  // sections join this dialog later.
  import { getCurrentWindow } from "@tauri-apps/api/window";
  import { APP_THEMES, appearance } from "../stores/appearance.svelte";
  import { PREVIEW_LAYOUTS, library } from "../stores/library.svelte";
  import AppColorsPicker from "./AppColorsPicker.svelte";
  import AppUpdateSettings from "./AppUpdateSettings.svelte";
  import BoardBackgroundPicker from "./BoardBackgroundPicker.svelte";
  import BoardThemePicker from "./BoardThemePicker.svelte";
  import Modal from "./Modal.svelte";

  let { onClose }: { onClose: () => void } = $props();
</script>

<Modal title="Settings" {onClose} width="520px">
  <section>
    <h3>Appearance</h3>
    <div class="themes" role="radiogroup" aria-label="Colour theme">
      {#each APP_THEMES as t (t.id)}
        <label class="theme" class:on={appearance.theme === t.id}>
          <input
            type="radio"
            name="app-theme"
            value={t.id}
            checked={appearance.theme === t.id}
            onchange={() => (appearance.theme = t.id)}
          />
          {t.label}
        </label>
      {/each}
    </div>
  </section>
  <section>
    <h3>App colours</h3>
    <AppColorsPicker />
  </section>
  <section>
    <h3>Board colours</h3>
    <BoardThemePicker />
  </section>
  <section>
    <h3>Board background</h3>
    <BoardBackgroundPicker />
  </section>
  <section>
    <h3>Database manager preview</h3>
    <div class="themes" role="radiogroup" aria-label="Preview layout">
      {#each PREVIEW_LAYOUTS as l (l.id)}
        <label class="theme" class:on={library.previewLayout === l.id}>
          <input
            type="radio"
            name="preview-layout"
            value={l.id}
            checked={library.previewLayout === l.id}
            onchange={() => (library.previewLayout = l.id)}
          />
          {l.label}
        </label>
      {/each}
    </div>
  </section>
  <!-- Updating closes every other window, so it's done from the library's. -->
  {#if getCurrentWindow().label === "main"}
    <AppUpdateSettings />
  {/if}
  {#snippet actions()}
    <button class="primary" onclick={onClose}>Done</button>
  {/snippet}
</Modal>

<style>
  h3 {
    margin: 0 0 8px;
    font-size: 13px;
    font-weight: 600;
    color: var(--ink-soft);
  }

  section + section {
    margin-top: 18px;
  }

  .themes {
    display: flex;
    flex-direction: column;
    gap: 2px;
  }

  .theme {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 6px 8px;
    border-radius: var(--radius);
    cursor: pointer;
  }

  .theme.on {
    background: var(--felt-soft);
  }

  .theme:has(input:focus-visible) {
    outline: 2px solid var(--felt);
    outline-offset: 1px;
  }
</style>
