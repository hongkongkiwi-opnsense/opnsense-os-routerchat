<script lang="ts">
  import { prettyJson, formatTime, riskLabel, riskClass, statusLabel } from '$lib/state.svelte';
  import type { LiveTool, ToolCallView } from '$lib/types';
  import { Wrench, CheckCircle2, XCircle, Clock, FilePlus2 } from 'lucide-svelte';

  let {
    call,
    live = false
  }: {
    call: LiveTool | ToolCallView;
    live?: boolean;
  } = $props();

  let toolName = $derived(call.tool_name);
  let status = $derived(call.status);
  let args = $derived(('args' in call ? call.args : {}) || {});
  let result = $derived('result' in call ? call.result : undefined);
  let risk = $derived('risk' in call ? String(call.risk || 'read') : 'read');
  let timestamp = $derived(
    'started_at' in call && call.started_at
      ? call.started_at
      : 'created_at' in call
        ? call.created_at
        : ''
  );
  let kind = $derived('kind' in call ? call.kind : 'tool');

  function prettyTool(name: string): string {
    return name.replaceAll('.', ' · ').replaceAll('_', ' ');
  }

  let statusClass = $derived(
    status === 'running'
      ? 'step-running'
      : status === 'error' || status === 'failed'
        ? 'step-failed'
        : status === 'done' || status === 'ok'
          ? 'step-done'
          : 'step-pending'
  );
</script>

<details class="tool-card">
  <summary>
    <span class={statusClass}>
      {#if status === 'running'}
        <span class="spinner"></span>
      {:else if status === 'error' || status === 'failed'}
        <XCircle size={14} class="step-failed-icon" />
      {:else if status === 'done' || status === 'ok'}
        <CheckCircle2 size={14} class="step-done-icon" />
      {:else if status === 'proposed'}
        <FilePlus2 size={14} />
      {:else}
        <Clock size={14} />
      {/if}
    </span>
    <Wrench size={13} class="faint" />
    <span class="grow" style="overflow: hidden; text-overflow: ellipsis; white-space: nowrap">
      <strong>{prettyTool(toolName)}</strong>
      <span class="faint"> · {kind === 'write' ? 'proposal' : kind === 'meta' ? 'planner' : 'read'}</span>
    </span>
    {#if risk !== 'read'}
      <span class="badge {riskClass(risk)}">{riskLabel(risk)}</span>
    {/if}
    <span class="badge">{statusLabel(status)}</span>
    {#if timestamp}
      <span class="faint small">{formatTime(timestamp)}</span>
    {/if}
  </summary>
  <div class="tool-card-body">
    <div>
      <div class="field-label" style="margin-bottom: 4px">Arguments</div>
      <pre class="code">{prettyJson(args)}</pre>
    </div>
    {#if result !== undefined && result !== null}
      <div>
        <div class="field-label" style="margin-bottom: 4px">Result</div>
        <pre class="code">{prettyJson(result)}</pre>
      </div>
    {/if}
    {#if live && status === 'running'}
      <div class="faint small">Waiting for tool result…</div>
    {/if}
  </div>
</details>

<style>
  .step-done-icon {
    color: var(--success);
  }
  .step-failed-icon {
    color: var(--danger);
  }
</style>
