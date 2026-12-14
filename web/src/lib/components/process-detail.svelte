<script lang="ts">
  import {
    ArrowLeft,
    Eraser,
    Eye,
    EyeOff,
    LoaderCircle,
    Pencil,
    Play,
    RefreshCw,
    RotateCcw,
    Square,
    Terminal,
    Trash,
  } from "@lucide/svelte";

  import { api, type Action, type ProcessModule, type ProcessRecord, type ProcessTask } from "$lib/api";
  import ActionTooltip from "$lib/components/action-tooltip.svelte";
  import HistoryChart from "$lib/components/history-chart.svelte";
  import Button from "$lib/components/ui/button/button.svelte";
  import {
    formatCpu,
    formatDuration,
    formatMemory,
    formatTimestamp,
    formatUptime,
    isRunning,
    statusLabel,
  } from "$lib/format";

  type Props = {
    record: ProcessRecord | null;
    processId: number;
    loading: boolean;
    busy?: string;
    onBack: () => void;
    onOpenLog: () => void;
    onAction: (action: Action) => void;
    /** Ask the page to reload the record after a module switch. */
    onModuleChanged?: () => void | Promise<void>;
    /** Modules installed on this host, to choose from when one is added. */
    installed?: ProcessRecord[];
  };

  type DeclarationRow = {
    label: string;
    value: string;
    mono?: boolean;
  };

  type DeclarationGroup = {
    title: string;
    rows: DeclarationRow[];
  };

  let {
    record,
    processId,
    loading,
    busy,
    onBack,
    onOpenLog,
    onAction,
    onModuleChanged,
    installed = [],
  }: Props = $props();

  function taskLines(tasks: ProcessTask[]): string {
    if (tasks.length === 0) return "—";
    return tasks
      .map((task) =>
        [task.schedule, task.name, task.commands.join(" && ")]
          .filter((part): part is string => Boolean(part))
          .join(" · "),
      )
      .join("\n");
  }

  let revealEnv = $state(false);
  let moduleBusy = $state<string | null>(null);
  let moduleError = $state("");

  async function toggleModule(name: string, enabled: boolean) {
    const target = record;
    if (!target || moduleBusy !== null) return;
    moduleBusy = name;
    moduleError = "";
    try {
      await api.setModule(target.id, name, enabled);
      await onModuleChanged?.();
    } catch (value) {
      moduleError = value instanceof Error ? value.message : String(value);
    } finally {
      moduleBusy = null;
    }
  }

  /** One module in the list that is sent to the daemon. */
  type ModuleDraft = {
    name: string;
    script: string;
    enabled: boolean;
    args: string[];
    env: Record<string, string>;
  };
  /** The edit form: env as `KEY=VALUE` lines, args on one line. */
  type ModuleForm = {
    name: string;
    script: string;
    enabled: boolean;
    env: string;
    args: string;
  };

  const modules = $derived(record?.modules ?? []);
  const enabledModules = $derived(modules.filter((module) => module.enabled).length);
  /** Installed modules that this app does not use yet. */
  const availableModules = $derived(
    installed.filter((candidate) => !modules.some((own) => own.name === candidate.name)),
  );
  let moduleDraft = $state<ModuleForm | null>(null);
  /** Name of the module being edited; null while a new module is added. */
  let moduleEditKey = $state<string | null>(null);

  function moduleList(): ModuleDraft[] {
    return modules.map((module) => ({
      name: module.name,
      script: module.script,
      enabled: module.enabled,
      args: module.args ?? [],
      env: module.env ?? {},
    }));
  }

  /** `KEY=VALUE` lines to an object. A bad line stops the save. */
  function parseModuleEnv(text: string): Record<string, string> {
    const env: Record<string, string> = {};
    for (const raw of text.split("\n")) {
      const line = raw.trim();
      if (!line) continue;
      const index = line.indexOf("=");
      if (index <= 0) {
        throw new Error(`Use KEY=VALUE for each environment line: ${line}`);
      }
      env[line.slice(0, index).trim()] = line.slice(index + 1);
    }
    return env;
  }

  function splitModuleArgs(text: string): string[] {
    return text.trim() ? text.trim().split(/\s+/) : [];
  }

  async function saveModules(next: ModuleDraft[]) {
    const target = record;
    if (!target) return;
    moduleBusy = "form";
    moduleError = "";
    try {
      await api.setModules(target.id, next);
      await onModuleChanged?.();
      moduleDraft = null;
      moduleEditKey = null;
    } catch (value) {
      moduleError = value instanceof Error ? value.message : String(value);
    } finally {
      moduleBusy = null;
    }
  }

  function startAddModule() {
    const first = availableModules[0];
    moduleDraft = {
      name: first?.name ?? "",
      script: first?.script ?? "",
      enabled: true,
      env: "",
      args: "",
    };
    moduleEditKey = null;
    moduleError = "";
  }

  /** Take the name and the script of one installed module. */
  function chooseModule(name: string) {
    const option = availableModules.find((candidate) => candidate.name === name);
    if (!moduleDraft) return;
    moduleDraft.name = option?.name ?? "";
    moduleDraft.script = option?.script ?? "";
  }

  function startEditModule(module: ProcessModule) {
    moduleDraft = {
      name: module.name,
      script: module.script,
      enabled: module.enabled,
      env: Object.entries(module.env ?? {})
        .map(([key, value]) => `${key}=${value}`)
        .join("\n"),
      args: (module.args ?? []).join(" "),
    };
    moduleEditKey = module.name;
    moduleError = "";
  }

  function cancelModuleEdit() {
    moduleDraft = null;
    moduleEditKey = null;
    moduleError = "";
  }

  function submitModule() {
    const draft = moduleDraft;
    if (!draft) return;
    const name = draft.name.trim();
    const script = draft.script.trim();
    if (!name || !script) {
      moduleError = "Choose an installed module first.";
      return;
    }
    let env: Record<string, string>;
    try {
      env = parseModuleEnv(draft.env);
    } catch (value) {
      moduleError = value instanceof Error ? value.message : String(value);
      return;
    }
    const next = moduleList().filter((module) => module.name !== moduleEditKey);
    if (next.some((module) => module.name === name)) {
      moduleError = `A module named ${name} already exists.`;
      return;
    }
    next.push({ name, script, enabled: draft.enabled, args: splitModuleArgs(draft.args), env });
    void saveModules(next);
  }

  function removeModule(name: string) {
    void saveModules(moduleList().filter((module) => module.name !== name));
  }

  const history = $derived(record?.history ?? []);
  const cpuValues = $derived(history.map((sample) => sample.cpu));
  const memoryValues = $derived(history.map((sample) => sample.memory));
  const cpuPeak = $derived(cpuValues.length ? Math.max(...cpuValues) : 0);
  const memoryPeak = $derived(memoryValues.length ? Math.max(...memoryValues) : 0);
  const envEntries = $derived(
    Object.entries(record?.env ?? {}).sort(([left], [right]) => left.localeCompare(right)),
  );

  const groups = $derived.by(() => {
    const r = record;
    if (!r) return [];

    const runtime: DeclarationRow[] = [
      { label: "id", value: String(r.id), mono: true },
      { label: "namespace", value: r.namespace, mono: true },
      { label: "script", value: r.script, mono: true },
      { label: "args", value: r.args.length ? r.args.join(" ") : "—", mono: true },
      { label: "cwd", value: r.cwd, mono: true },
      { label: "exec mode", value: r.exec_mode, mono: true },
      {
        label: "instances",
        value: r.exec_mode === "cluster" ? `${r.instances} workers` : "single process",
        mono: true,
      },
      {
        label: "interpreter",
        value: r.interpreter ?? "none (direct execution)",
        mono: true,
      },
      {
        label: "interpreter args",
        value: r.interpreter_args.length ? r.interpreter_args.join(" ") : "—",
        mono: true,
      },
      { label: "user", value: r.user ?? "—", mono: true },
      { label: "module", value: r.module ? "yes" : "no", mono: true },
    ];

    const supervision: DeclarationRow[] = [
      { label: "autostart", value: r.autostart ? "yes" : "no", mono: true },
      { label: "autorestart", value: r.autorestart ? "yes" : "no", mono: true },
      { label: "max restarts", value: String(r.max_restarts), mono: true },
      { label: "min uptime", value: formatDuration(r.min_uptime), mono: true },
      { label: "restart delay", value: formatDuration(r.restart_delay), mono: true },
      {
        label: "exp backoff",
        value: r.exp_backoff_restart_delay
          ? formatDuration(r.exp_backoff_restart_delay)
          : "off",
        mono: true,
      },
      {
        label: "max memory",
        value: r.max_memory_restart ?? "off",
        mono: true,
      },
      { label: "cron restart", value: r.cron_restart ?? "off", mono: true },
      { label: "kill timeout", value: formatDuration(r.kill_timeout), mono: true },
      { label: "treekill", value: r.treekill ? "yes" : "no", mono: true },
      { label: "wait ready", value: r.wait_ready ? "yes" : "no", mono: true },
      { label: "listen timeout", value: formatDuration(r.listen_timeout), mono: true },
      {
        label: "shutdown message",
        value: r.shutdown_with_message ? "yes" : "no",
        mono: true,
      },
      {
        label: "pre-start tasks",
        value: taskLines(r.pre_start_tasks),
        mono: true,
      },
      {
        label: "post-start tasks",
        value: taskLines(r.post_tasks),
        mono: true,
      },
      { label: "cron tasks", value: taskLines(r.cron_tasks), mono: true },
    ];

    const health = r.health;
    if (health && (health.target !== "" || health.last_check_at > 0)) {
      supervision.push(
        { label: "health", value: health.status, mono: true },
        { label: "health check", value: `${health.kind} ${health.target}`.trim(), mono: true },
        { label: "health checks", value: String(health.checks), mono: true },
        {
          label: "health failures",
          value: String(health.failures),
          mono: true,
        },
        {
          label: "health restarts",
          value: String(health.restarts),
          mono: true,
        },
        {
          label: "last ok",
          value: health.last_ok_at ? formatTimestamp(health.last_ok_at) : "—",
          mono: true,
        },
        { label: "health error", value: health.detail ?? "—", mono: true },
      );
    }

    const outputs: DeclarationRow[] = [
      { label: "watching", value: r.watching ? "yes" : "no", mono: true },
      {
        label: "ignore watch",
        value: r.ignore_watch.length ? r.ignore_watch.join(", ") : "—",
        mono: true,
      },
      { label: "out log", value: r.out_log_path, mono: true },
      { label: "error log", value: r.err_log_path, mono: true },
      { label: "pid file", value: r.pid_path, mono: true },
      { label: "version", value: r.version ?? "—", mono: true },
    ];

    const result: DeclarationGroup[] = [
      { title: "Runtime", rows: runtime },
      { title: "Supervision", rows: supervision },
      { title: "Watch and output", rows: outputs },
    ];

    const containers = r.containers ?? [];
    if (containers.length > 0) {
      const rows: DeclarationRow[] = [];
      for (const [index, container] of containers.entries()) {
        const prefix = containers.length > 1 ? `container ${index + 1} ` : "";
        rows.push({ label: `${prefix}image`, value: container.image, mono: true });
        rows.push({ label: `${prefix}engine`, value: container.engine ?? "auto", mono: true });
        rows.push({ label: `${prefix}name`, value: container.name ?? "—", mono: true });
        rows.push({
          label: `${prefix}ports`,
          value: container.ports.length ? container.ports.join(", ") : "—",
          mono: true,
        });
        rows.push({
          label: `${prefix}volumes`,
          value: container.volumes.length ? container.volumes.join(", ") : "—",
          mono: true,
        });
        rows.push({ label: `${prefix}memory limit`, value: container.memory ?? "none", mono: true });
        rows.push({ label: `${prefix}cpu limit`, value: container.cpus ?? "none", mono: true });
        rows.push({
          label: `${prefix}healthcheck`,
          value: container.healthcheck ?? "none",
          mono: true,
        });
        rows.push({
          label: `${prefix}health interval`,
          value: container.health_interval ?? "—",
          mono: true,
        });
      }
      result.push({ title: "Container", rows });
    }

    if (r.vcs) {
      result.push({
        title: "Source",
        rows: [
          { label: "branch", value: r.vcs.branch ?? "—", mono: true },
          { label: "revision", value: r.vcs.revision ?? "—", mono: true },
          { label: "remote", value: r.vcs.remote ?? "—", mono: true },
          { label: "dirty", value: r.vcs.dirty ? "yes" : "no", mono: true },
          { label: "last commit", value: r.vcs.last_commit ?? "—", mono: true },
        ],
      });
    }

    return result;
  });
