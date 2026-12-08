<script lang="ts">
  import type { Snippet } from "svelte";

  import * as Tooltip from "$lib/components/ui/tooltip/index";

  type Props = {
    label: string;
    tooltip: string;
    class?: string;
    disabled?: boolean;
    onclick?: (event: MouseEvent) => void;
    children?: Snippet;
  };

  let { label, tooltip, children, class: className, disabled, onclick }: Props = $props();
</script>

<Tooltip.Root>
  <Tooltip.Trigger
    type="button"
    aria-label={label}
    class={["icon-button", className].filter(Boolean).join(" ")}
    {disabled}
    {onclick}
  >
    {@render children?.()}
  </Tooltip.Trigger>
  <Tooltip.Content sideOffset={7}>{tooltip}</Tooltip.Content>
</Tooltip.Root>
