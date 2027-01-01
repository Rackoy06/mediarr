<script lang="ts">
  import { onDestroy, onMount } from "svelte";
  import {
    addIndexer,
    indexers,
    removeIndexer,
    searchIndexers,
    switchIndexer,
    testIndexer,
    type Found,
    type Indexer,
    type Release,
    type Reply,
  } from "../api/indexers";

  interface Props {
    /** Sign-out is under way, and decides what is shown next. */
    leaving: boolean;
    onsignedout: (notice: string) => void;
  }

  let { leaving, onsignedout }: Props = $props();

  /** `null` until the server has said. */
  let list = $state<Indexer[] | null>(null);
  let adding = $state(false);
  let name = $state("");
  let url = $state("");
  let key = $state("");
  let query = $state("");
  let found = $state<Found | null>(null);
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

  /** The value of a reply, or nothing after saying what went wrong. */
  function value<T>(reply: Reply<T>): T | null {
    if (gone || leaving) return null;
    if (reply.kind === "ok") return reply.value;
    if (reply.kind === "ended") {
      onsignedout("Your session has ended. Sign in again.");
    } else {
      problem = reply.message;
    }
    return null;
  }

  onMount(async () => {
    list = value(await indexers());
  });

  /** One change at a time; true if it was made. */
  async function change(
    request: () => Promise<Reply<Indexer[]>>,
    doing: string,
    done: string,
  ): Promise<boolean> {
    if (busy || leaving) return false;
    busy = true;
    problem = "";
    status = doing;
    const changed = value(await request());
    busy = false;
    status = changed ? done : "";
    if (changed) list = changed;
    return changed !== null;
  }

  async function add(event: SubmitEvent) {
    // The browser must never send the form itself.
    event.preventDefault();
    const added = await change(
      () => addIndexer(name, url, key),
      "Asking the indexer…",
      "Indexer added.",
    );
    if (added) {
      name = url = key = "";
      adding = false;
    }
  }

  async function search(event: SubmitEvent) {
    event.preventDefault();
    const text = query.trim();
    if (running || leaving || !text) return;
    const mine = new AbortController();
    running = mine;
    found = null;
    problem = "";
    status = "Searching…";
    const reply = await searchIndexers(text, mine.signal);
    if (running !== mine) return;
    running = null;
    status = "";
    found = value(reply);
    if (found) {
      const count = found.releases.length;
      status = count === 1 ? "1 result." : `${count} results.`;
    }
  }

  function cancel() {
    running?.abort();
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

<section aria-labelledby="search">
  <h3 id="search">Search</h3>
  {#if list?.some((indexer) => indexer.enabled)}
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
  {:else if list}
    <p>Add an indexer below, or switch one on, to search.</p>
  {/if}

  <p role="status">{status}</p>
  <div role="alert">
    {#if problem}
      <p class="problem">{problem}</p>
    {/if}
  </div>

  {#if found}
    {#each found.failed as failure, index (index)}
      <p class="problem">{failure.indexer}: {failure.message}</p>
    {/each}
    <ul aria-label="Search results">
      {#each found.releases as release, index (index)}
        <li>
          <span>{release.title}</span>
          <span class="details">{details(release)}</span>
        </li>
      {/each}
    </ul>
  {/if}
</section>

<section aria-labelledby="indexers">
  <h3 id="indexers">Indexers</h3>
  {#if list?.length}
    <ul aria-labelledby="indexers">
      {#each list as indexer (indexer.id)}
        <li>
          <span>{indexer.name}{indexer.enabled ? "" : " (off)"}</span>
          <span class="details">{indexer.url}</span>
          <div class="actions">
            {#if indexer.enabled}
              <button
                type="button"
                class="secondary"
                aria-label={`Test ${indexer.name}`}
                onclick={() =>
                  void change(
                    () => testIndexer(indexer.id),
                    "Testing…",
                    `${indexer.name} answered.`,
                  )}
              >
                Test
              </button>
            {/if}
            <button
              type="button"
              class="secondary"
              aria-label={`Switch ${indexer.enabled ? "off" : "on"} ${indexer.name}`}
              onclick={() =>
                void change(
                  () => switchIndexer(indexer.id, !indexer.enabled),
                  "Saving…",
                  "Saved.",
                )}
            >
              {indexer.enabled ? "Switch off" : "Switch on"}
            </button>
            <button
              type="button"
              class="secondary"
              aria-label={`Remove ${indexer.name}`}
              onclick={() =>
                void change(
                  () => removeIndexer(indexer.id),
                  "Removing…",
                  `${indexer.name} removed.`,
                )}
            >
              Remove
            </button>
          </div>
        </li>
      {/each}
    </ul>
  {/if}

  {#if adding}
    <p>
      For indexers with a Torznab or Newznab address, such as most Usenet
      indexers. The indexer shows you its address and API key.
    </p>
    <p>
      Mediarr connects to it directly, not through a VPN or proxy set up for
      other apps. Add only an indexer you are happy to reach that way.
    </p>
    <p class="warning">
      The key is not encrypted on its way to Mediarr over your network.
    </p>
    <!-- The fields have no names, so a submitted form would carry nothing. -->
    <form method="post" onsubmit={(event) => void add(event)}>
      <label for="indexer-name">Name</label>
      <input
        id="indexer-name"
        type="text"
        maxlength="40"
        autocomplete="off"
        required
        readonly={busy}
        bind:value={name}
      />
      <label for="indexer-url">Address</label>
      <input
        id="indexer-url"
        type="url"
        autocomplete="off"
        spellcheck="false"
        placeholder="https://api.example.com"
        required
        readonly={busy}
        bind:value={url}
      />
      <label for="indexer-key">API key</label>
      <input
        id="indexer-key"
        type="password"
        autocomplete="off"
        readonly={busy}
        bind:value={key}
      />
      <div class="actions">
        <button type="submit" aria-disabled={busy || leaving}>Add</button>
        <button
          type="button"
          class="secondary"
          onclick={() => {
            adding = false;
            key = "";
          }}
        >
          Cancel adding
        </button>
      </div>
    </form>
  {:else if list}
    <div class="actions">
      <button type="button" onclick={() => (adding = true)}>
        Add an indexer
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
