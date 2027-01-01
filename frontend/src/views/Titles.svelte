<script lang="ts">
  import { onDestroy, onMount, untrack } from "svelte";
  import { searchProwlarr, type Release } from "../api/prowlarr";
  import {
    backdropUrl,
    detailsOf,
    episodesOf,
    forgetToken,
    metadata,
    posterUrl,
    saveToken,
    searchTitles,
    seasonsOf,
    trendingTitles,
    type Details,
    type Episode,
    type Reply,
    type Season,
    type Title,
  } from "../api/titles";
  import {
    addTitle,
    removeTitle,
    setHave,
    type Reply as Shelf,
    type Target,
  } from "../api/library";
  import { entryFor, refresh, take, unitFor } from "../shelf.svelte";
  import AutoTitle from "./AutoTitle.svelte";
  import Badge from "./Badge.svelte";
  import tmdbLogo from "../assets/tmdb-logo.svg?no-inline";
  import Releases from "./Releases.svelte";

  interface Props {
    /** Sign-out is under way, and decides what is shown next. */
    leaving: boolean;
    onsignedout: (notice: string) => void;
    /** A title another page asked to have shown. */
    asked?: Title | null;
  }

  let { leaving, onsignedout, asked = null }: Props = $props();

  /** `undefined` until the server has said. */
  let configured = $state<boolean | undefined>(undefined);
  let token = $state("");
  let query = $state("");
  let titles = $state<Title[] | null>(null);
  /** Shown until something is searched for. */
  let trending = $state<Title[] | null>(null);
  const listed = $derived(titles ?? trending);
  let chosen = $state<Title | null>(null);
  /** More about the chosen title, once TMDB has said. */
  let about = $state<Details | null>(null);
  /** The titles passed through to reach the chosen one. */
  let trail: Title[] = $state([]);
  let seasons = $state<Season[] | null>(null);
  let season = $state<number | null>(null);
  let episodes = $state<Episode[] | null>(null);
  /** What the window's releases are for. */
  let target = $state<Target | undefined>(undefined);
  /** What the library holds of the chosen title. */
  const entry = $derived(chosen ? entryFor(chosen.kind, chosen.id) : undefined);

  /** The window of releases for the chosen title. */
  let finding = $state(false);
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

  $effect(() => {
    const title = asked;
    if (title) untrack(() => follow(title, true));
  });

  /** A library that cannot be read only leaves the badges out. */
  function shelved(reply: Shelf) {
    if (gone || leaving) return;
    if (reply.kind === "ended") {
      onsignedout("Your session has ended. Sign in again.");
    } else if (reply.kind === "problem") {
      problem = reply.message;
    }
  }

  async function keep(change: Promise<Shelf>) {
    if (leaving) return;
    problem = "";
    shelved(take(await change));
  }

  onMount(async () => {
    void refresh();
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
    titles = trending = chosen = about = null;
    trail = [];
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
    titles = chosen = about = null;
    trail = [];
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
    about = seasons = season = episodes = releases = null;
    finding = false;
    wanted = title.kind === "movie" ? named(title) : title.title;
    await Promise.all([describe(title), listSeasons(title)]);
  }

  /** The state holds its own copy, so a title is told apart by what it is. */
  const still = (title: Title) =>
    chosen?.kind === title.kind && chosen.id === title.id;

  async function describe(title: Title) {
    const found = value(await detailsOf(title.kind, title.id));
    if (still(title)) about = found;
  }

  async function listSeasons(title: Title) {
    if (title.kind !== "show") return;
    const found = value(await seasonsOf(title.id));
    if (still(title)) seasons = found;
  }

  /** From a recommendation, remembering the way back; from elsewhere, afresh. */
  function follow(title: Title, afresh = false) {
    if (afresh) trail = [];
    else if (chosen) trail.push(chosen);
    window.scrollTo?.({ top: 0 });
    void choose(title);
  }

  function back() {
    const before = trail.pop();
    if (before) {
      void choose(before);
      return;
    }
    abandon();
    chosen = about = null;
    finding = false;
  }

  /** Shown over the page; where the browser has no such thing, as a plain panel. */
  function modal(node: HTMLDialogElement) {
    if (node.showModal) node.showModal();
    else node.open = true;
  }

  function close() {
    running?.abort();
    running = null;
    finding = false;
    releases = null;
    problem = status = "";
  }

  const length = (minutes: number) =>
    minutes < 60
      ? `${minutes}m`
      : `${Math.floor(minutes / 60)}h ${minutes % 60}m`;

  const two = (number: number) => String(number).padStart(2, "0");

  async function open(number: number) {
    const title = chosen;
    if (!title) return;
    abandon();
    season = number;
    episodes = releases = null;
    const found = value(await episodesOf(title.id, number));
    if (still(title) && season === number) episodes = found;
  }

  async function find(text: string, wants?: Target) {
    target = wants ?? target;
    wanted = text;
    finding = true;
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

  {#snippet news()}
    <p role="status">{status}</p>
    <div role="alert">
      {#if problem}
        <p class="problem">{problem}</p>
      {/if}
    </div>
  {/snippet}

  {#if !finding}
    {@render news()}
  {/if}

  {#snippet tile(title: Title, pick: (title: Title) => void)}
    <li>
      <button type="button" onclick={() => pick(title)}>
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
  {/snippet}

  {#if chosen}
    <button type="button" class="secondary" onclick={back}>
      {trail.length ? "Back" : "Back to results"}
    </button>
    <article>
      {#if about?.backdrop && shown(about.backdrop)}
        <img
          class="backdrop"
          src={backdropUrl(about.backdrop)}
          alt=""
          onerror={() => missing.push(about?.backdrop ?? "")}
        />
      {/if}
      <div class="about">
        {#if chosen.poster && shown(chosen.poster)}
          <img class="cover" src={posterUrl(chosen.poster)} alt="" />
        {/if}
        <div>
          <h4>{chosen.title}</h4>
          <p>
            {label(chosen)}{about?.runtime ? ` · ${length(about.runtime)}` : ""}
          </p>
          {#if about}
            {#if about.score !== null}
              <p class="score">
                <strong>★ {(about.score / 10).toFixed(1)}</strong> / 10 from
                {about.votes.toLocaleString("en-GB")}
                {about.votes === 1 ? "vote" : "votes"} on TMDB
              </p>
            {/if}
            {#if about.genres.length}
              <ul class="genres" aria-label="Genres">
                {#each about.genres as genre (genre)}
                  <li>{genre}</li>
                {/each}
              </ul>
            {/if}
            {#if about.tagline}
              <p class="tagline">{about.tagline}</p>
            {/if}
          {/if}
          <p class="overview">{about?.title.overview || chosen.overview}</p>
          {#if about?.makers.length}
            <p class="makers">
              {chosen.kind === "movie" ? "Directed by" : "Created by"}
              <strong>{about.makers.join(", ")}</strong>
            </p>
          {/if}
        </div>
      </div>
    </article>

    <div class="mine">
      {#if entry}
        <Badge state={entry.state} progress={entry.progress} />
      {:else}
        <button
          type="button"
          class="secondary"
          onclick={() =>
            void keep(addTitle(chosen?.kind ?? "movie", chosen?.id ?? 0))}
        >
          Add to library
        </button>
      {/if}
      {#if chosen.kind === "movie"}
        {const had = $derived(unitFor(entry, null, null)?.state === "have")}
        <button
          type="button"
          class="secondary"
          aria-pressed={had}
          onclick={() =>
            void keep(setHave({ kind: "movie", id: chosen?.id ?? 0 }, !had))}
        >
          {had ? "✓ I have this" : "I already have this"}
        </button>
      {/if}
      {#if entry}
        <button
          type="button"
          class="secondary"
          onclick={() =>
            void keep(removeTitle(chosen?.kind ?? "movie", chosen?.id ?? 0))}
        >
          Remove from library
        </button>
      {/if}
    </div>

    {#key `${chosen.kind}-${chosen.id}`}
      <AutoTitle
        kind={chosen.kind}
        id={chosen.id}
        anime={chosen.anime}
        {leaving}
        {onsignedout}
        onchange={() => void refresh().then(shelved)}
      />
    {/key}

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

    {#if chosen.kind === "movie"}
      <button
        type="button"
        onclick={() =>
          void find(wanted, { kind: "movie", id: chosen?.id ?? 0 })}
      >
        Find releases
      </button>
    {/if}

    {#if season !== null}
      <button
        type="button"
        onclick={() =>
          void find(`${chosen?.title} S${two(season ?? 0)}`, {
            kind: "show",
            id: chosen?.id ?? 0,
            season: season ?? 0,
          })}
      >
        Find whole season {season}
      </button>
      {const whole = $derived(unitFor(entry, season, null))}
      <button
        type="button"
        class="secondary"
        aria-pressed={whole?.state === "have"}
        onclick={() =>
          void keep(
            setHave(
              { kind: "show", id: chosen?.id ?? 0, season: season ?? 0 },
              whole?.state !== "have",
            ),
          )}
      >
        {whole?.state === "have" ? "✓ I have" : "I already have"} season {season}
      </button>
    {/if}

    {#if episodes && season !== null}
      <ul class="episodes" aria-label="Episodes">
        {#each episodes as episode (episode.number)}
          {const held = $derived(unitFor(entry, season, episode.number))}
          <li>
            <span>
              {episode.number}. {episode.name}
              {#if episode.aired}
                <small>{episode.aired}</small>
              {/if}
            </span>
            {#if held && held.state !== "wanted"}
              <Badge state={held.state} progress={held.progress} />
            {/if}
            <button
              type="button"
              class="secondary"
              aria-pressed={held?.state === "have"}
              aria-label={`I have episode ${episode.number}`}
              onclick={() =>
                void keep(
                  setHave(
                    {
                      kind: "show",
                      id: chosen?.id ?? 0,
                      season: season ?? 0,
                      episode: episode.number,
                    },
                    held?.state !== "have",
                  ),
                )}
            >
              {held?.state === "have" ? "✓" : "Have"}
            </button>
            <button
              type="button"
              class="secondary"
              aria-label={`Find releases of episode ${episode.number}`}
              onclick={() =>
                void find(
                  `${chosen?.title} S${two(season ?? 0)}E${two(episode.number)}`,
                  {
                    kind: "show",
                    id: chosen?.id ?? 0,
                    season: season ?? 0,
                    episode: episode.number,
                  },
                )}
            >
              Find
            </button>
          </li>
        {/each}
      </ul>
    {/if}

    {#if chosen.kind === "show"}
      <button
        type="button"
        class="secondary"
        onclick={() => {
          // Not for one season, so there is nothing to note it against.
          target = undefined;
          void find(wanted);
        }}
      >
        Find releases
      </button>
    {/if}

    {#if finding}
      <dialog {@attach modal} onclose={close} aria-labelledby="finding">
        <header>
          <h4 id="finding">Downloads for {chosen.title}</h4>
          <button type="button" class="secondary" onclick={close}>Close</button>
        </header>
        <form
          class="finder"
          onsubmit={(event) => {
            event.preventDefault();
            void find(wanted);
          }}
        >
          <label class="hidden" for="wanted">Search your indexers for</label>
          <input
            id="wanted"
            type="search"
            maxlength="80"
            autocomplete="off"
            bind:value={wanted}
          />
          <button type="submit" aria-disabled={leaving}>Search again</button>
        </form>
        {#if chosen.anime}
          <p>
            Anime is often numbered differently. If nothing fits, try the name
            and the episode number alone.
          </p>
        {/if}
        {@render news()}
        {#if releases}
          <Releases
            {releases}
            kind={chosen.anime ? "anime" : chosen.kind}
            {target}
            onsent={() => void refresh().then(shelved)}
            {onsignedout}
          />
        {/if}
      </dialog>
    {/if}

    {#if about?.cast.length}
      <h4 class="shelf">Cast</h4>
      <ul class="cast" aria-label="Cast">
        {#each about.cast as person, index (index)}
          <li>
            {#if person.photo && shown(person.photo)}
              <img
                src={posterUrl(person.photo)}
                alt=""
                loading="lazy"
                onerror={() => missing.push(person.photo ?? "")}
              />
            {:else}
              <span class="blank" aria-hidden="true">No photo</span>
            {/if}
            <span class="name">{person.name}</span>
            <span class="details">{person.role}</span>
          </li>
        {/each}
      </ul>
    {/if}

    {#if about?.similar.length}
      <h4 class="shelf">You might also like</h4>
      <ul class="posters" aria-label="Recommendations">
        {#each about.similar as title (`${title.kind}-${title.id}`)}
          {@render tile(title, follow)}
        {/each}
      </ul>
    {/if}
  {:else if listed}
    <h4 class="shelf">{titles ? "Results" : "Trending this week"}</h4>
    <ul class="posters" aria-label="Titles">
      {#each listed as title (`${title.kind}-${title.id}`)}
        {@render tile(title, (found) => void choose(found))}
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

  dialog {
    width: min(70rem, calc(100vw - 2rem));
    max-height: calc(100vh - 2rem);
    padding: 1.25rem;
    overflow-y: auto;
    border: 1px solid var(--line);
    border-radius: 12px;
    background: var(--surface);
    color: var(--text);
  }

  dialog::backdrop {
    background: rgb(0 0 0 / 65%);
  }

  dialog header {
    display: flex;
    justify-content: space-between;
    align-items: start;
    gap: 1rem;
  }

  dialog header h4 {
    margin: 0 0 0.75rem;
    font-size: 1.35rem;
  }

  dialog header button {
    margin: 0;
  }

  dialog .finder {
    max-width: none;
  }

  .mine {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 0.75rem;
    margin-top: 1rem;
  }

  .mine button {
    margin: 0;
  }

  .episodes li > span {
    flex: 1;
  }

  button[aria-pressed="true"] {
    box-shadow: inset 0 0 0 2px var(--good);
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
    overflow: hidden;
    margin-top: 1rem;
    border-radius: 12px;
    background: var(--surface);
  }

  .backdrop {
    display: block;
    width: 100%;
    height: clamp(9rem, 28vw, 20rem);
    object-fit: cover;
    object-position: center 25%;
    mask-image: linear-gradient(#000 55%, transparent);
  }

  .about {
    display: flex;
    flex-wrap: wrap;
    gap: 1.5rem;
    position: relative;
    padding: 1.25rem;
  }

  .cover {
    width: 11rem;
    height: fit-content;
    border-radius: 8px;
    box-shadow: 0 6px 24px rgb(0 0 0 / 35%);
  }

  .backdrop + .about {
    margin-top: -4rem;
  }

  .about > div {
    flex: 1 1 14rem;
  }

  article h4 {
    margin: 0;
    font-size: 1.9rem;
    line-height: 1.2;
  }

  .score {
    margin-top: 0.5rem;
  }

  .score strong {
    color: var(--accent);
    font-size: 1.35rem;
  }

  .genres {
    display: flex;
    flex-wrap: wrap;
    gap: 0.4rem;
    margin: 0.6rem 0 0;
    padding: 0;
    list-style: none;
  }

  .genres li {
    padding: 0.1rem 0.7rem;
    border: 1px solid var(--line);
    border-radius: 999px;
    font-size: 0.85rem;
  }

  .tagline {
    margin-top: 0.75rem;
    font-style: italic;
  }

  .makers {
    margin-top: 0.75rem;
  }

  .cast {
    display: grid;
    grid-auto-flow: column;
    grid-auto-columns: 7.5rem;
    gap: 1rem;
    margin: 0;
    padding: 0 0 0.75rem;
    overflow-x: auto;
    list-style: none;
  }

  .cast img,
  .cast .blank {
    width: 100%;
    aspect-ratio: 2 / 3;
    border-radius: 6px;
    object-fit: cover;
  }

  .cast img {
    display: block;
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
