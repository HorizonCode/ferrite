<script lang="ts">
  import {
    ChevronDown,
    ChevronRight,
    FileCode2,
    Folder,
    FolderOpen,
    Home,
    LoaderCircle,
    Plus,
    Server,
    Trash2,
  } from "@lucide/svelte";

  import { api, type CreateProcessRequest, type FsEntry, type FsListing } from "$lib/api";
  import Button from "$lib/components/ui/button/button.svelte";
  import * as Collapsible from "$lib/components/ui/collapsible/index";
  import * as Dialog from "$lib/components/ui/dialog/index";
  import Input from "$lib/components/ui/input/input.svelte";
  import * as Select from "$lib/components/ui/select/index";
  import * as Tabs from "$lib/components/ui/tabs/index";
  import Textarea from "$lib/components/ui/textarea/textarea.svelte";
  import CreateField from "$lib/components/create-field.svelte";
  import SwitchField from "$lib/components/switch-field.svelte";

  type Props = {
    open?: boolean;
    onCreated: () => void;
    onError: (value: unknown) => string;
  };

  let { open = $bindable(false), onCreated, onError }: Props = $props();

  type Mode = "custom" | "container" | "ecosystem";
  type ContainerForm = {
    image: string;
    name: string;
    command: string;
    ports: string;
    healthcheck: string;
    healthInterval: string;
    memory: string;
    cpus: string;
  };

  function blankContainer(): ContainerForm {
    return {
      image: "",
      name: "",
      command: "",
      ports: "",
      healthcheck: "",
      healthInterval: "30s",
      memory: "",
      cpus: "",
    };
  }
  type BrowseTarget = "script" | "cwd" | "ecosystem";
  type EnvRow = { key: string; value: string };
  type ModuleRow = { name: string; script: string; enabled: boolean };
  type TaskRow = { name: string; commands: string };
  type CronTaskRow = { schedule: string; name: string; commands: string };

  type FormState = {
    name: string;
    script: string;
    args: string;
    cwd: string;
    interpreter: string;
    interpreter_args: string;
    exec_mode: string;
    instances: string;
    namespace: string;
    shell: boolean;
    force: boolean;
    envRows: EnvRow[];
    modules: ModuleRow[];
    autorestart: boolean;
    max_restarts: string;
    min_uptime: string;
    restart_delay: string;
    exp_backoff_restart_delay: string;
    stop_exit_codes: string;
    max_memory_restart: string;
    cron_restart: string;
    autostart: boolean;
    kill_timeout: string;
    kill_retry_time: string;
    treekill: boolean;
    wait_ready: boolean;
    listen_timeout: string;
    shutdown_with_message: boolean;
    pre_start_tasks: TaskRow[];
    post_tasks: TaskRow[];
    cron_tasks: CronTaskRow[];
    watch: boolean;
    watch_paths: string;
    ignore_watch: string;
    watch_delay: string;
    watch_options: string;
    out_file: string;
    error_file: string;
    log_file: string;
    pid_file: string;
    merge_logs: boolean;
    log_date_format: string;
    time: boolean;
    log_type: string;
    disable_logs: boolean;
    combine_logs: boolean;
    uid: string;
    gid: string;
    user: string;
    windows_hide: boolean;
    automation: boolean;
    filter_env: string;
    instance_var: string;
    increment_var: string;
    source_map_support: boolean;
    post_update: string;
    vizion: boolean;
    module: boolean;
    healthOn: boolean;
    healthKind: string;
    healthUrl: string;
    healthPort: string;
    healthCommand: string;
    healthInterval: string;
    healthTimeout: string;
    healthRetries: string;
    healthRestart: boolean;
    secrets: string[];
  };

  function blankForm(): FormState {
    return {
      name: "",
      script: "",
      args: "",
      cwd: "",
      interpreter: "",
      interpreter_args: "",
      exec_mode: "fork",
      instances: "1",
      namespace: "default",
      shell: false,
      force: false,
      envRows: [{ key: "", value: "" }],
      modules: [],
      autorestart: true,
      max_restarts: "16",
      min_uptime: "1000",
      restart_delay: "0",
      exp_backoff_restart_delay: "",
      stop_exit_codes: "",
      max_memory_restart: "",
      cron_restart: "",
      autostart: true,
      kill_timeout: "1600",
      kill_retry_time: "",
      treekill: true,
      wait_ready: false,
      listen_timeout: "3000",
      shutdown_with_message: false,
      pre_start_tasks: [{ name: "", commands: "" }],
      post_tasks: [{ name: "", commands: "" }],
      cron_tasks: [{ schedule: "", name: "", commands: "" }],
      watch: false,
      watch_paths: "",
      ignore_watch: "",
      watch_delay: "1000",
      watch_options: "",
      out_file: "",
      error_file: "",
      log_file: "",
      pid_file: "",
      merge_logs: false,
      log_date_format: "",
      time: false,
      log_type: "",
      disable_logs: false,
      combine_logs: false,
      uid: "",
      gid: "",
      user: "",
      windows_hide: false,
      automation: true,
      filter_env: "",
      instance_var: "",
      increment_var: "",
      source_map_support: false,
      post_update: "",
      vizion: true,
      module: false,
      healthOn: false,
      healthKind: "http",
      healthUrl: "",
      healthPort: "",
      healthCommand: "",
      healthInterval: "10000",
      healthTimeout: "2000",
      healthRetries: "3",
      healthRestart: true,
      secrets: [],
    };
  }

  let mode = $state<Mode>("custom");
  let form = $state<FormState>(blankForm());
  let ecosystem = $state({ path: "", env: "", only: "", force: false });
  let advancedOpen = $state(false);
  let submitting = $state(false);
  let error = $state("");
  let secretOptions = $state<string[]>([]);
  let container = $state<ContainerForm>(blankContainer());

  function toggleSecret(name: string) {
    form.secrets = form.secrets.includes(name)
      ? form.secrets.filter((entry) => entry !== name)
      : [...form.secrets, name];
  }

  function healthPayload(): Record<string, unknown> | null {
    const interval = Number.parseInt(form.healthInterval, 10);
    const timeout = Number.parseInt(form.healthTimeout, 10);
    const retries = Number.parseInt(form.healthRetries, 10);
    if (!Number.isFinite(interval) || interval < 100) {
      error = "The health interval must be at least 100 ms.";
      return null;
    }
    if (!Number.isFinite(timeout) || timeout < 100) {
      error = "The health timeout must be at least 100 ms.";
      return null;
    }
    if (!Number.isFinite(retries) || retries < 1) {
      error = "The health check needs at least one retry.";
      return null;
    }
    const payload: Record<string, unknown> = {
      kind: form.healthKind,
      interval,
      timeout,
      retries,
      restart: form.healthRestart,
    };
    if (form.healthKind === "http") {
      const url = form.healthUrl.trim();
      if (!/^https?:\/\//i.test(url)) {
        error = "The health URL must start with http:// or https://.";
        return null;
      }
      payload.url = url;
    } else if (form.healthKind === "tcp") {
      const port = Number.parseInt(form.healthPort, 10);
      if (!Number.isFinite(port) || port < 1 || port > 65535) {
        error = "The health port must be a number from 1 to 65535.";
        return null;
      }
      payload.port = port;
    } else {
      const command = form.healthCommand.trim();
      if (!command) {
        error = "A command health check needs a command.";
        return null;
      }
      payload.command = command;
    }
    return payload;
  }

  let browseTarget = $state<BrowseTarget | null>(null);
  let browsePath = $state("");
  let browseListing = $state<FsListing | null>(null);
  let browseLoading = $state(false);
  let browseError = $state("");

  const browseTitle = $derived(
    browseTarget === "script"
      ? "Choose a script"
      : browseTarget === "ecosystem"
        ? "Choose an ecosystem file"
        : "Choose a working directory",
  );

  const browseHint = $derived(
    browseTarget === "script"
      ? "Pick the file Ferrite should run."
      : browseTarget === "ecosystem"
        ? "Pick a JSON, YAML, TOML, or JavaScript ecosystem file."
        : "Pick the directory the process should run in.",
  );

  function splitList(value: string): string[] {
    return value
      .split(",")
      .map((item) => item.trim())
      .filter(Boolean);
  }

  function setText(target: Record<string, unknown>, key: string, value: string) {
    const text = value.trim();
    if (text) target[key] = text;
  }

  function setDuration(target: Record<string, unknown>, key: string, value: string) {
    const text = value.trim();
    if (text) target[key] = text;
  }

  function addModule() {
    form.modules = [...form.modules, { name: "", script: "", enabled: true }];
  }

  function removeModule(index: number) {
    form.modules = form.modules.filter((_, position) => position !== index);
  }

  function parseEnv(): Record<string, string> {
    const env: Record<string, string> = {};
    for (const row of form.envRows) {
      const key = row.key.trim();
      if (key) env[key] = row.value;
    }
    return env;
  }

  function buildCustomApp(): Record<string, unknown> | null {
    const script = form.script.trim();
    if (!script) {
      error = "Choose a script for the process.";
      return null;
    }

    const app: Record<string, unknown> = {
      script,
      exec_mode: form.exec_mode,
      namespace: form.namespace.trim() || "default",
      shell: form.shell,
      autorestart: form.autorestart,
      autostart: form.autostart,
      treekill: form.treekill,
      wait_ready: form.wait_ready,
      shutdown_with_message: form.shutdown_with_message,
      merge_logs: form.merge_logs,
      time: form.time,
      disable_logs: form.disable_logs,
      combine_logs: form.combine_logs,
      source_map_support: form.source_map_support,
      vizion: form.vizion,
      module: form.module,
      automation: form.automation,
      windows_hide: form.windows_hide,
    };

    setText(app, "name", form.name);
    setText(app, "args", form.args);
    setText(app, "cwd", form.cwd);
    setText(app, "interpreter", form.interpreter);
    setText(app, "interpreter_args", form.interpreter_args);
    setText(app, "instances", form.instances);

    const maxRestarts = form.max_restarts.trim();
    if (maxRestarts) {
      const parsed = Number(maxRestarts);
      if (!Number.isInteger(parsed) || parsed < 0 || parsed > 4_294_967_295) {
        error = "Max restarts must be a whole number.";
        return null;
      }
      app.max_restarts = parsed;
    }

    setText(app, "max_memory_restart", form.max_memory_restart);
    setText(app, "cron_restart", form.cron_restart);
    setDuration(app, "min_uptime", form.min_uptime);
    setDuration(app, "restart_delay", form.restart_delay);
    setDuration(app, "exp_backoff_restart_delay", form.exp_backoff_restart_delay);
    setText(app, "stop_exit_codes", form.stop_exit_codes);
    setDuration(app, "kill_timeout", form.kill_timeout);
    setDuration(app, "kill_retry_time", form.kill_retry_time);
    setDuration(app, "listen_timeout", form.listen_timeout);

    const watchPaths = splitList(form.watch_paths);
    app.watch = form.watch ? (watchPaths.length > 0 ? watchPaths : true) : false;
    setText(app, "ignore_watch", form.ignore_watch);
    setDuration(app, "watch_delay", form.watch_delay);

    if (form.watch_options.trim()) {
      try {
        app.watch_options = JSON.parse(form.watch_options);
      } catch {
        error = "Watch options must be valid JSON.";
        return null;
      }
    }

    setText(app, "out_file", form.out_file);
    setText(app, "error_file", form.error_file);
    setText(app, "log_file", form.log_file);
    setText(app, "pid_file", form.pid_file);
    setText(app, "log_date_format", form.log_date_format);
    setText(app, "log_type", form.log_type);

    setText(app, "uid", form.uid);
    setText(app, "gid", form.gid);
    setText(app, "user", form.user);
    setText(app, "filter_env", form.filter_env);
    setText(app, "instance_var", form.instance_var);
    setText(app, "increment_var", form.increment_var);
    setText(app, "post_update", form.post_update);

    const preStartTasks = taskPayload(form.pre_start_tasks);
    if (preStartTasks.length > 0) app.pre_start_tasks = preStartTasks;
    const postTasks = taskPayload(form.post_tasks);
    if (postTasks.length > 0) app.post_tasks = postTasks;
    for (const task of form.cron_tasks) {
      if (!task.schedule.trim() && !task.name.trim() && !task.commands.trim()) continue;
      if (!task.schedule.trim()) {
        error = "Each cron task needs a schedule, such as */5 * * * *.";
        return null;
      }
      if (!task.commands.trim()) {
        error = "Each cron task needs at least one command.";
        return null;
      }
    }
    const cronTasks = cronPayload(form.cron_tasks);
    if (cronTasks.length > 0) app.cron_tasks = cronTasks;

    const env = parseEnv();
    if (Object.keys(env).length > 0) app.env = env;

    const modules: { name: string; script: string; enabled: boolean }[] = [];
    for (const row of form.modules) {
      const name = row.name.trim();
      const moduleScript = row.script.trim();
      if (!name && !moduleScript) continue;
      if (!name || !moduleScript) {
        error = "Each module needs a name and a script.";
        return null;
      }
      modules.push({ name, script: moduleScript, enabled: row.enabled });
    }
    if (modules.length > 0) app.modules = modules;

    if (form.healthOn) {
      const health = healthPayload();
      if (!health) return null;
      app.health_check = health;
    }
    if (form.secrets.length > 0) app.secrets = form.secrets;
    return app;
  }

  function buildContainerApp(): Record<string, unknown> | null {
    const image = container.image.trim();
    if (!image) {
      error = "Enter a container image, such as redis:7-alpine.";
      return null;
    }
    const cpus = container.cpus.trim();
    if (cpus && (!Number.isFinite(Number(cpus)) || Number(cpus) <= 0)) {
      error = "The CPU limit must be a number such as 0.5.";
      return null;
    }

    const spec: Record<string, unknown> = { image };
    setText(spec, "name", container.name);
    setText(spec, "command", container.command);
    setText(spec, "healthcheck", container.healthcheck);
    setText(spec, "health_interval", container.healthInterval);
    setText(spec, "memory", container.memory);
    setText(spec, "cpus", cpus);
    const ports = splitList(container.ports);
    if (ports.length > 0) spec.ports = ports;

    const app: Record<string, unknown> = {
      containers: [spec],
      namespace: form.namespace.trim() || "default",
    };
    setText(app, "name", form.name);
    if (form.secrets.length > 0) app.secrets = form.secrets;
    return app;
  }

  async function submit(event: SubmitEvent) {
    event.preventDefault();
    if (submitting) return;
    error = "";

    let payload: CreateProcessRequest;
    if (mode === "ecosystem") {
      if (!ecosystem.path.trim()) {
        error = "Choose an ecosystem file.";
        return;
      }
      payload = {
        mode: "ecosystem",
        path: ecosystem.path.trim(),
        env: ecosystem.env.trim() || undefined,
        only: splitList(ecosystem.only),
        force: ecosystem.force,
      };
    } else if (mode === "container") {
      const app = buildContainerApp();
      if (!app) return;
      payload = { mode: "custom", app, force: form.force };
    } else {
      const app = buildCustomApp();
      if (!app) return;
      payload = { mode: "custom", app, force: form.force };
    }

    submitting = true;
    try {
      await api.create(payload);
      open = false;
      onCreated();
    } catch (value) {
      error = onError(value) || "Could not create the process.";
    } finally {
      submitting = false;
    }
  }

  function directoryOf(path: string): string {
    const value = path.trim().replace(/\/+$/, "");
    if (!value) return "";
    const slash = value.lastIndexOf("/");
    if (slash < 0) return "";
    return slash === 0 ? "/" : value.slice(0, slash);
  }

  function isEcosystemFile(name: string): boolean {
    return /\.(js|cjs|mjs|json|ya?ml|toml)$/i.test(name);
  }

  async function loadDirectory(path: string) {
    browseLoading = true;
    browseError = "";
    try {
      const listing = await api.browse(path || undefined);
      browseListing = listing;
      browsePath = listing.path;
    } catch (value) {
      browseListing = null;
      browseError = value instanceof Error ? value.message : String(value);
    } finally {
      browseLoading = false;
    }
  }

  function openBrowser(target: BrowseTarget) {
    browseTarget = target;
    const initial =
      target === "cwd"
        ? form.cwd
        : target === "script"
          ? directoryOf(form.script)
          : directoryOf(ecosystem.path);
    browsePath = initial;
    browseListing = null;
    browseError = "";
    void loadDirectory(initial);
  }

  function browseGo(event: SubmitEvent) {
    event.preventDefault();
    void loadDirectory(browsePath);
  }

  function chooseEntry(entry: FsEntry) {
    if (entry.is_dir) {
      void loadDirectory(entry.path);
      return;
    }
    if (browseTarget === "cwd") {
      browseError = "Choose a directory, not a file.";
      return;
    }
    if (browseTarget === "ecosystem" && !isEcosystemFile(entry.name)) {
      browseError = "Choose a .js, .json, .yaml, .yml, or .toml ecosystem file.";
      return;
    }
    if (browseTarget === "script") form.script = entry.path;
    if (browseTarget === "ecosystem") ecosystem.path = entry.path;
    browseTarget = null;
  }

  function useCurrentFolder() {
    if (browseTarget === "cwd" && browseListing) {
      form.cwd = browseListing.path;
      browseTarget = null;
    }
  }

  function addEnv() {
    form.envRows = [...form.envRows, { key: "", value: "" }];
  }

  function removeEnv(index: number) {
    form.envRows = form.envRows.filter((_, rowIndex) => rowIndex !== index);
    if (form.envRows.length === 0) form.envRows = [{ key: "", value: "" }];
  }

  function addTask(list: "pre" | "post") {
    const row = { name: "", commands: "" };
    if (list === "pre") form.pre_start_tasks = [...form.pre_start_tasks, row];
    else form.post_tasks = [...form.post_tasks, row];
  }

  function removeTask(list: "pre" | "post", index: number) {
    const rows = (list === "pre" ? form.pre_start_tasks : form.post_tasks).filter(
      (_, rowIndex) => rowIndex !== index,
    );
    const next = rows.length > 0 ? rows : [{ name: "", commands: "" }];
    if (list === "pre") form.pre_start_tasks = next;
    else form.post_tasks = next;
  }

  function addCronTask() {
    form.cron_tasks = [...form.cron_tasks, { schedule: "", name: "", commands: "" }];
  }

  function removeCronTask(index: number) {
    const rows = form.cron_tasks.filter((_, rowIndex) => rowIndex !== index);
    form.cron_tasks = rows.length > 0 ? rows : [{ schedule: "", name: "", commands: "" }];
  }

  function taskCommands(value: string): string[] {
    return value
      .split("\n")
      .map((line) => line.trim())
      .filter(Boolean);
  }

  function taskPayload(rows: TaskRow[]) {
    return rows
      .map((task) => {
        const commands = taskCommands(task.commands);
        if (commands.length === 0) return null;
        const name = task.name.trim();
        return name ? { name, commands } : { commands };
      })
      .filter((task): task is { name?: string; commands: string[] } => task !== null);
  }

  function cronPayload(rows: CronTaskRow[]) {
    return rows
      .map((task) => {
        const commands = taskCommands(task.commands);
        const schedule = task.schedule.trim();
        if (!schedule || commands.length === 0) return null;
        const name = task.name.trim();
        return name ? { schedule, name, commands } : { schedule, commands };
      })
      .filter(
        (task): task is { schedule: string; name?: string; commands: string[] } =>
          task !== null,
      );
  }

  $effect(() => {
    if (open) {
      form = blankForm();
      ecosystem = { path: "", env: "", only: "", force: false };
      mode = "custom";
      advancedOpen = false;
      error = "";
      form.secrets = [];
      container = blankContainer();
      void api
        .secrets()
        .then((store) => (secretOptions = [...store.names].sort()))
        .catch(() => (secretOptions = []));
    } else {
      browseTarget = null;
      error = "";
    }
  });
