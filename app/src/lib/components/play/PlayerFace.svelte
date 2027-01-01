<script lang="ts">
  // A player's picture: you, or an opponent's face (Noto Emoji, assets/faces).
  import allrounder from "../../../assets/faces/allrounder.svg";
  import attacker from "../../../assets/faces/attacker.svg";
  import endgame from "../../../assets/faces/endgame.svg";
  import hypermodern from "../../../assets/faces/hypermodern.svg";
  import positional from "../../../assets/faces/positional.svg";
  import robot from "../../../assets/faces/robot.svg";
  import swindler from "../../../assets/faces/swindler.svg";
  import timid from "../../../assets/faces/timid.svg";
  import type { PlayOpponentDto } from "../../bindings/PlayOpponentDto";
  import Icon from "../Icon.svelte";

  const FACES: Record<PlayOpponentDto, string> = { allrounder, attacker, swindler, positional, hypermodern, timid, endgame };
  /** With a `size` it's the face alone, for choosing one. */
  let { person = false, opponent = null, size }: { person?: boolean; opponent?: PlayOpponentDto | null; size?: number } = $props();
  const src = $derived(opponent ? FACES[opponent] : robot);
</script>

{#if size}
  <img {src} alt="" width={size} height={size} />
{:else}
  <span class="face">
    {#if person}<Icon name="user" size={20} />{:else}<img {src} alt="" width="30" height="30" />{/if}
  </span>
{/if}

<style>
  .face {
    display: grid;
    place-items: center;
    flex: none;
    width: 38px;
    height: 38px;
    border-radius: 5px;
    background: var(--felt-soft);
    color: var(--felt);
  }
</style>
