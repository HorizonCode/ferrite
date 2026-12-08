<script lang="ts">
  import { Dialog as DialogPrimitive } from "bits-ui";
  import type { Snippet } from "svelte";

  import { cn } from "$lib/utils";

  let {
    class: className,
    children,
    ...rest
  }: DialogPrimitive.DescriptionProps & { class?: string; children?: Snippet } = $props();
</script>

<DialogPrimitive.Description
  class={cn("m-0 text-xs leading-5 text-[var(--muted)]", className)}
  {...rest}
>
  {@render children?.()}
</DialogPrimitive.Description>
