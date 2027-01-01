<script lang="ts">
  import { onDestroy } from "svelte";
  import type { Shelved, Standing } from "../api/library";
  import { posterUrl, type Title } from "../api/titles";
  import { refresh, shelf } from "../shelf.svelte";
  import Badge from "./Badge.svelte";

  interface Props {
    /** Whether this page is in front. */
    visible: boolean;
    leaving: boolean;
    onsignedout: (notice: string) => void;
    onopen: (title: Title) => void;
  }

  let { visible, leaving, onsignedout, onopen }: Props = $props();

  const FILTERS: [string, Standing[]][] = [
    ["All", []],
    ["Downloaded", ["have", "downloaded", "partial"]],
    ["Downloading", ["downloading", "unknown"]],
    ["Wanted", ["wanted", "partial"]],
  ];
  /** While something is downloading, how often it is looked at again. */
  const AGAIN_MS = 10_000;

  let filter = $state("All");
  let problem = $state("");
  let missing = $state<string[]>([]);

  const listed = $derived.by(() => {
    const wanted = FILTERS.find(([name]) => name === filter)?.[1] ?? [];
    return (shelf.titles ?? []).filter(
      (title) => !wanted.length || wanted.includes(title.state),
    );
  });

  let timer: ReturnType<typeof setTimeout> | undefined;
  let gone = false;
  onDestroy(() => {
    gone = true;
    clearTimeout(timer);
  });

  async function load() {
    clearTimeout(timer);
    const reply = await refresh();
    if (gone || leaving) return;
    if (reply.kind === "ended") {
      onsignedout("Your session has ended. Sign in again.");
      return;
    }
    problem = reply.kind === "problem" ? reply.message : "";
    const moving = shelf.titles?.some((title) => title.state === "downloading");
    if (visible && moving) timer = setTimeout(() => void load(), AGAIN_MS);
  }

  $effect(() => {
    if (visible) void load();
    else clearTimeout(timer);
  });

  const opened = (entry: Shelved): Title => ({
    kind: entry.kind,
    id: entry.id,
    title: entry.title,
    year: entry.year,
    poster: entry.poster,
    anime: entry.anime,
    overview: "",
  });
</script>

<section aria-labelledby="library">
  <h3 id="library">Library</h3>

  <div class="filters" role="group" aria-label="Show">
    {#each FILTERS as [name] (name)}
      <button
        type="button"
        class="secondary"
        aria-pressed={filter === name}
        onclick={() => (filter = name)}
      >
        {name}
      </button>
    {/each}
  </div>

  <div role="alert">
    {#if problem}
      <p class="problem">{problem}</p>
    {/if}
  </div>

  {#if shelf.titles && !shelf.titles.length}
    <p>
      Nothing here yet. Open a film or show under Titles and add it, or download
      something.
    </p>
  {:else if shelf.titles && !listed.length}
    <p>Nothing is {filter.toLowerCase()}.</p>
  {/if}

  <ul aria-label="Library titles">
    {#each listed as entry (`${entry.kind}-${entry.id}`)}
      <li>
        <button type="button" onclick={() => onopen(opened(entry))}>
          {#if entry.poster && !missing.includes(entry.poster)}
            <img
              src={posterUrl(entry.poster)}
              alt=""
              loading="lazy"
              onerror={() => missing.push(entry.poster ?? "")}
            />
          {:else}
            <span class="blank" aria-hidden="true">No poster</span>
          {/if}
          <span class="name">{entry.title}</span>
          <Badge state={entry.state} progress={entry.progress} />
        </button>
      </li>
    {/each}
  </ul>
</section>

<style>
  .filters {
    display: flex;
    flex-wrap: wrap;
    gap: 0.5rem;
    margin-bottom: 1.25rem;
  }

  .filters button {
    margin: 0;
  }

  .filters button[aria-pressed="true"] {
    background: var(--accent);
    color: var(--on-accent);
  }

  ul {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(9rem, 1fr));
    gap: 1.25rem 1rem;
    margin: 0;
    padding: 0;
    list-style: none;
  }

  li button {
    display: block;
    width: 100%;
    height: auto;
    margin: 0;
    padding: 0;
    background: none;
    color: var(--text);
    text-align: left;
  }

  img,
  .blank {
    display: block;
    width: 100%;
    aspect-ratio: 2 / 3;
    border-radius: 6px;
    object-fit: cover;
    background: color-mix(in srgb, var(--muted) 20%, transparent);
  }

  .blank {
    display: grid;
    place-items: center;
    color: var(--muted);
  }

  li button:hover img,
  li button:hover .blank {
    outline: 3px solid var(--accent);
  }

  .name {
    display: block;
    margin: 0.4rem 0 0.2rem;
    overflow-wrap: anywhere;
  }

  .problem {
    margin-bottom: 1rem;
    padding-left: 0.75rem;
    border-left: 4px solid var(--danger);
    color: var(--text);
  }
</style>
