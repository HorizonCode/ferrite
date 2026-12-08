<script lang="ts">
  import type { Snippet } from "svelte";

  let { class: className, children }: { class?: string; children?: Snippet } = $props();
</script>

<div class={["grid gap-1.5", className].filter(Boolean).join(" ")}>
  {@render children?.()}
</div>
