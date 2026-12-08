<script lang="ts">
  type Props = {
    label: string;
    values: number[];
    format: (value: number) => string;
    tone: "accent" | "blue";
  };

  let { label, values, format, tone }: Props = $props();

  const latest = $derived(values.length ? (values[values.length - 1] ?? 0) : 0);
  const peak = $derived(values.length ? Math.max(...values) : 0);
  const average = $derived(values.length ? values.reduce((sum, value) => sum + value, 0) / values.length : 0);

  const points = $derived.by(() => {
    if (values.length === 0) return [];
    const width = 600;
    const height = 110;
    const padX = 2;
    const padY = 8;
    const max = Math.max(...values, 1);
    return values.map((value, index) => {
      const x = values.length === 1 ? width / 2 : padX + (index / (values.length - 1)) * (width - padX * 2);
      const y = height - padY - (value / max) * (height - padY * 2);
      return `${x.toFixed(1)},${y.toFixed(1)}`;
    });
  });

  const line = $derived(points.join(" "));
  const area = $derived(points.length ? `M0,110 L${points.join(" L")} L600,110 Z` : "");
</script>

<div class="history-card">
  <div class="history-card-head">
    <span class="history-label">{label}</span>
    <strong>{format(latest)}</strong>
  </div>
  <svg
    class="history-plot"
    viewBox="0 0 600 110"
    preserveAspectRatio="none"
    role="img"
    aria-label={`${label}: ${format(latest)}, average ${format(average)}, peak ${format(peak)}`}
  >
    {#if points.length}
      <path class="history-area tone-{tone}" d={area}></path>
      <polyline
        class="history-line tone-{tone}"
        points={line}
        vector-effect="non-scaling-stroke"
      ></polyline>
    {/if}
  </svg>
  <div class="history-card-foot">
    <span>avg {format(average)}</span>
    <span>peak {format(peak)}</span>
  </div>
</div>
