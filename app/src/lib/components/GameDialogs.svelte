<script lang="ts">
  import { untrack } from "svelte";
  import type { HeadersDto } from "../bindings/HeadersDto";
  import { dialogs } from "../stores/dialogs.svelte";
  import { dossier } from "../stores/dossier.svelte";
  import { game } from "../stores/game.svelte";
  import CrossTableDialog from "./CrossTableDialog.svelte";
  import HeaderEditor from "./HeaderEditor.svelte";

  // The open game's dialogs, opened from its header or the ribbon (UI-20).
  // Not in the Notation tab: a hidden tab hides everything in it, and a
  // minimized or covered one isn't there at all.

  // Each tab's players as saved, for whose dossier (REF-01) can be opened.
  $effect(() => {
    const view = game.view;
    if (!view || view.dirty) return;
    const { session, headers } = view;
    untrack(() => (dossier.savedPlayers = { ...dossier.savedPlayers, [session]: [headers.white, headers.black] }));
  });
</script>

{#if dialogs.crossTable}
  {@const { handle, game: gameId } = dialogs.crossTable}
  <CrossTableDialog {handle} {gameId} onClose={() => (dialogs.crossTable = null)} />
{/if}

{#if dialogs.details && game.view}
  <HeaderEditor
    headers={game.view.headers}
    onSave={(next: HeadersDto) => {
      dialogs.details = false;
      game.setHeaders(next);
    }}
    onCancel={() => (dialogs.details = false)}
  />
{/if}
