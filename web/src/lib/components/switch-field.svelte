<script lang="ts">
  import Switch from "$lib/components/ui/switch/switch.svelte";

  type Props = {
    label: string;
    hint?: string;
    checked: boolean;
  };

  let { label, hint, checked = $bindable(false) }: Props = $props();
</script>

<div class="switch-field">
  <div class="switch-copy">
    <p class="switch-label">{label}</p>
    {#if hint}<p class="switch-hint">{hint}</p>{/if}
  </div>
  <Switch aria-label={label} bind:checked />
</div>
