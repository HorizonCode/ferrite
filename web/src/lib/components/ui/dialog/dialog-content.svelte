<script lang="ts">
  import { Dialog as DialogPrimitive } from "bits-ui";
  import { X } from "@lucide/svelte";
  import type { ComponentProps } from "svelte";
  import type { Snippet } from "svelte";

  import { cn } from "$lib/utils";

  import DialogOverlay from "./dialog-overlay.svelte";
  import DialogPortal from "./dialog-portal.svelte";

  type Props = DialogPrimitive.ContentProps & {
    class?: string;
    children?: Snippet;
    showClose?: boolean;
    portalProps?: ComponentProps<typeof DialogPortal>;
  };

  let {
    class: className,
    children,
    showClose = true,
    portalProps,
    ...rest
  }: Props = $props();
</script>

<DialogPortal {...portalProps}>
  <DialogOverlay />
  <DialogPrimitive.Content
    class={cn(
      "fixed left-1/2 top-1/2 z-50 max-h-[calc(100dvh-2rem)] w-[calc(100vw-2rem)] max-w-4xl -translate-x-1/2 -translate-y-1/2 overflow-y-auto rounded-xl border border-[var(--line-strong)] bg-[var(--surface)] p-0 text-[var(--ink)] shadow-[0_30px_100px_rgb(0_0_0/30%)] outline-none",
      className,
    )}
    {...rest}
  >
    {@render children?.()}
    {#if showClose}
      <DialogPrimitive.Close
        class="absolute right-3 top-3 inline-flex h-8 w-8 items-center justify-center rounded-md text-[var(--muted)] transition-colors hover:bg-[var(--surface-muted)] hover:text-[var(--ink)] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--accent)]"
        aria-label="Close dialog"
      >
        <X class="h-4 w-4" />
      </DialogPrimitive.Close>
    {/if}
  </DialogPrimitive.Content>
</DialogPortal>
