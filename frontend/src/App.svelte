<script lang="ts">
  /** The image build names its own commit. */
  const source = `https://github.com/Rackoy06/mediarr/tree/${import.meta.env.VITE_REVISION ?? "main"}`;

  import { onMount } from "svelte";
  import { currentSession, type Session } from "./api/session";
  import FirstAccount from "./views/FirstAccount.svelte";
  import Signed from "./views/Signed.svelte";
  import SignIn from "./views/SignIn.svelte";
  import Status from "./views/Status.svelte";

  let session = $state<Session | { kind: "checking" }>({ kind: "checking" });
  let notice = $state("");

  /** Whether this page was opened on the computer that runs the development sign-in. */
  const local = [
    "localhost",
    "127.0.0.1",
    "[::1]",
    "mediarr.localhost",
  ].includes(location.hostname);
  /** The one address at which that works, on the port this page came from. */
  const address = `http://mediarr.localhost${location.port ? `:${location.port}` : ""}/`;

  async function check() {
    session = { kind: "checking" };
    session = await currentSession();
  }

  function signedOut(why: string) {
    notice = why;
    session = { kind: "signed-out" };
  }

  function wrongAddress() {
    session = { kind: "wrong-address" };
  }

  onMount(() => void check());
</script>

<main>
  <h1 class="brand">Mediarr</h1>
  {#if session.kind === "checking"}
    <p role="status">Checking the server…</p>
  {:else if session.kind === "disabled"}
    <Status />
  {:else if session.kind === "setup-required"}
    <FirstAccount
      onsignedin={(username) => (session = { kind: "signed-in", username })}
      onexists={() =>
        signedOut("There is already an account. Sign in with it.")}
      onwrongaddress={wrongAddress}
    />
  {:else if session.kind === "signed-out"}
    <SignIn
      {notice}
      onsignedin={(username) => (session = { kind: "signed-in", username })}
      onwrongaddress={wrongAddress}
    />
  {:else if session.kind === "signed-in"}
    <Signed
      username={session.username}
      onsignedout={signedOut}
      onwrongaddress={wrongAddress}
    />
  {:else if session.kind === "wrong-address"}
    <h2>Use Mediarr’s own address</h2>
    {#if local}
      <p>
        Sign-in works only at <a href={address}>{address}</a>
      </p>
    {:else}
      <p>
        Open Mediarr by its IP address and port, without a proxy in between,
        then sign in again.
      </p>
    {/if}
  {:else}
    <div role="alert">
      <h2>Can’t reach Mediarr</h2>
      <p>Make sure the server is running, then check again.</p>
    </div>
    <button type="button" onclick={() => void check()}>Check again</button>
  {/if}

  <!-- AGPL: whoever uses Mediarr over a network is offered the source of this build. -->
  <footer>
    <a href={source} target="_blank" rel="noreferrer">Source code</a> (AGPL-3.0)
  </footer>
</main>

<style>
  footer {
    margin-top: 3rem;
    color: var(--muted);
    font-size: 0.9rem;
  }
</style>
