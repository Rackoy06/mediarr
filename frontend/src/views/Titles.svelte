<script lang="ts">
  import { onDestroy, onMount } from "svelte";
  import { searchProwlarr, type Release } from "../api/prowlarr";
  import {
    episodesOf,
    forgetToken,
    metadata,
    posterUrl,
    saveToken,
    searchTitles,
    seasonsOf,
    trendingTitles,
    type Episode,
    type Reply,
    type Season,
    type Title,
  } from "../api/titles";
  import tmdbLogo from "../assets/tmdb-logo.svg?no-inline";
  import Releases from "./Releases.svelte";

  interface Props {
    /** Sign-out is under way, and decides what is shown next. */
    leaving: boolean;
    onsignedout: (notice: string) => void;
  }

  let { leaving, onsignedout }: Props = $props();

  /** `undefined` until the server has said. */
  let configured = $state<boolean | undefined>(undefined);
  let token = $state("");
  let query = $state("");
  let titles = $state<Title[] | null>(null);
  /** Shown until something is searched for. */
  let trending = $state<Title[] | null>(null);
  const listed = $derived(titles ?? trending);
  let chosen = $state<Title | null>(null);
  let seasons = $state<Season[] | null>(null);
  let season = $state<number | null>(null);
  let episodes = $state<Episode[] | null>(null);
  /** What the indexers are asked for; the reader may change it. */
  let wanted = $state("");
  let releases = $state<Release[] | null>(null);
  /** Posters that did not arrive, shown as none. */
  let missing = $state<string[]>([]);

  const shown = (poster: string | null) =>
    poster !== null && !missing.includes(poster);
  let status = $state("");
  let problem = $state("");
  let busy = $state(false);
  /** The search under way; an answer to any other is out of date. */
  let running: AbortController | null = null;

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
    const said = value(await metadata());
    if (said !== null) configured = said;
    if (said) await browse();
  });

  /** A failure here only leaves the page as it was. */
  async function browse() {
    const reply = await trendingTitles();
    if (!gone && !leaving && reply.kind === "ok") trending = reply.value;
  }

  async function save(event: SubmitEvent) {
    // The browser must never send the form itself.
    event.preventDefault();
    if (busy || leaving) return;
    busy = true;
    problem = "";
    status = "Asking TMDB…";
    const saved = value(await saveToken(token));
    busy = false;
    status = "";
    if (saved === null) return;
    token = "";
    configured = saved;
    if (saved) await browse();
  }

  async function disconnect() {
    if (busy || leaving) return;
    busy = true;
    problem = "";
    const saved = value(await forgetToken());
    busy = false;
    if (saved === null) return;
    configured = saved;
    titles = trending = chosen = null;
    status = "";
  }

  /** A new search or a new choice leaves earlier answers behind. */
  function abandon() {
    running?.abort();
    running = null;
    problem = "";
    status = "";
  }

  async function search(event: SubmitEvent) {
    event.preventDefault();
    const text = query.trim();
    if (leaving || !text) return;
    abandon();
    const mine = (running = new AbortController());
    titles = chosen = null;
    status = "Searching…";
    const reply = await searchTitles(text, mine.signal);
    if (running !== mine) return;
    running = null;
    status = "";
    titles = value(reply);
    if (titles) {
      status = titles.length === 1 ? "1 title." : `${titles.length} titles.`;
    }
  }

  const named = (title: Title) =>
    title.year === null ? title.title : `${title.title} ${title.year}`;

  const label = (title: Title) =>
    [
      title.anime ? "Anime" : "",
      title.kind === "movie" ? "Film" : "Series",
      title.year === null ? "" : String(title.year),
    ]
      .filter(Boolean)
      .join(" · ");

  async function choose(title: Title) {
    abandon();
    chosen = title;
    seasons = season = episodes = releases = null;
    wanted = title.kind === "movie" ? named(title) : title.title;
    if (title.kind !== "show") return;
    const found = value(await seasonsOf(title.id));
    if (chosen === title) seasons = found;
  }

  function back() {
    abandon();
    chosen = null;
  }

  const two = (number: number) => String(number).padStart(2, "0");

  async function open(number: number) {
    const title = chosen;
    if (!title) return;
    abandon();
    season = number;
    episodes = releases = null;
    wanted = `${title.title} S${two(number)}`;
    const found = value(await episodesOf(title.id, number));
    if (chosen === title && season === number) episodes = found;
  }

  async function find(text: string) {
    wanted = text;
    if (leaving || !text.trim()) return;
    abandon();
    const mine = (running = new AbortController());
    releases = null;
    status = "Asking your indexers…";
    const reply = await searchProwlarr(text.trim(), mine.signal);
    if (running !== mine) return;
    running = null;
    status = "";
    if (gone || leaving) return;
    if (reply.kind === "ok") {
      releases = reply.value;
      status =
        releases.length === 1 ? "1 release." : `${releases.length} releases.`;
    } else if (reply.kind === "ended") {
      onsignedout("Your session has ended. Sign in again.");
    } else {
      problem = reply.message;
    }
  }
