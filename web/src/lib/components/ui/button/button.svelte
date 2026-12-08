<script lang="ts">
  import type { HTMLButtonAttributes } from "svelte/elements";
  import type { Snippet } from "svelte";

  import { cn } from "$lib/utils";

  type Variant = "default" | "secondary" | "outline" | "ghost" | "destructive";
  type Size = "default" | "sm" | "icon";

  type Props = HTMLButtonAttributes & {
    variant?: Variant;
    size?: Size;
    class?: string;
    children?: Snippet;
  };

  let {
    variant = "default",
    size = "default",
    class: className,
    children,
    type = "button",
    ...rest
  }: Props = $props();

  const variants: Record<Variant, string> = {
    default:
      "bg-[var(--accent)] text-[var(--on-accent)] shadow-sm hover:bg-[var(--accent-hover)]",
    secondary:
      "bg-[var(--surface-muted)] text-[var(--ink)] hover:bg-[var(--surface-raised)]",
    outline:
      "border border-[var(--line-strong)] bg-transparent text-[var(--ink)] hover:bg-[var(--surface-muted)]",
    ghost: "bg-transparent text-[var(--muted)] hover:bg-[var(--surface-muted)] hover:text-[var(--ink)]",
    destructive: "bg-[var(--red-soft)] text-[var(--red)] hover:bg-[var(--red)] hover:text-white",
  };

  const sizes: Record<Size, string> = {
    default: "h-9 px-3.5 text-xs",
    sm: "h-8 px-2.5 text-[11px]",
    icon: "h-9 w-9 p-0",
  };
</script>

<button
  {type}
  class={cn(
    "inline-flex items-center justify-center gap-2 rounded-md font-semibold transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--accent)] focus-visible:ring-offset-2 focus-visible:ring-offset-[var(--bg)] disabled:pointer-events-none disabled:opacity-45",
    variants[variant],
    sizes[size],
    className,
  )}
  {...rest}
>
  {@render children?.()}
</button>