</script>

<section class="process-detail">
  <a
    class="detail-back"
    href="/"
    onclick={(event) => {
      event.preventDefault();
      onBack();
    }}
  >
    <ArrowLeft />
    runtime ledger
  </a>

  {#if !record}
    <div class="detail-state">
      <p class="detail-kicker">process {processId}</p>
      <h1>{loading ? "Reading runtime" : "Process not found"}</h1>
      <p>
        {loading
          ? "The daemon is returning the current process ledger."
          : "This process is no longer in the daemon ledger."}
      </p>
      <Button variant="outline" size="sm" onclick={onBack}>Back to ledger</Button>
    </div>
  {:else}
    <header class="detail-head">
      <div class="detail-identity">
        <p class="detail-kicker">process declaration / id {record.id}</p>
        <div class="detail-name-row">
          <span class="status-dot status-{record.status}" aria-hidden="true"></span>
          <h1>{record.name}</h1>
          <span class="status-pill status-{record.status}">
            <span class="status-dot"></span>
            {statusLabel(record.status)}
          </span>
        </div>
        <p class="detail-script" title={record.script}>
          {record.script}{#if record.args.length}&nbsp;{record.args.join(" ")}{/if}
        </p>
        <div class="detail-meta">
          <span>{record.namespace}</span>
          <span>PID {record.pid ?? "—"}</span>
          <span>{record.exec_mode === "cluster" ? `${record.instances} workers` : "fork"}</span>
          <span>{formatUptime(record.uptime)} uptime</span>
        </div>
      </div>
      <div class="detail-actions">
        <Button variant="outline" size="sm" onclick={onOpenLog}>
          <Terminal />
          Output
        </Button>
        {#if isRunning(record)}
          <ActionTooltip
            label={`Restart ${record.name}`}
            tooltip="Restart process"
            disabled={busy !== undefined}
            onclick={() => onAction("restart")}
          >
            {#if busy === "restart"}<LoaderCircle class="spin" />{:else}<RotateCcw />{/if}
          </ActionTooltip>
          <ActionTooltip
            label={`Reload ${record.name}`}
            tooltip="Reload process"
            disabled={busy !== undefined}
            onclick={() => onAction("reload")}
          >
            {#if busy === "reload"}<LoaderCircle class="spin" />{:else}<RefreshCw />{/if}
          </ActionTooltip>
          <ActionTooltip
            label={`Stop ${record.name}`}
            tooltip="Stop process"
            disabled={busy !== undefined}
            onclick={() => onAction("stop")}
          >
            {#if busy === "stop"}<LoaderCircle class="spin" />{:else}<Square />{/if}
          </ActionTooltip>
        {:else if record.status === "stopping"}
          <ActionTooltip label={`${record.name} is stopping`} tooltip="Stopping process" disabled>
            <LoaderCircle class="spin" />
          </ActionTooltip>
        {:else}
          <ActionTooltip
            label={`Start ${record.name}`}
            tooltip="Start process"
            class="start-button"
            disabled={busy !== undefined}
            onclick={() => onAction("start")}
          >
            {#if busy === "start"}<LoaderCircle class="spin" />{:else}<Play />{/if}
          </ActionTooltip>
        {/if}
        <ActionTooltip
          label={`Reset restart counter for ${record.name}`}
          tooltip="Reset restart counter"
          disabled={busy !== undefined}
          onclick={() => onAction("reset")}
        >
          {#if busy === "reset"}<LoaderCircle class="spin" />{:else}<Eraser />{/if}
        </ActionTooltip>
        <ActionTooltip
          label={`Delete ${record.name}`}
          tooltip="Delete process"
          class="danger"
          disabled={busy !== undefined}
          onclick={() => onAction("delete")}
        >
          {#if busy === "delete"}<LoaderCircle class="spin" />{:else}<Trash />{/if}
        </ActionTooltip>
      </div>
    </header>

    <div class="detail-stats" aria-label="Current process resources">
      <div class="detail-stat">
        <span>CPU</span>
        <strong>{formatCpu(record.cpu)}</strong>
        <small>peak {history.length ? formatCpu(cpuPeak) : "—"}</small>
      </div>
      <div class="detail-stat">
        <span>Memory</span>
        <strong>{formatMemory(record.memory)}</strong>
        <small>peak {history.length ? formatMemory(memoryPeak) : "—"}</small>
      </div>
      <div class="detail-stat">
        <span>Uptime</span>
        <strong>{formatUptime(record.uptime)}</strong>
        <small>restarted {record.restart_count} times</small>
      </div>
      <div class="detail-stat">
        <span>Unstable</span>
        <strong>{record.unstable_restarts}</strong>
        <small>restarts under min uptime</small>
      </div>
    </div>

    <section class="detail-section modules-section" aria-labelledby="modules-title">
      <div class="detail-section-head">
        <div>
          <p class="kicker">Modules</p>
          <h2 id="modules-title">Process modules</h2>
        </div>
        <div class="module-head-actions">
          <span class="detail-section-note">{enabledModules} of {modules.length} on</span>
          <button
            class="module-action"
            type="button"
            disabled={moduleBusy !== null || moduleDraft !== null || availableModules.length === 0}
            onclick={startAddModule}
          >
            Add module
          </button>
        </div>
      </div>
      {#if installed.length === 0 && !moduleDraft}
        <p class="module-empty">
          No modules are installed. Run {`fe install <package>`} in a terminal, then add it here.
        </p>
      {:else if modules.length === 0 && !moduleDraft}
        <p class="module-empty">
          No modules. Add one to run a helper process with this app, for example a git updater or
          a watchdog.
        </p>
      {/if}
      <ul class="module-list">
        {#each modules as module (module.name)}
          <li class="module-row" class:is-off={!module.enabled}>
            {#if moduleEditKey === module.name && moduleDraft}
              <form
                class="module-form"
                onsubmit={(event) => {
                  event.preventDefault();
                  submitModule();
                }}
              >
                <span class="module-name">{moduleDraft.name}</span>
                <code class="module-script" title={moduleDraft.script}>{moduleDraft.script}</code>
                <textarea
                  class="module-input is-lines"
                  bind:value={moduleDraft.env}
                  aria-label="Module environment"
                  placeholder="KEY=VALUE per line"
                  rows="2"
                ></textarea>
                <input
                  class="module-input is-wide"
                  bind:value={moduleDraft.args}
                  aria-label="Module arguments"
                  placeholder="arguments, for example --once"
                />
                <button
                  class="module-action is-primary"
                  type="submit"
                  disabled={moduleBusy !== null}
                >
                  Save
                </button>
                <button class="module-action" type="button" onclick={cancelModuleEdit}>Cancel</button>
              </form>
            {:else}
              <div class="module-identity">
                <span class="module-name">{module.name}</span>
                <code class="module-script" title={module.script}>{module.script}</code>
                {#if (module.args ?? []).length || Object.keys(module.env ?? {}).length}
                  <span class="module-config">
                    {[
                      ...(module.args ?? []),
                      ...Object.entries(module.env ?? {}).map(([key, value]) => `${key}=${value}`),
                    ].join(" · ")}
                  </span>
                {/if}
              </div>
              <div class="module-state">
                <span class="status-pill status-{module.status}">
                  <span class="status-dot"></span>
                  {statusLabel(module.status)}
                </span>
                {#if module.pid !== null}
                  <span class="module-meta">PID {module.pid}</span>
                {/if}
                {#if module.restarts > 0}
                  <span class="module-meta">{module.restarts} restarts</span>
                {/if}
                <button
                  class="module-icon"
                  type="button"
                  title="Edit"
                  aria-label={`Edit module ${module.name}`}
                  disabled={moduleBusy !== null}
                  onclick={() => startEditModule(module)}
                >
                  <Pencil />
                </button>
                <button
                  class="module-icon"
                  type="button"
                  title="Remove"
                  aria-label={`Remove module ${module.name}`}
                  disabled={moduleBusy !== null}
                  onclick={() => removeModule(module.name)}
                >
                  <Trash />
                </button>
                {#if moduleBusy === module.name}
                  <span class="module-busy"><LoaderCircle class="spin" /></span>
                {/if}
                <button
                  class="module-switch"
                  class:is-on={module.enabled}
                  type="button"
                  role="switch"
                  aria-checked={module.enabled}
                  aria-label={`${module.enabled ? "Disable" : "Enable"} module ${module.name}`}
                  disabled={moduleBusy !== null}
                  onclick={() => toggleModule(module.name, !module.enabled)}
                >
                  <span class="module-switch-thumb"></span>
                </button>
              </div>
            {/if}
          </li>
        {/each}
        {#if moduleDraft && moduleEditKey === null}
          <li class="module-row">
            <form
              class="module-form"
              onsubmit={(event) => {
                event.preventDefault();
                submitModule();
              }}
            >
              <select
                class="module-input is-wide"
                aria-label="Installed module"
                value={moduleDraft.name}
                onchange={(event) => chooseModule(event.currentTarget.value)}
              >
                <option value="">Choose an installed module</option>
                {#each availableModules as option (option.name)}
                  <option value={option.name}>{option.name} · {option.script}</option>
                {/each}
              </select>
              <textarea
                class="module-input is-lines"
                bind:value={moduleDraft.env}
                aria-label="New module environment"
                placeholder="KEY=VALUE per line"
                rows="2"
              ></textarea>
              <input
                class="module-input is-wide"
                bind:value={moduleDraft.args}
                aria-label="New module arguments"
                placeholder="arguments, for example --once"
              />
              <button
                class="module-action is-primary"
                type="submit"
                disabled={moduleBusy !== null || !moduleDraft.name}
              >
                Install
              </button>
              <button class="module-action" type="button" onclick={cancelModuleEdit}>Cancel</button>
            </form>
          </li>
        {/if}
      </ul>
      {#if moduleError}
        <p class="module-error" role="alert">{moduleError}</p>
      {/if}
      <p class="module-hint">
        A module starts and stops with the app. An installed module brings its own script.
      </p>
    </section>

    <div class="detail-grid">
      <div class="detail-main">
        <section class="detail-section" aria-labelledby="history-title">
          <div class="detail-section-head">
            <div>
              <p class="kicker">History</p>
              <h2 id="history-title">Resource samples</h2>
            </div>
            <span class="detail-section-note">{history.length} / 60 samples</span>
          </div>
          {#if history.length}
            <div class="history-grid">
              <HistoryChart
                label="CPU"
                values={cpuValues}
                format={formatCpu}
                tone="accent"
              />
              <HistoryChart
                label="Memory"
                values={memoryValues}
                format={formatMemory}
                tone="blue"
              />
            </div>
          {:else}
            <p class="detail-empty-copy">
              No samples have been collected for this process yet. History appears after the
              supervisor's first sampling pass.
            </p>
          {/if}
        </section>

        <section class="detail-section" aria-labelledby="declaration-title">
          <div class="detail-section-head">
            <div>
              <p class="kicker">Declaration</p>
              <h2 id="declaration-title">Effective start options</h2>
            </div>
            <span class="detail-section-note">normalized by the daemon</span>
          </div>
          <div class="declaration-groups">
            {#each groups as group (group.title)}
              <section class="declaration-group">
                <h3>{group.title}</h3>
                <dl>
                  {#each group.rows as row (row.label)}
                    <div class="declaration-row">
                      <dt>{row.label}</dt>
                      <dd class:is-mono={row.mono}>{row.value}</dd>
                    </div>
                  {/each}
                </dl>
              </section>
            {/each}
          </div>
          {#if record.health &&
            record.health.status === "unhealthy" &&
            record.status === "errored" &&
            record.max_restarts > 0 &&
            record.health.restarts >= record.max_restarts}
            <p class="detail-empty-copy">
              Health restarts reached max restarts ({record.max_restarts}), so Ferrite stopped
              restarting the app. Fix the check, then restart or reset the process.
            </p>
          {/if}
        </section>
      </div>

      <aside class="detail-side">
        <section class="detail-section" aria-labelledby="environment-title">
          <div class="detail-section-head">
            <div>
              <p class="kicker">Environment</p>
              <h2 id="environment-title">Env keys</h2>
            </div>
            <span class="detail-section-note">{envEntries.length} keys</span>
          </div>
          <div class="detail-env-actions">
            <Button
              class="env-toggle"
              variant="ghost"
              size="sm"
              onclick={() => (revealEnv = !revealEnv)}
            >
              {#if revealEnv}<EyeOff /> Hide values{:else}<Eye /> Show values{/if}
            </Button>
          </div>
          <div class="env-list">
            {#each envEntries as [key, value] (key)}
              <div class="env-row">
                <code>{key}</code>
                <span class:is-hidden={!revealEnv}>{revealEnv ? value || "—" : "••••••"}</span>
              </div>
            {:else}
              <p class="detail-empty-copy">No environment keys declared.</p>
            {/each}
          </div>
          <p class="env-note">
            Values are hidden by default. This is the effective environment handed to the
            process.
          </p>
        </section>

        <section class="detail-section" aria-labelledby="lifecycle-title">
          <div class="detail-section-head">
            <div>
              <p class="kicker">Lifecycle</p>
              <h2 id="lifecycle-title">This run</h2>
            </div>
          </div>
          <dl class="lifecycle-list">
            <div>
              <dt>created</dt>
              <dd>{formatTimestamp(record.created_at)}</dd>
            </div>
            <div>
              <dt>pids</dt>
              <dd>{record.pids.length ? record.pids.join(", ") : record.pid ?? "—"}</dd>
            </div>
            <div>
              <dt>last exit</dt>
              <dd>
                {record.exit_code !== null ? `code ${record.exit_code}` : "—"}
                {#if record.exit_signal}<span> / {record.exit_signal}</span>{/if}
              </dd>
            </div>
          </dl>
        </section>
      </aside>
    </div>
  {/if}
</section>
