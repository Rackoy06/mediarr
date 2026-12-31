<script lang="ts">
  import { onDestroy, onMount } from "svelte";
  import {
    cancelCheck,
    checkState,
    startCheck,
    type Check,
    type CheckReply,
  } from "../api/session";

  interface Props {
    /** Sign-out is under way, and decides what is shown next. */
    leaving: boolean;
    onsignedout: (notice: string) => void;
  }

  let { leaving, onsignedout }: Props = $props();

  /** Time between looks at a running check, and how many before asking the reader. */
  const POLL_MS = 1000;
  const MAX_POLLS = 60;

  let check = $state<Check | null>(null);
  let reading = $state(false);
  /** A start or cancel not yet answered. */
  let changing = $state(false);
  /** About the last start or cancel. */
  let notice = $state("");
  /** About reading the state. */
  let problem = $state("");

  const active = $derived(
    check?.state === "running" || check?.state === "stopping",
  );

  /** Set once this view is left: nothing more is asked or shown. */
  let gone = false;
  let timer: ReturnType<typeof setTimeout> | undefined;
  let polls = 0;
  /** Requests go one after another, so an older answer cannot replace a newer one. */
  let queue = Promise.resolve();
  let waiting = 0;

  onDestroy(() => {
    gone = true;
    clearTimeout(timer);
  });

  function enqueue(work: () => Promise<void>) {
    clearTimeout(timer);
    waiting += 1;
    queue = queue.then(async () => {
      // Nothing is sent once signing out or the view has begun to close.
      if (!gone && !leaving) await work();
      waiting -= 1;
      if (waiting === 0) schedule();
    });
  }

  /** One look later, and only while a check is known to be running. */
  function schedule() {
    clearTimeout(timer);
    if (gone || !(check?.state === "running" || check?.state === "stopping"))
      return;
    if (polls >= MAX_POLLS) {
      notice = "Still not finished. Refresh the check status to look again.";
      return;
    }
    timer = setTimeout(() => {
      // A sign-out that fails leaves this view open, so keep the place.
      if (leaving) return schedule();
      polls += 1;
      enqueue(read);
    }, POLL_MS);
  }

  /** Whether the answer is still wanted; an ended session is reported here. */
  function wanted(reply: CheckReply) {
    if (gone || leaving) return false;
    if (reply.kind !== "ended") return true;
    onsignedout("Your session has ended. Sign in again.");
    return false;
  }

  async function read() {
    reading = true;
    const reply = await checkState();
    reading = false;
    if (!wanted(reply)) return;
    if (reply.kind === "check") {
      check = reply.check;
      problem = "";
    } else {
      // An old state must not pass for the current one.
      check = null;
      problem = "The check status could not be loaded.";
    }
  }

  async function change(
    request: () => Promise<CheckReply>,
    conflict: string,
    lost: string,
  ) {
    const reply = await request();
    changing = false;
    if (!wanted(reply)) return;
    if (reply.kind === "check") {
      check = reply.check;
      problem = "";
      return;
    }
    notice =
      reply.kind === "conflict"
        ? conflict
        : reply.kind === "unavailable"
          ? "A check cannot be started now."
          : lost;
    // Ask what is really the case rather than guess.
    await read();
  }

  function refresh() {
    if (reading || changing || leaving) return;
    notice = "";
    polls = 0;
    enqueue(read);
  }

  function start() {
    if (changing || leaving || active) return;
    changing = true;
    notice = "";
    polls = 0;
    enqueue(() =>
      change(
        startCheck,
        "Another check was already running.",
        "Mediarr did not confirm that the check started.",
      ),
    );
  }

  function cancel() {
    const id = check?.id;
    if (changing || leaving || check?.state !== "running" || !id) return;
    changing = true;
    notice = "";
    enqueue(() =>
      change(
        () => cancelCheck(id),
        "That check was no longer running.",
        "Mediarr did not confirm the cancellation.",
      ),
    );
  }

  // A request dropped or held back by a sign-out that then failed.
  $effect(() => {
    if (!leaving) changing = false;
  });

  onMount(() => enqueue(read));
</script>

<h4 id="check">Database check</h4>
<p>Reads the database and changes nothing. It runs only when you ask.</p>

<div role="alert">
  {#if problem}
    <p>{problem}</p>
  {/if}
  {#if notice}
    <p>{notice}</p>
  {/if}
</div>

<div role="status">
  {#if !check}
    {#if reading}<p>Loading the check status…</p>{/if}
  {:else if check.state === "not_run"}
    <p>No check has run since Mediarr started.</p>
  {:else if check.state === "running"}
    <p>Checking the database…</p>
  {:else if check.state === "stopping"}
    <p>Stopping. The check has not ended yet.</p>
  {:else if check.outcome === "no_problems"}
    <p class="result">No problems found.</p>
    <p>
      This does not prove the database is sound: the disk is not tested, and
      some damage cannot be detected.
    </p>
  {:else if check.outcome === "problems_found"}
    <p class="result">
      {check.problem === "damaged"
        ? "The check found damage."
        : check.problem === "foreign_key"
          ? "Some records refer to records that are missing."
          : "The database is not laid out as this version expects."}
    </p>
    <p>
      Nothing was repaired. Stop Mediarr and run <code>mediarr inspect</code> before
      relying on the database.
    </p>
  {:else if check.outcome === "cancelled"}
    <p class="result">The check was cancelled.</p>
    <p>It says nothing about the database.</p>
  {:else if check.outcome === "timed_out"}
    <p class="result">The check took too long and was stopped.</p>
    <p>It says nothing about the database.</p>
  {:else}
    <p class="result">The database could not be checked.</p>
    <p>
      Try again, or stop Mediarr and run <code>mediarr inspect</code>.
    </p>
  {/if}
</div>
{#if check?.state === "finished"}
  <p>Result of the last check. A restart of Mediarr clears it.</p>
{/if}

<div class="actions">
  <button
    type="button"
    aria-disabled={changing || leaving || active}
    onclick={start}
  >
    Check database
  </button>
  <button
    type="button"
    class="secondary"
    aria-disabled={changing || leaving || check?.state !== "running"}
    onclick={cancel}
  >
    Cancel check
  </button>
  <button
    type="button"
    class="secondary"
    aria-disabled={reading || changing || leaving}
    onclick={refresh}
  >
    Refresh check status
  </button>
</div>

<style>
  h4 {
    margin: 1.5rem 0 0.25rem;
    font-size: 1rem;
  }

  .result {
    color: var(--text);
    font-weight: 600;
  }

  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: 0 1rem;
  }

  button {
    margin-top: 0.75rem;
  }
</style>
