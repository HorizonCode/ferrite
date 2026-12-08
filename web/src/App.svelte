<script lang="ts">
  import { onMount } from "svelte";
  import {
    Activity,
    Cpu,
    KeyRound,
    MemoryStick,
    RefreshCw,
    RotateCcw,
    Square,
    Terminal,
    Trash2,
    X,
  } from "@lucide/svelte";

  import {
    api,
    ApiError,
    getToken,
    saveToken,
    type Action,
    type LogEvent,
    type ProcessRecord,
  } from "$lib/api";
  import Badge from "$lib/components/ui/badge/badge.svelte";
  import Button from "$lib/components/ui/button/button.svelte";
  import Card from "$lib/components/ui/card/card.svelte";
  import CardContent from "$lib/components/ui/card/card-content.svelte";
  import CardDescription from "$lib/components/ui/card/card-description.svelte";
  import CardHeader from "$lib/components/ui/card/card-header.svelte";
  import CardTitle from "$lib/components/ui/card/card-title.svelte";
  import Input from "$lib/components/ui/input/input.svelte";
  import { cn } from "$lib/utils";

  interface LogLine {
    text: string;
    err: boolean;
  }

  let records = $state<ProcessRecord[]>([]);
  let error = $state("");
  let loading = $state(true);
  let refreshing = $state(false);
  let connected = $state(false);
  let selected = $state<number | null>(null);
  let logLines = $state<LogLine[]>([]);
  let busy = $state<Record<number, string>>({});
  let showToken = $state(false);
  let tokenDraft = $state(getToken());
  let tokenVersion = $state(0);
  let logBox: HTMLDivElement | undefined = $state();

  const selectedRecord = $derived(records.find((r) => r.id === selected) ?? null);
  const online = $derived(records.filter((r) => r.status === "online").length);
  const totalCpu = $derived(records.reduce((sum, r) => sum + r.cpu, 0));
  const totalMemory = $derived(records.reduce((sum, r) => sum + r.memory, 0));

  function describeError(value: unknown): string {
    if (value instanceof ApiError && value.status === 401) {
      showToken = true;
      return "Authentication required: save the web token, then retry.";
    }
    return value instanceof Error ? value.message : String(value);
  }

  async function refresh() {
    if (refreshing) return;
    refreshing = true;
    try {
      records = await api.list();
      connected = true;
      if (error.startsWith("Authentication required")) error = "";
    } catch (value) {
      connected = false;
      error = describeError(value);
    } finally {
      refreshing = false;
      loading = false;
    }
  }

  function setBusy(id: number, action: string | null) {
    const next = { ...busy };
    if (action) next[id] = action;
    else delete next[id];
    busy = next;
  }

  async function act(id: number, action: Action) {
    if (action === "delete" && !window.confirm("Delete this process?")) return;
    setBusy(id, action);
    try {
      await api.action(id, action);
      if (action === "delete" && selected === id) selected = null;
      await refresh();
    } catch (value) {
      error = describeError(value);
    } finally {
      setBusy(id, null);
    }
  }

  function applyToken() {
    saveToken(tokenDraft.trim());
    showToken = false;
    tokenVersion += 1;
    void refresh();
  }

  onMount(() => {
    void refresh();
    const timer = setInterval(refresh, 2000);
    return () => clearInterval(timer);
  });

  $effect(() => {
    const id = selected;
    void tokenVersion;
    logLines = [];
    if (id === null) return;

    const source = new EventSource(api.logUrl(id));
    source.onmessage = (event) => {
      let data: LogEvent;
      try {
        data = JSON.parse(event.data) as LogEvent;
      } catch {
        return;
      }
      if (data.channel !== "log_out" && data.channel !== "log_err") return;
      const line = { text: data.line ?? "", err: data.channel === "log_err" };
      logLines = [...logLines.slice(-499), line];
    };
    return () => source.close();
  });

  $effect(() => {
    if (logBox && logLines.length > 0) {
      logBox.scrollTop = logBox.scrollHeight;
    }
  });

  function formatUptime(ms: number): string {
    if (!ms) return "—";
    const seconds = Math.floor(ms / 1000);
    if (seconds < 60) return `${seconds}s`;
    const minutes = Math.floor(seconds / 60);
    if (minutes < 60) return `${minutes}m ${seconds % 60}s`;
    const hours = Math.floor(minutes / 60);
    if (hours < 24) return `${hours}h ${minutes % 60}m`;
    return `${Math.floor(hours / 24)}d ${hours % 24}h`;
  }

  function formatMemory(bytes: number): string {
    if (bytes < 1024 * 1024) return `${Math.round(bytes / 1024)} KB`;
    return `${(bytes / 1024 / 1024).toFixed(1)} MB`;
  }

  function formatCpu(value: number): string {
    return value < 10 ? `${value.toFixed(1)}%` : `${value.toFixed(0)}%`;
  }

  const statusStyles: Record<string, string> = {
    online: "border-emerald-500/30 bg-emerald-500/10 text-emerald-400",
    launching: "border-amber-500/30 bg-amber-500/10 text-amber-400",
    stopping: "border-amber-500/30 bg-amber-500/10 text-amber-400",
    stopped: "border-border bg-muted text-muted-foreground",
    errored: "border-red-500/30 bg-red-500/10 text-red-400",
    "one-launch-status": "border-sky-500/30 bg-sky-500/10 text-sky-400",
  };

  const statusDots: Record<string, string> = {
    online: "bg-emerald-400",
    launching: "bg-amber-400",
    stopping: "bg-amber-400",
    stopped: "bg-zinc-500",
    errored: "bg-red-400",
    "one-launch-status": "bg-sky-400",
  };
