<script lang="ts">
  import { Tabs as TabsPrimitive } from "bits-ui";
  import type { Snippet } from "svelte";

  import { cn } from "$lib/utils";

  let {
    class: className,
    children,
    ...rest
  }: TabsPrimitive.TriggerProps & { class?: string; children?: Snippet } = $props();
</script>

<TabsPrimitive.Trigger
  class={cn(
    "inline-flex items-center justify-center gap-2 whitespace-nowrap rounded-md px-3 py-1 text-[11px] font-semibold transition-colors hover:text-[var(--ink)] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--accent)] data-[state=active]:bg-[var(--surface-raised)] data-[state=active]:text-[var(--ink)] data-[state=active]:shadow-sm",
    className,
  )}
  {...rest}
>
  {@render children?.()}
</TabsPrimitive.Trigger>
