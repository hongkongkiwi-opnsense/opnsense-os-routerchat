<script lang="ts">
  import type { ArtifactView } from '$lib/types';
  import { prettyJson } from '$lib/state.svelte';
  import { X, Copy, Download, Check } from 'lucide-svelte';
  import MermaidBlock from './MermaidBlock.svelte';
  import ChartBlock from './ChartBlock.svelte';
  import TopologyMap from './TopologyMap.svelte';
  import Markdown from './Markdown.svelte';
  import MetricsBlock from './MetricsBlock.svelte';
  import TableBlock from './TableBlock.svelte';
  import DiffBlock from './DiffBlock.svelte';

  let {
    artifact,
    onclose
  }: {
    artifact: ArtifactView;
    onclose: () => void;
  } = $props();

  let copied = $state(false);
  let spec = $derived(artifact.spec || {});

  let kind = $derived.by(() => {
    const k = (artifact.kind || '').toLowerCase();
    if (k === 'mermaid' || (spec && typeof (spec as any).code === 'string' && (spec as any).diagram === 'mermaid')) {
      return 'mermaid';
    }
    if (k === 'topology' || Array.isArray((spec as any).nodes)) return 'topology';
    if (k === 'chart' || Array.isArray((spec as any).series) || (spec as any).echarts_option) return 'chart';
    if (k === 'metrics' || Array.isArray((spec as any).items)) return 'metrics';
    if (k === 'table' || Array.isArray((spec as any).columns)) return 'table';
    if (k === 'diff' || typeof (spec as any).diff === 'string') return 'diff';
    if (k === 'markdown' || k === 'report' || typeof (spec as any).markdown === 'string') return 'markdown';
    return 'json';
  });

  let mermaidCode = $derived(
    typeof (spec as any).code === 'string'
      ? String((spec as any).code)
      : typeof (spec as any).mermaid === 'string'
        ? String((spec as any).mermaid)
        : ''
  );
  let markdownText = $derived(
    typeof (spec as any).markdown === 'string' ? String((spec as any).markdown) : prettyJson(spec)
  );

  async function copySource() {
    try {
      await navigator.clipboard.writeText(
        kind === 'mermaid' ? mermaidCode : prettyJson(spec)
      );
      copied = true;
      setTimeout(() => (copied = false), 1500);
    } catch {
      // ignore
    }
  }

  function downloadJson() {
    const blob = new Blob([prettyJson(spec)], { type: 'application/json' });
    const url = URL.createObjectURL(blob);
    const a = document.createElement('a');
    a.href = url;
    a.download = `${artifact.title.replace(/[^a-z0-9_-]+/gi, '-').toLowerCase() || 'artifact'}.json`;
    a.click();
    URL.revokeObjectURL(url);
  }

  function downloadSvg() {
    const svgEl = document.querySelector('.artifact-body .artifact-diagram svg');
    if (!svgEl) {
      downloadJson();
      return;
    }
    const blob = new Blob([svgEl.outerHTML], { type: 'image/svg+xml' });
    const url = URL.createObjectURL(blob);
    const a = document.createElement('a');
    a.href = url;
    a.download = `${artifact.title.replace(/[^a-z0-9_-]+/gi, '-').toLowerCase() || 'diagram'}.svg`;
    a.click();
    URL.revokeObjectURL(url);
  }
</script>

<svelte:window onkeydown={(e) => e.key === 'Escape' && onclose()} />

<button class="artifact-backdrop" aria-label="Close artifact panel" onclick={onclose}></button>
<aside class="artifact-drawer" aria-label={`Artifact: ${artifact.title}`}>
  <div class="artifact-head">
    <div class="row" style="min-width: 0">
      <span class="badge badge-violet">{kind}</span>
      <strong style="overflow: hidden; text-overflow: ellipsis; white-space: nowrap">{artifact.title}</strong>
    </div>
    <div class="row">
      <button class="btn btn-ghost btn-sm" onclick={copySource} title="Copy source / JSON">
        {#if copied}<Check size={13} />{:else}<Copy size={13} />{/if}
        Copy
      </button>
      {#if kind === 'mermaid' || kind === 'topology'}
        <button class="btn btn-ghost btn-sm" onclick={downloadSvg} title="Download SVG">
          <Download size={13} /> SVG
        </button>
      {:else}
        <button class="btn btn-ghost btn-sm" onclick={downloadJson} title="Download JSON">
          <Download size={13} /> JSON
        </button>
      {/if}
      <button class="btn btn-ghost btn-icon" aria-label="Close" onclick={onclose}><X size={16} /></button>
    </div>
  </div>
  <div class="artifact-body">
    {#if kind === 'mermaid'}
      {#if mermaidCode}
        <MermaidBlock code={mermaidCode} />
      {:else}
        <div class="banner banner-warn">This artifact has no Mermaid source.</div>
        <pre class="code">{prettyJson(spec)}</pre>
      {/if}
    {:else if kind === 'topology'}
      <TopologyMap {spec} />
    {:else if kind === 'chart'}
      <ChartBlock {spec} />
    {:else if kind === 'metrics'}
      <MetricsBlock {spec} />
    {:else if kind === 'table'}
      <TableBlock {spec} />
    {:else if kind === 'diff'}
      <DiffBlock {spec} />
    {:else if kind === 'markdown'}
      <Markdown text={markdownText} />
    {:else}
      <pre class="code">{prettyJson(spec)}</pre>
    {/if}
  </div>
</aside>