</script>

<div class="min-h-screen">
  <header class="sticky top-0 z-10 border-b border-border/70 bg-background/80 backdrop-blur">
    <div class="mx-auto flex max-w-7xl flex-wrap items-center gap-3 px-6 py-3">
      <div class="flex size-9 items-center justify-center rounded-lg bg-emerald-500/15 text-base font-bold text-emerald-400 ring-1 ring-emerald-500/30">
        F
      </div>
      <div class="mr-2">
        <h1 class="text-sm font-semibold leading-tight">Ferrite</h1>
        <p class="text-xs text-muted-foreground">process manager</p>
      </div>

      <span class="flex items-center gap-1.5 rounded-full border border-border/70 px-2.5 py-1 text-xs text-muted-foreground">
        <span class={cn("size-1.5 rounded-full", connected ? "bg-emerald-400" : "bg-red-400")}></span>
        {connected ? "daemon connected" : "daemon offline"}
      </span>

      <div class="ml-auto flex items-center gap-2">
        <Button variant="ghost" size="sm" onclick={() => (showToken = !showToken)}>
          <KeyRound />
          Token
        </Button>
        <Button variant="outline" size="sm" onclick={refresh} disabled={refreshing}>
          <RefreshCw class={refreshing ? "animate-spin" : ""} />
          Refresh
        </Button>
      </div>
    </div>

    {#if showToken}
      <form
        class="border-t border-border/70 bg-muted/20"
        onsubmit={(event) => {
          event.preventDefault();
          applyToken();
        }}
      >
        <div class="mx-auto flex max-w-7xl flex-wrap items-center gap-2 px-6 py-2.5">
          <Input
            bind:value={tokenDraft}
            type="password"
            placeholder="Bearer token (leave empty to clear)"
            class="max-w-xs"
            aria-label="Web API token"
          />
          <Button type="submit" size="sm">Save token</Button>
          <Button type="button" variant="ghost" size="sm" onclick={() => (showToken = false)}>
            Cancel
          </Button>
          <span class="text-xs text-muted-foreground">
            Required only when <code class="font-mono">fe web --token</code> is used.
          </span>
        </div>
      </form>
    {/if}
  </header>

  <main class="mx-auto max-w-7xl space-y-6 px-6 py-6">
    {#if error}
      <div class="flex items-start justify-between gap-4 rounded-lg border border-red-500/30 bg-red-500/10 px-4 py-3 text-sm text-red-300">
        <span>{error}</span>
        <button class="text-red-300/70 hover:text-red-200" onclick={() => (error = "")} aria-label="Dismiss">
          <X class="size-4" />
        </button>
      </div>
    {/if}

    <section class="grid gap-4 sm:grid-cols-2 lg:grid-cols-4">
      <Card>
        <CardContent class="flex items-center gap-3 p-5">
          <span class="flex size-9 items-center justify-center rounded-lg bg-muted text-muted-foreground">
            <Activity class="size-4" />
          </span>
          <div>
            <p class="text-xs text-muted-foreground">Processes</p>
            <p class="text-2xl font-semibold leading-tight">{records.length}</p>
          </div>
        </CardContent>
      </Card>
      <Card>
        <CardContent class="flex items-center gap-3 p-5">
          <span class="flex size-9 items-center justify-center rounded-lg bg-emerald-500/10 text-emerald-400">
            <Activity class="size-4" />
          </span>
          <div>
            <p class="text-xs text-muted-foreground">Online</p>
            <p class="text-2xl font-semibold leading-tight">
              {online}<span class="text-sm font-normal text-muted-foreground">/{records.length}</span>
            </p>
          </div>
        </CardContent>
      </Card>
      <Card>
        <CardContent class="flex items-center gap-3 p-5">
          <span class="flex size-9 items-center justify-center rounded-lg bg-sky-500/10 text-sky-400">
            <Cpu class="size-4" />
          </span>
          <div>
            <p class="text-xs text-muted-foreground">CPU</p>
            <p class="text-2xl font-semibold leading-tight">{formatCpu(totalCpu)}</p>
          </div>
        </CardContent>
      </Card>
      <Card>
        <CardContent class="flex items-center gap-3 p-5">
          <span class="flex size-9 items-center justify-center rounded-lg bg-violet-500/10 text-violet-400">
            <MemoryStick class="size-4" />
          </span>
          <div>
            <p class="text-xs text-muted-foreground">Memory</p>
            <p class="text-2xl font-semibold leading-tight">{formatMemory(totalMemory)}</p>
          </div>
        </CardContent>
      </Card>
    </section>

    <Card>
      <CardHeader class="flex-row items-center justify-between space-y-0 pb-5">
        <div>
          <CardTitle>Processes</CardTitle>
          <CardDescription>Live state, refreshed every two seconds.</CardDescription>
        </div>
        <span class="text-xs text-muted-foreground">{records.length} managed</span>
      </CardHeader>
      <CardContent class="p-0">
        <div class="overflow-x-auto">
          <table class="w-full min-w-[860px] text-left text-sm">
            <thead class="border-y border-border/60 bg-muted/30 text-xs uppercase tracking-wide text-muted-foreground">
              <tr>
                <th class="px-6 py-2.5 font-medium">Process</th>
                <th class="px-3 py-2.5 font-medium">Status</th>
                <th class="px-3 py-2.5 font-medium">PID</th>
                <th class="px-3 py-2.5 font-medium">Uptime</th>
                <th class="px-3 py-2.5 font-medium">Restarts</th>
                <th class="px-3 py-2.5 font-medium">CPU</th>
                <th class="px-3 py-2.5 font-medium">Memory</th>
                <th class="px-6 py-2.5 text-right font-medium">Actions</th>
              </tr>
            </thead>
            <tbody>
              {#if records.length === 0}
                <tr>
                  <td colspan="8" class="px-6 py-12 text-center text-sm text-muted-foreground">
                    {#if loading}
                      Loading processes…
                    {:else}
                      No processes are managed yet. Start one with <code class="font-mono text-foreground">fe start app.js</code>.
                    {/if}
                  </td>
                </tr>
              {/if}
              {#each records as record (record.id)}
                <tr class="border-b border-border/50 transition-colors last:border-0 hover:bg-muted/30">
                  <td class="px-6 py-3">
                    <div class="flex flex-col">
                      <span class="font-medium">{record.name}</span>
                      <span class="text-xs text-muted-foreground">
                        {record.namespace}
                        {record.exec_mode === "cluster" ? ` · ${record.instances}×` : ""}
                        {` · id ${record.id}`}
                      </span>
                    </div>
                  </td>
                  <td class="px-3 py-3">
                    <Badge class={statusStyles[record.status] ?? ""}>
                      <span class={cn("size-1.5 rounded-full", statusDots[record.status] ?? "bg-zinc-500")}></span>
                      {record.status}
                    </Badge>
                  </td>
                  <td class="px-3 py-3 font-mono text-xs text-muted-foreground">{record.pid ?? "—"}</td>
                  <td class="px-3 py-3 text-muted-foreground">{formatUptime(record.uptime)}</td>
                  <td class="px-3 py-3 text-muted-foreground">{record.restart_count}</td>
                  <td class="px-3 py-3 text-muted-foreground">{formatCpu(record.cpu)}</td>
                  <td class="px-3 py-3 text-muted-foreground">{formatMemory(record.memory)}</td>
                  <td class="px-6 py-3">
                    <div class="flex items-center justify-end gap-1">
                      <Button
                        variant="ghost"
                        size="icon"
                        title="Logs"
                        aria-label={`Logs for ${record.name}`}
                        onclick={() => (selected = selected === record.id ? null : record.id)}
                      >
                        <Terminal />
                      </Button>
                      <Button
                        variant="ghost"
                        size="icon"
                        title="Restart"
                        aria-label={`Restart ${record.name}`}
                        disabled={busy[record.id] !== undefined}
                        onclick={() => act(record.id, "restart")}
                      >
                        <RotateCcw />
                      </Button>
                      <Button
                        variant="ghost"
                        size="icon"
                        title="Reload"
                        aria-label={`Reload ${record.name}`}
                        disabled={busy[record.id] !== undefined}
                        onclick={() => act(record.id, "reload")}
                      >
                        <RefreshCw />
                      </Button>
                      <Button
                        variant="ghost"
                        size="icon"
                        title="Stop"
                        aria-label={`Stop ${record.name}`}
                        disabled={busy[record.id] !== undefined}
                        onclick={() => act(record.id, "stop")}
                      >
                        <Square />
                      </Button>
                      <Button
                        variant="ghost"
                        size="icon"
                        title="Delete"
                        aria-label={`Delete ${record.name}`}
                        class="text-muted-foreground hover:text-red-400"
                        disabled={busy[record.id] !== undefined}
                        onclick={() => act(record.id, "delete")}
                      >
                        <Trash2 />
                      </Button>
                    </div>
                  </td>
                </tr>
              {/each}
            </tbody>
          </table>
        </div>
      </CardContent>
    </Card>

    {#if selectedRecord}
      <Card>
        <CardHeader class="flex-row items-center justify-between space-y-0 pb-4">
          <div class="flex flex-col gap-1">
            <CardTitle class="flex items-center gap-2">
              <Terminal class="size-4 text-muted-foreground" />
              {selectedRecord.name}
            </CardTitle>
            <CardDescription class="font-mono">{selectedRecord.script}</CardDescription>
          </div>
          <Button variant="ghost" size="icon" onclick={() => (selected = null)} aria-label="Close logs">
            <X />
          </Button>
        </CardHeader>
        <CardContent class="p-0">
          <div
            bind:this={logBox}
            class="h-72 overflow-auto rounded-b-xl border-t border-border/60 bg-black/50 p-4 font-mono text-xs leading-relaxed"
          >
            {#if logLines.length === 0}
              <p class="text-muted-foreground">Waiting for output…</p>
            {/if}
            {#each logLines as line}
              <div class={cn("whitespace-pre-wrap break-words", line.err ? "text-red-400" : "text-zinc-300")}>
                {line.text}
              </div>
            {/each}
          </div>
        </CardContent>
      </Card>
    {/if}

    <footer class="pb-4 text-center text-xs text-muted-foreground">
      Ferrite · UI embedded in the binary · API at <code class="font-mono">/api</code>
    </footer>
  </main>
</div>
