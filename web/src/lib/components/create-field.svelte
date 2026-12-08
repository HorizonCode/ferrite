<script lang="ts">
  import type { Snippet } from "svelte";

  import Label from "$lib/components/ui/label/label.svelte";

  type Props = {
    label: string;
    hint?: string;
    class?: string;
    children?: Snippet;
  };

  let { label, hint, class: className, children }: Props = $props();
</script>

<div class={["create-field", className].filter(Boolean).join(" ")}>
  <Label class="create-label">{label}</Label>
  {@render children?.()}
  {#if hint}<p class="create-hint">{hint}</p>{/if}
</div>
