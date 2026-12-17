<script lang="ts">
  let { spec }: { spec: Record<string, unknown> } = $props();

  let diffText = $derived(typeof spec.diff === 'string' ? spec.diff : '');
  let lines = $derived(diffText.replace(/\r\n?/g, '\n').replace(/\n$/, '').split('\n'));

  function lineClass(line: string): string {
    if (line.startsWith('+++') || line.startsWith('---') || line.startsWith('@@') || line.startsWith('diff --git') || line.startsWith('index ')) {
      return 'diff-meta';
    }
    if (line.startsWith('+')) return 'diff-add';
    if (line.startsWith('-')) return 'diff-del';
    return 'diff-context';
  }
</script>

{#if !diffText.trim()}
  <div class="banner banner-warn">This diff widget is empty.</div>
{:else}
  <pre class="diff-view" aria-label="Unified diff">{#each lines as line, i (i)}<span class={`diff-line ${lineClass(line)}`}>{line || ' '}{'\n'}</span>{/each}</pre>
{/if}
