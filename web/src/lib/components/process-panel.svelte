<script lang="ts">
  import { LoaderCircle, Play, Plus, Square } from "@lucide/svelte";

  import type { Action, ProcessRecord } from "$lib/api";
  import ProcessRow from "$lib/components/process-row.svelte";
  import Button from "$lib/components/ui/button/button.svelte";
  import { isRunning } from "$lib/format";

  type NamespaceAction = "start" | "stop";

  type Props = {
    records: ProcessRecord[];
    loading: boolean;
    selected: number | null;
    busy: Record<number, string>;
    namespaceBusy: Record<string, string>;
    onSelect: (id: number | null) => void;
    onOpenProcess: (id: number) => void;
    onAction: (id: number, action: Action) => void;
    onNamespaceAction: (namespace: string, action: NamespaceAction) => void;
    onCreate: () => void;
  };

  let {
    records,
    loading,
    selected,
    busy,
    namespaceBusy,
    onSelect,
    onOpenProcess,
    onAction,
    onNamespaceAction,
    onCreate,
  }: Props = $props();

  const namespaces = $derived.by(() => {
    const groups = new Map<string, ProcessRecord[]>();
    for (const record of records) {
      const group = groups.get(record.namespace);
      if (group) group.push(record);
      else groups.set(record.namespace, [record]);
    }
    return [...groups.entries()]
      .map(([name, group]) => ({
        name,
        total: group.length,
        running: group.filter(isRunning).length,
        canStart: group.some((record) => !isRunning(record) && record.status !== "stopping"),
        canStop: group.some(isRunning),
        blocked: group.some((record) => busy[record.id] !== undefined),
        busy: namespaceBusy[name],
      }))
      .sort((left, right) => left.name.localeCompare(right.name));
  });
</script>

<section class="panel process-panel" aria-labelledby="process-title">
  <header class="panel-head">
    <div>
      <h2 id="process-title">Processes</h2>
      <p class="panel-subtitle">The working set on this host</p>
    </div>
    <div class="panel-actions">
      <Button size="sm" onclick={onCreate}>
        <Plus />
        New process
      </Button>
      <span class="panel-count">{records.length}</span>
    </div>
  </header>

  {#if records.length === 0}
    <div class="empty-state">
      {#if loading}
        <p class="empty-title">Reading the runtime…</p>
        <p class="empty-copy">The first sync is in flight.</p>
      {:else}
        <p class="empty-title">No processes yet</p>
        <p class="empty-copy">
          Use <strong>New process</strong> above, or start one with <code>fe start app.js</code>. It
          will appear here automatically.
        </p>
      {/if}
    </div>
  {:else}
    <div class="namespace-bar" aria-label="Namespace controls">
      <div class="namespace-bar-heading">
        <span class="namespace-bar-title">Namespaces</span>
        <span class="namespace-bar-note">start or stop a whole group</span>
      </div>
      <div class="namespace-list">
        {#each namespaces as namespace (namespace.name)}
          <div
            class="namespace-item"
            class:is-busy={namespace.busy !== undefined}
            aria-label={`${namespace.name}: ${namespace.running} of ${namespace.total} running`}
          >
            <span class="namespace-id" title={namespace.name}>
              <span class="namespace-name">{namespace.name}</span>
              <span class="namespace-count">{namespace.running}/{namespace.total}</span>
            </span>
            <button
              class="namespace-action start"
              type="button"
              aria-label={`Start all processes in ${namespace.name}`}
              title={`Start all in ${namespace.name}`}
              disabled={!namespace.canStart || namespace.blocked || namespace.busy !== undefined}
              onclick={() => onNamespaceAction(namespace.name, "start")}
            >
              {#if namespace.busy === "start"}<LoaderCircle class="spin" />{:else}<Play />{/if}
              <span>Start</span>
            </button>
            <button
              class="namespace-action stop"
              type="button"
              aria-label={`Stop all processes in ${namespace.name}`}
              title={`Stop all in ${namespace.name}`}
              disabled={!namespace.canStop || namespace.blocked || namespace.busy !== undefined}
              onclick={() => onNamespaceAction(namespace.name, "stop")}
            >
              {#if namespace.busy === "stop"}<LoaderCircle class="spin" />{:else}<Square />{/if}
              <span>Stop</span>
            </button>
          </div>
        {/each}
      </div>
    </div>
    <div class="process-columns" aria-hidden="true">
      <span>Process</span>
      <span>PID</span>
      <span>Uptime</span>
      <span>Restarts</span>
      <span>CPU</span>
      <span>Memory</span>
      <span>Actions</span>
    </div>
    <div class="process-list" role="list">
      {#each records as record (record.id)}
        <ProcessRow
          {record}
          selected={selected === record.id}
          busy={busy[record.id]}
          onOpen={() => onOpenProcess(record.id)}
          onToggleOutput={() => onSelect(selected === record.id ? null : record.id)}
          onAction={(action) => onAction(record.id, action)}
        />
      {/each}
    </div>
  {/if}
</section>
