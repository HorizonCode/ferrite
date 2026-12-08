<script lang="ts">
  import { Tabs as TabsPrimitive } from "bits-ui";
  import type { Snippet } from "svelte";

  import { cn } from "$lib/utils";

  let {
    class: className,
    children,
    ...rest
  }: TabsPrimitive.ListProps & { class?: string; children?: Snippet } = $props();
</script>

<TabsPrimitive.List
  class={cn(
    "inline-flex h-9 items-center justify-center gap-1 rounded-lg bg-[var(--surface-muted)] p-1 text-[var(--muted)]",
    className,
  )}
  {...rest}
>
  {@render children?.()}
</TabsPrimitive.List>
