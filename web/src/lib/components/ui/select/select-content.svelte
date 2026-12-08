<script lang="ts">
  import { Select as SelectPrimitive } from "bits-ui";
  import type { Snippet } from "svelte";

  import { cn } from "$lib/utils";

  let {
    class: className,
    children,
    sideOffset = 5,
    ...rest
  }: SelectPrimitive.ContentProps & { class?: string; children?: Snippet } = $props();
</script>

<SelectPrimitive.Portal>
  <SelectPrimitive.Content
    {sideOffset}
    class={cn(
      "z-[60] max-h-72 min-w-[var(--bits-select-trigger-width)] overflow-hidden rounded-md border border-[var(--line-strong)] bg-[var(--surface-raised)] p-1 text-[var(--ink)] shadow-[0_18px_50px_rgb(0_0_0/24%)]",
      className,
    )}
    {...rest}
  >
    <SelectPrimitive.Viewport>
      {@render children?.()}
    </SelectPrimitive.Viewport>
  </SelectPrimitive.Content>
</SelectPrimitive.Portal>
