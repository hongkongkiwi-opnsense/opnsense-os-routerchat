<script lang="ts">
  import { app } from '$lib/state.svelte';
  import { uploadAttachment, fetchAttachmentBlob, errorMessage } from '$lib/api';
  import type { AttachmentMeta } from '$lib/types';
  import { startDictation, speechInputSupported, serverStt, recordUtterance, type DictationHandle } from '$lib/audio';
  import { Send, Mic, MicOff, Paperclip, X } from 'lucide-svelte';

  type ComposerAttachment = AttachmentMeta & { previewUrl?: string };

  let {
    send,
    disabled = false,
    streaming = false,
    placeholder = 'Message RouterChat…',
    conversationId = '',
    serverSttEnabled = false
  }: {
    send: (text: string, attachmentIds?: string[]) => Promise<boolean> | boolean;
    disabled?: boolean;
    streaming?: boolean;
    placeholder?: string;
    conversationId?: string;
    serverSttEnabled?: boolean;
  } = $props();

  let text = $state('');
  let attachments = $state<ComposerAttachment[]>([]);
  let uploading = $state(false);
  let attachmentError = $state('');
  let dragging = $state(false);
  let fileInput: HTMLInputElement | undefined = $state();
  let listening = $state(false);
  let dictation: DictationHandle | null = null;
  let baseText = '';
  let textarea: HTMLTextAreaElement | undefined = $state();
  let micSupported = $state(true);
  let previousConversation = '';
  let uploadSeq = 0;
  let recordingServer = $state(false);

  $effect(() => {
    micSupported = speechInputSupported();
  });

  $effect(() => {
    const id = conversationId;
    if (id !== previousConversation) {
      previousConversation = id;
      uploadSeq += 1;
      clearAttachments();
      uploading = false;
    }
  });

  function clearAttachments() {
    for (const a of attachments) {
      if (a.previewUrl) URL.revokeObjectURL(a.previewUrl);
    }
    attachments = [];
    attachmentError = '';
  }

  function removeAttachment(id: string) {
    const item = attachments.find((a) => a.id === id);
    if (item?.previewUrl) URL.revokeObjectURL(item.previewUrl);
    attachments = attachments.filter((a) => a.id !== id);
  }

  async function addFiles(files: File[]) {
    if (!files.length) return;
    attachmentError = '';
    if (!conversationId) {
      attachmentError = 'Start a conversation first to attach files.';
      return;
    }
    const room = 10 - attachments.length;
    if (room <= 0) {
      attachmentError = 'At most 10 attachments per message.';
      return;
    }
    const seq = uploadSeq;
    uploading = true;
    try {
      for (const file of files.slice(0, room)) {
        if (file.size > 16 * 1024 * 1024) {
          attachmentError = `${file.name} is larger than 16 MB.`;
          continue;
        }
        const meta = await uploadAttachment(conversationId, file);
        if (seq !== uploadSeq) return;
        let previewUrl: string | undefined;
        if (meta.kind === 'image') {
          try {
            previewUrl = URL.createObjectURL(await fetchAttachmentBlob(meta.id));
          } catch {
            // preview is optional; chip fallback still renders
          }
        }
        attachments = [...attachments, { ...meta, previewUrl }];
      }
      if (files.length > room) {
        attachmentError = 'Only the first 10 attachments were added.';
      }
    } catch (e) {
      attachmentError = errorMessage(e);
      app.toast(attachmentError, 'error');
    } finally {
      if (seq === uploadSeq) uploading = false;
    }
  }

  function onFileInput(event: Event) {
    const input = event.currentTarget as HTMLInputElement;
    const files = Array.from(input.files || []);
    input.value = '';
    void addFiles(files);
  }

  function onPaste(event: ClipboardEvent) {
    const files = Array.from(event.clipboardData?.files || []);
    if (files.length) {
      event.preventDefault();
      void addFiles(files);
    }
  }

  function onDrop(event: DragEvent) {
    event.preventDefault();
    dragging = false;
    if (disabled || uploading) return;
    void addFiles(Array.from(event.dataTransfer?.files || []));
  }

  function resize() {
    if (!textarea) return;
    textarea.style.height = 'auto';
    textarea.style.height = `${Math.min(textarea.scrollHeight, 220)}px`;
  }

  $effect(() => {
    void text;
    resize();
  });

  async function submit() {
    const content = text.trim();
    const ids = attachments.map((a) => a.id);
    if ((!content && ids.length === 0) || disabled || streaming || uploading) return;
    const ok = await send(content, ids);
    if (ok === false) return;
    text = '';
    uploadSeq += 1;
    clearAttachments();
    resize();
    textarea?.focus();
  }

  function onkeydown(event: KeyboardEvent) {
    if (event.key === 'Enter' && !event.shiftKey && !event.isComposing) {
      event.preventDefault();
      void submit();
    }
  }

  const canDictate = $derived(
    !disabled && !streaming && (serverSttEnabled || micSupported)
  );

  async function toggleServerDictation() {
    if (recordingServer) {
      recordingServer = false;
      return;
    }
    recordingServer = true;
    try {
      const blob = await recordUtterance({ maxWaitMs: 12000, maxSpeechMs: 20000, silenceMs: 900 });
      if (!blob.size) {
        app.toast('No speech detected.', 'info');
        return;
      }
      const transcript = await serverStt(blob, app.voice.language);
      if (transcript) {
        text = text.trim() ? `${text.trim()} ${transcript}` : transcript;
        textarea?.focus();
      }
    } catch (e) {
      app.toast((e as Error).message || 'Server dictation failed', 'error');
    } finally {
      recordingServer = false;
    }
  }

  function toggleMic() {
    if (serverSttEnabled) {
      void toggleServerDictation();
      return;
    }
    if (listening) {
      dictation?.stop();
      dictation = null;
      listening = false;
      return;
    }
    baseText = text.trim() ? text.trim() + ' ' : '';
    const handle = startDictation({
      onTranscript: (transcript) => {
        text = (baseText + transcript).trimStart();
      },
      onError: (message) => app.toast(message, 'error'),
      onEnd: () => {
        listening = false;
        dictation = null;
      }
    });
    if (handle) {
      dictation = handle;
      listening = true;
    }
  }

  function formatSize(bytes: number): string {
    if (!bytes) return '0 B';
    if (bytes < 1024) return `${bytes} B`;
    if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
    return `${(bytes / 1024 / 1024).toFixed(1)} MB`;
  }
