<script lang="ts">
  import { onMount } from "svelte";
  import { isHealthy } from "../api/health";

  type Status = "checking" | "running" | "unreachable";

  const messages: Record<Status, { title: string; detail: string }> = {
    checking: {
      title: "Checking the server…",
      detail: "This usually takes a moment.",
    },
    running: {
      title: "Mediarr is running",
      detail:
        "This early build only reports server status. Libraries and setup are not available yet.",
    },
    unreachable: {
      title: "Can’t reach Mediarr",
      detail:
        "Make sure the server is running and that this device can connect to it, then check again.",
    },
  };

  let status = $state<Status>("checking");
  const message = $derived(messages[status]);

  async function check() {
    status = "checking";
    status = (await isHealthy()) ? "running" : "unreachable";
  }

  function checkAgain() {
    if (status !== "checking") void check();
  }

  onMount(() => void check());
</script>

<div class="status {status}" role="status">
  <p class="title">{message.title}</p>
  <p>{message.detail}</p>
</div>
<!-- aria-disabled keeps keyboard focus on the button while a check runs. -->
<button
  type="button"
  aria-disabled={status === "checking"}
  onclick={checkAgain}
>
  Check again
</button>

<style>
  .status {
    padding-left: 1.25rem;
    border-left: 4px solid var(--muted);
  }

  .running {
    border-color: var(--accent);
  }

  .unreachable {
    border-color: var(--danger);
  }

  .title {
    margin-bottom: 0.5rem;
    font-size: 1.75rem;
    font-weight: 650;
    line-height: 1.2;
    color: var(--text);
  }
</style>
