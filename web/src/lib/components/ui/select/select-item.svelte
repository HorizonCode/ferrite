<script lang="ts">
  import { Select as SelectPrimitive } from "bits-ui";
  import type { Snippet } from "svelte";

  import { cn } from "$lib/utils";

  let {
    class: className,
    children,
    ...rest
  }: SelectPrimitive.ItemProps & { class?: string; children?: Snippet } = $props();
</script>

<SelectPrimitive.Item
  class={cn(
    "relative flex cursor-default select-none items-center rounded-sm px-2.5 py-2 text-xs text-[var(--ink)] outline-none data-[highlighted]:bg-[var(--accent-soft)] data-[highlighted]:text-[var(--accent)]",
    className,
  )}
  {...rest}
>
  {@render children?.()}
</SelectPrimitive.Item>
