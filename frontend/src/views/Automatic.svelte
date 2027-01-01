<script lang="ts">
  import { onDestroy, onMount } from "svelte";
  import { automatic, saveRules, type Auto, type Reply } from "../api/auto";

  interface Props {
    /** Sign-out is under way, and decides what is shown next. */
    leaving: boolean;
    onsignedout: (notice: string) => void;
  }

  let { leaving, onsignedout }: Props = $props();

  const PICTURES = [2160, 1080, 720, 480];

  let auto = $state<Auto | null>(null);
  let enabled = $state(false);
  let resolutions = $state<number[]>([]);
  let film = $state(15);
  let episode = $state(4);
  let seeds = $state(3);
  let status = $state("");
  let problem = $state("");
  let busy = $state(false);

  let gone = false;
  onDestroy(() => (gone = true));

  function take(reply: Reply): boolean {
    if (gone || leaving) return false;
    if (reply.kind === "ok") {
      auto = reply.auto;
      enabled = auto.enabled;
      resolutions = [...auto.resolutions];
      film = auto.film_gib;
      episode = auto.episode_gib;
      seeds = auto.min_seeds;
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
    take(await automatic());
  });

  async function save(event: SubmitEvent) {
    // The browser must never send the form itself.
    event.preventDefault();
    if (busy || leaving) return;
    problem = status = "";
    if (!resolutions.length) {
      problem = "Choose at least one picture size.";
      return;
    }
    busy = true;
    const done = take(
      await saveRules({
        enabled,
        resolutions: [...resolutions],
        film_gib: film,
        episode_gib: episode,
        min_seeds: seeds,
      }),
    );
    busy = false;
    status = done ? "Saved." : "";
  }
</script>

<section aria-labelledby="automatic">
  <h3 id="automatic">Automatic downloads</h3>
  <p>
    While this is on, Mediarr adds torrents to your qBittorrent without asking,
    for the films and shows you switch on one by one on their own pages. It
    switches itself off whenever Mediarr restarts, including for an update.
  </p>
  {#if auto?.paused}
    <p class="warning">{auto.paused}</p>
  {/if}
  {#if auto}
    <form method="post" onsubmit={(event) => void save(event)}>
      <label class="tick">
        <input type="checkbox" bind:checked={enabled} />
        Download automatically
      </label>
      <fieldset>
        <legend>Picture sizes that will do</legend>
        {#each PICTURES as height (height)}
          <label class="tick">
            <input type="checkbox" value={height} bind:group={resolutions} />
            {height}p
          </label>
        {/each}
      </fieldset>
      <label for="auto-film">Largest film (GiB)</label>
      <input
        id="auto-film"
        type="number"
        min="1"
        max="200"
        required
        bind:value={film}
      />
      <label for="auto-episode">Largest episode (GiB)</label>
      <input
        id="auto-episode"
        type="number"
        min="1"
        max="50"
        required
        bind:value={episode}
      />
      <label for="auto-seeds">Fewest seeds</label>
      <input
        id="auto-seeds"
        type="number"
        min="1"
        max="1000"
        required
        bind:value={seeds}
      />
      <button type="submit" aria-disabled={busy || leaving}>
        Save automatic downloads
      </button>
    </form>
    <p>
      {auto.sent_today} of {auto.daily_cap} used in the last 24 hours. Mediarr looks
      every 15 minutes and asks your indexers about one title at most every 6 hours.
    </p>
  {/if}
  <p role="status">{status}</p>
  <div role="alert">
    {#if problem}
      <p class="warning">{problem}</p>
    {/if}
  </div>
</section>

<style>
  .tick {
    display: flex;
    align-items: center;
    gap: 0.5rem;
  }

  .tick input {
    width: auto;
    margin: 0;
  }

  fieldset {
    display: flex;
    flex-wrap: wrap;
    gap: 0 1rem;
    margin: 0.75rem 0;
    border: 1px solid var(--line);
    border-radius: 8px;
  }

  .warning {
    margin-top: 1rem;
    padding-left: 0.75rem;
    border-left: 4px solid var(--danger);
    color: var(--text);
  }
</style>
