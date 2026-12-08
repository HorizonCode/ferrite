<script lang="ts">
  import { Collapsible as CollapsiblePrimitive } from "bits-ui";
  import type { Snippet } from "svelte";

  import { cn } from "$lib/utils";

  let {
    class: className,
    children,
    ...rest
  }: CollapsiblePrimitive.TriggerProps & { class?: string; children?: Snippet } = $props();
</script>

<CollapsiblePrimitive.Trigger
  class={cn(
    "flex w-full items-center justify-between gap-3 rounded-md px-1 py-2 text-left text-xs font-semibold text-[var(--ink)] transition-colors hover:text-[var(--accent)] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--accent)]",
    className,
  )}
  {...rest}
>
  {@render children?.()}
</CollapsiblePrimitive.Trigger>
