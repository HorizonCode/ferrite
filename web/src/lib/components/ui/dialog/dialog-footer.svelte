<script lang="ts">
  import type { Snippet } from "svelte";

  let { class: className, children }: { class?: string; children?: Snippet } = $props();
</script>

<div
  class={[
    "flex flex-col-reverse gap-2 sm:flex-row sm:justify-end",
    className,
  ]
    .filter(Boolean)
    .join(" ")}
>
  {@render children?.()}
</div>
