<script lang="ts">
  let { spec }: { spec: Record<string, unknown> } = $props();

  interface MetricItem {
    label?: string;
    value?: unknown;
    unit?: string;
    status?: string;
    hint?: string;
  }

  let items = $derived(
    Array.isArray(spec.items) ? (spec.items as MetricItem[]).filter((i) => i && typeof i === 'object') : []
  );

  function statusClass(status: string | undefined): string {
    switch ((status || 'info').toLowerCase()) {
      case 'ok':
      case 'pass':
      case 'up':
      case 'healthy':
        return 'metric-ok';
      case 'warn':
      case 'warning':
      case 'degraded':
        return 'metric-warn';
      case 'error':
      case 'down':
      case 'fail':
      case 'failed':
        return 'metric-error';
      default:
        return 'metric-info';
    }
  }
</script>

{#if items.length === 0}
  <div class="banner banner-warn">This metrics widget has no items.</div>
  <pre class="code">{JSON.stringify(spec, null, 2)}</pre>
{:else}
  <div class="metrics-grid">
    {#each items as item, i (i)}
      <div class={`metric-card ${statusClass(item.status)}`}>
        <div class="metric-label">
          <span class="metric-dot"></span>
          {item.label || 'Metric'}
        </div>
        <div class="metric-value">
          {item.value === null || item.value === undefined ? '—' : String(item.value)}
          {#if item.unit}<span class="metric-unit">{item.unit}</span>{/if}
        </div>
        {#if item.hint}<div class="metric-hint">{item.hint}</div>{/if}
      </div>
    {/each}
  </div>
{/if}
