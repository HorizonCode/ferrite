<script lang="ts">
  import { KeyRound, RefreshCw, SlidersHorizontal } from "@lucide/svelte";

  import { formatClock } from "$lib/format";
  import ThemePicker from "$lib/components/theme-picker.svelte";
  import type { ThemeMode } from "$lib/theme";

  type Props = {
    themeMode: ThemeMode;
    streamLive: boolean;
    connected: boolean;
    lastSync: Date | null;
    showToken: boolean;
    tokenDraft: string;
    refreshing: boolean;
    onThemeChange: (mode: ThemeMode) => void;
    onRefresh: () => void;
    onApplyToken: () => void;
    onOpenSettings: () => void;
  };

  let {
    themeMode,
    streamLive,
    connected,
    lastSync,
    showToken = $bindable(false),
    tokenDraft = $bindable(""),
    refreshing,
    onThemeChange,
    onRefresh,
    onApplyToken,
    onOpenSettings,
  }: Props = $props();
</script>

<header class="masthead">
  <div class="masthead-inner">
    <a class="brand" href="/" aria-label="Ferrite runtime ledger">
      <img class="brand-logo logo-light" src="/ferrite-logo-light.svg" alt="Ferrite" />
      <img class="brand-logo logo-dark" src="/ferrite-logo-dark.svg" alt="" aria-hidden="true" />
      <img
        class="brand-mark brand-mark-light"
        src="/ferrite-icon-light.svg"
        alt=""
        aria-hidden="true"
      />
      <img
        class="brand-mark brand-mark-dark"
        src="/ferrite-icon-dark.svg"
        alt=""
        aria-hidden="true"
      />
      <span class="brand-rule" aria-hidden="true"></span>
      <span class="brand-sub">runtime ledger</span>
    </a>

    <div class="masthead-meta">
      <div class="connection" aria-live="polite">
        <span
          class="signal-dot"
          class:is-live={streamLive}
          class:is-reconnecting={!streamLive && connected}
        ></span>
        <span class="connection-label">
          {streamLive ? "Live" : connected ? "Reconnecting" : "Offline"}
        </span>
        <span class="connection-sync">
          {lastSync ? `Synced ${formatClock(lastSync)}` : "Awaiting sync"}
        </span>
      </div>

      <div class="masthead-actions">
        <ThemePicker mode={themeMode} onChange={onThemeChange} />
        <button
          class="quiet-button"
          type="button"
          aria-label="Settings"
          title="Settings"
          onclick={onOpenSettings}
        >
          <SlidersHorizontal />
          <span class="button-label">Settings</span>
        </button>
        <button
          class="quiet-button"
          type="button"
          aria-label="Web token"
          title="Web token"
          aria-expanded={showToken}
          onclick={() => (showToken = !showToken)}
        >
          <KeyRound />
          <span class="button-label">Token</span>
        </button>
        <button
          class="quiet-button"
          type="button"
          aria-label="Refresh processes"
          title="Refresh processes"
          onclick={onRefresh}
          disabled={refreshing}
        >
          <RefreshCw class={refreshing ? "spin" : ""} />
          <span class="button-label">Refresh</span>
        </button>
      </div>
    </div>
  </div>

  {#if showToken}
    <form
      class="token-bar"
      onsubmit={(event) => {
        event.preventDefault();
        onApplyToken();
      }}
    >
      <div class="token-inner">
        <label class="field-label" for="token-input">API token</label>
        <input
          id="token-input"
          class="text-input"
          bind:value={tokenDraft}
          type="password"
          placeholder="Paste the token from fe web"
          autocomplete="off"
        />
        <button class="solid-button" type="submit">Apply</button>
        <button class="text-button" type="button" onclick={() => (showToken = false)}>
          Cancel
        </button>
        <p class="token-note">
          Required by the daemon. Run <code>fe web</code> in a terminal to print the URL and token.
          The token is kept in this browser only.
        </p>
      </div>
    </form>
  {/if}
</header>
