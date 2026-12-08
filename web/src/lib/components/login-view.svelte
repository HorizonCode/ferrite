<script lang="ts">
  import { ArrowRight, KeyRound, LoaderCircle } from "@lucide/svelte";

  import ThemePicker from "$lib/components/theme-picker.svelte";
  import type { ThemeMode } from "$lib/theme";

  type Props = {
    themeMode: ThemeMode;
    tokenDraft: string;
    busy: boolean;
    checking: boolean;
    error: string;
    onThemeChange: (mode: ThemeMode) => void;
    onSubmit: () => void;
  };

  let {
    themeMode,
    tokenDraft = $bindable(""),
    busy,
    checking,
    error,
    onThemeChange,
    onSubmit,
  }: Props = $props();

  let inputElement: HTMLInputElement | undefined = $state();

  $effect(() => {
    if (inputElement && !busy && !checking) inputElement.focus();
  });
</script>

<div class="login-shell">
  <div class="login-page">
    <header class="login-top">
      <div class="login-brand">
        <img class="login-logo logo-light" src="/ferrite-logo-light.svg" alt="Ferrite" />
        <img
          class="login-logo logo-dark"
          src="/ferrite-logo-dark.svg"
          alt=""
          aria-hidden="true"
        />
        <span class="login-brand-sub">Runtime console</span>
      </div>

      <ThemePicker mode={themeMode} onChange={onThemeChange} />
    </header>

    <main class="login-card">
      <p class="login-kicker">
        <span class="signal-dot"></span>
        Restricted console
      </p>
      <h1>Enter access token</h1>
      <p class="login-copy">
        This dashboard is protected by the Ferrite web token. Unlock it to see runtime telemetry
        and manage processes.
      </p>

      <form
        class="login-form"
        onsubmit={(event) => {
          event.preventDefault();
          onSubmit();
        }}
      >
        <label class="login-field" for="login-token">
          <span>Web token</span>
          <span class="login-field-hint">Bearer credential</span>
        </label>

        <div class="login-input-shell">
          <KeyRound aria-hidden="true" />
          <input
            id="login-token"
            bind:this={inputElement}
            bind:value={tokenDraft}
            class="login-input"
            type="password"
            placeholder="Paste the token from fe web"
            autocomplete="off"
            autocapitalize="off"
            spellcheck="false"
            aria-invalid={error ? "true" : undefined}
            aria-describedby="login-help"
            disabled={busy || checking}
          />
        </div>

        <button class="solid-button login-submit" type="submit" disabled={busy || checking}>
          {#if busy || checking}
            <LoaderCircle class="spin" />
          {:else}
            <ArrowRight />
          {/if}
          <span>{checking ? "Checking saved token…" : busy ? "Verifying…" : "Unlock console"}</span>
        </button>
      </form>

      {#if error}
        <p class="login-error" role="alert">{error}</p>
      {:else if checking}
        <p class="login-status" role="status">Validating the token saved in this browser…</p>
      {/if}

      <div class="login-help" id="login-help">
        <p>
          Run <code>fe web</code> in a terminal and copy the token it prints. The same token
          protects the dashboard API and log streams.
        </p>
        <p class="login-note">Stored only in this browser. Clear it from the console header.</p>
      </div>
    </main>

    <footer class="login-foot">
      <span>Ferrite runtime ledger</span>
      <span>Token required</span>
    </footer>
  </div>
</div>
