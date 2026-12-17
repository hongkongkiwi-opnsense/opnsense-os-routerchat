<script lang="ts">
  import { app } from '$lib/state.svelte';
  import { startDictation, speechInputSupported, type DictationHandle } from '$lib/audio';
  import { Send, Mic, MicOff } from 'lucide-svelte';

  let {
    send,
    disabled = false,
    streaming = false,
    placeholder = 'Message RouterChat…'
  }: {
    send: (text: string) => Promise<boolean> | boolean;
    disabled?: boolean;
    streaming?: boolean;
    placeholder?: string;
  } = $props();

  let text = $state('');
  let listening = $state(false);
  let dictation: DictationHandle | null = null;
  let baseText = '';
  let textarea: HTMLTextAreaElement | undefined = $state();
  let micSupported = $state(true);

  $effect(() => {
    micSupported = speechInputSupported();
  });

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
    if (!content || disabled || streaming) return;
    text = '';
    const ok = await send(content);
    if (ok === false) text = content;
    resize();
    textarea?.focus();
  }

  function onkeydown(event: KeyboardEvent) {
    if (event.key === 'Enter' && !event.shiftKey && !event.isComposing) {
      event.preventDefault();
      void submit();
    }
  }

  function toggleMic() {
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
</script>

<div class="composer-wrap">
  <div class="composer">
    <textarea
      bind:this={textarea}
      bind:value={text}
      {placeholder}
      rows="1"
      aria-label="Message RouterChat"
      disabled={disabled}
      {onkeydown}
      oninput={resize}
    ></textarea>
    <div class="composer-bar">
      <div class="row">
        <button
          class="btn btn-ghost btn-icon"
          class:mic-listening={listening}
          aria-label={listening ? 'Stop dictation' : 'Start dictation'}
          title={
            !micSupported
              ? 'Browser speech input is not supported here'
              : listening
                ? 'Stop dictation'
                : 'Dictate a message (browser speech recognition)'
          }
          onclick={toggleMic}
          disabled={disabled || !micSupported}
        >
          {#if listening}<MicOff size={16} /><!-- keep accessible -->{:else}<Mic size={16} />{/if}
        </button>
        {#if listening}
          <span class="small muted">Listening… speak your request</span>
        {/if}
      </div>
      <div class="row">
        <span class="composer-hint">Enter to send · Shift+Enter newline · /caveman mode</span>
        <button
          class="btn btn-primary"
          onclick={submit}
          disabled={disabled || streaming || !text.trim()}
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
