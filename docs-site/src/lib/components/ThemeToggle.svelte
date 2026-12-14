<script lang="ts">
  import { onMount } from "svelte";

  type Mode = "system" | "light" | "dark";

  const modes: Mode[] = ["system", "light", "dark"];
  const labels: Record<Mode, string> = { system: "System", light: "Light", dark: "Dark" };
  const KEY = "ferrite.theme";

  let mode = $state<Mode>("system");

  const isDark = (value: Mode): boolean =>
    value === "dark" ||
    (value === "system" && window.matchMedia("(prefers-color-scheme: dark)").matches);

  const paint = (value: Mode): void => {
    document.documentElement.classList.toggle("dark", isDark(value));
  };

  onMount(() => {
    try {
      const stored = localStorage.getItem(KEY);
      if (modes.includes(stored as Mode)) mode = stored as Mode;
    } catch (error) {
      // The browser may block storage; the default mode still works.
    }
    paint(mode);

    const media = window.matchMedia("(prefers-color-scheme: dark)");
    const onChange = (): void => {
      if (mode === "system") paint(mode);
    };
    media.addEventListener("change", onChange);
    return () => media.removeEventListener("change", onChange);
  });

  function next(): void {
    mode = modes[(modes.indexOf(mode) + 1) % modes.length];
    try {
      localStorage.setItem(KEY, mode);
    } catch (error) {
      // The choice still applies to this page.
    }
    paint(mode);
  }
</script>

<button
  id="theme-toggle"
  class="theme-toggle"
  type="button"
  data-mode={mode}
  title="Theme: {labels[mode]}"
  aria-label="Theme: {labels[mode]}. Click to change theme."
  onclick={next}
>
  <svg class="icon icon-system" viewBox="0 0 24 24" aria-hidden="true"
    ><rect width="20" height="14" x="2" y="3" rx="2" /><line x1="8" x2="16" y1="21" y2="21" /><line
      x1="12"
      x2="12"
      y1="17"
      y2="21"
    /></svg
  >
  <svg class="icon icon-light" viewBox="0 0 24 24" aria-hidden="true"
    ><circle cx="12" cy="12" r="4" /><path d="M12 2v2" /><path d="M12 20v2" /><path
      d="m4.93 4.93 1.41 1.41"
    /><path d="m17.66 17.66 1.41 1.41" /><path d="M2 12h2" /><path d="M20 12h2" /><path
      d="m6.34 17.66-1.41 1.41"
    /><path d="m19.07 4.93-1.41 1.41"
    /></svg
  >
  <svg class="icon icon-dark" viewBox="0 0 24 24" aria-hidden="true"
    ><path d="M12 3a6 6 0 0 0 9 9 9 9 0 1 1-9-9Z" /></svg
  >
  <span class="theme-label">{labels[mode]}</span>
</button>
