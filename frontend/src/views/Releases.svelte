<script lang="ts">
  import { download, type Sort } from "../api/downloads";
  import type { Release } from "../api/prowlarr";

  interface Props {
    releases: Release[];
    /** What the reader was looking at, which picks the category. */
    kind?: Sort;
    onsignedout: (notice: string) => void;
  }

  let { releases, kind, onsignedout }: Props = $props();

  /** The release waiting to be confirmed. */
  let asking = $state<string | null>(null);
  /** What became of each one sent, or being sent. */
  let said = $state<Record<string, string>>({});

  async function send(id: string | null) {
    if (id === null) return;
    asking = null;
    said[id] = "Sending to qBittorrent…";
    const reply = await download(id, kind);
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

  /** What the release's name says of the picture; indexers give no such field. */
  function quality(title: string): string {
    return [
      /\b(2160p|1080p|720p|480p)\b/i.exec(title)?.[1]?.toLowerCase(),
      /\b(remux|blu-?ray|web-?dl|webrip|hdtv|dvdrip|telesync|cam)\b/i.exec(
        title,
      )?.[1],
    ]
      .filter(Boolean)
      .join(" ");
  }

  type Column = "size" | "seeders" | "leechers" | "age_days";
  const COLUMNS: [Column, string][] = [
    ["size", "Size"],
    ["seeders", "Seeds"],
    ["leechers", "Peers"],
    ["age_days", "Age"],
  ];
  /** `null` keeps the server's order, which is best seeded first. */
  let order = $state<{ by: Column; down: boolean } | null>(null);

  const sorted = $derived.by(() => {
    if (!order) return releases;
    const { by, down } = order;
    // The unknown go last whichever way it is sorted.
    const number = (release: Release) =>
      release[by] === null ? (down ? -1 : Infinity) : Number(release[by]);
    return [...releases].sort((a, b) =>
      down ? number(b) - number(a) : number(a) - number(b),
    );
  });

  function sortBy(by: Column) {
    // Smallest and newest first are what is usually wanted; most seeds and peers.
    const first = by === "seeders" || by === "leechers";
    order = { by, down: order?.by === by ? !order.down : first };
  }

  const age = (days: number) => (days === 1 ? "1 day" : `${days} days`);

  /** A rough sign of how quickly it should come down. */
  const health = (seeds: number) =>
    seeds === 0 ? "poor" : seeds < 20 ? "fair" : "good";
</script>

<table aria-label="Releases">
  <thead>
    <tr>
      <th scope="col">Release</th>
      {#each COLUMNS as [column, heading] (column)}
        <th
          scope="col"
          aria-sort={order?.by === column
            ? order.down
              ? "descending"
              : "ascending"
            : undefined}
        >
          <button type="button" class="sort" onclick={() => sortBy(column)}>
            {heading}{order?.by === column ? (order.down ? " ▼" : " ▲") : ""}
          </button>
        </th>
      {/each}
      <th scope="col"><span class="hidden">Download</span></th>
    </tr>
  </thead>
  <tbody>
    {#each sorted as release, index (release.id ?? index)}
      <tr>
        <td class="release">
          <span class="title">{release.title}</span>
          <span class="details">
            {#if quality(release.title)}
              <span class="badge">{quality(release.title)}</span>
            {/if}
            {release.indexer}
          </span>
        </td>
        <td data-label="Size">
          {release.size === null ? "–" : size(release.size)}
        </td>
        <td data-label="Seeds">
          {#if release.seeders === null}
            –
          {:else}
            <span class={health(release.seeders)}>{release.seeders}</span>
          {/if}
        </td>
        <td data-label="Peers">{release.leechers ?? "–"}</td>
        <td data-label="Age">
          {release.age_days === null ? "–" : age(release.age_days)}
        </td>
        <td class="get">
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
              <button
                type="button"
                class="secondary"
                aria-label={`Download ${release.title}`}
                onclick={() => (asking = release.id)}
              >
                Download
              </button>
            {/if}
          {/if}
        </td>
      </tr>
    {/each}
  </tbody>
</table>

<style>
  table {
    width: 100%;
    margin: 0.75rem 0;
    border-collapse: collapse;
    font-size: 0.9rem;
  }

  th,
  td {
    padding: 0.5rem;
    border-bottom: 1px solid var(--line);
    text-align: left;
    vertical-align: top;
  }

  td:not(.release, .get) {
    white-space: nowrap;
  }

  button {
    min-height: 2.25rem;
    margin: 0;
    padding: 0 0.75rem;
  }

  .sort {
    padding: 0;
    background: none;
    color: var(--text);
    white-space: nowrap;
  }

  .release {
    width: 100%;
    overflow-wrap: anywhere;
  }

  .title {
    display: block;
  }

  .details {
    display: block;
    color: var(--muted);
    font-size: 0.85rem;
  }

  .badge {
    display: inline-block;
    margin-right: 0.4rem;
    padding: 0 0.4rem;
    border: 1px solid var(--accent);
    border-radius: 4px;
    color: var(--accent);
  }

  .good,
  .fair,
  .poor {
    font-weight: 700;
  }

  .good {
    color: var(--good);
  }

  .fair {
    color: var(--fair);
  }

  .poor {
    color: var(--danger);
  }

  .actions {
    display: flex;
    flex-direction: column;
    gap: 0.4rem;
  }

  .hidden {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
  }

  /* On a phone each release is a block, with its figures named. */
  @media (max-width: 46rem) {
    table,
    tbody,
    tr {
      display: block;
    }

    thead {
      display: flex;
    }

    thead tr {
      display: flex;
      flex-wrap: wrap;
      gap: 0 0.25rem;
    }

    thead th:first-child,
    thead th:last-child {
      display: none;
    }

    tr {
      padding: 0.5rem 0;
      border-bottom: 1px solid var(--line);
    }

    td {
      display: inline-block;
      padding: 0.15rem 0.75rem 0.15rem 0;
      border: 0;
    }

    td[data-label]::before {
      content: attr(data-label) " ";
      color: var(--muted);
    }

    .release,
    .get {
      display: block;
    }
  }
</style>