</script>

<div
  class="composer-wrap"
  class:dragging
  role="region"
  aria-label="Message composer"
  ondragover={(e) => {
    e.preventDefault();
    if (!disabled) dragging = true;
  }}
  ondragleave={() => (dragging = false)}
  ondrop={onDrop}
>
  <div class="composer">
    {#if attachments.length > 0}
      <div class="composer-attachments" aria-label="Pending attachments">
        {#each attachments as a (a.id)}
          <div class="composer-attachment" title={`${a.filename} · ${formatSize(a.size)}`}>
            {#if a.previewUrl}
              <img src={a.previewUrl} alt={a.filename} />
            {:else}
              <Paperclip size={13} />
            {/if}
            <span class="attachment-name">{a.filename}</span>
            <span class="faint small">{formatSize(a.size)}</span>
            <button
              class="icon-btn"
              aria-label={`Remove ${a.filename}`}
              title="Remove attachment"
              onclick={() => removeAttachment(a.id)}
              disabled={streaming}
            >
              <X size={12} />
            </button>
          </div>
        {/each}
      </div>
    {/if}
    <textarea
      bind:this={textarea}
      bind:value={text}
      {placeholder}
      rows="1"
      aria-label="Message RouterChat"
      disabled={disabled}
      {onkeydown}
      oninput={resize}
      onpaste={onPaste}
    ></textarea>
    {#if attachmentError}
      <div class="composer-error small" role="alert">{attachmentError}</div>
    {/if}
    <div class="composer-bar">
      <div class="row">
        <input bind:this={fileInput} type="file" multiple hidden onchange={onFileInput} />
        <button
          class="btn btn-ghost btn-icon"
          aria-label="Attach files or images"
          title={
            !conversationId
              ? 'Start a conversation first to attach files'
              : 'Attach images or files (or paste/drop them)'
          }
          onclick={() => fileInput?.click()}
          disabled={disabled || uploading || streaming || !conversationId}
        >
          <Paperclip size={16} />
        </button>
        <button
          class="btn btn-ghost btn-icon"
          class:mic-listening={listening || recordingServer}
          aria-label={listening || recordingServer ? 'Stop dictation' : 'Start dictation'}
          title={
            serverSttEnabled
              ? recordingServer
                ? 'Stop recording'
                : 'Dictate a message (server STT)'
              : !micSupported
                ? 'Browser speech input is not supported here'
                : listening
                  ? 'Stop dictation'
                  : 'Dictate a message (browser speech recognition)'
          }
          onclick={toggleMic}
          disabled={!canDictate}
        >
          {#if listening || recordingServer}<MicOff size={16} /><!-- keep accessible -->{:else}<Mic size={16} />{/if}
        </button>
        {#if listening}
          <span class="small muted">Listening… speak your request</span>
        {:else if recordingServer}
          <span class="small muted">Recording… speak, then pause</span>
        {/if}
        {#if uploading}
          <span class="small muted"><span class="spinner"></span> Uploading…</span>
        {/if}
      </div>
      <div class="row composer-actions">
        <span class="composer-hint">Enter to send · Shift+Enter newline · /caveman mode</span>
        <button
          class="btn btn-primary"
          onclick={submit}
          disabled={disabled || streaming || uploading || (!text.trim() && attachments.length === 0)}
          aria-label="Send message"
        >
          {#if streaming}
            <span class="spinner"></span>
          {:else}
            <Send size={14} />
          {/if}
          Send
        </button>
      </div>
    </div>
  </div>
</div>
