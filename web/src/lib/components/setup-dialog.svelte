<script lang="ts">
  import { onDestroy } from "svelte";
  import {
    AlertTriangle,
    ArrowRight,
    Boxes,
    Check,
    ChevronDown,
    Copy,
    Download,
    LoaderCircle,
    Power,
    RefreshCw,
    Server,
    X,
  } from "@lucide/svelte";

  import { api, ApiError, type SetupAction, type SetupProgress, type SetupStatus } from "$lib/api";
  import Button from "$lib/components/ui/button/button.svelte";
  import * as Dialog from "$lib/components/ui/dialog/index";

  type Props = {
    open?: boolean;
    status: SetupStatus;
    onDone: () => void;
    onError: (value: unknown) => string;
  };

  let { open = $bindable(false), status, onDone, onError }: Props = $props();

  let currentStatus = $state<SetupStatus | null>(null);
  const view = $derived(currentStatus ?? status);
  let busy = $state<SetupAction | "">("");
  let progress = $state<SetupProgress | null>(null);
  let error = $state("");
  let showLog = $state(true);
  let consoleEl = $state<HTMLPreElement | undefined>(undefined);
  let startedAt = $state(0);
  let now = $state(Date.now());
  let onlyText = $state("");
  let previewReady = $state<"pm2" | "containers" | "">("");
  let viewingLog = $state(false);
  let copied = $state(false);
  let cancelling = $state(false);
  let pollTimer: number | null = null;
  let tickTimer: number | null = null;

  const label = $derived(
    busy === "pm2-preview"
      ? "Reading PM2 apps"
      : busy === "containers-preview"
        ? "Reading containers"
        : busy === "pm2"
          ? "Migrating PM2 apps"
          : busy === "containers"
            ? "Importing containers"
            : busy === "boot"
              ? "Installing the boot entry"
              : "Setup",
  );
  const running = $derived(progress?.running ?? busy !== "");
  const succeeded = $derived(
    progress?.done === true && progress?.ok === true && progress?.preview !== true,
  );
  const failed = $derived(progress?.done === true && progress?.ok === false);
  const failedAction = $derived(
    failed
      ? progress?.action === "pm2-preview"
        ? "pm2"
        : progress?.action === "containers-preview"
          ? "containers"
          : progress?.action
      : null,
  );
  const previewDone = $derived(progress?.preview === true && progress?.ok === true);
  const elapsed = $derived(startedAt ? Math.max(0, Math.floor((now - startedAt) / 1000)) : 0);
  const idle = $derived(
    progress?.running ? Math.max(0, Math.floor((now - progress.last_line_at) / 1000)) : 0,
  );
  const phase = $derived.by(() => {
    const lines = progress?.lines ?? [];
    return lines.length > 0 ? lines[lines.length - 1] : label;
  });
  const output = $derived(
    progress && progress.lines.length > 0
      ? progress.lines.join("\n")
      : "waiting for output\u2026",
  );
  const only = $derived(
    onlyText
      .split(",")
      .map((name) => name.trim())
      .filter(Boolean),
  );

  function message(value: unknown): string {
    return value instanceof Error ? value.message : String(value);
  }

  function stopTimers() {
    if (pollTimer !== null) {
      window.clearInterval(pollTimer);
      pollTimer = null;
    }
    if (tickTimer !== null) {
      window.clearInterval(tickTimer);
      tickTimer = null;
    }
  }

  function startTimers() {
    stopTimers();
    pollTimer = window.setInterval(() => void poll(), 500);
    tickTimer = window.setInterval(() => {
      now = Date.now();
    }, 1000);
  }

  async function resume() {
    try {
      const [job, fresh] = await Promise.all([api.setupProgress(), api.setup()]);
      currentStatus = fresh;
      if (!job) return;
      // A finished job from an earlier run is not the current first run.
      if (job.done && fresh.first_run) return;
      if (job.done && !fresh.first_run) viewingLog = true;
      progress = job;
      if (job.running) {
        busy = job.action as SetupAction;
        startedAt = job.started_at || Date.now();
        now = Date.now();
        showLog = true;
        startTimers();
      } else if (job.preview && job.ok) {
        previewReady = job.action === "pm2-preview" ? "pm2" : "containers";
      } else if (job.done && job.ok && job.action !== "boot") {
        currentStatus = { ...view, first_run: false };
      }
    } catch {
      /* the daemon may not answer yet; the normal actions still work */
    }
  }

  async function start(action: SetupAction) {
    busy = action;
    progress = null;
    error = "";
    cancelling = false;
    showLog = true;
    startedAt = Date.now();
    now = startedAt;
    try {
      await api.setupAction(action, only);
      startTimers();
    } catch (value) {
      error = onError(value) || message(value);
      busy = "";
    }
  }

  async function run(action: SetupAction) {
    if (busy) return;
    error = "";
    if (action === "skip") {
      busy = "skip";
      try {
        await api.setupAction("skip");
        onDone();
      } catch (value) {
        error = onError(value) || message(value);
      } finally {
        busy = "";
      }
      return;
    }
    if (action === "pm2" || action === "containers") {
      if (previewReady !== action) {
        await start(action === "pm2" ? "pm2-preview" : "containers-preview");
        return;
      }
    }
    await start(action);
  }

  async function cancel() {
    if (!running || cancelling) return;
    cancelling = true;
    try {
      await api.cancelSetup();
    } catch (value) {
      cancelling = false;
      // The job may have finished before the cancel arrived.
      if (value instanceof ApiError && value.status === 409) return;
      error = onError(value) || message(value);
    }
  }

  async function rescan() {
    try {
      currentStatus = await api.setup();
    } catch (value) {
      error = onError(value) || message(value);
    }
  }

  async function copyLog() {
    try {
      await navigator.clipboard.writeText(output);
      copied = true;
      window.setTimeout(() => (copied = false), 1500);
    } catch (value) {
      error = onError(value) || message(value);
    }
  }

  function downloadLog() {
    const blob = new Blob([output], { type: "text/plain" });
    const url = URL.createObjectURL(blob);
    const link = document.createElement("a");
    link.href = url;
    link.download = "ferrite-setup.log";
    link.click();
    URL.revokeObjectURL(url);
  }

  async function poll() {
    try {
      const job = await api.setupProgress();
      if (!job) {
        if (busy) {
          stopTimers();
          busy = "";
          error = "The setup process stopped, or the daemon restarted. Try again.";
        }
        return;
      }
      progress = job;
      if (job.done) {
        stopTimers();
        busy = "";
        cancelling = false;
        if (!job.ok) {
          error = job.error ?? "setup failed";
        } else if (job.preview) {
          previewReady = job.action === "pm2-preview" ? "pm2" : "containers";
        } else if (job.action !== "boot") {
          currentStatus = { ...view, first_run: false };
        }
      }
    } catch (value) {
      stopTimers();
      busy = "";
      error = onError(value) || message(value);
    }
  }

  $effect(() => {
    const count = progress?.lines.length ?? 0;
    if (consoleEl && count > 0) {
      consoleEl.scrollTop = consoleEl.scrollHeight;
    }
  });

  $effect(() => {
    if (open) {
      currentStatus = status;
      viewingLog = false;
      void resume();
    }
  });

  // A changed selection makes an earlier preview stale.
  $effect(() => {
    void onlyText;
    previewReady = "";
  });

  onDestroy(stopTimers);
