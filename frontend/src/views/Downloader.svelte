<script lang="ts">
  import { onDestroy, onMount } from "svelte";
  import {
    connectDownloader,
    downloader,
    forgetDownloader,
    saveCategories,
    type Downloader,
    type Reply,
  } from "../api/downloads";

  interface Props {
    /** Sign-out is under way, and decides what is shown next. */
    leaving: boolean;
    onsignedout: (notice: string) => void;
  }

  let { leaving, onsignedout }: Props = $props();

  /** `undefined` until the server has said. */
  let current = $state<Downloader | undefined>(undefined);
  let url = $state("");
  let username = $state("");
  let password = $state("");
  const categories = $state({ films: "", shows: "", anime: "" });
  const FIELDS = [
    ["films", "Films category (optional)"],
    ["shows", "TV category (optional)"],
    ["anime", "Anime category (optional)"],
  ] as const;
  let status = $state("");
  let problem = $state("");
  let busy = $state(false);

  let gone = false;
  onDestroy(() => (gone = true));

  function take(reply: Reply<Downloader>): boolean {
    if (gone || leaving) return false;
    if (reply.kind === "ok") {
      current = reply.value;
      categories.films = current.films;
      categories.shows = current.shows;
      categories.anime = current.anime;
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
    take(await downloader());
  });

  async function connect(event: SubmitEvent) {
    // The browser must never send the form itself.
    event.preventDefault();
    if (busy || leaving) return;
    busy = true;
    problem = "";
    status = "Asking qBittorrent…";
    const done = take(
      await connectDownloader(url, username, password, { ...categories }),
    );
    busy = false;
    status = done ? "qBittorrent is connected. Search again to download." : "";
    if (done) password = "";
  }

  async function recategorise(event: SubmitEvent) {
    event.preventDefault();
    if (busy || leaving) return;
    busy = true;
    problem = "";
    status = "Asking qBittorrent…";
    const done = take(await saveCategories({ ...categories }));
    busy = false;
    status = done ? "Categories saved. Search again to download." : "";
  }

  async function forget() {
    if (busy || leaving) return;
    busy = true;
    problem = "";
    const done = take(await forgetDownloader());
    busy = false;
    status = done ? "qBittorrent is disconnected." : "";
  }
</script>

{#snippet fields()}
  {#each FIELDS as [key, label] (key)}
    <label for={`qbit-${key}`}>{label}</label>
    <input
      id={`qbit-${key}`}
      type="text"
      autocomplete="off"
      readonly={busy}
      bind:value={categories[key]}
    />
  {/each}
  <p>A category must already exist in qBittorrent.</p>
{/snippet}

<section aria-labelledby="downloader">
  <h3 id="downloader">qBittorrent</h3>

  {#if current && current.url === null}
    <p>
      Connect your qBittorrent to get a Download button beside torrent results.
      Use its address and the user name and password of its Web UI.
    </p>
    <p class="warning">
      The password is not encrypted on your network, either on its way to
      Mediarr or from Mediarr to an http address.
    </p>
    <!-- The fields have no names, so a submitted form would carry nothing. -->
    <form method="post" onsubmit={(event) => void connect(event)}>
      <label for="qbit-url">qBittorrent address</label>
      <input
        id="qbit-url"
        type="url"
        autocomplete="off"
        spellcheck="false"
        placeholder="http://192.168.1.10:8080"
        required
        readonly={busy}
        bind:value={url}
      />
      <label for="qbit-user">User name</label>
      <input
        id="qbit-user"
        type="text"
        autocomplete="off"
        required
        readonly={busy}
        bind:value={username}
      />
      <label for="qbit-password">Password</label>
      <input
        id="qbit-password"
        type="password"
        autocomplete="off"
        required
        readonly={busy}
        bind:value={password}
      />
      {@render fields()}
      <button type="submit" aria-disabled={busy || leaving}>
        Connect qBittorrent
      </button>
    </form>
  {:else if current}
    <p>Connected to {current.url}.</p>
    <form method="post" onsubmit={(event) => void recategorise(event)}>
      {@render fields()}
      <button type="submit" aria-disabled={busy || leaving}>
        Save categories
      </button>
    </form>
    <button type="button" class="secondary" onclick={() => void forget()}>
      Disconnect qBittorrent
    </button>
  {/if}

  <p role="status">{status}</p>
  <div role="alert">
    {#if problem}
      <p class="problem">{problem}</p>
    {/if}
  </div>
</section>

<style>
  .warning,
  .problem {
    margin-top: 1rem;
    padding-left: 0.75rem;
    border-left: 4px solid var(--danger);
    color: var(--text);
  }
</style>
