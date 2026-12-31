<script lang="ts">
  import { onDestroy, onMount } from "svelte";
  import { systemDetails, type System } from "../api/session";
  import DatabaseCheck from "./DatabaseCheck.svelte";

  interface Props {
    /** Sign-out is under way, and decides what is shown next. */
    leaving: boolean;
    onsignedout: (notice: string) => void;
  }

  let { leaving, onsignedout }: Props = $props();

  let system = $state<Extract<System, { kind: "loaded" }> | null>(null);
  let loading = $state(false);
  let failed = $state(false);

  /** Set once this view is left: answers still on their way no longer matter. */
  let gone = false;
  onDestroy(() => (gone = true));

  const unit = (count: number, name: string) =>
    `${count} ${name}${count === 1 ? "" : "s"}`;

  /** The two or three largest units; seconds only in the first minute. */
  function duration(seconds: number) {
    if (seconds < 60) return unit(seconds, "second");
    const days = Math.floor(seconds / 86_400);
    const hours = Math.floor(seconds / 3600) % 24;
    const minutes = Math.floor(seconds / 60) % 60;
    return [
      days > 0 && unit(days, "day"),
      (days > 0 || hours > 0) && unit(hours, "hour"),
      unit(minutes, "minute"),
    ]
      .filter(Boolean)
      .join(", ");
  }

  async function load() {
    if (loading || leaving) return;
    loading = true;
    failed = false;
    const found = await systemDetails();
    loading = false;
    if (gone || leaving) return;
    if (found.kind === "loaded") system = found;
    else if (found.kind === "ended")
      onsignedout("Your session has ended. Sign in again.");
    else {
      // An old reading must not pass for a current one.
      system = null;
      failed = true;
    }
  }

  onMount(() => void load());
</script>

<section aria-labelledby="system">
  <h3 id="system">System</h3>
  <div role="alert">
    {#if failed}
      <p>The system details could not be loaded.</p>
    {/if}
  </div>
  {#if system}
    <dl aria-busy={loading}>
      <dt>Version</dt>
      <dd>{system.version}</dd>
      <dt>Running for, at the last refresh</dt>
      <dd>{duration(system.uptimeSeconds)}</dd>
      <dt>Database schema at start</dt>
      <dd>{system.schemaVersion}</dd>
    </dl>
  {:else if loading}
    <p role="status">Loading the system details…</p>
  {/if}
  <button
    type="button"
    class="secondary"
    aria-disabled={loading || leaving}
    onclick={() => void load()}
  >
    Refresh system details
  </button>
  <DatabaseCheck {leaving} {onsignedout} />
</section>

<style>
  dl {
    margin: 0;
  }

  dt {
    margin-top: 0.5rem;
    font-weight: 600;
  }

  dd {
    margin: 0;
    color: var(--muted);
  }

  button {
    margin-top: 0.75rem;
  }
</style>
