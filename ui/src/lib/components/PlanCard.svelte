<script lang="ts">
  import { app, prettyJson, riskClass, riskLabel, statusLabel, formatTime } from '$lib/state.svelte';
  import { api, jsonBody, errorMessage } from '$lib/api';
  import type { PlanView } from '$lib/types';
  import {
    ShieldCheck,
    Play,
    X,
    RotateCcw,
    Check,
    AlertTriangle,
    LockKeyhole,
    Clock,
    FileDiff,
    CircleCheck,
    Hand
  } from 'lucide-svelte';

  let {
    plan,
    onupdate
  }: {
    plan: PlanView;
    onupdate?: (plan: PlanView) => void;
  } = $props();

  // svelte-ignore state_referenced_locally
  let local = $state<PlanView>(plan);
  let secrets = $state<Record<string, string>>({});
  let typed = $state('');
  let expectedPhrase = $state('CONFIRM');
  let autoRevertSecs = $state(120);
  let error = $state('');
  let busy = $state<string | null>(null);
  let now = $state(Math.floor(Date.now() / 1000));
  let phraseLoaded = $state(false);

  $effect(() => {
    local = plan;
  });

  $effect(() => {
    if (local.status === 'awaiting_confirmation' && local.auto_revert_at) {
      now = Math.floor(Date.now() / 1000);
      const timer = setInterval(() => {
        now = Math.floor(Date.now() / 1000);
      }, 1000);
      return () => clearInterval(timer);
    }
  });

  $effect(() => {
    if (local.risk === 'high_risk' && local.status === 'pending_approval' && !phraseLoaded) {
      phraseLoaded = true;
      api<{ phrase: string; auto_revert_secs: number }>('/system/confirmation')
        .then((res) => {
          expectedPhrase = res.phrase;
          autoRevertSecs = res.auto_revert_secs;
        })
        .catch(() => {
          expectedPhrase = 'CONFIRM';
        });
    }
  });

  let remaining = $derived(
    local.auto_revert_at ? Math.max(0, local.auto_revert_at - now) : 0
  );

  function formatRemaining(seconds: number): string {
    const m = Math.floor(seconds / 60);
    const s = seconds % 60;
    return `${m}:${String(s).padStart(2, '0')}`;
  }

  function apply(next: PlanView) {
    local = next;
    onupdate?.(next);
  }

  let statusClass = $derived(
    local.status === 'completed'
      ? 'badge-success'
      : local.status === 'failed' || local.status === 'rolled_back'
        ? 'badge-danger'
        : local.status === 'awaiting_confirmation' || local.status === 'pending_approval'
          ? 'badge-warn'
          : 'badge-accent'
  );

  async function approve() {
    if (busy) return;
    error = '';
    if (!app.hasScope('configure')) {
      error = 'Your OPNsense session has read-only (ask) scope. Use an account with configure permission.';
      return;
    }
    if (local.risk === 'high_risk' && typed.trim() !== expectedPhrase) {
      error = `Type "${expectedPhrase}" exactly to confirm this high-risk change.`;
      return;
    }
    if (local.required_secrets.length) {
      const missing = local.required_secrets.filter((req) => !(secrets[req.key] || '').trim());
      if (missing.length) {
        error = `Provide secure values for: ${missing.map((m) => m.label).join(', ')}`;
        return;
      }
    }
    busy = 'approve';
    try {
      if (local.required_secrets.length) {
        const payload: Record<string, string> = {};
        for (const req of local.required_secrets) payload[req.key] = secrets[req.key];
        await api(`/plans/${local.id}/secrets`, jsonBody({ secrets: payload }));
      }
      const next = await api<PlanView>(
        `/plans/${local.id}/approve`,
        jsonBody({
          typed_confirmation: local.risk === 'high_risk' ? typed.trim() : undefined
        })
      );
      apply(next);
      app.toast(
        next.status === 'awaiting_confirmation'
          ? 'Changes applied. Confirm them before the rollback timer expires.'
          : next.status === 'failed'
            ? 'Plan execution failed. Review the step error and roll back if needed.'
            : 'Plan applied successfully.',
        next.status === 'failed' ? 'error' : 'success'
      );
    } catch (e) {
      error = errorMessage(e);
      app.toast(error, 'error');
    } finally {
      busy = null;
    }
  }

  async function reject() {
    if (busy) return;
    error = '';
    busy = 'reject';
    try {
      const next = await api<PlanView>(`/plans/${local.id}/reject`, jsonBody({}));
      apply(next);
      app.toast('Plan rejected. Nothing was applied.', 'info');
    } catch (e) {
      error = errorMessage(e);
    } finally {
      busy = null;
    }
  }

  async function keep() {
    if (busy) return;
    error = '';
    busy = 'keep';
    try {
      const next = await api<PlanView>(`/plans/${local.id}/keep`, jsonBody({}));
      apply(next);
      app.toast('Changes confirmed and kept.', 'success');
    } catch (e) {
      error = errorMessage(e);
      app.toast(error, 'error');
    } finally {
      busy = null;
    }
  }

  async function rollback() {
    if (busy) return;
    if (!window.confirm('Roll back the firewall configuration to the snapshot taken before this plan?')) {
      return;
    }
    error = '';
    busy = 'rollback';
    try {
      const next = await api<PlanView>(`/plans/${local.id}/rollback`, jsonBody({}));
      apply(next);
      app.toast('Previous configuration restored from snapshot.', 'success');
    } catch (e) {
      error = errorMessage(e);
      app.toast(error, 'error');
    } finally {
      busy = null;
    }
  }
