<script lang="ts">
  import type { HTMLTextareaAttributes } from "svelte/elements";

  import { cn } from "$lib/utils";

  type Props = Omit<HTMLTextareaAttributes, "class" | "value"> & {
    class?: string;
    value?: string;
  };

  let { class: className, value = $bindable(""), ...rest }: Props = $props();
</script>

<textarea
  bind:value
  class={cn(
    "min-h-20 w-full resize-y rounded-md border border-[var(--line-strong)] bg-[var(--surface-raised)] px-3 py-2 font-mono text-xs text-[var(--ink)] outline-none transition-[border-color,box-shadow] placeholder:text-[var(--muted)] focus-visible:border-[var(--accent)] focus-visible:ring-2 focus-visible:ring-[var(--accent-soft)] disabled:opacity-50",
    className,
  )}
  {...rest}
></textarea>
