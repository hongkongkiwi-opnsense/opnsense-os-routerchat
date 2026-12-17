<script lang="ts">
  import type {
    MessageView,
    PlanView,
    LiveTool,
    AttachmentMeta
  } from '$lib/types';
  import { formatTime } from '$lib/state.svelte';
  import {
    Bot,
    UserRound,
    Copy,
    Volume2,
    Wrench
  } from 'lucide-svelte';
  import Markdown from './Markdown.svelte';
  import ToolCallCard from './ToolCallCard.svelte';
  import PlanCard from './PlanCard.svelte';
  import AttachmentList from './AttachmentList.svelte';
  import { app } from '$lib/state.svelte';

  let {
    messages,
    streaming,
    streamingText,
    reasoning,
    liveTools,
    plans,
    attachments = [],
    onopenmermaid,
    onplanupdate,
    onspeak
  }: {
    messages: MessageView[];
    streaming: boolean;
    streamingText: string;
    reasoning: string;
    liveTools: LiveTool[];
    plans: PlanView[];
    attachments?: AttachmentMeta[];
    onopenmermaid?: (code: string) => void;
    onplanupdate?: (plan: PlanView) => void;
    onspeak?: (text: string) => void;
  } = $props();

  function attachmentsFor(messageId: string): AttachmentMeta[] {
    return attachments.filter((a) => a.message_id === messageId);
  }

  let plansById = $derived(new Map(plans.map((p) => [p.id, p])));

  let referencedPlanIds = $derived.by(() => {
    const ids = new Set<string>();
    for (const message of messages) {
      if (!Array.isArray(message.parts)) continue;
      for (const part of message.parts) {
        if (part && part.type === 'plan' && typeof (part as any).plan_id === 'string') {
          ids.add((part as any).plan_id);
        }
      }
    }
    return ids;
  });

  let unattachedPlans = $derived(plans.filter((p) => !referencedPlanIds.has(p.id)));

  function planRefs(message: MessageView): PlanView[] {
    const out: PlanView[] = [];
    if (!Array.isArray(message.parts)) return out;
    for (const part of message.parts) {
      if (part && part.type === 'plan' && typeof (part as any).plan_id === 'string') {
        const plan = plansById.get((part as any).plan_id as string);
        if (plan) out.push(plan);
      }
    }
    return out;
  }

  async function copyMessage(content: string) {
    try {
      await navigator.clipboard.writeText(content);
      app.toast('Copied message', 'success');
    } catch {
      app.toast('Clipboard is unavailable', 'error');
    }
  }
</script>

<div class="messages">
  <div class="messages-inner" aria-live="polite">
    {#each messages as message (message.id)}
      <article class={`msg msg-${message.role}`}>
        <div class="msg-avatar" aria-hidden="true">
          {#if message.role === 'user'}
            <UserRound size={15} />
          {:else}
            <Bot size={16} />
          {/if}
        </div>
        <div class="msg-body">
          {#if message.role === 'user'}
            <div class="msg-bubble" style="white-space: pre-wrap">{message.content}</div>
          {:else}
            <div class="msg-bubble">
              <Markdown text={message.content} onopenmermaid={onopenmermaid} />
              {#if message.pending}
                <span class="streaming-caret"></span>
              {/if}
            </div>
          {/if}
          <AttachmentList attachments={attachmentsFor(message.id)} />
          <div class="msg-meta">
            <span>{formatTime(message.created_at)}</span>
            <span class="msg-actions">
              <button
                class="icon-btn"
                aria-label="Copy message"
                title="Copy"
                onclick={() => copyMessage(message.content)}
              >
                <Copy size={12} />
              </button>
              {#if message.role === 'assistant' && onspeak}
                <button
                  class="icon-btn"
                  aria-label="Read message aloud"
                  title="Read aloud"
                  onclick={() => onspeak?.(message.content)}
                >
                  <Volume2 size={12} />
                </button>
              {/if}
            </span>
          </div>
          {#each planRefs(message) as plan (plan.id)}
            <div style="margin-top: 8px; width: 100%">
              <PlanCard {plan} onupdate={onplanupdate} />
            </div>
          {/each}
        </div>
      </article>
    {/each}

    {#if streaming}
      <article class="msg msg-assistant">
        <div class="msg-avatar" aria-hidden="true"><Bot size={16} /></div>
        <div class="msg-body" style="width: 100%">
          {#if reasoning}
            <details class="reasoning">
              <summary>Reasoning</summary>
              <div style="margin-top: 6px">
                <Markdown text={reasoning} />
              </div>
            </details>
          {/if}
          {#if streamingText}
            <div class="msg-bubble">
              <Markdown text={streamingText} onopenmermaid={onopenmermaid} />
              <span class="streaming-caret"></span>
            </div>
          {:else if liveTools.length === 0}
            <div class="msg-bubble row">
              <span class="spinner"></span>
              <span class="muted small">Thinking…</span>
            </div>
          {/if}
          {#if liveTools.length > 0}
            <div class="stack-sm" style="width: 100%">
              <div class="row faint small">
                <Wrench size={12} /> Tool activity
              </div>
              {#each liveTools as tool (tool.call_id)}
                <ToolCallCard call={tool} live />
              {/each}
            </div>
          {/if}
        </div>
      </article>
    {/if}

    {#each unattachedPlans as plan (plan.id)}
      <div>
        <PlanCard {plan} onupdate={onplanupdate} />
      </div>
    {/each}
  </div>
</div>
