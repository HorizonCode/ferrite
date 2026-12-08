<script lang="ts">
  import { Monitor, Moon, Sun } from "@lucide/svelte";

  import type { ThemeMode } from "$lib/theme";

  type Props = {
    mode: ThemeMode;
    onChange: (mode: ThemeMode) => void;
  };

  let { mode, onChange }: Props = $props();

  const order: ThemeMode[] = ["system", "light", "dark"];
  const labels: Record<ThemeMode, string> = {
    system: "System",
    light: "Light",
    dark: "Dark",
  };

  function cycleTheme() {
    const index = order.indexOf(mode);
    onChange(order[(index + 1) % order.length] ?? "system");
  }
</script>

<button
  class="quiet-button"
  type="button"
  title={`Theme: ${labels[mode]}`}
  aria-label={`Theme: ${labels[mode]}. Click to change theme.`}
  onclick={cycleTheme}
>
  {#if mode === "system"}
    <Monitor aria-hidden="true" />
  {:else if mode === "dark"}
    <Moon aria-hidden="true" />
  {:else}
    <Sun aria-hidden="true" />
  {/if}
  <span class="button-label">{labels[mode]}</span>
</button>
