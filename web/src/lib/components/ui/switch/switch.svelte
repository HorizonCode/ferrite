<script lang="ts">
  import { Switch as SwitchPrimitive } from "bits-ui";

  import { cn } from "$lib/utils";

  type Props = SwitchPrimitive.RootProps & {
    class?: string;
  };

  let { class: className, checked = $bindable(false), ...rest }: Props = $props();
</script>

<SwitchPrimitive.Root
  bind:checked
  class={cn(
    "peer inline-flex h-5 w-9 shrink-0 cursor-pointer items-center rounded-full border border-transparent bg-[var(--line-strong)] transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--accent)] focus-visible:ring-offset-2 focus-visible:ring-offset-[var(--bg)] disabled:cursor-not-allowed disabled:opacity-50 data-[state=checked]:bg-[var(--accent)]",
    className,
  )}
  {...rest}
>
  <SwitchPrimitive.Thumb
    class="pointer-events-none block h-4 w-4 rounded-full bg-[var(--surface-raised)] shadow-sm transition-transform data-[state=checked]:translate-x-4 data-[state=unchecked]:translate-x-0"
  />
</SwitchPrimitive.Root>
