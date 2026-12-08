<script lang="ts">
  import { Dialog as DialogPrimitive } from "bits-ui";
  import type { Snippet } from "svelte";

  let {
    class: className,
    children,
    ...rest
  }: DialogPrimitive.TitleProps & { class?: string; children?: Snippet } = $props();
</script>

<DialogPrimitive.Title
  class={["m-0 text-lg font-semibold tracking-[-0.03em] text-[var(--ink)]", className]
    .filter(Boolean)
    .join(" ")}
  {...rest}
>
  {@render children?.()}
</DialogPrimitive.Title>
