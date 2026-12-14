<script lang="ts">
  import { onMount } from "svelte";
  import { X } from "@lucide/svelte";

  import * as Tooltip from "$lib/components/ui/tooltip/index";
  import CreateProcessDialog from "$lib/components/create-process-dialog.svelte";
  import LoginView from "$lib/components/login-view.svelte";
  import LogDialog from "$lib/components/log-dialog.svelte";
  import Masthead from "$lib/components/masthead.svelte";
  import Overview from "$lib/components/overview.svelte";
  import ProcessActionDialog from "$lib/components/process-action-dialog.svelte";
  import ProcessDetail from "$lib/components/process-detail.svelte";
  import ProcessPanel from "$lib/components/process-panel.svelte";
  import SettingsDialog from "$lib/components/settings-dialog.svelte";
  import SetupDialog from "$lib/components/setup-dialog.svelte";
  import {
    api,
    ApiError,
    getToken,
    saveToken,
    type Action,
    type ProcessRecord,
    type SetupStatus,
  } from "$lib/api";
  import { isRunning } from "$lib/format";
  import { applyDocumentTheme, initialThemeMode, type ThemeMode } from "$lib/theme";

  type AuthState = "checking" | "signed-out" | "signed-in";

  const TOKEN_REJECTED = "Your web token was rejected. Run `fe web` to print the current token.";
  const TOKEN_REQUIRED = "Enter the token printed by `fe web` to open the console.";

  function processIdFromPath(pathname: string): number | null {
    const match = pathname.match(/^\/process\/(\d+)\/?$/);
    return match ? Number(match[1]) : null;
  }

  /// The app list. Module processes belong to their app, which shows them in
  /// its own card, so they are not apps of their own here. They are kept apart
  /// as the modules installed on this host.
  async function loadRecords(): Promise<ProcessRecord[]> {
    const all = await api.list();
    installedModules = all.filter((record) => record.module);
    return all.filter((record) => !record.module);
  }

  let records = $state<ProcessRecord[]>([]);
  let installedModules = $state<ProcessRecord[]>([]);
  let error = $state("");
  let loading = $state(true);
  let refreshing = $state(false);
  let connected = $state(false);
  let streamLive = $state(false);
  let selected = $state<number | null>(null);
  let detailId = $state<number | null>(
    typeof window === "undefined" ? null : processIdFromPath(window.location.pathname),
  );
  let busy = $state<Record<number, string>>({});
  let namespaceBusy = $state<Record<string, string>>({});
  let actionTarget = $state<{ id: number; action: "restart" | "reload" } | null>(null);
  let showToken = $state(false);
  let tokenDraft = $state(getToken());
  let tokenVersion = $state(0);
  let showCreate = $state(false);
  let setupStatus = $state<SetupStatus | null>(null);
  let showSetup = $state(false);
  let showSettings = $state(false);
  let themeMode = $state<ThemeMode>(initialThemeMode());
  let lastSync = $state<Date | null>(null);
  let authState = $state<AuthState>(getToken() ? "checking" : "signed-out");
  let authError = $state("");
  let authBusy = $state(false);
  let eventSource: EventSource | null = null;
  let refreshTimer: number | null = null;
  let pollTimer: number | null = null;

  const selectedRecord = $derived(records.find((record) => record.id === selected) ?? null);
  const online = $derived(records.filter((record) => record.status === "online").length);
  const detailRecord = $derived(
    detailId === null ? null : (records.find((record) => record.id === detailId) ?? null),
  );
  const actionRecord = $derived.by(() => {
    const target = actionTarget;
    return target ? (records.find((record) => record.id === target.id) ?? null) : null;
  });

  function navigateTo(path: string, replace = false) {
    if (window.location.pathname !== path) {
      if (replace) window.history.replaceState(null, "", path);
      else window.history.pushState(null, "", path);
    }
    detailId = processIdFromPath(path);
    selected = null;
    window.scrollTo(0, 0);
  }

  function handlePopState() {
    detailId = processIdFromPath(window.location.pathname);
  }

  function isUnauthorized(value: unknown): boolean {
    return value instanceof ApiError && value.status === 401;
  }

  function errorMessage(value: unknown): string {
    return value instanceof Error ? value.message : String(value);
  }

  function clearRuntime() {
    records = [];
    selected = null;
    actionTarget = null;
    busy = {};
    namespaceBusy = {};
    error = "";
    connected = false;
    streamLive = false;
    lastSync = null;
    loading = false;
    refreshing = false;
  }

  function stopPolling() {
    if (pollTimer !== null) {
      window.clearInterval(pollTimer);
      pollTimer = null;
    }
    if (refreshTimer !== null) {
      window.clearTimeout(refreshTimer);
      refreshTimer = null;
    }
  }

  function stopRealtime() {
    eventSource?.close();
    eventSource = null;
    streamLive = false;
    stopPolling();
  }

  function startPolling() {
    if (pollTimer !== null) return;
    pollTimer = window.setInterval(() => void refresh(), 1200);
  }

  function startEventStream() {
    eventSource?.close();
    streamLive = false;
    eventSource = new EventSource(api.eventsUrl());
    eventSource.onopen = () => {
      streamLive = true;
    };
    eventSource.onmessage = (event) => {
      try {
        const data = JSON.parse(event.data) as { channel?: string };
        if (data.channel === "process" || data.channel === "daemon") scheduleRefresh();
      } catch {
        /* ignore malformed event */
      }
    };
    eventSource.onerror = () => {
      streamLive = false;
    };
  }

  function startRealtime() {
    stopRealtime();
    startEventStream();
    startPolling();
  }

  function showLogin(message: string, clearToken = true) {
    stopRealtime();
    if (clearToken) {
      saveToken("");
      tokenDraft = "";
    }
    clearRuntime();
    showToken = false;
    authState = "signed-out";
    authError = message;
  }

  function handleError(value: unknown): string {
    if (isUnauthorized(value)) {
      showLogin(TOKEN_REJECTED);
      return "";
    }
    return errorMessage(value);
  }

  async function refresh() {
    if (authState !== "signed-in" || refreshing) return;
    refreshing = true;
    try {
      records = await loadRecords();
      connected = true;
      lastSync = new Date();
      authError = "";
    } catch (value) {
      if (isUnauthorized(value)) {
        showLogin(TOKEN_REJECTED);
        return;
      }
      connected = false;
      error = errorMessage(value);
    } finally {
      refreshing = false;
      loading = false;
    }
  }

  async function loadSetup() {
    try {
      const status = await api.setup();
      const job = await api.setupProgress();
      if (status.first_run || job) {
        setupStatus = status;
        showSetup = status.first_run;
      }
    } catch {
      /* older daemon without the setup endpoint */
    }
  }

  function scheduleRefresh() {
    if (authState !== "signed-in" || refreshTimer !== null) return;
    refreshTimer = window.setTimeout(() => {
      refreshTimer = null;
      void refresh();
    }, 120);
  }

  function setBusy(id: number, action: string | null) {
    const next = { ...busy };
    if (action) next[id] = action;
    else delete next[id];
    busy = next;
  }

  async function act(id: number, action: Action, reloadEnv = false) {
    if (authState !== "signed-in") return;
    if (action === "delete" && !window.confirm("Delete this process?")) return;
    const requestAction: Action =
      reloadEnv && action === "restart"
        ? "restart-env"
        : reloadEnv && action === "reload"
          ? "reload-env"
          : action;
    setBusy(id, action);
    try {
      await api.action(id, requestAction);
      if (action === "delete" && selected === id) selected = null;
      await refresh();
      if (action === "delete" && detailId === id) navigateTo("/", true);
    } catch (value) {
      if (isUnauthorized(value)) {
        showLogin(TOKEN_REJECTED);
        return;
      }
      error = errorMessage(value);
    } finally {
      setBusy(id, null);
    }
  }

  function requestAction(id: number, action: Action) {
    if (action === "restart" || action === "reload") {
      actionTarget = { id, action };
      return;
    }
    void act(id, action);
  }

  function confirmAction(reloadEnv: boolean) {
    const target = actionTarget;
    if (!target) return;
    actionTarget = null;
    void act(target.id, target.action, reloadEnv);
  }

  async function actNamespace(namespace: string, action: "start" | "stop") {
    if (authState !== "signed-in" || namespaceBusy[namespace] !== undefined) return;
    const targets = records.filter(
      (record) =>
        record.namespace === namespace &&
        (action === "stop"
          ? isRunning(record)
          : !isRunning(record) && record.status !== "stopping"),
    );
    if (targets.length === 0) return;

    const processBusy = { ...busy };
    for (const record of targets) processBusy[record.id] = action;
    busy = processBusy;
    namespaceBusy = { ...namespaceBusy, [namespace]: action };
    try {
      const results = await Promise.allSettled(
        targets.map((record) => api.action(record.id, action)),
      );
      const failure = results.find((result) => result.status === "rejected");
      if (failure && failure.status === "rejected") throw failure.reason;
      await refresh();
    } catch (value) {
      if (isUnauthorized(value)) {
        showLogin(TOKEN_REJECTED);
        return;
      }
      error = errorMessage(value);
    } finally {
      const nextBusy = { ...busy };
      for (const record of targets) delete nextBusy[record.id];
      busy = nextBusy;
      const nextNamespaces = { ...namespaceBusy };
      delete nextNamespaces[namespace];
      namespaceBusy = nextNamespaces;
    }
  }

  async function authenticateStoredToken() {
    if (!getToken()) {
      authState = "signed-out";
      loading = false;
      return;
    }

    authState = "checking";
    authError = "";
    try {
      records = await loadRecords();
      connected = true;
      lastSync = new Date();
      loading = false;
      authState = "signed-in";
      startRealtime();
      void loadSetup();
    } catch (value) {
      loading = false;
      if (isUnauthorized(value)) {
        showLogin(TOKEN_REJECTED);
      } else {
        showLogin(`Could not reach the Ferrite daemon: ${errorMessage(value)}`, false);
      }
    }
  }

  async function applyToken() {
    if (authBusy) return;
    const candidate = tokenDraft.trim();
    if (!candidate) {
      if (authState === "signed-in") showLogin(TOKEN_REQUIRED);
      else authError = TOKEN_REQUIRED;
      return;
    }

    authBusy = true;
    authError = "";
    saveToken(candidate);
    try {
      records = await loadRecords();
      connected = true;
      lastSync = new Date();
      loading = false;
      authState = "signed-in";
      showToken = false;
      tokenVersion += 1;
      startRealtime();
      void loadSetup();
    } catch (value) {
      loading = false;
      stopRealtime();
      clearRuntime();
      authState = "signed-out";
      if (isUnauthorized(value)) {
        saveToken("");
        tokenDraft = "";
        authError = "That token was not accepted. Check the value printed by `fe web` and try again.";
      } else {
        authError = `Could not verify the token: ${errorMessage(value)}`;
      }
    } finally {
      authBusy = false;
    }
  }

  function applyThemeMode(next: ThemeMode, persist = true) {
    themeMode = next;
    applyDocumentTheme(next, persist);
  }

  function syncSystemTheme() {
    if (themeMode === "system") applyDocumentTheme("system", false);
  }

  onMount(() => {
    applyThemeMode(initialThemeMode(), false);
    const systemTheme = window.matchMedia("(prefers-color-scheme: dark)");
    systemTheme.addEventListener("change", syncSystemTheme);
    window.addEventListener("popstate", handlePopState);
    if (getToken()) void authenticateStoredToken();
    else loading = false;

    return () => {
      systemTheme.removeEventListener("change", syncSystemTheme);
      window.removeEventListener("popstate", handlePopState);
      stopRealtime();
    };
  });

  $effect(() => {
    if (selected !== null && records.length > 0 && !records.some((record) => record.id === selected)) {
      selected = null;
    }
  });

  $effect(() => {
    const target = actionTarget;
    if (target && !records.some((record) => record.id === target.id)) {
      actionTarget = null;
    }
  });
