<script lang="ts">
  import { Collapsible as CollapsiblePrimitive } from "bits-ui";
  import type { Snippet } from "svelte";

  import { cn } from "$lib/utils";

  let {
    class: className,
    children,
    ...rest
  }: CollapsiblePrimitive.ContentProps & { class?: string; children?: Snippet } = $props();
</script>

<CollapsiblePrimitive.Content class={cn("pt-2", className)} {...rest}>
  {@render children?.()}
</CollapsiblePrimitive.Content>
