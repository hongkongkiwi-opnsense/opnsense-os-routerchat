<script lang="ts">
  import { app, formatTime, prettyJson } from '$lib/state.svelte';
  import { api, errorMessage } from '$lib/api';
  import type { AuditRow } from '$lib/types';
  import {
    Activity,
    RefreshCw,
    Search,
    ShieldAlert,
    Wrench,
    UserRound,
    ChevronDown
  } from 'lucide-svelte';

  let rows = $state<AuditRow[]>([]);
  let loading = $state(false);
  let error = $state('');
  let filter = $state('');
  let actionFilter = $state('all');

  $effect(() => {
    app.init();
    if (app.token) void load();
  });

  async function load() {
    loading = true;
    error = '';
    try {
      const res = await api<{ audit: AuditRow[] }>('/audit?limit=300');
      rows = res.audit;
    } catch (e) {
      error = errorMessage(e);
    } finally {
      loading = false;
    }
  }

  let actions = $derived(
    [...new Set(rows.map((r) => r.action.split('.')[0]))].sort()
  );

  let filtered = $derived.by(() => {
    const q = filter.trim().toLowerCase();
    return rows.filter((row) => {
      if (actionFilter !== 'all' && !row.action.startsWith(actionFilter)) return false;
      if (!q) return true;
      return (
        row.action.toLowerCase().includes(q) ||
        row.actor.toLowerCase().includes(q) ||
        (row.tool_name || '').toLowerCase().includes(q) ||
        (row.result_summary || '').toLowerCase().includes(q) ||
        (row.plan_id || '').toLowerCase().includes(q)
      );
    });
  });

  function actionBadge(action: string): string {
    if (action.startsWith('plan.step') || action.startsWith('plan.executed') || action.startsWith('plan.failed')) {
      return 'badge-warn';
    }
    if (action.startsWith('plan.created') || action.startsWith('plan.approved')) return 'badge-accent';
    if (action.includes('rejected') || action.includes('rolled_back') || action.includes('failed')) {
      return 'badge-danger';
    }
    return '';
  }
</script>

<div class="page">
  <div class="page-pad">
    <div class="section-title">
      <h2><Activity size={18} style="display:inline; vertical-align:-3px" /> Activity &amp; audit log</h2>
      <div class="row">
        <span class="badge">{rows.length} entries</span>
        <button class="btn btn-sm" onclick={() => void load()} disabled={loading}>
          {#if loading}<span class="spinner"></span>{:else}<RefreshCw size={13} />{/if} Refresh
        </button>
      </div>
    </div>

    <p class="muted small" style="margin-top: -4px">
      Durable record of tool reads, proposed plan steps, approvals, executions, rollbacks and setting
      changes. Secrets and secret values are never written here.
    </p>

    {#if !app.hasScope('configure')}
      <div class="banner banner-warn" style="margin-top: 12px">
        <ShieldAlert size={15} />
        The audit log requires configure scope; your current session is read-only.
      </div>
    {/if}
    {#if error}
      <div class="banner banner-error" style="margin-top: 12px">{error}</div>
    {/if}

    <div class="card card-pad" style="margin-top: 14px">
      <div class="input-row">
        <div class="field" style="flex: 1 1 260px">
          <label for="audit-filter">Filter entries</label>
          <input id="audit-filter" type="search" bind:value={filter} placeholder="actor, action, tool, summary…" />
        </div>
        <div class="field" style="flex: 0 1 190px">
          <label for="audit-action">Category</label>
          <select id="audit-action" bind:value={actionFilter}>
            <option value="all">All</option>
            {#each actions as action (action)}
              <option value={action}>{action}</option>
            {/each}
          </select>
        </div>
      </div>
    </div>

    <div class="card" style="margin-top: 14px; overflow: hidden">
      {#if filtered.length === 0 && !loading}
        <div class="empty-state" style="padding: 34px">
          <p class="muted">No audit entries match your filter yet.</p>
        </div>
      {:else}
        {#each filtered as row (row.id)}
          <div class="audit-item">
            <div>
              <div class="small" style="font-weight: 600">{formatTime(row.ts)}</div>
              <div class="faint small row" style="margin-top: 3px">
                <UserRound size={11} /> {row.actor}
              </div>
            </div>
            <div style="min-width: 0">
              <div class="row wrap">
                <span class="badge {actionBadge(row.action)}">{row.action}</span>
                {#if row.tool_name}
                  <span class="badge mono"><Wrench size={11} /> {row.tool_name}</span>
                {/if}
                {#if row.plan_id}
                  <span class="badge mono" title={row.plan_id}>plan {row.plan_id.slice(0, 8)}</span>
                {/if}
              </div>
              {#if row.result_summary}
                <div class="small" style="margin-top: 4px; overflow-wrap: anywhere">{row.result_summary}</div>
              {/if}
              {#if Object.keys(row.metadata || {}).length > 0 || row.args_hash}
                <details style="margin-top: 5px">
                  <summary class="faint small" style="cursor: pointer">
                    Details <ChevronDown size={11} style="display:inline; vertical-align:-1px" />
                  </summary>
                  {#if row.args_hash}
                    <div class="faint mono small" style="margin-top: 4px">args_hash: {row.args_hash}</div>
                  {/if}
                  <pre class="code" style="margin-top: 5px">{prettyJson(row.metadata || {})}</pre>
                </details>
              {/if}
            </div>
          </div>
        {/each}
      {/if}
    </div>
  </div>
</div>