</script>

{#if authState === "signed-in"}
  <Tooltip.Provider>
    <div class="app-shell">
      <Masthead
        {themeMode}
        {streamLive}
        {connected}
        {lastSync}
        bind:showToken
        bind:tokenDraft
        {refreshing}
        onThemeChange={applyThemeMode}
        onRefresh={refresh}
        onApplyToken={applyToken}
        onOpenSettings={() => (showSettings = true)}
      />

      <main class="app-main">
        {#if error}
          <div class="error-banner" role="alert">
            <span>{error}</span>
            <button
              class="icon-button error-close"
              type="button"
              onclick={() => (error = "")}
              aria-label="Dismiss error"
            >
              <X />
            </button>
          </div>
        {/if}

        {#if detailId !== null}
          <ProcessDetail
            record={detailRecord}
            installed={installedModules}
            processId={detailId}
            {loading}
            busy={busy[detailId]}
            onBack={() => navigateTo("/")}
            onOpenLog={() => {
              if (detailRecord) selected = detailRecord.id;
            }}
            onAction={(action) => {
              if (detailId !== null) requestAction(detailId, action);
            }}
            onModuleChanged={() => void refresh()}
          />
        {:else}
          <header class="page-head">
            <div class="page-heading">
              <span class="page-mark" aria-hidden="true">fe</span>
              <div>
                <p class="page-kicker">runtime ledger</p>
                <h1>Under supervision</h1>
              </div>
            </div>
            <p class="page-copy">
              A live ledger of every process the local daemon is supervising.
            </p>
          </header>

          <Overview {records} />

          <div class="workspace">
            <ProcessPanel
              {records}
              {loading}
              {selected}
              {busy}
              {namespaceBusy}
              onSelect={(id) => (selected = id)}
              onOpenProcess={(id) => navigateTo(`/process/${id}`)}
              onAction={requestAction}
              onNamespaceAction={actNamespace}
              onCreate={() => (showCreate = true)}
            />
          </div>
        {/if}

        <SettingsDialog bind:open={showSettings} onError={handleError} />

        <CreateProcessDialog
          bind:open={showCreate}
          onCreated={() => {
            showCreate = false;
            void refresh();
          }}
          onError={handleError}
        />

        {#if setupStatus}
          <SetupDialog
            bind:open={showSetup}
            status={setupStatus}
            onDone={() => {
              showSetup = false;
              // Keep the last log after a migration; a skip clears it.
              void api
                .setupProgress()
                .then((job) => {
                  if (!job) setupStatus = null;
                })
                .catch(() => (setupStatus = null));
              void refresh();
            }}
            onError={handleError}
          />
        {/if}

        <ProcessActionDialog
          open={actionTarget !== null}
          record={actionRecord}
          action={actionTarget?.action ?? "restart"}
          onOpenChange={(open) => {
            if (!open) actionTarget = null;
          }}
          onConfirm={confirmAction}
        />

        {#if selectedRecord}
          <LogDialog
            record={selectedRecord}
            {tokenVersion}
            onClose={() => (selected = null)}
            onError={handleError}
          />
        {/if}

        <footer class="site-foot">
          <span>ferrite runtime ledger, {records.length} processes, {online} online</span>
          <span>
            {#if setupStatus && !showSetup}
              <button
                type="button"
                class="mr-3 underline hover:text-[var(--ink)]"
                onclick={() => (showSetup = true)}
              >
                Setup log
              </button>
            {/if}
            Daemon API at <code>/api</code>
          </span>
        </footer>
      </main>
    </div>
  </Tooltip.Provider>
{:else}
  <LoginView
    {themeMode}
    bind:tokenDraft
    busy={authBusy}
    checking={authState === "checking"}
    error={authError}
    onThemeChange={applyThemeMode}
    onSubmit={applyToken}
  />
{/if}
