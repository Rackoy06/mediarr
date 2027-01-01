<script lang="ts">
  import { onMount, tick } from "svelte";
  import { createAccount, type CreateResult } from "../api/session";

  interface Props {
    onsignedin: (username: string) => void;
    /** Someone made the account meanwhile. */
    onexists: () => void;
    onwrongaddress: () => void;
  }

  let { onsignedin, onexists, onwrongaddress }: Props = $props();

  let code = $state("");
  let username = $state("");
  let password = $state("");
  let repeated = $state("");
  let problem = $state("");
  let busy = $state(false);
  let heading: HTMLHeadingElement;

  type Problem = Exclude<
    CreateResult,
    { kind: "signed-in" | "exists" | "wrong-address" }
  >;

  function explain(result: Problem): string {
    switch (result.kind) {
      case "refused":
        return result.message;
      case "wrong-code":
        return "That is not the setup code. Use the newest one in Mediarr’s log.";
      case "expired":
        return "That setup code has expired. Restart Mediarr and use the new one from its log.";
      case "wait":
        return "Another attempt is being checked. Try again.";
      case "unavailable":
        return "The account could not be created. Check Mediarr’s log.";
      case "unreachable":
        return "Mediarr did not answer. Check that it is running, then try again.";
    }
  }

  async function fail(message: string) {
    problem = "";
    // Cleared first, so that the same message is announced again.
    await tick();
    problem = message;
  }

  async function submit(event: SubmitEvent) {
    // The browser must never send the form itself.
    event.preventDefault();
    if (busy) return;
    if (password !== repeated) {
      await fail("The two passwords are not the same.");
      return;
    }
    busy = true;
    problem = "";
    const result = await createAccount(code, username, password);
    busy = false;
    if (result.kind === "signed-in") {
      code = username = password = repeated = "";
      onsignedin(result.username);
    } else if (result.kind === "exists") {
      onexists();
    } else if (result.kind === "wrong-address") {
      onwrongaddress();
    } else {
      await fail(explain(result));
    }
  }

  onMount(() => heading.focus());
</script>

<h2 bind:this={heading} tabindex="-1">Create your account</h2>
<p>
  This will be the administrator. Enter the setup code from Mediarr’s log: in
  Dockge, it is in the container’s log, after “Mediarr setup code”.
</p>
<p class="warning">
  Only for your home network. This page is not encrypted, so someone on the same
  network could read your password. Do not use one you use anywhere else.
</p>

<!-- The fields have no names, so a submitted form would carry nothing. -->
<form method="post" onsubmit={submit}>
  <label for="code">Setup code</label>
  <input
    id="code"
    type="text"
    autocomplete="off"
    autocapitalize="characters"
    spellcheck="false"
    required
    readonly={busy}
    bind:value={code}
  />
  <label for="new-username">User name</label>
  <input
    id="new-username"
    type="text"
    autocomplete="username"
    autocapitalize="none"
    spellcheck="false"
    required
    readonly={busy}
    bind:value={username}
  />
  <label for="new-password">Password</label>
  <p id="rule">At least 15 characters. A few words with spaces work well.</p>
  <!-- No maxlength: it would silently cut a long password short. -->
  <input
    id="new-password"
    type="password"
    autocomplete="new-password"
    aria-describedby="rule"
    required
    readonly={busy}
    bind:value={password}
  />
  <label for="repeated">Password again</label>
  <input
    id="repeated"
    type="password"
    autocomplete="new-password"
    required
    readonly={busy}
    bind:value={repeated}
  />
  <div role="alert">
    {#if problem}
      <p class="problem">{problem}</p>
    {/if}
  </div>
  <button type="submit" aria-disabled={busy}>
    {busy ? "Creating…" : "Create account"}
  </button>
</form>

<style>
  .warning {
    margin-top: 1rem;
    padding-left: 0.75rem;
    border-left: 4px solid var(--danger);
    color: var(--text);
  }

  .problem {
    margin-top: 1.25rem;
    padding-left: 0.75rem;
    border-left: 4px solid var(--danger);
    color: var(--text);
  }
</style>
