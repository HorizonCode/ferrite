<script lang="ts">
  import { Tabs as TabsPrimitive } from "bits-ui";
  import type { Snippet } from "svelte";

  import { cn } from "$lib/utils";

  let {
    class: className,
    children,
    ...rest
  }: TabsPrimitive.ContentProps & { class?: string; children?: Snippet } = $props();
</script>

<TabsPrimitive.Content class={cn("mt-5 outline-none", className)} {...rest}>
  {@render children?.()}
</TabsPrimitive.Content>
