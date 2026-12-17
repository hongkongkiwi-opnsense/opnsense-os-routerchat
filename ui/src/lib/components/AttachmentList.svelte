<script lang="ts">
  import { onDestroy } from 'svelte';
  import type { AttachmentMeta } from '$lib/types';
  import { fetchAttachmentBlob, errorMessage } from '$lib/api';
  import { FileText, Download, Image as ImageIcon, LoaderCircle } from 'lucide-svelte';

  let {
    attachments = [],
    compact = false
  }: {
    attachments?: AttachmentMeta[];
    compact?: boolean;
  } = $props();

  let previews = $state<Record<string, string>>({});
  let failed = $state<Record<string, boolean>>({});
  let requested = new Set<string>();
  let objectUrls: string[] = [];

  onDestroy(() => {
    for (const url of objectUrls) URL.revokeObjectURL(url);
    objectUrls = [];
  });

  $effect(() => {
    for (const a of attachments) {
      if (a.kind === 'image' && !requested.has(a.id)) {
        requested.add(a.id);
        void loadPreview(a.id);
      }
    }
  });

  async function loadPreview(id: string) {
    try {
      const blob = await fetchAttachmentBlob(id);
      const url = URL.createObjectURL(blob);
      objectUrls.push(url);
      previews = { ...previews, [id]: url };
    } catch {
      failed = { ...failed, [id]: true };
    }
  }

  async function download(a: AttachmentMeta) {
    try {
      const blob = await fetchAttachmentBlob(a.id);
      const url = URL.createObjectURL(blob);
      const anchor = document.createElement('a');
      anchor.href = url;
      anchor.download = a.filename || 'attachment';
      anchor.click();
      setTimeout(() => URL.revokeObjectURL(url), 1000);
    } catch (e) {
      window.dispatchEvent(new CustomEvent('routerchat:toast', { detail: errorMessage(e) }));
    }
  }

  function fmtSize(bytes: number): string {
    if (!bytes) return '0 B';
    if (bytes < 1024) return `${bytes} B`;
    if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
    return `${(bytes / 1024 / 1024).toFixed(1)} MB`;
  }
</script>

{#if attachments.length > 0}
  <div class="attachment-row" class:compact>
    {#each attachments as a (a.id)}
      {#if a.kind === 'image' && previews[a.id]}
        <a
          class="attachment-thumb"
          href={previews[a.id]}
          target="_blank"
          rel="noopener noreferrer"
          title={`${a.filename} (${fmtSize(a.size)})`}
        >
          <img src={previews[a.id]} alt={a.filename} loading="lazy" />
        </a>
      {:else}
        <button
          class="attachment-chip"
          type="button"
          onclick={() => download(a)}
          title={`Download ${a.filename} (${fmtSize(a.size)})`}
        >
          {#if a.kind === 'image'}
            {#if failed[a.id]}<ImageIcon size={13} />{:else}<LoaderCircle size={13} class="spin" />{/if}
          {:else}
            <FileText size={13} />
          {/if}
          <span class="attachment-name">{a.filename}</span>
          <span class="faint small">{fmtSize(a.size)}</span>
          <Download size={12} />
        </button>
      {/if}
    {/each}
  </div>
{/if}
