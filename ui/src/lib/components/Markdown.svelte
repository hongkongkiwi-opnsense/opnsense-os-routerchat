<script lang="ts">
  import { marked } from 'marked';
  import DOMPurify from 'dompurify';
  import MermaidBlock from './MermaidBlock.svelte';

  let {
    text,
    onopenmermaid
  }: {
    text: string;
    onopenmermaid?: (code: string) => void;
  } = $props();

  type Segment =
    | { kind: 'html'; html: string }
    | { kind: 'mermaid'; code: string }
    | { kind: 'code'; code: string; lang: string };

  let sanitizeHookInstalled = false;
  function ensureSanitizeHook() {
    if (sanitizeHookInstalled || typeof window === 'undefined') return;
    DOMPurify.addHook('afterSanitizeAttributes', (node) => {
      if (node.tagName === 'A') {
        node.setAttribute('target', '_blank');
        node.setAttribute('rel', 'noopener noreferrer');
      }
    });
    sanitizeHookInstalled = true;
  }

  function buildSegments(markdown: string): Segment[] {
    if (!markdown) return [];
    const tokens = marked.lexer(markdown) as any[];
    const segments: Segment[] = [];
    let buffer: any[] = [];
    const flush = () => {
      if (!buffer.length) return;
      try {
        const html = marked.parser(buffer as any, { gfm: true, breaks: true }) as unknown as string;
        ensureSanitizeHook();
        segments.push({
          kind: 'html',
          html: DOMPurify.sanitize(html, {
            ADD_ATTR: ['target', 'rel'],
            FORBID_ATTR: ['style'],
            FORBID_TAGS: ['style', 'form', 'input', 'button', 'iframe', 'script']
          })
        });
      } catch (e) {
        segments.push({ kind: 'code', lang: '', code: buffer.map((t) => t.raw || '').join('') });
      }
      buffer = [];
    };
    for (const token of tokens) {
      if (token.type === 'code') {
        const lang = String(token.lang || '').trim().split(/\s+/)[0];
        flush();
        if (lang.toLowerCase() === 'mermaid') {
          segments.push({ kind: 'mermaid', code: token.text || '' });
        } else {
          segments.push({ kind: 'code', code: token.text || '', lang });
        }
      } else {
        buffer.push(token);
      }
    }
    flush();
    return segments;
  }

  let segments = $derived(buildSegments(text || ''));
</script>

<div class="md">
  {#each segments as segment, idx (idx)}
    {#if segment.kind === 'html'}
      {@html segment.html}
    {:else if segment.kind === 'mermaid'}
      <MermaidBlock code={segment.code} onopen={onopenmermaid} />
    {:else}
      <pre class="code block-code" data-lang={segment.lang}>{segment.code}</pre>
    {/if}
  {/each}
</div>

<style>
  .block-code {
    margin: 0.7em 0;
    white-space: pre;
  }
</style>
