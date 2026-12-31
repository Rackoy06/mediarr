<script lang="ts">
  import { onDestroy } from "svelte";
  import { searchTestServer, type Found } from "../api/session";

  interface Props {
    /** Sign-out is under way, and decides what is shown next. */
    leaving: boolean;
    onsignedout: (notice: string) => void;
  }

  let { leaving, onsignedout }: Props = $props();

  let query = $state("");
  let found = $state<Extract<Found, { kind: "found" }> | null>(null);
  let problem = $state("");
  let status = $state("");
  /** The search under way; an answer to any other is out of date. */
  let running = $state<AbortController | null>(null);

  onDestroy(() => running?.abort());

  const problems = {
    busy: "Another search has not ended yet.",
    unreachable: "The test server could not be reached. Is it running?",
    "timed-out": "The test server took too long.",
    bad: "The test server answered with an error or something unreadable.",
    invalid: "Enter some text without line breaks.",
    failed: "The search did not reach Mediarr. Try again.",
  };

  async function search(event: SubmitEvent) {
    event.preventDefault();
    const text = query.trim();
    if (running || leaving || !text) return;
    const mine = new AbortController();
    running = mine;
    found = null;
    problem = "";
    status = "Searching…";
    const reply = await searchTestServer(text, mine.signal);
    if (running !== mine) return;
    running = null;
    status = "";
    if (leaving) return;
    if (reply.kind === "found") {
      found = reply;
      const count = reply.releases.length;
      status = count === 1 ? "1 result." : `${count} results.`;
    } else if (reply.kind === "ended") {
      onsignedout("Your session has ended. Sign in again.");
    } else if (reply.kind === "wait") {
      problem = `The test server failed a search. Wait ${reply.seconds ?? "a few"} seconds, then try again.`;
    } else {
      problem = problems[reply.kind];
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

  /** The day in UTC, or nothing for a time a date cannot hold. */
  function day(seconds: number): string {
    const date = new Date(seconds * 1000);
    return Number.isNaN(date.getTime()) ? "" : date.toISOString().slice(0, 10);
  }

  function details(release: {
    size: string | null;
    published: number | null;
    seeders: number | null;
  }): string {
    return [
      release.size === null ? "" : size(release.size),
      release.published === null ? "" : day(release.published),
      release.seeders === null ? "" : `${release.seeders} seeders`,
    ]
      .filter(Boolean)
      .join(" · ");
  }
</script>

<section aria-labelledby="search">
  <h3 id="search">Test search</h3>
  <p>
    A test fixture only: results come from a test program on this computer, not
    from an indexer. Nothing is downloaded or saved.
  </p>
  <form onsubmit={(event) => void search(event)}>
    <label for="query">Search text</label>
    <input
      id="query"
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
        <button type="button" class="secondary" onclick={cancel}>Cancel</button>
      {/if}
    </div>
  </form>

  <p role="status">{status}</p>
  <div role="alert">
    {#if problem}
      <p class="problem">{problem}</p>
    {/if}
  </div>

  {#if found}
    <ul aria-label="Search results">
      {#each found.releases as release, index (index)}
        <li>
          <span class="title">{release.title}</span>
          <span class="details">{details(release)}</span>
        </li>
      {/each}
    </ul>
    {#if found.unusable}
      <p>Entries without a usable title, left out: {found.unusable}.</p>
    {/if}
    {#if found.truncated}
      <p>The test server listed more than is shown.</p>
    {/if}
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

  .problem {
    padding-left: 0.75rem;
    border-left: 4px solid var(--danger);
    color: var(--text);
  }
</style>
