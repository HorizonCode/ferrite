<script lang="ts">
  import { Dialog as DialogPrimitive } from "bits-ui";

  import { cn } from "$lib/utils";

  let { class: className, ...rest }: DialogPrimitive.OverlayProps = $props();
</script>

<DialogPrimitive.Overlay
  class={cn("fixed inset-0 z-40 bg-black/55 backdrop-blur-[2px]", className)}
  {...rest}
/>