</script>

{#snippet secretsPicker()}
  {#if secretOptions.length > 0}
    <div class="create-field">
      <p class="create-label">Secrets</p>
      <div class="mt-1 flex flex-wrap gap-1">
        {#each secretOptions as name (name)}
          <button
            type="button"
            class="rounded-full border px-2 py-0.5 font-mono text-[11px]"
            class:border-[var(--accent)]={form.secrets.includes(name)}
            class:bg-[var(--accent-soft)]={form.secrets.includes(name)}
            class:text-[var(--accent)]={form.secrets.includes(name)}
            class:border-[var(--line)]={!form.secrets.includes(name)}
            class:text-[var(--muted)]={!form.secrets.includes(name)}
            aria-pressed={form.secrets.includes(name)}
            onclick={() => toggleSecret(name)}
          >
            {name}
          </button>
        {/each}
      </div>
      <p class="create-hint">
        Values come from the secrets store when the process starts. Manage them in Settings.
      </p>
    </div>
  {:else}
    <p class="create-hint">No secrets saved yet. Add them in Settings.</p>
  {/if}
{/snippet}

<Dialog.Root bind:open>
  <Dialog.Content class="create-dialog">
    {#if browseTarget}
      <div class="create-dialog-head">
        <Dialog.Header>
          <Dialog.Title>{browseTitle}</Dialog.Title>
          <Dialog.Description>{browseHint}</Dialog.Description>
        </Dialog.Header>
      </div>

      <div class="create-browser">
        <form class="create-pathbar" onsubmit={browseGo}>
          <Button variant="outline" size="icon" aria-label="Home directory" onclick={() => void loadDirectory("")}>
            <Home />
          </Button>
          <Button
            variant="outline"
            size="icon"
            aria-label="Parent directory"
            disabled={!browseListing?.parent || browseLoading}
            onclick={() => browseListing?.parent && void loadDirectory(browseListing.parent)}
          >
            <ChevronRight class="rotate-180" />
          </Button>
          <Input bind:value={browsePath} aria-label="Server path" placeholder="/path/to/project" />
          <Button type="submit" variant="outline" disabled={browseLoading}>Go</Button>
        </form>

        <div class="create-browser-meta">
          <span><Server /> Server filesystem</span>
          {#if browseListing}
            <span>{browseListing.entries.length} entries</span>
          {/if}
        </div>

        {#if browseError}
          <p class="create-browser-error" role="alert">{browseError}</p>
        {/if}

        <div class="create-browser-list" aria-busy={browseLoading}>
          {#if browseLoading}
            <div class="create-browser-empty"><LoaderCircle class="spin" /> Reading directory…</div>
          {:else if browseListing && browseListing.entries.length > 0}
            {#each browseListing.entries as entry (entry.path)}
              <Button
                variant="ghost"
                class="create-browser-row"
                onclick={() => chooseEntry(entry)}
              >
                <span class="create-browser-icon">
                  {#if entry.is_dir}<Folder />{:else}<FileCode2 />{/if}
                </span>
                <span class="create-browser-name">{entry.name}</span>
                {#if entry.is_dir}
                  <ChevronRight class="create-browser-arrow" />
                {:else if browseTarget === "ecosystem" && !isEcosystemFile(entry.name)}
                  <span class="create-browser-note">not config</span>
                {/if}
              </Button>
            {/each}
          {:else if browseListing}
            <div class="create-browser-empty"><FolderOpen /> This folder is empty.</div>
          {/if}
        </div>

        {#if browseListing?.truncated}
          <p class="create-hint">Showing the first 1,000 entries. Type a path to go deeper.</p>
        {/if}

        <div class="create-dialog-actions">
          <Button variant="outline" onclick={() => (browseTarget = null)}>Back</Button>
          {#if browseTarget === "cwd"}
            <Button onclick={useCurrentFolder} disabled={!browseListing || browseLoading}>
              Use this folder
            </Button>
          {/if}
        </div>
      </div>
    {:else}
      <form class="create-form" onsubmit={submit}>
        <div class="create-dialog-head">
          <Dialog.Header>
            <Dialog.Title>New process</Dialog.Title>
            <Dialog.Description>
              Start a single custom process or launch the apps in an ecosystem file. The daemon runs
              the command, so paths refer to the server.
            </Dialog.Description>
          </Dialog.Header>
        </div>

        <div class="create-dialog-body">
          <Tabs.Root bind:value={mode} class="create-tabs">
            <Tabs.List class="create-tabs-list">
              <Tabs.Trigger value="custom">Custom process</Tabs.Trigger>
              <Tabs.Trigger value="container">Container image</Tabs.Trigger>
              <Tabs.Trigger value="ecosystem">Ecosystem file</Tabs.Trigger>
            </Tabs.List>

            <Tabs.Content value="custom">
              <section class="create-section">
                <div class="create-section-head">
                  <h3>Basics</h3>
                  <p>The command and where it runs.</p>
                </div>
                <div class="create-grid">
                  <CreateField label="Name" hint="Optional; derived from the script when empty.">
                    <Input bind:value={form.name} placeholder="api" />
                  </CreateField>
                  <CreateField label="Namespace">
                    <Input bind:value={form.namespace} placeholder="default" />
                  </CreateField>
                  <CreateField label="Script" class="create-span-2">
                    <div class="create-input-action">
                      <Input bind:value={form.script} placeholder="/srv/app/server.js" />
                      <Button variant="outline" size="sm" onclick={() => openBrowser("script")}>
                        Browse
                      </Button>
                    </div>
                  </CreateField>
                  <CreateField label="Working directory" class="create-span-2">
                    <div class="create-input-action">
                      <Input bind:value={form.cwd} placeholder="/srv/app" />
                      <Button variant="outline" size="sm" onclick={() => openBrowser("cwd")}>
                        Browse
                      </Button>
                    </div>
                  </CreateField>
                  <CreateField label="Arguments" hint="Shell-split; quotes are honoured.">
                    <Input bind:value={form.args} placeholder="--port 3000" />
                  </CreateField>
                  <CreateField label="Interpreter" hint="Optional; defaults to the script type.">
                    <Input bind:value={form.interpreter} placeholder="node" />
                  </CreateField>
                  <CreateField label="Interpreter arguments">
                    <Input bind:value={form.interpreter_args} placeholder="--max-old-space-size=512" />
                  </CreateField>
                  <CreateField label="Instances" hint='A number, or "max" for all CPUs.'>
                    <Input bind:value={form.instances} placeholder="1" />
                  </CreateField>
                  <CreateField label="Execution mode">
                    <Select.Root bind:value={form.exec_mode}>
                      <Select.Trigger><Select.Value placeholder="Fork" /></Select.Trigger>
                      <Select.Content>
                        <Select.Item value="fork">Fork</Select.Item>
                        <Select.Item value="cluster">Cluster</Select.Item>
                      </Select.Content>
                    </Select.Root>
                  </CreateField>
                </div>
                <SwitchField
                  label="Run through a shell"
                  hint="Use a shell to interpret the script and arguments."
                  bind:checked={form.shell}
                />
              </section>

              <section class="create-section">
                <div class="create-section-head">
                  <h3>Environment</h3>
                  <p>Variables passed to the child process.</p>
                </div>
                <div class="create-env-list">
                  {#each form.envRows as row, index}
                    <div class="create-env-row">
                      <Input bind:value={row.key} placeholder="KEY" aria-label={`Environment key ${index + 1}`} />
                      <Input bind:value={row.value} placeholder="value" aria-label={`Environment value ${index + 1}`} />
                      <Button
                        variant="ghost"
                        size="icon"
                        aria-label={`Remove environment variable ${index + 1}`}
                        onclick={() => removeEnv(index)}
                      >
                        <Trash2 />
                      </Button>
                    </div>
                  {/each}
                </div>
                <Button variant="outline" size="sm" onclick={addEnv}>
                  <Plus /> Add variable
                </Button>

                {@render secretsPicker()}
              </section>

              <section class="create-section">
                <div class="create-section-head">
                  <h3>Modules</h3>
                  <p>Extra processes that start and stop with this app. Each one can be switched off later.</p>
                </div>
                <div class="create-env-list">
                  {#each form.modules as row, index}
                    <div class="create-module-row">
                      <Input
                        bind:value={row.name}
                        placeholder="name"
                        aria-label={`Module name ${index + 1}`}
                      />
                      <Input
                        bind:value={row.script}
                        placeholder="./module.js"
                        aria-label={`Module script ${index + 1}`}
                      />
                      <SwitchField label="On" bind:checked={row.enabled} />
                      <Button
                        variant="ghost"
                        size="icon"
                        aria-label={`Remove module ${index + 1}`}
                        onclick={() => removeModule(index)}
                      >
                        <Trash2 />
                      </Button>
                    </div>
                  {/each}
                </div>
                <Button variant="outline" size="sm" onclick={addModule}>
                  <Plus /> Add module
                </Button>
              </section>

              <section class="create-section">
                <div class="create-section-head">
                  <h3>Restart and health</h3>
                  <p>How Ferrite supervises the process after it exits.</p>
                </div>
                <div class="create-grid">
                  <CreateField label="Max restarts">
                    <Input bind:value={form.max_restarts} inputmode="numeric" />
                  </CreateField>
                  <CreateField label="Min uptime" hint="Duration such as 1000, 2s, or 1m.">
                    <Input bind:value={form.min_uptime} />
                  </CreateField>
                  <CreateField label="Restart delay">
                    <Input bind:value={form.restart_delay} />
                  </CreateField>
                  <CreateField label="Exponential backoff">
                    <Input bind:value={form.exp_backoff_restart_delay} placeholder="optional" />
                  </CreateField>
                  <CreateField label="Stop exit codes" hint="Comma-separated, e.g. 0,143.">
                    <Input bind:value={form.stop_exit_codes} />
                  </CreateField>
                  <CreateField label="Max memory restart" hint="e.g. 300M or 1G.">
                    <Input bind:value={form.max_memory_restart} />
                  </CreateField>
                  <CreateField label="Cron restart">
                    <Input bind:value={form.cron_restart} placeholder="0 3 * * *" />
                  </CreateField>
                  <CreateField label="Kill timeout">
                    <Input bind:value={form.kill_timeout} />
                  </CreateField>
                  <CreateField label="Kill retry time">
                    <Input bind:value={form.kill_retry_time} placeholder="optional" />
                  </CreateField>
                  <CreateField label="Listen timeout" hint="Used with wait-ready.">
                    <Input bind:value={form.listen_timeout} />
                  </CreateField>
                </div>
                <div class="create-switches">
                  <SwitchField label="Autorestart" hint="Restart when the process exits unexpectedly." bind:checked={form.autorestart} />
                  <SwitchField label="Autostart" hint="Restore this process on daemon start." bind:checked={form.autostart} />
                  <SwitchField label="Kill process tree" hint="Stop child processes with the app." bind:checked={form.treekill} />
                  <SwitchField label="Wait for ready" hint="Wait for the app to report readiness." bind:checked={form.wait_ready} />
                  <SwitchField label="Shutdown message" hint="Send a shutdown message instead of a signal." bind:checked={form.shutdown_with_message} />
                </div>
              </section>

              <section class="create-section">
                <div class="create-section-head">
                  <h3>Health check</h3>
                  <p>Probe the app while it runs, and restart it when the probe keeps failing.</p>
                </div>
                <SwitchField
                  label="Check this process"
                  hint="The daemon probes it about a second after start, then on the interval."
                  bind:checked={form.healthOn}
                />
                {#if form.healthOn}
                  <div class="create-grid">
                    <CreateField label="Check type">
                      <Select.Root bind:value={form.healthKind}>
                        <Select.Trigger><Select.Value placeholder="HTTP" /></Select.Trigger>
                        <Select.Content>
                          <Select.Item value="http">HTTP</Select.Item>
                          <Select.Item value="tcp">TCP port</Select.Item>
                          <Select.Item value="command">Command</Select.Item>
                        </Select.Content>
                      </Select.Root>
                    </CreateField>
                    {#if form.healthKind === "http"}
                      <CreateField label="URL" hint="A status code from 200 to 399 is healthy.">
                        <Input
                          bind:value={form.healthUrl}
                          placeholder="http://127.0.0.1:3000/health"
                        />
                      </CreateField>
                    {:else if form.healthKind === "tcp"}
                      <CreateField label="Port" hint="An open TCP port is healthy.">
                        <Input bind:value={form.healthPort} inputmode="numeric" placeholder="3000" />
                      </CreateField>
                    {:else}
                      <CreateField
                        label="Command"
                        hint="Exit code 0 is healthy; it runs in the app's folder."
                      >
                        <Input
                          bind:value={form.healthCommand}
                          placeholder="curl -fsS localhost:3000/health"
                        />
                      </CreateField>
                    {/if}
                    <CreateField label="Interval (ms)">
                      <Input bind:value={form.healthInterval} inputmode="numeric" />
                    </CreateField>
                    <CreateField label="Timeout (ms)">
                      <Input bind:value={form.healthTimeout} inputmode="numeric" />
                    </CreateField>
                    <CreateField
                      label="Retries"
                      hint="Failed checks in a row before the app counts as unhealthy."
                    >
                      <Input bind:value={form.healthRetries} inputmode="numeric" />
                    </CreateField>
                  </div>
                  <SwitchField
                    label="Restart when unhealthy"
                    hint="Restarts count against max restarts; after that the app is errored."
                    bind:checked={form.healthRestart}
                  />
                {/if}
              </section>

              <section class="create-section">
                <div class="create-section-head">
                  <h3>Watch</h3>
                  <p>Reload the process when files change.</p>
                </div>
                <SwitchField label="Watch files" hint="Empty paths watch the working directory." bind:checked={form.watch} />
                {#if form.watch}
                  <div class="create-grid">
                    <CreateField label="Watch paths" hint="Comma-separated paths.">
                      <Input bind:value={form.watch_paths} placeholder="src, config" />
                    </CreateField>
                    <CreateField label="Ignore paths" hint="Space-separated globs.">
                      <Input bind:value={form.ignore_watch} placeholder="node_modules .git" />
                    </CreateField>
                    <CreateField label="Watch delay">
                      <Input bind:value={form.watch_delay} />
                    </CreateField>
                    <CreateField label="Watch options (JSON)">
                      <Textarea
                        bind:value={form.watch_options}
                        placeholder={'{"usePolling": true}'}
                      />
                    </CreateField>
                  </div>
                {/if}
              </section>

              <section class="create-section">
                <div class="create-section-head">
                  <h3>Logs</h3>
                  <p>Files and formatting for stdout, stderr, and pid output.</p>
                </div>
                <div class="create-grid">
                  <CreateField label="Stdout file"><Input bind:value={form.out_file} placeholder="default" /></CreateField>
                  <CreateField label="Stderr file"><Input bind:value={form.error_file} placeholder="default" /></CreateField>
                  <CreateField label="Combined log file"><Input bind:value={form.log_file} placeholder="optional" /></CreateField>
                  <CreateField label="PID file"><Input bind:value={form.pid_file} placeholder="default" /></CreateField>
                  <CreateField label="Log date format"><Input bind:value={form.log_date_format} placeholder="YYYY-MM-DD HH:mm:ss" /></CreateField>
                  <CreateField label="Log type"><Input bind:value={form.log_type} placeholder="optional" /></CreateField>
                </div>
                <div class="create-switches">
                  <SwitchField label="Merge logs" hint="Combine stdout and stderr." bind:checked={form.merge_logs} />
                  <SwitchField label="Timestamp log lines" bind:checked={form.time} />
                  <SwitchField label="Disable logs" bind:checked={form.disable_logs} />
                  <SwitchField label="Combine logs" bind:checked={form.combine_logs} />
                </div>
              </section>

              <Collapsible.Root bind:open={advancedOpen} class="create-advanced">
                <Collapsible.Trigger>
                  <span>Advanced settings</span>
                  <ChevronDown class={advancedOpen ? "rotate-180 transition-transform" : "transition-transform"} />
                </Collapsible.Trigger>
                <Collapsible.Content>
                  <section class="create-section">
                    <div class="create-grid">
                      <CreateField label="User"><Input bind:value={form.user} placeholder="optional" /></CreateField>
                      <CreateField label="UID"><Input bind:value={form.uid} placeholder="optional" /></CreateField>
                      <CreateField label="GID"><Input bind:value={form.gid} placeholder="optional" /></CreateField>
                      <CreateField label="Environment filter" hint="Space-separated variable names.">
                        <Input bind:value={form.filter_env} placeholder="PATH HOME" />
                      </CreateField>
                      <CreateField label="Instance variable"><Input bind:value={form.instance_var} placeholder="APP_INSTANCE" /></CreateField>
                      <CreateField label="Increment variable"><Input bind:value={form.increment_var} placeholder="optional" /></CreateField>
                      <CreateField label="Post-update command"><Input bind:value={form.post_update} placeholder="optional" /></CreateField>
                      <CreateField
                        label="Pre-start tasks"
                        hint="Each task runs before every start and restart; its name shows in the status. One command per line."
                        class="create-span-2"
                      >
                        <div class="create-env-list">
                          {#each form.pre_start_tasks as task, index}
                            <div class="create-task-row">
                              <Input
                                bind:value={task.name}
                                placeholder="name (optional)"
                                aria-label={`Pre-start task name ${index + 1}`}
                              />
                              <Textarea
                                bind:value={task.commands}
                                placeholder="bun install"
                                rows={2}
                                aria-label={`Pre-start task commands ${index + 1}`}
                              />
                              <Button
                                variant="ghost"
                                size="icon"
                                aria-label={`Remove pre-start task ${index + 1}`}
                                onclick={() => removeTask("pre", index)}
                              >
                                <Trash2 />
                              </Button>
                            </div>
                          {/each}
                        </div>
                        <Button variant="outline" size="sm" onclick={() => addTask("pre")}>
                          <Plus /> Add task
                        </Button>
                      </CreateField>
                      <CreateField
                        label="Post-start tasks"
                        hint="Each task runs after the app starts; its name shows in the status. One command per line."
                        class="create-span-2"
                      >
                        <div class="create-env-list">
                          {#each form.post_tasks as task, index}
                            <div class="create-task-row">
                              <Input
                                bind:value={task.name}
                                placeholder="name (optional)"
                                aria-label={`Post-start task name ${index + 1}`}
                              />
                              <Textarea
                                bind:value={task.commands}
                                placeholder="curl -fsS http://localhost:3000/health"
                                rows={2}
                                aria-label={`Post-start task commands ${index + 1}`}
                              />
                              <Button
                                variant="ghost"
                                size="icon"
                                aria-label={`Remove post-start task ${index + 1}`}
                                onclick={() => removeTask("post", index)}
                              >
                                <Trash2 />
                              </Button>
                            </div>
                          {/each}
                        </div>
                        <Button variant="outline" size="sm" onclick={() => addTask("post")}>
                          <Plus /> Add task
                        </Button>
                      </CreateField>
                      <CreateField
                        label="Cron tasks"
                        hint="Each task runs on its five-field cron schedule while the app is managed."
                        class="create-span-2"
                      >
                        <div class="create-env-list">
                          {#each form.cron_tasks as task, index}
                            <div class="create-cron-row">
                              <Input
                                bind:value={task.schedule}
                                placeholder="*/5 * * * *"
                                aria-label={`Cron task schedule ${index + 1}`}
                              />
                              <Input
                                bind:value={task.name}
                                placeholder="name (optional)"
                                aria-label={`Cron task name ${index + 1}`}
                              />
                              <Textarea
                                bind:value={task.commands}
                                placeholder="bun run backup"
                                rows={2}
                                aria-label={`Cron task commands ${index + 1}`}
                              />
                              <Button
                                variant="ghost"
                                size="icon"
                                aria-label={`Remove cron task ${index + 1}`}
                                onclick={() => removeCronTask(index)}
                              >
                                <Trash2 />
                              </Button>
                            </div>
                          {/each}
                        </div>
                        <Button variant="outline" size="sm" onclick={addCronTask}>
                          <Plus /> Add cron task
                        </Button>
                      </CreateField>
                    </div>
                    <div class="create-switches">
                      <SwitchField label="Automation" hint="Expose Ferrite's automation API." bind:checked={form.automation} />
                      <SwitchField label="Windows hide" hint="Hide the console window on Windows." bind:checked={form.windows_hide} />
                      <SwitchField label="Source-map support" bind:checked={form.source_map_support} />
                      <SwitchField label="Vizion" hint="Track source-control metadata." bind:checked={form.vizion} />
                      <SwitchField label="Module" hint="Treat this as a Ferrite module." bind:checked={form.module} />
                      <SwitchField label="Force start" hint="Replace an existing process with the same name." bind:checked={form.force} />
                    </div>
                  </section>
                </Collapsible.Content>
              </Collapsible.Root>
            </Tabs.Content>

            <Tabs.Content value="container">
            <section class="create-section">
              <div class="create-section-head">
                <h3>Container image</h3>
                <p>
                  Ferrite runs the image with Docker, Podman or nerdctl, streams its logs and
                  removes it on stop.
                </p>
              </div>
              <div class="create-grid">
                <CreateField
                  label="Image"
                  hint="Such as redis:7-alpine, nginx:1.27 or ghcr.io/acme/api:1.4."
                  class="create-span-2"
                >
                  <Input bind:value={container.image} placeholder="redis:7-alpine" />
                </CreateField>
                <CreateField label="Process name" hint="Optional; the daemon derives it from the image.">
                  <Input bind:value={form.name} placeholder="redis" />
                </CreateField>
                <CreateField label="Namespace">
                  <Input bind:value={form.namespace} placeholder="default" />
                </CreateField>
                <CreateField label="Container name" hint="Optional; defaults to fe-<id>-<app>.">
                  <Input bind:value={container.name} placeholder="optional" />
                </CreateField>
                <CreateField label="Command" hint="Optional; replaces the image command.">
                  <Input bind:value={container.command} placeholder="redis-server --appendonly yes" />
                </CreateField>
                <CreateField label="Ports" hint="Comma-separated, host:container." class="create-span-2">
                  <Input bind:value={container.ports} placeholder="6379:6379" />
                </CreateField>
              </div>
            </section>

            <section class="create-section">
              <div class="create-section-head">
                <h3>Container limits</h3>
                <p>Passed to the engine when the container starts.</p>
              </div>
              <div class="create-grid">
                <CreateField
                  label="Health command"
                  hint="The engine runs it inside the container; exit 0 means healthy."
                  class="create-span-2"
                >
                  <Input bind:value={container.healthcheck} placeholder="redis-cli ping" />
                </CreateField>
                <CreateField label="Health interval" hint="Such as 30s or 1m.">
                  <Input bind:value={container.healthInterval} />
                </CreateField>
                <CreateField label="Memory limit" hint="Such as 512m or 1g.">
                  <Input bind:value={container.memory} placeholder="512m" />
                </CreateField>
                <CreateField label="CPU limit" hint="Such as 0.5 or 2.">
                  <Input bind:value={container.cpus} placeholder="0.5" />
                </CreateField>
              </div>
            </section>

            <section class="create-section">
              <div class="create-section-head">
                <h3>Access</h3>
                <p>Secrets and start options for this container.</p>
              </div>
              {@render secretsPicker()}
              <SwitchField
                label="Force start"
                hint="Replace an existing process with the same name."
                bind:checked={form.force}
              />
            </section>
          </Tabs.Content>

          <Tabs.Content value="ecosystem">
              <section class="create-section">
                <div class="create-section-head">
                  <h3>Ecosystem file</h3>
                  <p>Ferrite reads the file on the server and starts the selected apps.</p>
                </div>
                <div class="create-grid">
                  <CreateField label="File" class="create-span-2">
                    <div class="create-input-action">
                      <Input bind:value={ecosystem.path} placeholder="/srv/app/ecosystem.config.js" />
                      <Button variant="outline" size="sm" onclick={() => openBrowser("ecosystem")}>
                        Browse
                      </Button>
                    </div>
                  </CreateField>
                  <CreateField label="Deployment environment" hint="Selects an env_<name> block when present.">
                    <Input bind:value={ecosystem.env} placeholder="production" />
                  </CreateField>
                  <CreateField label="Only apps" hint="Comma-separated names; empty starts all.">
                    <Input bind:value={ecosystem.only} placeholder="api, worker" />
                  </CreateField>
                </div>
                <SwitchField label="Force start" hint="Replace existing processes with the same names." bind:checked={ecosystem.force} />
                <p class="create-note">
                  JavaScript ecosystem files are evaluated with Node.js on the daemon host. JSON,
                  YAML, and TOML files are read directly.
                </p>
              </section>
            </Tabs.Content>
          </Tabs.Root>
          {#if error}
            <p class="create-error" role="alert">{error}</p>
          {/if}
        </div>

        <div class="create-dialog-actions">
          <Button variant="outline" onclick={() => (open = false)}>Cancel</Button>
          <Button type="submit" disabled={submitting}>
            {#if submitting}<LoaderCircle class="spin" />{:else}<Plus />{/if}
            {mode === "ecosystem"
              ? "Start ecosystem"
              : mode === "container"
                ? "Start container"
                : "Create process"}
          </Button>
        </div>
      </form>
    {/if}
  </Dialog.Content>
</Dialog.Root>
