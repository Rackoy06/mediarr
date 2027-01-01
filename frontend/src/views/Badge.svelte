<script lang="ts">
  import { words, type Standing } from "../api/library";

  interface Props {
    state: Standing;
    progress: number | null;
  }

  let { state, progress }: Props = $props();
</script>

<span class={state}>{words(state, progress)}</span>

<style>
  span {
    display: inline-block;
    padding: 0.05rem 0.5rem;
    border: 1px solid currentcolor;
    border-radius: 999px;
    font-size: 0.8rem;
    font-weight: 700;
    white-space: nowrap;
  }

  .have,
  .downloaded {
    color: var(--good);
  }

  .downloading,
  .partial {
    color: var(--accent);
  }

  .wanted,
  .unknown {
    color: var(--fair);
  }

  .unmonitored {
    color: var(--muted);
  }
</style>
