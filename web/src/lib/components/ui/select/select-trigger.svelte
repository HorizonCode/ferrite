<script lang="ts">
  import { Select as SelectPrimitive } from "bits-ui";
  import { ChevronDown } from "@lucide/svelte";
  import type { Snippet } from "svelte";

  import { cn } from "$lib/utils";

  let {
    class: className,
    children,
    ...rest
  }: SelectPrimitive.TriggerProps & { class?: string; children?: Snippet } = $props();
</script>

<SelectPrimitive.Trigger
  class={cn(
    "flex h-9 w-full items-center justify-between gap-2 rounded-md border border-[var(--line-strong)] bg-[var(--surface-raised)] px-3 text-left text-xs text-[var(--ink)] outline-none transition-[border-color,box-shadow] focus-visible:border-[var(--accent)] focus-visible:ring-2 focus-visible:ring-[var(--accent-soft)] disabled:opacity-50",
    className,
  )}
  {...rest}
>
  {@render children?.()}
  <ChevronDown class="h-3.5 w-3.5 shrink-0 text-[var(--muted)]" />
</SelectPrimitive.Trigger>