</script>

<section aria-labelledby="titles">
  <h3 id="titles">Films, shows and anime</h3>

  {#if configured === false}
    <p>
      Titles and posters come from TMDB (The Movie Database), which is free for
      personal use. Make an account at themoviedb.org, open Settings, then API,
      and copy the <strong>API Read Access Token</strong>, the long one.
    </p>
    <!-- The field has no name, so a submitted form would carry nothing. -->
    <form method="post" onsubmit={(event) => void save(event)}>
      <label for="tmdb-token">TMDB API Read Access Token</label>
      <input
        id="tmdb-token"
        type="password"
        autocomplete="off"
        required
        readonly={busy}
        bind:value={token}
      />
      <button type="submit" aria-disabled={busy || leaving}>Save</button>
    </form>
  {:else if configured}
    <form class="finder" role="search" onsubmit={(event) => void search(event)}>
      <label class="hidden" for="title-text">Title</label>
      <input
        id="title-text"
        type="search"
        maxlength="80"
        autocomplete="off"
        placeholder="Search films, shows and anime"
        bind:value={query}
      />
      <button type="submit" aria-disabled={leaving}>Find title</button>
    </form>
  {/if}

  <p role="status">{status}</p>
  <div role="alert">
    {#if problem}
      <p class="problem">{problem}</p>
    {/if}
  </div>

  {#if chosen}
    <button type="button" class="secondary" onclick={back}>
      Back to results
    </button>
    <article>
      {#if chosen.poster && shown(chosen.poster)}
        <img src={posterUrl(chosen.poster)} alt="" />
      {/if}
      <div>
        <h4>{chosen.title}</h4>
        <p>{label(chosen)}</p>
        <p class="overview">{chosen.overview}</p>
      </div>
    </article>

    {#if seasons}
      <div class="actions" role="group" aria-label="Seasons">
        {#each seasons as found (found.number)}
          <button
            type="button"
            class="secondary"
            aria-pressed={season === found.number}
            onclick={() => void open(found.number)}
          >
            {found.name || `Season ${found.number}`}
          </button>
        {/each}
      </div>
    {/if}

    {#if season !== null}
      <button
        type="button"
        onclick={() => void find(`${chosen?.title} S${two(season ?? 0)}`)}
      >
        Find whole season {season}
      </button>
    {/if}

    {#if episodes && season !== null}
      <ul class="episodes" aria-label="Episodes">
        {#each episodes as episode (episode.number)}
          <li>
            <span>
              {episode.number}. {episode.name}
              {#if episode.aired}
                <small>{episode.aired}</small>
              {/if}
            </span>
            <button
              type="button"
              class="secondary"
              aria-label={`Find releases of episode ${episode.number}`}
              onclick={() =>
                void find(
                  `${chosen?.title} S${two(season ?? 0)}E${two(episode.number)}`,
                )}
            >
              Find
            </button>
          </li>
        {/each}
      </ul>
    {/if}

    <form
      onsubmit={(event) => {
        event.preventDefault();
        void find(wanted);
      }}
    >
      <label for="wanted">Search your indexers for</label>
      <input
        id="wanted"
        type="search"
        maxlength="80"
        autocomplete="off"
        bind:value={wanted}
      />
      <button type="submit" aria-disabled={leaving}>Find releases</button>
    </form>
    {#if chosen.anime}
      <p>
        Anime is often numbered differently. If nothing fits, try the name and
        the episode number alone.
      </p>
    {/if}
    {#if releases}
      <Releases {releases} {onsignedout} />
    {/if}
  {:else if listed}
    <h4 class="shelf">{titles ? "Results" : "Trending this week"}</h4>
    <ul class="posters" aria-label="Titles">
      {#each listed as title (`${title.kind}-${title.id}`)}
        <li>
          <button type="button" onclick={() => void choose(title)}>
            {#if title.poster && shown(title.poster)}
              <img
                src={posterUrl(title.poster)}
                alt=""
                loading="lazy"
                onerror={() => missing.push(title.poster ?? "")}
              />
            {:else}
              <span class="blank" aria-hidden="true">No poster</span>
            {/if}
            <span class="name">{title.title}</span>
            <span class="details">{label(title)}</span>
          </button>
        </li>
      {/each}
    </ul>
  {/if}

  {#if configured}
    <footer>
      <img class="tmdb" src={tmdbLogo} alt="TMDB" />
      <p>
        This product uses the TMDB API but is not endorsed or certified by TMDB.
      </p>
      <button type="button" class="secondary" onclick={() => void disconnect()}>
        Remove the TMDB token
      </button>
    </footer>
  {/if}
</section>

<style>
  .finder {
    display: flex;
    gap: 0.75rem;
    max-width: 40rem;
  }

  .finder input,
  .finder button {
    margin: 0;
  }

  .finder button {
    white-space: nowrap;
  }

  .hidden {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
  }

  .shelf {
    margin: 1.5rem 0 0.75rem;
    font-size: 1.15rem;
  }

  .posters button:hover img,
  .posters button:hover .blank {
    outline: 3px solid var(--accent);
  }

  .posters {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(9rem, 1fr));
    gap: 1.25rem 1rem;
    margin: 0;
    padding: 0;
    list-style: none;
  }

  .posters button {
    display: block;
    width: 100%;
    height: auto;
    margin: 0;
    padding: 0;
    background: none;
    color: var(--text);
    text-align: left;
  }

  .posters img,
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

  .name {
    display: block;
    margin-top: 0.4rem;
    overflow-wrap: anywhere;
  }

  .details {
    display: block;
    color: var(--muted);
    font-size: 0.85rem;
    font-weight: 400;
  }

  article {
    display: flex;
    flex-wrap: wrap;
    gap: 1.5rem;
    margin-top: 1rem;
    padding: 1.25rem;
    border-radius: 10px;
    background: var(--surface);
  }

  article img {
    width: 11rem;
    height: fit-content;
    border-radius: 6px;
  }

  article div {
    flex: 1 1 14rem;
  }

  article h4 {
    margin: 0;
    font-size: 1.75rem;
  }

  .overview {
    margin-top: 0.75rem;
    color: var(--text);
  }

  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: 0 0.5rem;
  }

  .actions button {
    margin-top: 0.75rem;
  }

  .actions button[aria-pressed="true"] {
    background: var(--accent);
    color: var(--on-accent);
  }

  .episodes {
    margin: 0.75rem 0 0;
    padding: 0;
    list-style: none;
  }

  .episodes li {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 1rem;
    padding: 0.4rem 0;
    border-bottom: 1px solid color-mix(in srgb, var(--muted) 35%, transparent);
  }

  .episodes button {
    margin: 0;
  }

  small {
    display: block;
    color: var(--muted);
  }

  footer {
    margin-top: 2rem;
    font-size: 0.85rem;
  }

  .tmdb {
    display: block;
    width: 5rem;
    margin-bottom: 0.5rem;
  }

  footer button {
    margin-top: 0.75rem;
  }

  .problem {
    margin-top: 1rem;
    padding-left: 0.75rem;
    border-left: 4px solid var(--danger);
    color: var(--text);
  }
</style>
