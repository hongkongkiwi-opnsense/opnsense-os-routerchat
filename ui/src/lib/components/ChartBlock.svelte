<script lang="ts">
  import { app } from '$lib/state.svelte';

  let { spec }: { spec: Record<string, unknown> } = $props();

  let container: HTMLDivElement | undefined = $state();
  let chart: any = null;
  let error = $state('');

  function buildOption(spec: Record<string, unknown>) {
    if (Array.isArray((spec as any).echarts_series)) {
      return (spec as any).echarts_option || { series: (spec as any).echarts_series };
    }
    if ((spec as any).option) return (spec as any).option;
    const categories = ((spec as any).x || (spec as any).categories || []) as (string | number)[];
    const series = (((spec as any).series || []) as any[]).map((s) => ({
      name: s.name || 'value',
      type: s.type || (spec as any).type || 'line',
      smooth: true,
      areaStyle: (spec as any).type === 'area' ? { opacity: 0.15 } : undefined,
      data: s.data || [],
      symbolSize: 6
    }));
    const labelColor = app.theme === 'dark' ? '#93a1bf' : '#566581';
    const gridColor = app.theme === 'dark' ? '#253252' : '#e6ebf5';
    return {
      title: (spec as any).title ? { text: String((spec as any).title), textStyle: { fontSize: 13, color: labelColor } } : undefined,
      tooltip: { trigger: 'axis' },
      legend: series.length > 1 ? { top: 0, textStyle: { color: labelColor, fontSize: 11 } } : undefined,
      grid: { left: 44, right: 18, top: 34, bottom: 34 },
      xAxis: { type: 'category', data: categories, axisLabel: { color: labelColor, fontSize: 10 }, axisLine: { lineStyle: { color: gridColor } } },
      yAxis: { type: 'value', axisLabel: { color: labelColor, fontSize: 10 }, splitLine: { lineStyle: { color: gridColor } } },
      series
    };
  }

  $effect(() => {
    const data = spec;
    const theme = app.theme;
    let disposed = false;
    (async () => {
      if (!container) return;
      try {
        const echarts = await import('echarts');
        if (disposed || !container) return;
        if (!chart || chart.isDisposed?.()) {
          chart = echarts.init(container, theme === 'dark' ? 'dark' : undefined, { renderer: 'svg' });
        }
        chart.setOption(buildOption(data), true);
        error = '';
      } catch (e) {
        error = (e as Error).message;
      }
    })();
    return () => {
      disposed = true;
      chart?.dispose?.();
      chart = null;
    };
  });
</script>

{#if error}
  <div class="banner banner-error">Chart error: {error}</div>
  <pre class="code">{JSON.stringify(spec, null, 2)}</pre>
{:else}
  <div class="artifact-diagram" bind:this={container} style="height: 320px"></div>
{/if}
