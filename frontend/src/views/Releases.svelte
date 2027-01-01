<script lang="ts">
  import { download } from "../api/downloads";
  import type { Release } from "../api/prowlarr";

  interface Props {
    releases: Release[];
    onsignedout: (notice: string) => void;
  }

  let { releases, onsignedout }: Props = $props();

  /** The release waiting to be confirmed. */
  let asking = $state<string | null>(null);
  /** What became of each one sent, or being sent. */
  let said = $state<Record<string, string>>({});

  async function send(id: string | null) {
    if (id === null) return;
    asking = null;
    said[id] = "Sending to qBittorrent…";
    const reply = await download(id);
    if (reply.kind === "ok") {
      said[id] =
        reply.value === "added"
          ? "Added to qBittorrent."
          : "qBittorrent already has it.";
    } else if (reply.kind === "ended") {
      onsignedout("Your session has ended. Sign in again.");
    } else {
      said[id] = reply.message;
    }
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

<ul aria-label="Releases">
  {#each releases as release, index (release.id ?? index)}
    <li>
      <span>{release.title}</span>
      <span class="details">{details(release)}</span>
      {#if release.id !== null}
        {#if said[release.id]}
          <span role="status">{said[release.id]}</span>
        {:else if asking === release.id}
          <div class="actions">
            <button type="button" onclick={() => void send(release.id)}>
              Confirm: send to qBittorrent
            </button>
            <button
              type="button"
              class="secondary"
              onclick={() => (asking = null)}
            >
              Cancel
            </button>
          </div>
        {:else}
          <div class="actions">
            <button
              type="button"
              class="secondary"
              aria-label={`Download ${release.title}`}
              onclick={() => (asking = release.id)}
            >
              Download
            </button>
          </div>
        {/if}
      {/if}
    </li>
  {/each}
</ul>

<style>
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

  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: 0 0.75rem;
  }

  .actions button {
    margin-top: 0.5rem;
  }
</style>
