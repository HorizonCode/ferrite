<script lang="ts">
  import type { HTMLLabelAttributes } from "svelte/elements";
  import type { Snippet } from "svelte";

  import { cn } from "$lib/utils";

  type Props = HTMLLabelAttributes & {
    class?: string;
    children?: Snippet;
  };

  let { class: className, children, ...rest }: Props = $props();
</script>

<label
  class={cn("text-[11px] font-semibold text-[var(--ink-soft)]", className)}
  {...rest}
>
  {@render children?.()}
</label>
