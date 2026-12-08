<script lang="ts">
  import type { ProcessRecord } from "$lib/api";
  import { formatCpu, formatMemory, statusLabel } from "$lib/format";

  type Props = {
    records: ProcessRecord[];
  };

  let { records }: Props = $props();

  const online = $derived(records.filter((record) => record.status === "online").length);
  const totalCpu = $derived(records.reduce((sum, record) => sum + record.cpu, 0));
  const totalMemory = $derived(records.reduce((sum, record) => sum + record.memory, 0));
  const totalRestarts = $derived(records.reduce((sum, record) => sum + record.restart_count, 0));
</script>

<section class="telemetry" aria-label="Runtime overview">
  <div class="telemetry-lead">
    <div class="telemetry-lead-head">
      <span class="telemetry-label">Fleet state</span>
      <span class="telemetry-fraction">{online}<small>/{records.length}</small></span>
    </div>
    <div
      class="fleet-meter"
      role="img"
      aria-label={`${online} of ${records.length} processes online`}
    >
      {#each records as record (record.id)}
        <span
          class="fleet-segment status-{record.status}"
          title={`${record.name}: ${statusLabel(record.status)}`}
        ></span>
      {:else}
        <span class="fleet-empty">No processes registered</span>
      {/each}
    </div>
    <p class="telemetry-note">
      {online} online <span aria-hidden="true">/</span>
      {totalRestarts} restarts
    </p>
  </div>

  <div class="telemetry-item">
    <span class="telemetry-label">CPU</span>
    <span class="telemetry-value">{formatCpu(totalCpu)}</span>
    <span class="telemetry-note">aggregate load</span>
  </div>
  <div class="telemetry-item">
    <span class="telemetry-label">Memory</span>
    <span class="telemetry-value">{formatMemory(totalMemory)}</span>
    <span class="telemetry-note">resident set</span>
  </div>
</section>
