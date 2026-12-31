<script lang="ts">
  import { onDestroy, onMount } from "svelte";
  import { setupOverview, type Setup, type SetupModule } from "../api/session";

  interface Props {
    /** Sign-out is under way, and decides what is shown next. */
    leaving: boolean;
    onsignedout: (notice: string) => void;
    onloaded: (modules: SetupModule[]) => void;
  }

  let { leaving, onsignedout, onloaded }: Props = $props();

  let setup = $state<Extract<Setup, { kind: "loaded" }> | null>(null);
  let loading = $state(false);
  let failed = $state(false);

  /** Set once this view is left: answers still on their way no longer matter. */
  let gone = false;
  onDestroy(() => (gone = true));

  const enabled = $derived(setup?.modules.filter((module) => module.enabled));
  const available = $derived(
    setup?.modules.filter((module) => module.available).length,
  );

  async function load() {
    if (loading || leaving) return;
    loading = true;
    failed = false;
    const found = await setupOverview();
    loading = false;
    if (gone || leaving) return;
    if (found.kind === "loaded") {
      setup = found;
      onloaded(found.modules);
    } else if (found.kind === "ended")
      onsignedout("Your session has ended. Sign in again.");
    else failed = true;
  }

  onMount(() => void load());
</script>

<section aria-labelledby="setup">
  <h3 id="setup">Setup</h3>
  {#if setup}
    <dl>
      <dt>Settings</dt>
      <dd>
        {setup.source === "file"
          ? "Read from settings.json when Mediarr started."
          : "Defaults: there was no settings.json when Mediarr started."}
      </dd>
      <dt>Enabled modules</dt>
      <dd>
        {enabled?.length
          ? enabled.map((module) => module.name).join(", ")
          : "None."}
      </dd>
      <dt>Available modules</dt>
      <dd>
        {available
          ? setup.modules.some((module) => module.status === "test_fixture")
            ? "Only a test fixture for Indexers. It is not indexer support."
            : `${available} of ${setup.modules.length}.`
          : "None yet. A planned module cannot be enabled."}
      </dd>
      <dt>Account</dt>
      <dd>
        An administrator exists. Sign-in works on this computer only, for
        development.
      </dd>
    </dl>
    <p>
      To change settings, edit settings.json in Mediarr’s configuration folder,
      check it with <code>mediarr config check</code>, then restart Mediarr.
    </p>
  {:else if loading}
    <p role="status">Loading the setup…</p>
  {:else}
    <div role="alert">
      {#if failed}
        <p>The setup could not be loaded.</p>
      {/if}
    </div>
    <button
      type="button"
      class="secondary"
      aria-disabled={leaving}
      onclick={() => void load()}
    >
      Load setup
    </button>
  {/if}
</section>

<style>
  dl {
    margin: 0 0 0.75rem;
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
