<script lang="ts">
  import type { HTMLAttributes } from "svelte/elements";
  import type { Snippet } from "svelte";

  import { cn } from "$lib/utils";

  type Variant = "default" | "secondary" | "outline" | "destructive";

  let {
    variant = "default",
    class: className,
    children,
    ...rest
  }: HTMLAttributes<HTMLSpanElement> & {
    variant?: Variant;
    children?: Snippet;
  } = $props();

  const variants: Record<Variant, string> = {
    default: "border-transparent bg-primary text-primary-foreground",
    secondary: "border-transparent bg-secondary text-secondary-foreground",
    outline: "border-border text-foreground",
    destructive: "border-transparent bg-destructive text-destructive-foreground",
  };
</script>

<span
  class={cn(
    "inline-flex items-center gap-1 rounded-md border px-2 py-0.5 text-xs font-medium whitespace-nowrap",
    variants[variant],
    className,
  )}
  {...rest}
>
  {@render children?.()}
</span>
