<script lang="ts">
  import { app } from '$lib/state.svelte';
  import { Copy, Check, Maximize2 } from 'lucide-svelte';

  let {
    code,
    onopen
  }: {
    code: string;
    onopen?: (code: string) => void;
  } = $props();

  let svg = $state('');
  let error = $state('');
  let loading = $state(true);
  let copied = $state(false);
  let counter = 0;

  $effect(() => {
    const source = code;
    const theme = app.theme;
    let cancelled = false;
    loading = true;
    error = '';
    counter += 1;
    const renderId = `rc-mermaid-${counter}-${Math.random().toString(36).slice(2, 8)}`;
    (async () => {
      try {
        const mermaid = (await import('mermaid')).default;
        mermaid.initialize({
          startOnLoad: false,
          securityLevel: 'strict',
          theme: theme === 'dark' ? 'dark' : 'default',
          fontFamily: 'var(--font-sans)',
          flowchart: { htmlLabels: true, curve: 'basis' }
        });
        const result = await mermaid.render(renderId, source);
        if (!cancelled) {
          svg = result.svg;
          loading = false;
          // Mermaid injects a temporary element for measurement in some versions.
          document.getElementById(renderId)?.remove();
        }
      } catch (e) {
        if (!cancelled) {
          error = (e as Error).message || 'Could not render diagram';
          loading = false;
          document.getElementById(renderId)?.remove();
        }
      }
    })();
    return () => {
      cancelled = true;
    };
  });

  async function copyCode() {
    try {
      await navigator.clipboard.writeText(code);
      copied = true;
      setTimeout(() => (copied = false), 1500);
    } catch {
      // ignore clipboard failures
    }
  }
</script>

<div class="mermaid-wrap">
  <div class="mermaid-toolbar">
    <span class="badge badge-violet">Mermaid diagram</span>
    <div class="row">
      <button class="btn btn-ghost btn-sm" onclick={copyCode} title="Copy diagram source">
        {#if copied}<Check size={12} />{:else}<Copy size={12} />{/if}
        {copied ? 'Copied' : 'Copy'}
      </button>
      {#if onopen}
        <button class="btn btn-ghost btn-sm" onclick={() => onopen?.(code)} title="Open in artifact panel">
          <Maximize2 size={12} /> Open
        </button>
      {/if}
    </div>
  </div>
  {#if loading}
    <div class="artifact-diagram row" style="justify-content:center; padding: 28px">
      <span class="spinner"></span>
      <span class="muted small">Rendering diagram…</span>
    </div>
  {:else if error}
    <div class="banner banner-error" style="margin: 8px 0">
      Diagram could not be rendered: {error}
    </div>
    <pre class="code">{code}</pre>
  {:else}
    <div class="artifact-diagram">{@html svg}</div>
  {/if}
</div>

<style>
  .mermaid-wrap {
    margin: 0.6em 0;
  }
  .mermaid-toolbar {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    margin-bottom: 6px;
  }
</style>
