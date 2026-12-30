<script lang="ts">
  // A player's picture: you, or the engine's robot (Noto Emoji, assets/faces).
  import robot from "../../../assets/faces/robot.svg";
  import Icon from "../Icon.svelte";

  let { person }: { person: boolean } = $props();
</script>

<span class="face">
  {#if person}<Icon name="user" size={20} />{:else}<img src={robot} alt="" width="30" height="30" />{/if}
</span>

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