</script>

<Dialog.Root bind:open>
  <Dialog.Content class="max-w-xl">
    <div class="max-h-[85vh] space-y-4 overflow-y-auto p-6">
      <Dialog.Header>
        <Dialog.Title>{viewingLog ? "Setup log" : "Welcome to Ferrite"}</Dialog.Title>
        <Dialog.Description>
          {viewingLog
            ? "The last setup run and its output. Run `fe setup --force` to migrate again."
            : "Ferrite can take over the apps that already run on this machine. Preview first, then migrate, or skip and start fresh."}
        </Dialog.Description>
      </Dialog.Header>

      <div class="space-y-1 rounded-lg border border-[var(--line)] p-3 text-[11px] text-[var(--muted)]">
        <div class="flex items-center justify-between gap-2">
          <span class="font-semibold text-[var(--ink)]">Detected</span>
          <button
            type="button"
            class="flex items-center gap-1 font-semibold hover:text-[var(--ink)]"
            onclick={() => void rescan()}
            disabled={busy !== ""}
          >
            <RefreshCw class="h-3 w-3" /> Rescan
          </button>
        </div>
        <p>PM2: {view.pm2_home ?? "not found"}</p>
        <p>
          {view.engine ?? "containers"}:
          {view.engine_path ?? "not found"}
          {#if view.engine}
            ({view.engine_running ? "running" : "not running"})
          {/if}
        </p>
      </div>

      {#if view.warnings.length > 0}
        <div class="space-y-1 rounded-lg bg-[var(--amber-soft)] p-2 text-[11px] text-[var(--amber)]">
          {#each view.warnings as warning}
            <p class="flex items-start gap-1">
              <AlertTriangle class="mt-0.5 h-3 w-3 shrink-0" />
              <span>{warning}</span>
            </p>
          {/each}
        </div>
      {/if}

      <label class="block space-y-1 text-[11px] text-[var(--muted)]">
        <span class="font-semibold text-[var(--ink)]">Only these apps (optional)</span>
        <input
          class="w-full rounded-md border border-[var(--line)] bg-transparent px-2 py-1 text-xs text-[var(--ink)] outline-none focus:border-[var(--accent)]"
          placeholder="api, worker"
          bind:value={onlyText}
          disabled={busy !== "" || succeeded}
        />
        <span>Comma-separated names. Leave empty to migrate everything.</span>
      </label>

      <div class="space-y-3">
        {#if view.pm2}
          <div class="flex items-start gap-3 rounded-lg border border-[var(--line)] p-3">
            <span class="mt-0.5 text-[var(--accent)]"><Server class="h-4 w-4" /></span>
            <div class="min-w-0 flex-1">
              <p class="text-sm font-semibold text-[var(--ink)]">PM2 apps</p>
              <p class="text-xs text-[var(--muted)]">
                Import the saved apps with their names, ports and environment.
              </p>
            </div>
            <Button
              size="sm"
              disabled={busy !== "" || succeeded}
              onclick={() => void run("pm2")}
            >
              {#if busy === "pm2" || busy === "pm2-preview"}<LoaderCircle class="spin" />{:else}<ArrowRight />{/if}
              {previewReady === "pm2"
                ? "Start migration"
                : failedAction === "pm2"
                  ? "Retry"
                  : "Preview"}
            </Button>
          </div>
        {/if}

        {#if view.containers}
          <div class="flex items-start gap-3 rounded-lg border border-[var(--line)] p-3">
            <span class="mt-0.5 text-[var(--accent)]"><Boxes class="h-4 w-4" /></span>
            <div class="min-w-0 flex-1">
              <p class="text-sm font-semibold text-[var(--ink)]">Containers</p>
              <p class="text-xs text-[var(--muted)]">
                Import running containers from {view.engine ?? "the engine"} as Ferrite
                apps.
              </p>
            </div>
            <Button
              variant="outline"
              size="sm"
              disabled={busy !== "" || succeeded}
              onclick={() => void run("containers")}
            >
              {#if busy === "containers" || busy === "containers-preview"}<LoaderCircle class="spin" />{:else}<ArrowRight />{/if}
              {previewReady === "containers"
                ? "Start migration"
                : failedAction === "containers"
                  ? "Retry"
                  : "Preview"}
            </Button>
          </div>
        {/if}

        {#if !view.pm2 && !view.containers}
          <p class="rounded-lg border border-[var(--line)] p-3 text-xs text-[var(--muted)]">
            No PM2 apps or containers were found. Start an app with <code>fe start</code>, or create
            one from the dashboard.
          </p>
        {/if}
      </div>

      {#if previewDone}
        <p class="rounded-md bg-[var(--accent-soft)] p-2 text-[11px] text-[var(--accent)]">
          Preview ready. Review the summary in the console, then start the migration.
        </p>
      {/if}

      {#if progress || (busy !== "" && busy !== "skip")}
        <div class="space-y-2 rounded-lg border border-[var(--line)] p-3">
          <div class="flex items-center justify-between gap-3 text-xs">
            <span class="font-semibold text-[var(--ink)]">
              {previewDone
                ? "Preview ready"
                : succeeded
                  ? progress?.action === "boot"
                    ? "Boot entry installed"
                    : "Setup finished"
                  : failed
                    ? progress?.action === "boot"
                      ? "Boot entry failed"
                      : progress?.preview
                        ? "Preview failed"
                        : "Setup failed"
                    : label}
            </span>
            <span class="flex items-center gap-2 text-[var(--muted)]">
              {#if progress?.apps_started}
                <span>
                  {progress.apps_started}
                  {progress.apps_started === 1 ? "app" : "apps"}
                </span>
              {/if}
              <span>{succeeded ? "done" : failed ? "stopped" : `${elapsed}s`}</span>
              {#if running}
                <button
                  type="button"
                  class="flex items-center gap-1 font-semibold text-[var(--red)] hover:underline"
                  onclick={() => void cancel()}
                  disabled={cancelling}
                >
                  <X class="h-3 w-3" /> {cancelling ? "Cancelling" : "Cancel"}
                </button>
              {/if}
            </span>
          </div>

          <div class="h-1.5 overflow-hidden rounded-full bg-[var(--surface-muted)]">
            <div
              class="h-full rounded-full {failed
                ? 'bg-[var(--red)]'
                : 'bg-[var(--accent)]'} {running ? 'setup-sweep' : ''}"
              style={running ? "" : "width: 100%"}
            ></div>
          </div>

          <p class="truncate text-[11px] text-[var(--muted)]" title={phase}>{phase}</p>

          {#if running && idle >= 15}
            <p class="text-[11px] text-[var(--amber)]">
              No output for {idle}s. The command may be waiting.
            </p>
          {/if}

          {#if progress && progress.warnings.length > 0}
            <div class="space-y-1 rounded-md bg-[var(--amber-soft)] p-2 text-[11px] text-[var(--amber)]">
              {#each progress.warnings as warning}
                <p class="flex items-start gap-1">
                  <AlertTriangle class="mt-0.5 h-3 w-3 shrink-0" />
                  <span>{warning}</span>
                </p>
              {/each}
            </div>
          {/if}

          <div class="flex items-center gap-2">
            <button
              type="button"
              class="flex flex-1 items-center gap-2 rounded-md px-1 py-1 text-[11px] font-semibold text-[var(--muted)] hover:text-[var(--ink)]"
              onclick={() => (showLog = !showLog)}
              aria-expanded={showLog}
            >
              <ChevronDown
                class={showLog ? "rotate-180 transition-transform" : "transition-transform"}
              />
              Console log
              <span class="ml-auto font-normal">{progress?.lines.length ?? 0} lines</span>
            </button>
            <button
              type="button"
              class="rounded-md p-1 text-[var(--muted)] hover:text-[var(--ink)]"
              title="Copy log"
              onclick={() => void copyLog()}
            >
              {#if copied}<Check class="h-3.5 w-3.5" />{:else}<Copy class="h-3.5 w-3.5" />{/if}
            </button>
            <button
              type="button"
              class="rounded-md p-1 text-[var(--muted)] hover:text-[var(--ink)]"
              title="Download log"
              onclick={downloadLog}
            >
              <Download class="h-3.5 w-3.5" />
            </button>
          </div>

          {#if showLog}
            <pre
              bind:this={consoleEl}
              class="max-h-44 overflow-auto whitespace-pre-wrap rounded-md bg-[var(--surface-muted)] p-2 text-[11px] leading-relaxed text-[var(--muted)]">{output}</pre>
          {/if}
        </div>
      {/if}

      {#if error}
        <p class="rounded-md bg-[var(--red-soft)] p-2 text-xs text-[var(--red)]" role="alert">
          {error}
        </p>
      {/if}

      <div class="flex flex-wrap items-center justify-between gap-2">
        <p class="text-[11px] text-[var(--muted)]">
          Run this again with <code>fe setup --force</code>.
        </p>
        <div class="flex items-center gap-2">
          {#if succeeded}
            {#if progress?.action !== "boot"}
              <Button
                variant="outline"
                size="sm"
                disabled={busy !== ""}
                onclick={() => void run("boot")}
              >
                {#if busy === "boot"}<LoaderCircle class="spin" />{:else}<Power />{/if}
                Install boot entry
              </Button>
            {/if}
            <Button size="sm" onclick={onDone}>View apps</Button>
          {:else if failed || previewDone}
            {#if failed && progress?.action === "boot"}
              <Button
                variant="outline"
                size="sm"
                disabled={busy !== ""}
                onclick={() => void run("boot")}
              >
                {#if busy === "boot"}<LoaderCircle class="spin" />{:else}<Power />{/if}
                Retry boot entry
              </Button>
            {/if}
            <Button variant="ghost" size="sm" onclick={onDone}>Close</Button>
          {:else}
            <Button
              variant="ghost"
              size="sm"
              disabled={busy !== ""}
              onclick={() => void run("skip")}
            >
              {#if busy === "skip"}<LoaderCircle class="spin" />{/if}
              Skip for now
            </Button>
          {/if}
        </div>
      </div>
    </div>
  </Dialog.Content>
</Dialog.Root>

<style>
  .setup-sweep {
    width: 40%;
    animation: setup-sweep 1.4s ease-in-out infinite;
  }

  @keyframes setup-sweep {
    0% {
      margin-left: -40%;
    }
    100% {
      margin-left: 100%;
    }
  }
</style>
