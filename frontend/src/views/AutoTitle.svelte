<script lang="ts">
  import { onDestroy, onMount } from "svelte";
  import {
    automatic,
    heights,
    switchTitle,
    type Auto,
    type Reply,
  } from "../api/auto";

  interface Props {
    kind: "movie" | "show";
    id: number;
    anime: boolean;
    leaving: boolean;
    onsignedout: (notice: string) => void;
    /** Switching on may add the title to the library. */
    onchange: () => void;
  }

  let { kind, id, anime, leaving, onsignedout, onchange }: Props = $props();

  let auto = $state<Auto | null>(null);
  let problem = $state("");
  let busy = $state(false);
  let gone = false;
  onDestroy(() => (gone = true));

  const mine = $derived(
    auto?.titles.find((title) => title.kind === kind && title.id === id),
  );
  const sent = $derived(
    (auto?.sent ?? []).filter((one) => one.kind === kind && one.id === id),
  );
  const category = $derived(
    (anime
      ? auto?.anime_category
      : kind === "movie"
        ? auto?.films_category
        : auto?.shows_category) ?? "",
  );

  const two = (number: number) => String(number).padStart(2, "0");

  function take(reply: Reply): boolean {
    if (gone || leaving) return false;
    if (reply.kind === "ok") {
      auto = reply.auto;
      problem = "";
      return true;
    }
    if (reply.kind === "ended") {
      onsignedout("Your session has ended. Sign in again.");
    } else {
      problem = reply.message;
    }
    return false;
  }

  onMount(async () => {
    const reply = await automatic();
    // Where it cannot be asked about, the switch is simply not offered.
    if (reply.kind === "ok") take(reply);
  });

  async function flip() {
    if (busy || leaving) return;
    busy = true;
    const done = take(await switchTitle(kind, id, !mine));
    busy = false;
    if (done) onchange();
  }
</script>

{#if auto}
  <div class="auto">
    <button
      type="button"
      class="secondary"
      aria-pressed={mine !== undefined}
      aria-disabled={busy || leaving}
      onclick={() => void flip()}
    >
      {mine ? "✓ Downloading automatically" : "Download automatically"}
    </button>
    <p>
      {mine ? "Mediarr adds" : "Switching this on lets Mediarr add"} torrents to qBittorrent
      by itself, without asking:
      {#if kind === "movie"}
        this film, once its release day has passed.
      {:else}
        episodes that air from {mine?.since ?? "today"} on, one at a time and no season
        packs.
      {/if}
    </p>
    <p class="rules">
      {heights(auto.resolutions)}, up to {kind === "movie"
        ? auto.film_gib
        : auto.episode_gib} GiB, at least {auto.min_seeds}
      {auto.min_seeds === 1 ? "seed" : "seeds"}, never cam or telesync copies.
      At most {auto.daily_cap} downloads a day.
      {#if auto.client}
        Sent to {auto.client}{category ? ` in category ${category}` : ""}.
      {:else}
        Connect qBittorrent under Releases first.
      {/if}
    </p>
    {#if !auto.enabled}
      <p class="warning">
        Automatic downloading is switched off overall, so nothing is taken.
        Switch it on under Releases.
      </p>
    {/if}
    {#if mine && kind === "movie" && mine.released === null}
      <p class="warning">
        TMDB gives no release date for this film, so it is never taken.
      </p>
    {/if}
    {#if sent.length}
      <p>
        Sent automatically:
        {sent
          .map((one) =>
            one.season === null || one.episode === null
              ? "the film"
              : `S${two(one.season)}E${two(one.episode)}`,
          )
          .join(", ")}.
      </p>
    {/if}
    <div role="alert">
      {#if problem}
        <p class="warning">{problem}</p>
      {/if}
    </div>
  </div>
{/if}

<style>
  .auto {
    margin-top: 1rem;
  }

  .auto button {
    margin: 0;
  }

  button[aria-pressed="true"] {
    box-shadow: inset 0 0 0 2px var(--good);
  }

  p {
    margin: 0.4rem 0 0;
  }

  .rules {
    color: var(--muted);
    font-size: 0.9rem;
  }

  .warning {
    padding-left: 0.75rem;
    border-left: 4px solid var(--danger);
  }
</style>
