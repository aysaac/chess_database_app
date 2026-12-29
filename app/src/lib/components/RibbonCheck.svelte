<script lang="ts">
  // An on/off choice in the ribbon (UI-20): a checkbox, as high as its small
  // buttons. A button with the checkbox role, so the arrow keys stay the game's.
  import Icon from "./Icon.svelte";

  let {
    label,
    title,
    checked,
    disabled = false,
    onchange,
  }: { label: string; title: string; checked: boolean; disabled?: boolean; onchange: (on: boolean) => unknown } = $props();
</script>

<button role="checkbox" aria-checked={checked} aria-label={label} {title} {disabled} onclick={() => onchange(!checked)}>
  <span class="box">{#if checked}<Icon name="check" size={12} />{/if}</span>
  <span>{label}</span>
</button>

<style>
  button {
    display: flex;
    align-items: center;
    gap: 6px;
    height: 24px;
    padding: 0 6px;
    font-size: 13px;
    line-height: 1.15;
  }

  .box {
    display: grid;
    place-items: center;
    width: 14px;
    height: 14px;
    border: 1px solid var(--ink-soft);
    border-radius: 3px;
    background: var(--paper);
  }

  [aria-checked="true"] .box {
    border-color: var(--felt);
    background: var(--felt);
    color: var(--paper);
  }
</style>
