<script lang="ts">
  import type { Release } from "../api/prowlarr";

  interface Props {
    releases: Release[];
  }

  let { releases }: Props = $props();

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
  {#each releases as release, index (index)}
    <li>
      <span>{release.title}</span>
      <span class="details">{details(release)}</span>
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
</style>
