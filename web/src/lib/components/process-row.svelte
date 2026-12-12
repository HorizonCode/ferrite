<script lang="ts">
  import {
    Eraser,
    LoaderCircle,
    Play,
    RefreshCw,
    RotateCcw,
    Square,
    Terminal,
    Trash,
  } from "@lucide/svelte";

  import type { Action, ProcessRecord } from "$lib/api";
  import {
    formatCpu,
    formatMemory,
    formatUptime,
    isRunning,
    sparkHeights,
    statusLabel,
  } from "$lib/format";
  import ActionTooltip from "$lib/components/action-tooltip.svelte";

  type Props = {
    record: ProcessRecord;
    selected: boolean;
    busy?: string;
    onOpen: () => void;
    onToggleOutput: () => void;
    onAction: (action: Action) => void;
  };

  let { record, selected, busy, onOpen, onToggleOutput, onAction }: Props = $props();

  const spark = $derived(sparkHeights(record));

  const health = $derived(record.health ?? null);
  const healthOn = $derived(
    health !== null && (health.target !== "" || health.last_check_at > 0),
  );
  const healthLabel = $derived(
    health?.status === "healthy"
      ? "healthy"
      : health?.status === "unhealthy"
        ? `failing${health.failures > 1 ? ` x${health.failures}` : ""}`
        : "checking",
  );
  const healthTitle = $derived(
    health
      ? [
          `health ${health.status}`,
          `${health.kind} ${health.target}`,
          `${health.checks} checks`,
          health.restarts > 0 ? `${health.restarts} restarts` : "",
          health.detail ?? "",
        ]
          .filter(Boolean)
          .join(" / ")
      : "",
  );
</script>

<article
  class="process-row"
  class:is-selected={selected}
  aria-busy={busy !== undefined}
  role="listitem"
>
  <div class="process-identity">
    <div class="process-name-row">
      <span class="status-dot status-{record.status}" aria-hidden="true"></span>
      <h3>
        <a
          class="process-name-link"
          href={`/process/${record.id}`}
          onclick={(event) => {
            event.preventDefault();
            onOpen();
          }}
        >
          {record.name}
        </a>
      </h3>
      <span class="process-status status-text-{record.status}">{statusLabel(record.status)}</span>
      {#if healthOn}
        <span
          class="inline-flex items-center gap-1 rounded-full px-1.5 py-0.5 text-[10px] font-semibold uppercase tracking-wide"
          class:bg-[var(--green-soft)]={health?.status === "healthy"}
          class:text-[var(--green)]={health?.status === "healthy"}
          class:bg-[var(--red-soft)]={health?.status === "unhealthy"}
          class:text-[var(--red)]={health?.status === "unhealthy"}
          class:bg-[var(--surface-muted)]={health?.status === "unknown"}
          class:text-[var(--muted)]={health?.status === "unknown"}
          title={healthTitle}
        >
          <span
            class="h-1.5 w-1.5 rounded-full"
            class:bg-[var(--green)]={health?.status === "healthy"}
            class:bg-[var(--red)]={health?.status === "unhealthy"}
            class:bg-[var(--muted)]={health?.status === "unknown"}
          ></span>
          {healthLabel}
        </span>
      {/if}
      {#if record.current_task}
        <span class="process-task">{record.current_task}</span>
      {/if}
    </div>
    <p class="process-script" title={record.script}>{record.script}</p>
    <p class="process-meta">
      <span>{record.namespace}</span>
      <span>ID {record.id}</span>
      {#if record.exec_mode === "cluster"}
        <span>{record.instances} workers</span>
      {:else}
        <span>single process</span>
      {/if}
    </p>
  </div>

  <div class="process-cell" data-label="PID">
    <span>{record.pid ?? "—"}</span>
  </div>

  <div class="process-cell" data-label="Uptime">
    <span>{formatUptime(record.uptime)}</span>
  </div>

  <div class="process-cell" data-label="Restarts">
    <span>{record.restart_count}</span>
  </div>

  <div class="process-cell process-cpu" data-label="CPU">
    <span>{formatCpu(record.cpu)}</span>
    {#if spark.length > 0}
      <div class="sparkline" aria-hidden="true">
        {#each spark as height}
          <span style={`height: ${height}%`}></span>
        {/each}
      </div>
    {/if}
  </div>

  <div class="process-cell" data-label="Memory">
    <span>{formatMemory(record.memory)}</span>
  </div>

  <div class="process-actions">
    <ActionTooltip
      label={`Open output for ${record.name}`}
      tooltip="Open output stream"
      class={selected ? "is-active" : undefined}
      onclick={onToggleOutput}
    >
      <Terminal />
    </ActionTooltip>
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
</article>