</script>

<section class="plan-card" aria-label={`Plan: ${local.title}`}>
  <div class="plan-head">
    <div class="plan-title-row">
      <div class="row" style="min-width: 0">
        <span class="brand-mark" style="width: 28px; height: 28px; border-radius: 8px">
          <ShieldCheck size={15} />
        </span>
        <div style="min-width: 0">
          <h3 class="plan-title">{local.title}</h3>
          <div class="row wrap" style="margin-top: 4px">
            <span class="badge {riskClass(local.risk)}">{riskLabel(local.risk)}</span>
            <span class="badge {statusClass}">{statusLabel(local.status)}</span>
            <span class="badge">{local.steps.length} step{local.steps.length === 1 ? '' : 's'}</span>
            {#if local.risk === 'high_risk'}
              <span class="badge badge-danger"><AlertTriangle size={11} /> auto-revert armed</span>
            {/if}
          </div>
        </div>
      </div>
      <span class="faint mono small" title={`Plan hash: ${local.hash}`}>#{local.hash.slice(0, 10)}</span>
    </div>
    <p class="plan-summary">{local.summary}</p>
    {#if local.approved_by}
      <div class="faint small">
        Approved by {local.approved_by}{#if local.approved_at} at {formatTime(local.approved_at)}{/if}
      </div>
    {/if}
  </div>

  <div class="plan-body">
    {#if local.status === 'awaiting_confirmation'}
      <div class="countdown-banner">
        <Clock size={16} />
        <div class="grow">
          Changes are live and not confirmed yet. Previous configuration will be restored in
          <strong>{formatRemaining(remaining)}</strong> unless you keep them.
        </div>
        <button class="btn btn-primary btn-sm" onclick={keep} disabled={busy !== null}>
          {#if busy === 'keep'}<span class="spinner"></span>{:else}<Hand size={13} />{/if}
          Keep changes
        </button>
      </div>
    {/if}

    {#if error}
      <div class="banner banner-error">{error}</div>
    {/if}

    {#if local.steps.length === 0}
      <div class="banner banner-warn">This plan has no steps.</div>
    {/if}

    <div class="steps">
      {#each local.steps as step (step.id)}
        <details
          class={`step step-${step.status}`}
          open={local.status === 'failed' && step.status === 'failed'}
        >
          <summary class="step-head">
            <span class="step-index">
              {#if step.status === 'done'}
                <Check size={11} />
              {:else if step.status === 'failed'}
                <X size={11} />
              {:else}
                {step.seq + 1}
              {/if}
            </span>
            <span class="step-title">{step.title}</span>
            <span class="step-tool">{step.tool_name}</span>
            <span class="badge {riskClass(step.risk)}">{riskLabel(step.risk)}</span>
            <span class="badge">{statusLabel(step.status)}</span>
          </summary>
          <div class="step-detail">
            {#if step.preview}
              <div>
                <div class="field-label" style="margin-bottom: 4px">Preview / impact</div>
                <pre class="code">{prettyJson(step.preview)}</pre>
              </div>
            {/if}
            <div>
              <div class="field-label" style="margin-bottom: 4px">Arguments</div>
              <pre class="code">{prettyJson(step.args)}</pre>
            </div>
            {#if step.result}
              <div>
                <div class="field-label" style="margin-bottom: 4px">Result</div>
                <pre class="code">{prettyJson(step.result)}</pre>
              </div>
            {/if}
            {#if step.error}
              <div class="banner banner-error">{step.error}</div>
            {/if}
            {#if step.started_at || step.finished_at}
              <div class="faint small">
                {#if step.started_at}Started {formatTime(step.started_at)}{/if}
                {#if step.finished_at} · finished {formatTime(step.finished_at)}{/if}
              </div>
            {/if}
          </div>
        </details>
      {/each}
    </div>

    {#if local.status === 'pending_approval' && local.required_secrets.length > 0}
      <div class="secrets-box">
        <div class="row">
          <LockKeyhole size={14} />
          <strong>Secure values required</strong>
        </div>
        <p class="faint small" style="margin: 0">
          These values are sent directly to the encrypted vault over TLS. They never enter the chat
          transcript or the model context.
        </p>
        {#each local.required_secrets as req (req.key)}
          <div class="field">
            <label for={`secret-${local.id}-${req.key}`}>{req.label}</label>
            <input
              id={`secret-${local.id}-${req.key}`}
              type="password"
              autocomplete="new-password"
              placeholder={`Enter ${req.label}`}
              value={secrets[req.key] ?? ''}
              oninput={(e) => (secrets[req.key] = (e.currentTarget as HTMLInputElement).value)}
            />
          </div>
        {/each}
      </div>
    {/if}

    {#if local.status === 'pending_approval' && local.risk === 'high_risk'}
      <div class="banner banner-warn" style="flex-direction: column; gap: 6px">
        <div class="row">
          <AlertTriangle size={15} />
          <strong>High-risk change</strong>
        </div>
        <div>
          After approval, the firewall will wait for confirmation and automatically restore the
          previous configuration after {Math.floor(autoRevertSecs / 60) || 1} minute(s) unless you keep it.
          Type <code class="code-inline">{expectedPhrase}</code> below to confirm.
        </div>
        <input
          type="text"
          placeholder={expectedPhrase}
          value={typed}
          oninput={(e) => (typed = (e.currentTarget as HTMLInputElement).value)}
          aria-label="Typed confirmation phrase"
          autocomplete="off"
          spellcheck="false"
        />
      </div>
    {/if}
  </div>

  <div class="plan-actions">
    {#if local.status === 'pending_approval'}
      <span class="plan-action-note row">
        <FileDiff size={13} />
        Nothing has been applied. Review each step, then approve to run them in order with a snapshot.
      </span>
      {#if !app.hasScope('configure')}
        <span class="badge badge-warn">read-only session</span>
      {/if}
      <button class="btn btn-primary" onclick={approve} disabled={busy !== null || !app.hasScope('configure')}>
        {#if busy === 'approve'}<span class="spinner"></span>{:else}<Play size={14} />{/if}
        Approve &amp; run
      </button>
      <button class="btn btn-danger" onclick={reject} disabled={busy !== null}>
        {#if busy === 'reject'}<span class="spinner"></span>{:else}<X size={14} />{/if}
        Reject
      </button>
    {:else if local.status === 'awaiting_confirmation'}
      <span class="plan-action-note">
        Confirm the changes if the router is still reachable and behaving as expected.
      </span>
      <button class="btn btn-danger" onclick={rollback} disabled={busy !== null}>
        {#if busy === 'rollback'}<span class="spinner"></span>{:else}<RotateCcw size={14} />{/if}
        Roll back now
      </button>
    {:else if local.status === 'approved' || local.status === 'executing'}
      <span class="plan-action-note row">
        <span class="spinner"></span> Executing approved steps…
      </span>
    {:else if local.status === 'completed'}
      <span class="plan-action-note row">
        <CircleCheck size={14} style="color: var(--success)" />
        All steps completed and verified. Snapshot retained for rollback.
      </span>
      {#if local.snapshot_id}
        <button class="btn btn-danger" onclick={rollback} disabled={busy !== null}>
          {#if busy === 'rollback'}<span class="spinner"></span>{:else}<RotateCcw size={14} />{/if}
          Roll back
        </button>
      {/if}
    {:else if local.status === 'failed'}
      <span class="plan-action-note row">
        <AlertTriangle size={14} style="color: var(--danger)" />
        Execution stopped on a failed step.
      </span>
      {#if local.snapshot_id}
        <button class="btn btn-danger" onclick={rollback} disabled={busy !== null}>
          {#if busy === 'rollback'}<span class="spinner"></span>{:else}<RotateCcw size={14} />{/if}
          Roll back
        </button>
      {/if}
    {:else if local.status === 'rejected'}
      <span class="plan-action-note">Rejected. No changes were applied.</span>
    {:else if local.status === 'rolled_back'}
      <span class="plan-action-note">Rolled back to the pre-plan snapshot.</span>
    {/if}
  </div>
</section>

<style>
  .secrets-box {
    border: 1px solid var(--border);
    border-radius: 10px;
    padding: 12px 14px;
    background: var(--bg-elevated);
    display: flex;
    flex-direction: column;
    gap: 9px;
  }
</style>
