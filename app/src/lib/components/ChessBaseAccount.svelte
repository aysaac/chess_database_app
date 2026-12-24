<script lang="ts">
  // The login to ChessBase's cloud (NET-15): who is logged in, or the name
  // and password, which are sent to ChessBase once. Rust keeps the token
  // ChessBase gives for them; neither reaches the page.
  import { onMount } from "svelte";
  import { api, errorMessage } from "../api";
  import type { ChessBaseAccountDto } from "../bindings/ChessBaseAccountDto";

  let {
    account = $bindable(null),
    disabled = false,
  }: { account?: ChessBaseAccountDto | null; disabled?: boolean } = $props();

  let name = $state("");
  let password = $state("");
  let busy = $state(false);
  let error = $state("");

  onMount(async () => {
    try {
      account = await api.chessbaseAccount();
    } catch (e) {
      error = errorMessage(e);
    }
  });

  async function logIn(e: SubmitEvent) {
    e.preventDefault();
    if (busy) return;
    if (!name.trim() || !password) {
      error = "Type your ChessBase name and password.";
      return;
    }
    busy = true;
    error = "";
    try {
      account = await api.chessbaseLogIn(name, password);
      password = "";
    } catch (err) {
      error = errorMessage(err);
    } finally {
      busy = false;
    }
  }

  async function logOut() {
    try {
      account = await api.chessbaseLogOut();
    } catch (e) {
      error = errorMessage(e);
    }
  }
</script>

{#if account?.user}
  <p class="who">
    <span>
      Logged in to ChessBase as <strong>{account.user}</strong>
      <span class="soft"
        >{account.kept
          ? "(kept in the system's keyring)"
          : "(until the app closes: no keyring is running to keep the login in)"}</span
      >
    </span>
    <button type="button" {disabled} title="Forget the login; the databases here stay" onclick={logOut}
      >Log out</button
    >
  </p>
{:else if account}
  <form onsubmit={logIn} aria-label="ChessBase login">
    <p>Log in with your ChessBase account.</p>
    <label>
      Name
      <input bind:value={name} disabled={busy} autocomplete="username" autocapitalize="off" spellcheck="false" />
    </label>
    <label>
      Password
      <input type="password" bind:value={password} disabled={busy} autocomplete="current-password" />
    </label>
    <p class="soft">
      Your password is sent to ChessBase once and not kept: the app keeps the token ChessBase gives for it. This is not
      an official ChessBase connection, so a change on their side can stop it working.
    </p>
    <button class="primary" disabled={busy}>{busy ? "Logging in…" : "Log in"}</button>
  </form>
{/if}
{#if error}<p class="error" role="alert">{error}</p>{/if}

<style>
  p {
    margin: 0;
  }

  .who {
    display: flex;
    gap: 10px;
    align-items: center;
    justify-content: space-between;
  }

  .soft {
    color: var(--ink-soft);
    font-size: 0.92em;
  }

  form {
    display: grid;
    gap: 10px;
  }

  label {
    display: grid;
    gap: 3px;
  }

  form button {
    justify-self: start;
  }

  .error {
    color: var(--danger);
    margin-top: 8px;
  }
</style>
