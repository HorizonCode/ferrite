<script lang="ts">
  import { onDestroy } from "svelte";
  import { LoaderCircle, Plus, RefreshCw, Trash2 } from "@lucide/svelte";

  import {
    api,
    type ConfigSnapshot,
    type DoctorReport,
    type PortReport,
  } from "$lib/api";
  import AlertEmbedEditor from "$lib/components/alert-embed-editor.svelte";
  import Button from "$lib/components/ui/button/button.svelte";
  import * as Dialog from "$lib/components/ui/dialog/index";

  type Tab = "alerts" | "secrets" | "doctor" | "ports";

  type Props = {
    open?: boolean;
    onError: (value: unknown) => string;
  };

  let { open = $bindable(false), onError }: Props = $props();

  const TABS: { id: Tab; label: string }[] = [
    { id: "alerts", label: "Alerts" },
    { id: "secrets", label: "Secrets" },
    { id: "doctor", label: "Doctor" },
    { id: "ports", label: "Ports" },
  ];

  const EMPTY_VALUES: Record<string, string> = {};

  let tab = $state<Tab>("alerts");
  let error = $state("");
  let loading = $state(false);
  let saving = $state(false);

  let config = $state<ConfigSnapshot | null>(null);
  let configRevision = $state(0);
  let alertCommand = $state("");
  let alertEvents = $state("");
  let alertDiscord = $state("");
  let restartHint = $state(false);

  let names = $state<string[]>([]);
  let secretName = $state("");
  let secretValue = $state("");
  let secretBusy = $state("");
  let removing = $state("");

  let doctor = $state<DoctorReport | null>(null);
  let doctorBusy = $state(false);

  let ports = $state<PortReport | null>(null);
  let portsBusy = $state(false);

  let pollTimer: number | null = null;

  const doctorCounts = $derived.by(() => {
    const checks = doctor?.checks ?? [];
    return {
      ok: checks.filter((check) => check.level === "ok").length,
      warn: checks.filter((check) => check.level === "warn").length,
      fail: checks.filter((check) => check.level === "fail").length,
    };
  });

  function text(value: unknown): string {
    return value instanceof Error ? value.message : String(value);
  }

  function report(value: unknown) {
    error = onError(value) || text(value);
  }

  function stopPolling() {
    if (pollTimer !== null) {
      window.clearInterval(pollTimer);
      pollTimer = null;
    }
  }

  async function loadConfig() {
    const snapshot = await api.config();
    config = snapshot;
    configRevision += 1;
    alertCommand = snapshot.values["alert:command"] ?? "";
    alertEvents = snapshot.values["alert:events"] ?? "";
    alertDiscord = snapshot.values["alert:discord"] ?? "";
  }

  async function loadSecrets() {
    const store = await api.secrets();
    names = [...store.names].sort();
  }

  async function loadPorts() {
    portsBusy = true;
    try {
      ports = await api.ports();
    } catch (value) {
      report(value);
    } finally {
      portsBusy = false;
    }
  }

  async function runDoctor() {
    if (doctorBusy) return;
    doctorBusy = true;
    error = "";
    try {
      doctor = await api.doctor();
    } catch (value) {
      report(value);
    } finally {
      doctorBusy = false;
    }
  }

  async function refresh() {
    loading = true;
    error = "";
    try {
      await Promise.all([loadConfig(), loadSecrets()]);
    } catch (value) {
      report(value);
    } finally {
      loading = false;
    }
  }

  async function saveSetting(key: string, value: string) {
    if (saving) return;
    saving = true;
    error = "";
    restartHint = false;
    try {
      const result = await api.setConfig(key, value);
      restartHint = result.restart_required;
      await loadConfig();
    } catch (value) {
      report(value);
    } finally {
      saving = false;
    }
  }

  async function addSecret(event: SubmitEvent) {
    event.preventDefault();
    const name = secretName.trim();
    const value = secretValue;
    if (!name || !value) {
      error = "A secret needs a name and a value.";
      return;
    }
    secretBusy = name;
    error = "";
    try {
      await api.setSecret(name, value);
      secretName = "";
      secretValue = "";
      await loadSecrets();
    } catch (value) {
      report(value);
    } finally {
      secretBusy = "";
    }
  }

  async function removeSecret(name: string) {
    if (!window.confirm(`Delete the secret ${name}? Apps that use it keep the old value until they restart.`)) {
      return;
    }
    removing = name;
    error = "";
    try {
      await api.deleteSecret(name);
      await loadSecrets();
    } catch (value) {
      report(value);
    } finally {
      removing = "";
    }
  }

  function openTab(next: Tab) {
    tab = next;
    error = "";
    if (next === "ports" && !ports) void loadPorts();
    if (next === "doctor" && !doctor) void runDoctor();
  }

  $effect(() => {
    if (!open) {
      stopPolling();
      return;
    }
    void refresh();
    // The ports view keeps pace with the daemon while it is open.
    pollTimer = window.setInterval(() => {
      if (tab === "ports") void loadPorts();
    }, 3000);
  });

  onDestroy(stopPolling);
