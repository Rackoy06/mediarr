<script lang="ts">
  import { onDestroy, onMount } from "svelte";
  import {
    connectProwlarr,
    forgetProwlarr,
    prowlarrAddress,
    searchProwlarr,
    type Release,
  } from "../api/prowlarr";

  interface Props {
    /** Sign-out is under way, and decides what is shown next. */
    leaving: boolean;
    onsignedout: (notice: string) => void;
  }

  let { leaving, onsignedout }: Props = $props();

  /** `undefined` until the server has said; `null` before Prowlarr is connected. */
  let connected = $state<string | null | undefined>(undefined);
  let editing = $state(false);
  let url = $state("http://prowlarr:9696");
  let key = $state("");
  let query = $state("");
  let releases = $state<Release[] | null>(null);
  let status = $state("");
  let problem = $state("");
  let busy = $state(false);
  /** The search under way; an answer to any other is out of date. */
  let running = $state<AbortController | null>(null);

  let gone = false;
  onDestroy(() => {
    gone = true;
    running?.abort();
  });

  const ended = () => onsignedout("Your session has ended. Sign in again.");

  async function load() {
    const reply = await prowlarrAddress();
    if (gone || leaving) return;
    if (reply.kind === "ok") connected = reply.value.url;
    else if (reply.kind === "ended") ended();
    else problem = "The Prowlarr connection could not be loaded.";
  }

  onMount(() => void load());

  async function connect(event: SubmitEvent) {
    // The browser must never send the form itself.
    event.preventDefault();
    if (busy || leaving) return;
    busy = true;
    problem = "";
    status = "Asking Prowlarr…";
    const reply = await connectProwlarr(url, key);
    busy = false;
    status = "";
    if (gone || leaving) return;
    if (reply.kind === "ok") {
      key = "";
      editing = false;
      connected = reply.value.url;
      status = "Prowlarr is connected.";
    } else if (reply.kind === "ended") ended();
    else problem = reply.message;
  }

  async function forget() {
    if (busy || leaving) return;
    cancel();
    busy = true;
    problem = "";
    const reply = await forgetProwlarr();
    busy = false;
    if (gone || leaving) return;
    if (reply.kind === "ok") {
      connected = null;
      releases = null;
      editing = false;
      status = "Prowlarr is disconnected.";
    } else if (reply.kind === "ended") ended();
    else problem = reply.message;
  }

  async function search(event: SubmitEvent) {
    event.preventDefault();
    const text = query.trim();
    if (running || leaving || !text) return;
    const mine = new AbortController();
    running = mine;
    releases = null;
    problem = "";
    status = "Searching…";
    const reply = await searchProwlarr(text, mine.signal);
    if (running !== mine) return;
    running = null;
    status = "";
    if (gone || leaving) return;
    if (reply.kind === "ok") {
      releases = reply.value;
      status =
        releases.length === 1 ? "1 result." : `${releases.length} results.`;
    } else if (reply.kind === "ended") ended();
    else problem = reply.message;
  }

  function cancel() {
    if (!running) return;
    running.abort();
    running = null;
    status = "Search cancelled.";
  }

  function size(bytes: string): string {
    let value = Number(bytes);
    const units = ["B", "KiB", "MiB", "GiB", "TiB"];
    let unit = 0;
    while (value >= 1024 && unit < units.length - 1) {
      value /= 1024;
      unit += 1;
    }
    return `${unit ? value.toFixed(1) : value} ${units[unit]}`;
  }

  function details(release: Release): string {
    return [
      release.indexer,
      release.size === null ? "" : size(release.size),
      release.seeders === null ? "" : `${release.seeders} seeders`,
      release.age_days === null ? "" : `${release.age_days} days old`,
    ]
      .filter(Boolean)
      .join(" · ");
  }
</script>

<section aria-labelledby="prowlarr">
  <h3 id="prowlarr">Search</h3>

  {#if connected === null || editing}
    <p>
      Connect your Prowlarr to search it. Its API key is in Prowlarr under
      Settings, General.
    </p>
    <p class="warning">
      The key is not encrypted on your network, either on its way to Mediarr or
      from Mediarr to an http address.
    </p>
    <!-- The fields have no names, so a submitted form would carry nothing. -->
    <form method="post" onsubmit={connect}>
      <label for="prowlarr-url">Prowlarr address</label>
      <input
        id="prowlarr-url"
        type="url"
        autocomplete="off"
        spellcheck="false"
        required
        readonly={busy}
        bind:value={url}
      />
      <label for="prowlarr-key">API key</label>
      <input
        id="prowlarr-key"
        type="password"
        autocomplete="off"
        required
        readonly={busy}
        bind:value={key}
      />
      <div class="actions">
        <button type="submit" aria-disabled={busy || leaving}>Connect</button>
        {#if editing}
          <button
            type="button"
            class="secondary"
            onclick={() => (editing = false)}
          >
            Keep the current one
          </button>
        {/if}
      </div>
    </form>
  {:else if connected !== undefined}
    <form onsubmit={(event) => void search(event)}>
      <label for="search-text">Film or show</label>
      <input
        id="search-text"
        type="search"
        maxlength="80"
        autocomplete="off"
        bind:value={query}
      />
      <div class="actions">
        <button type="submit" aria-disabled={running !== null || leaving}>
          Search
        </button>
        {#if running}
          <button type="button" class="secondary" onclick={cancel}>
            Cancel
          </button>
        {/if}
      </div>
    </form>
  {/if}

  <p role="status">{status}</p>
  <div role="alert">
    {#if problem}
      <p class="problem">{problem}</p>
    {/if}
  </div>

  {#if releases}
    <ul aria-label="Search results">
      {#each releases as release, index (index)}
        <li>
          <span class="title">{release.title}</span>
          <span class="details">{details(release)}</span>
        </li>
      {/each}
    </ul>
  {/if}

  {#if connected && !editing}
    <p>Connected to {connected}. Nothing is downloaded.</p>
    <div class="actions">
      <button
        type="button"
        class="secondary"
        onclick={() => {
          url = connected ?? url;
          editing = true;
        }}
      >
        Change connection
      </button>
      <button type="button" class="secondary" onclick={() => void forget()}>
        Disconnect
      </button>
    </div>
  {/if}
</section>

<style>
  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: 0 1rem;
    margin-bottom: 0.75rem;
  }

  .actions button {
    margin-top: 0.75rem;
  }

  ul {
    margin: 0.5rem 0;
    padding: 0;
    list-style: none;
  }

  li {
    padding: 0.5rem 0;
    border-bottom: 1px solid color-mix(in srgb, var(--muted) 35%, transparent);
    overflow-wrap: anywhere;
  }

  span {
    display: block;
  }

  .details {
    color: var(--muted);
    font-size: 0.9rem;
  }

  .warning,
  .problem {
    margin-top: 1rem;
    padding-left: 0.75rem;
    border-left: 4px solid var(--danger);
    color: var(--text);
  }
</style>
