<script lang="ts">
  import { onDestroy, onMount } from "svelte";
  import {
    moduleCatalog,
    signOut,
    type Module,
    type SetupModule,
  } from "../api/session";
  import Automatic from "./Automatic.svelte";
  import Downloader from "./Downloader.svelte";
  import Prowlarr from "./Prowlarr.svelte";
  import Search from "./Search.svelte";
  import Setup from "./Setup.svelte";
  import System from "./System.svelte";
  import Titles from "./Titles.svelte";
  import Library from "./Library.svelte";
  import type { Title } from "../api/titles";
  import { shelf } from "../shelf.svelte";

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

  const pages = ["Titles", "Library", "Releases", "System"] as const;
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

  async function leave(everywhere = false) {
    if (leaving) return;
    leaving = true;
    problem = "";
    const result = await signOut(everywhere);
    leaving = false;
    if (gone) return;
    if (result === "signed-out") onsignedout("You are signed out.");
    else if (result === "wrong-address") onwrongaddress();
    else
      problem =
        "Sign-out did not reach Mediarr, so you may still be signed in. Try again.";
  }

  /** A title opened from the library; a new object each time, so that it is taken. */
  let asked = $state.raw<Title | null>(null);
  // Nothing of an earlier sign-in is kept.
  shelf.titles = null;

  onMount(() => {
    heading.focus();
    void load();
  });
</script>

<div class="signed">
  <aside>
    <nav aria-label="Pages">
      {#each pages as name (name)}
        <button
          type="button"
          aria-current={page === name ? "page" : undefined}
          onclick={() => (page = name)}
        >
          {name}
        </button>
      {/each}
    </nav>
    <div class="account">
      <h2 bind:this={heading} tabindex="-1">Signed in as {username}</h2>
      <button
        type="button"
        class="secondary"
        aria-disabled={leaving}
        onclick={() => void leave()}
      >
        {leaving ? "Signing out…" : "Sign out"}
      </button>
      <button
        type="button"
        class="secondary"
        aria-disabled={leaving}
        onclick={() => void leave(true)}
      >
        Sign out everywhere
      </button>
    </div>
  </aside>

  <div class="content">
    <div role="alert">
      {#if problem}
        <p class="problem">{problem}</p>
      {/if}
    </div>

    <div hidden={page !== "Titles"}>
      <Titles {leaving} {onsignedout} {asked} />
    </div>

    <div hidden={page !== "Library"}>
      <Library
        visible={page === "Library"}
        {leaving}
        {onsignedout}
        onopen={(title) => {
          asked = title;
          page = "Titles";
        }}
      />
    </div>

    <div class="cards" hidden={page !== "Releases"}>
      {#if searchable}
        <Search {leaving} {onsignedout} />
      {/if}
      <Prowlarr {leaving} {onsignedout} />
      <Downloader {leaving} {onsignedout} />
      <!-- Made when the page is shown, so that it shows what is so now. -->
      {#if page === "Releases"}
        <Automatic {leaving} {onsignedout} />
      {/if}
    </div>

    <div class="cards" hidden={page !== "System"}>
      <Setup {leaving} {onsignedout} onloaded={found} />
      <System {leaving} {onsignedout} />
      <section aria-label="Module list">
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
        <button
          type="button"
          class="secondary"
          aria-disabled={loading || leaving}
          onclick={() => void load()}
        >
          Reload list
        </button>
      </section>
    </div>
  </div>
</div>

<style>
  /* The signed-in pages use the whole window. */
  :global(main:has(.signed)) {
    max-width: none;
    padding: 0;
  }

  :global(main:has(.signed) .brand) {
    margin: 0;
    padding: 0.85rem 1.25rem;
    background: var(--surface);
    border-bottom: 1px solid var(--line);
    font-size: 1.4rem;
  }

  .signed {
    display: grid;
    grid-template-columns: 13rem minmax(0, 1fr);
    min-height: calc(100vh - 7rem);
  }

  aside {
    display: flex;
    flex-direction: column;
    gap: 1.5rem;
    padding: 1rem 0.75rem;
    background: var(--surface);
    border-right: 1px solid var(--line);
  }

  nav {
    display: flex;
    flex-direction: column;
    gap: 0.25rem;
  }

  nav button {
    margin: 0;
    background: transparent;
    color: var(--text);
    text-align: left;
  }

  nav button[aria-current="page"] {
    background: var(--accent);
    color: var(--on-accent);
  }

  .account {
    padding-top: 1rem;
    border-top: 1px solid var(--line);
  }

  .account h2 {
    margin: 0;
    font-size: 0.9rem;
    font-weight: 400;
    color: var(--muted);
    overflow-wrap: anywhere;
  }

  .account button {
    width: 100%;
    margin-top: 0.5rem;
    padding: 0 0.25rem;
    font-size: 0.9rem;
    white-space: nowrap;
  }

  .content {
    padding: 1.25rem clamp(1rem, 3vw, 2.5rem) 2rem;
  }

  .content :global(h3) {
    margin-top: 0;
  }

  .cards:not([hidden]) {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(min(24rem, 100%), 1fr));
    gap: 1.25rem;
    align-items: start;
  }

  .cards > :global(section) {
    padding: 1.25rem;
    border: 1px solid var(--line);
    border-radius: 10px;
    background: var(--surface);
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
    border-bottom: 1px solid var(--line);
  }

  .state {
    color: var(--muted);
  }

  .problem {
    margin-bottom: 1rem;
    padding-left: 0.75rem;
    border-left: 4px solid var(--danger);
    color: var(--text);
  }

  @media (max-width: 40rem) {
    .signed {
      grid-template-columns: minmax(0, 1fr);
      grid-template-rows: auto 1fr;
    }

    aside {
      gap: 0.75rem;
      border-right: 0;
      border-bottom: 1px solid var(--line);
    }

    nav {
      flex-direction: row;
    }

    .account {
      padding-top: 0;
      border-top: 0;
      display: flex;
      justify-content: space-between;
      align-items: center;
      gap: 1rem;
    }

    .account button {
      width: auto;
      margin: 0;
    }
  }
</style>