</script>

<Dialog.Root bind:open>
  <Dialog.Content class={tab === "alerts" ? "max-w-4xl" : "max-w-2xl"}>
    <div class="max-h-[85vh] space-y-4 overflow-y-auto p-6">
      <Dialog.Header>
        <Dialog.Title>Settings</Dialog.Title>
        <Dialog.Description>
          Alerts, secrets, diagnostics and ports for this daemon. Values are stored in
          <code>~/.ferrite</code>.
        </Dialog.Description>
      </Dialog.Header>

      <div class="flex flex-wrap gap-1 border-b border-[var(--line)] pb-2 text-[11px] font-semibold">
        {#each TABS as entry}
          <button
            type="button"
            class="rounded-md px-2 py-1 uppercase tracking-wide"
            class:text-[var(--ink)]={tab === entry.id}
            class:bg-[var(--accent-soft)]={tab === entry.id}
            class:text-[var(--muted)]={tab !== entry.id}
            aria-pressed={tab === entry.id}
            onclick={() => openTab(entry.id)}
          >
            {entry.label}
          </button>
        {/each}
        <button
          type="button"
          class="ml-auto flex items-center gap-1 px-2 py-1 text-[var(--muted)] hover:text-[var(--ink)]"
          onclick={() => void refresh()}
          disabled={loading}
          title="Reload"
        >
          <RefreshCw class={loading ? "spin h-3 w-3" : "h-3 w-3"} />
        </button>
      </div>

      {#if tab === "alerts"}
        <div class="space-y-4">
          <form
            class="space-y-1"
            onsubmit={(event) => {
              event.preventDefault();
              void saveSetting("alert:command", alertCommand);
            }}
          >
            <label class="block space-y-1 text-[11px] text-[var(--muted)]" for="alert-command">
              <span class="font-semibold text-[var(--ink)]">Alert command</span>
              <input
                id="alert-command"
                class="text-input w-full"
                bind:value={alertCommand}
                placeholder="curl -fsS -X POST https://example.test/hook -d @-"
                spellcheck="false"
              />
              <span>
                A shell command that runs on an event. FERRITE_NAME, FERRITE_EVENT,
                FERRITE_ID, FERRITE_CODE and FERRITE_MESSAGE are set. Empty turns alerts off.
              </span>
            </label>
            <div class="flex justify-end">
              <Button size="sm" type="submit" disabled={saving}>
                {#if saving}<LoaderCircle class="spin" />{/if} Save
              </Button>
            </div>
          </form>

          <form
            class="space-y-1"
            onsubmit={(event) => {
              event.preventDefault();
              void saveSetting("alert:events", alertEvents);
            }}
          >
            <label class="block space-y-1 text-[11px] text-[var(--muted)]" for="alert-events">
              <span class="font-semibold text-[var(--ink)]">Events</span>
              <input
                id="alert-events"
                class="text-input w-full font-mono"
                bind:value={alertEvents}
                placeholder="error,restart,memory-restart,health-failed"
                spellcheck="false"
              />
              <span>
                Comma-separated. The default is error,restart,memory-restart,health-failed. The
                command and the Discord webhook both use this list. An empty list turns alerts off.
              </span>
            </label>
            <div class="flex justify-end">
              <Button size="sm" type="submit" disabled={saving}>
                {#if saving}<LoaderCircle class="spin" />{/if} Save
              </Button>
            </div>
          </form>

          <form
            class="space-y-1"
            onsubmit={(event) => {
              event.preventDefault();
              void saveSetting("alert:discord", alertDiscord);
            }}
          >
            <label class="block space-y-1 text-[11px] text-[var(--muted)]" for="alert-discord">
              <span class="font-semibold text-[var(--ink)]">Discord webhook</span>
              <input
                id="alert-discord"
                class="text-input w-full font-mono"
                bind:value={alertDiscord}
                placeholder="https://discord.com/api/webhooks/…"
                spellcheck="false"
              />
              <span>
                Ferrite posts one embed per event, with the app, the event, the exit code and the
                message. Empty turns Discord alerts off.
              </span>
            </label>
            <div class="flex justify-end">
              <Button size="sm" type="submit" disabled={saving}>
                {#if saving}<LoaderCircle class="spin" />{/if} Save
              </Button>
            </div>
          </form>

          <div class="space-y-2 border-t border-[var(--line)] pt-4">
            <div>
              <p class="text-xs font-semibold text-[var(--ink)]">Embed design</p>
              <p class="text-[11px] text-[var(--muted)]">
                Change how the Discord alerts look. The preview uses sample data and updates as you
                type. The daemon reads these values for each alert.
              </p>
            </div>
            <AlertEmbedEditor
              values={config?.values ?? EMPTY_VALUES}
              revision={configRevision}
              {onError}
              onSaved={loadConfig}
            />
          </div>

          <p class="rounded-md bg-[var(--surface-muted)] p-2 text-[11px] text-[var(--muted)]">
            One run at a time, stopped after 30 seconds. A webhook request stops after 10 seconds.
            The same app and event alert at most once in 10 seconds, so a crash loop cannot flood
            the endpoint.
          </p>

          {#if restartHint}
            <p class="rounded-md bg-[var(--amber-soft)] p-2 text-[11px] text-[var(--amber)]">
              Restart the daemon to apply this setting.
            </p>
          {/if}
        </div>
      {/if}

      {#if tab === "secrets"}
        <div class="space-y-4">
          <p class="text-[11px] text-[var(--muted)]">
            Secret names only. Values stay in <code>~/.ferrite/secrets.json</code> (mode 600) and
            reach an app only when it names the secret with <code>--secret</code>.
          </p>

          <ul class="space-y-1">
            {#each names as name (name)}
              <li class="flex items-center justify-between gap-2 rounded-md border border-[var(--line)] px-2 py-1">
                <span class="font-mono text-xs text-[var(--ink)]">{name}</span>
                <button
                  type="button"
                  class="rounded-md p-1 text-[var(--muted)] hover:text-[var(--red)]"
                  title={`Delete ${name}`}
                  aria-label={`Delete ${name}`}
                  disabled={removing === name}
                  onclick={() => void removeSecret(name)}
                >
                  {#if removing === name}
                    <LoaderCircle class="spin h-3.5 w-3.5" />
                  {:else}
                    <Trash2 class="h-3.5 w-3.5" />
                  {/if}
                </button>
              </li>
            {:else}
              <li class="rounded-md border border-dashed border-[var(--line)] px-2 py-3 text-center text-xs text-[var(--muted)]">
                No secrets yet.
              </li>
            {/each}
          </ul>

          <form class="space-y-2 rounded-lg border border-[var(--line)] p-3" onsubmit={addSecret}>
            <div class="grid gap-2 sm:grid-cols-2">
              <label class="block space-y-1 text-[11px] text-[var(--muted)]" for="secret-name">
                <span class="font-semibold text-[var(--ink)]">Name</span>
                <input
                  id="secret-name"
                  class="text-input w-full font-mono"
                  bind:value={secretName}
                  placeholder="DATABASE_URL"
                  autocapitalize="characters"
                  spellcheck="false"
                />
              </label>
              <label class="block space-y-1 text-[11px] text-[var(--muted)]" for="secret-value">
                <span class="font-semibold text-[var(--ink)]">Value</span>
                <input
                  id="secret-value"
                  class="text-input w-full font-mono"
                  type="password"
                  bind:value={secretValue}
                  placeholder="stored but never shown"
                  autocomplete="new-password"
                  spellcheck="false"
                />
              </label>
            </div>
            <div class="flex justify-end">
              <Button size="sm" type="submit" disabled={secretBusy !== ""}>
                {#if secretBusy}<LoaderCircle class="spin" />{:else}<Plus />{/if}
                Add secret
              </Button>
            </div>
          </form>
        </div>
      {/if}

      {#if tab === "doctor"}
        <div class="space-y-3">
          <div class="flex items-center justify-between gap-2">
            <p class="text-[11px] text-[var(--muted)]">
              {#if doctor}
                {doctorCounts.ok} ok, {doctorCounts.warn} warn, {doctorCounts.fail} fail
              {:else}
                Same checks as <code>fe doctor</code>.
              {/if}
            </p>
            <Button size="sm" variant="outline" disabled={doctorBusy} onclick={() => void runDoctor()}>
              {#if doctorBusy}<LoaderCircle class="spin" />{:else}<RefreshCw />{/if}
              Run
            </Button>
          </div>

          {#if doctor}
            <ul class="divide-y divide-[var(--line)] rounded-lg border border-[var(--line)]">
              {#each doctor.checks as check}
                <li class="flex items-start gap-2 px-3 py-2 text-xs">
                  <span
                    class="mt-1.5 h-2 w-2 shrink-0 rounded-full"
                    class:bg-[var(--green)]={check.level === "ok"}
                    class:bg-[var(--amber)]={check.level === "warn"}
                    class:bg-[var(--red)]={check.level === "fail"}
                    title={check.level}
                  ></span>
                  <div class="min-w-0">
                    <span class="font-semibold text-[var(--ink)]">{check.name}</span>
                    <p class="break-words font-mono text-[11px] text-[var(--muted)]">{check.text}</p>
                  </div>
                </li>
              {/each}
            </ul>
          {/if}
        </div>
      {/if}

      {#if tab === "ports"}
        <div class="space-y-3">
          {#if ports && ports.ports.length > 0}
            <div class="overflow-x-auto rounded-lg border border-[var(--line)]">
              <table class="w-full text-left text-xs">
                <thead class="text-[10px] uppercase tracking-wide text-[var(--muted)]">
                  <tr class="border-b border-[var(--line)]">
                    <th class="px-3 py-2 font-semibold">App</th>
                    <th class="px-3 py-2 font-semibold">Host</th>
                    <th class="px-3 py-2 font-semibold">Container</th>
                    <th class="px-3 py-2 font-semibold">Source</th>
                    <th class="px-3 py-2 font-semibold">State</th>
                  </tr>
                </thead>
                <tbody>
                  {#each ports.ports as port (`${port.id}:${port.host}:${port.container ?? ""}`)}
                    <tr class="border-b border-[var(--line)] last:border-0">
                      <td class="px-3 py-2 text-[var(--ink)]">{port.name}</td>
                      <td class="px-3 py-2 font-mono">{port.host}</td>
                      <td class="px-3 py-2 font-mono text-[var(--muted)]">{port.container ?? "–"}</td>
                      <td class="px-3 py-2 text-[var(--muted)]">{port.source}</td>
                      <td class="px-3 py-2">
                        <span
                          class="rounded-full px-2 py-0.5 text-[10px] font-semibold uppercase tracking-wide"
                          class:bg-[var(--green-soft)]={port.state === "listening"}
                          class:text-[var(--green)]={port.state === "listening"}
                          class:bg-[var(--amber-soft)]={port.state === "closed"}
                          class:text-[var(--amber)]={port.state === "closed"}
                          class:bg-[var(--surface-muted)]={port.state === "stopped"}
                          class:text-[var(--muted)]={port.state === "stopped"}
                        >
                          {port.state}
                        </span>
                      </td>
                    </tr>
                  {/each}
                </tbody>
              </table>
            </div>
          {:else if !portsBusy}
            <p class="rounded-lg border border-dashed border-[var(--line)] p-4 text-center text-xs text-[var(--muted)]">
              No app declares a port yet.
            </p>
          {/if}
        </div>
      {/if}

      {#if error}
        <p class="rounded-md bg-[var(--red-soft)] p-2 text-xs text-[var(--red)]" role="alert">
          {error}
        </p>
      {/if}
    </div>
  </Dialog.Content>
</Dialog.Root>
