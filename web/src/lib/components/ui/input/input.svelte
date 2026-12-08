<script lang="ts">
  import type { HTMLInputAttributes } from "svelte/elements";

  import { cn } from "$lib/utils";

  type Props = Omit<HTMLInputAttributes, "class" | "value"> & {
    class?: string;
    value?: string;
  };

  let { class: className, value = $bindable(""), ...rest }: Props = $props();
</script>

<input
  bind:value
  class={cn(
    "h-9 w-full rounded-md border border-[var(--line-strong)] bg-[var(--surface-raised)] px-3 py-1 font-mono text-xs text-[var(--ink)] outline-none transition-[border-color,box-shadow] placeholder:text-[var(--muted)] focus-visible:border-[var(--accent)] focus-visible:ring-2 focus-visible:ring-[var(--accent-soft)] disabled:opacity-50",
    className,
  )}
  {...rest}
/>
