<script lang="ts">
  import { onMount, tick } from "svelte";
  import { signIn, type SignInResult } from "../api/session";

  interface Props {
    /** Why the form is showing, such as an ended session. */
    notice: string;
    onsignedin: (username: string) => void;
    onwrongaddress: () => void;
  }

  let { notice, onsignedin, onwrongaddress }: Props = $props();

  /** The development sign-in has this one name; any other is a home network. */
  const development = location.hostname === "mediarr.localhost";

  let username = $state("");
  let password = $state("");
  let remember = $state(false);
  let problem = $state("");
  let busy = $state(false);
  let heading: HTMLHeadingElement;
  let passwordField: HTMLInputElement;

  function explain(
    result: Exclude<SignInResult, { kind: "signed-in" | "wrong-address" }>,
  ): string {
    switch (result.kind) {
      case "refused":
        return "Sign-in failed: the user name or password is wrong, or the password may no longer be used. If it keeps failing, stop Mediarr and run “mediarr admin reset-password”.";
      case "wait":
        return result.seconds === null
          ? "Too many attempts. Wait, then try again."
          : `Too many attempts. Wait ${result.seconds} ${result.seconds === 1 ? "second" : "seconds"}, then try again.`;
      case "stopped":
        return "Too many failed attempts. Sign-in stays off until Mediarr is restarted.";
      case "unavailable":
        return "Sign-in is not possible at the moment. Check the server’s log.";
      case "unreachable":
        return "Mediarr did not answer. Check that it is running, then try again.";
    }
  }

  async function submit(event: SubmitEvent) {
    // The browser must never send the form itself.
    event.preventDefault();
    if (busy) return;
    busy = true;
    problem = "";
    const entered = password;
    password = "";
    const result = await signIn(username, entered, remember);
    busy = false;
    if (result.kind === "signed-in") {
      username = "";
      onsignedin(result.username);
    } else if (result.kind === "wrong-address") {
      onwrongaddress();
    } else {
      problem = explain(result);
      await tick();
      passwordField.focus();
    }
  }

  onMount(() => heading.focus());
</script>

<h2 bind:this={heading} tabindex="-1">Sign in</h2>
{#if development}
  <p>For development on this computer only.</p>
{:else}
  <p>
    Only for your home network: this page is not encrypted, so someone on the
    same network could read your password.
  </p>
{/if}
{#if notice}
  <p class="notice" role="status">{notice}</p>
{/if}

<!-- The fields have no names, so a submitted form would carry nothing. -->
<form method="post" onsubmit={submit}>
  <label for="username">User name</label>
  <input
    id="username"
    type="text"
    autocomplete="username"
    autocapitalize="none"
    spellcheck="false"
    required
    readonly={busy}
    bind:value={username}
  />
  <!-- No maxlength: it would silently cut a long password short. -->
  <label for="password">Password</label>
  <input
    id="password"
    type="password"
    autocomplete="current-password"
    required
    readonly={busy}
    aria-describedby={problem ? "problem" : undefined}
    bind:this={passwordField}
    bind:value={password}
  />
  <label class="check">
    <input type="checkbox" bind:checked={remember} />
    Remember me on this browser until I sign out
  </label>
  <div role="alert">
    {#if problem}
      <p class="problem" id="problem">{problem}</p>
    {/if}
  </div>
  <button type="submit" aria-disabled={busy}>
    {busy ? "Signing in…" : "Sign in"}
  </button>
</form>

<style>
  .notice {
    margin-top: 1rem;
    color: var(--text);
  }

  .problem {
    margin-top: 1.25rem;
    padding-left: 0.75rem;
    border-left: 4px solid var(--danger);
    color: var(--text);
  }
</style>
