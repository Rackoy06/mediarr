<script lang="ts">
  import { onDestroy, onMount } from "svelte";
  import {
    moduleCatalog,
    signOut,
    type Module,
    type SetupModule,
  } from "../api/session";
  import Prowlarr from "./Prowlarr.svelte";
  import Search from "./Search.svelte";
  import Setup from "./Setup.svelte";
  import System from "./System.svelte";
  import Titles from "./Titles.svelte";

  interface Props {
    username: string;
    onsignedout: (notice: string) => void;
    onwrongaddress: () => void;
  }

  let { username, onsignedout, onwrongaddress }: Props = $props();

  let modules = $state<Module[] | null>(null);
  let loading = $state(false);
  let leaving = $state(false);
  let problem = $state("");
  /** Whether the server said at start that the test search is on. */
  let searchable = $state(false);
  const found = (list: SetupModule[]) => {
    searchable = list.some(
      (module) => module.status === "test_fixture" && module.enabled,
    );
  };
  let heading: HTMLHeadingElement;

  const pages = ["Titles", "Releases", "System"] as const;
  /** Every page stays loaded; only the chosen one is shown. */
  let page = $state<(typeof pages)[number]>("Titles");

  /** Set once this view is left: answers still on their way no longer matter. */
  let gone = false;
  onDestroy(() => (gone = true));

  async function load() {
    if (loading || leaving) return;
    loading = true;
    problem = "";
    const catalog = await moduleCatalog();
    loading = false;
    // Signing out decides what is shown next.
    if (gone || leaving) return;
    if (catalog.kind === "list") {
      modules = catalog.modules;
    } else if (catalog.kind === "ended") {
      onsignedout("Your session has ended. Sign in again.");
    } else {
      modules = null;
      problem = "The module list could not be loaded.";
    }
  }

  async function leave() {
    if (leaving) return;
    leaving = true;
    problem = "";
    const result = await signOut();
    leaving = false;
    if (gone) return;
    if (result === "signed-out") onsignedout("You are signed out.");
    else if (result === "wrong-address") onwrongaddress();
    else
      problem =
        "Sign-out did not reach Mediarr, so you may still be signed in. Try again.";
  }

  onMount(() => {
    heading.focus();
    void load();
  });
</script>

<h2 bind:this={heading} tabindex="-1">Signed in as {username}</h2>

<div role="alert">
  {#if problem}
    <p class="problem">{problem}</p>
  {/if}
</div>

<div class="signed">
  <nav aria-label="Pages">
    {#each pages as name (name)}
      <button
        type="button"
        class="secondary"
        aria-current={page === name ? "page" : undefined}
        onclick={() => (page = name)}
      >
        {name}
      </button>
    {/each}
  </nav>

  <div hidden={page !== "Titles"}>
    <Titles {leaving} {onsignedout} />
  </div>

  <div hidden={page !== "Releases"}>
    {#if searchable}
      <Search {leaving} {onsignedout} />
    {/if}
    <Prowlarr {leaving} {onsignedout} />
  </div>

  <div hidden={page !== "System"}>
    <Setup {leaving} {onsignedout} onloaded={found} />
    <System {leaving} {onsignedout} />
    <h3 id="modules">Modules</h3>
    {#if modules}
      <ul aria-labelledby="modules" aria-busy={loading}>
        {#each modules as module (module.id)}
          <li>
            <span>{module.name}</span>
            <span class="state">
              {module.status === "test_fixture"
                ? "test fixture only"
                : module.status}
            </span>
          </li>
        {/each}
      </ul>
    {:else if loading}
      <p role="status">Loading the module list…</p>
    {/if}
  </div>
</div>

<div class="actions">
  <button
    type="button"
    class="secondary"
    aria-disabled={loading || leaving}
    onclick={() => void load()}
  >
    Reload list
  </button>
  <button type="button" aria-disabled={leaving} onclick={() => void leave()}>
    {leaving ? "Signing out…" : "Sign out"}
  </button>
</div>

<style>
  /* The signed-in pages have posters and lists, and want the width. */
  :global(main:has(.signed)) {
    max-width: 72rem;
    padding-top: 2rem;
  }

  nav {
    display: flex;
    flex-wrap: wrap;
    gap: 0.5rem;
    margin-top: 1rem;
    border-bottom: 1px solid color-mix(in srgb, var(--muted) 35%, transparent);
    padding-bottom: 0.75rem;
  }

  nav button {
    margin: 0;
  }

  nav button[aria-current="page"] {
    background: var(--accent);
    color: var(--on-accent);
  }

  ul {
    margin: 0;
    padding: 0;
    list-style: none;
  }

  li {
    display: flex;
    justify-content: space-between;
    gap: 1rem;
    padding: 0.5rem 0;
    border-bottom: 1px solid color-mix(in srgb, var(--muted) 35%, transparent);
  }

  .state {
    color: var(--muted);
  }

  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: 0 1rem;
  }

  .problem {
    margin-top: 1.25rem;
    padding-left: 0.75rem;
    border-left: 4px solid var(--danger);
    color: var(--text);
  }
</style>
