<script lang="ts">
  import { onMount } from 'svelte';
  import { page } from '$app/state';
  import { goto } from '$app/navigation';
  import { base } from '$app/paths';
  import { api, jsonBody, deleteReq, errorMessage } from '$lib/api';
  import { app, formatTime } from '$lib/state.svelte';
  import type { Conversation } from '$lib/types';
  import {
    MessageSquarePlus,
    MessagesSquare,
    Trash2,
    Settings,
    Activity,
    Router,
    RefreshCw
  } from 'lucide-svelte';

  let { open = false, onclose }: { open?: boolean; onclose?: () => void } = $props();

  let conversations = $state<Conversation[]>([]);
  let loading = $state(false);
  let error = $state('');
  let creating = $state(false);

  let currentConvId = $derived(page.url.searchParams.get('c') || '');
  let pathname = $derived(page.url.pathname);
  let relPath = $derived(
    base && base !== '/' && pathname.startsWith(base)
      ? pathname.slice(base.length) || '/'
      : pathname
  );

  async function loadConversations() {
    loading = true;
    error = '';
    try {
      const res = await api<{ conversations: Conversation[] }>('/conversations');
      conversations = res.conversations;
    } catch (e) {
      error = errorMessage(e);
    } finally {
      loading = false;
    }
  }

  onMount(() => {
    const handler = () => void loadConversations();
    window.addEventListener('routerchat:conversations-changed', handler);
    return () => window.removeEventListener('routerchat:conversations-changed', handler);
  });

  $effect(() => {
    const token = app.token;
    if (token) void loadConversations();
  });

  async function newChat() {
    if (creating) return;
    creating = true;
    try {
      const res = await api<{ conversation: Conversation }>(
        '/conversations',
        jsonBody({ mode: 'ask', title: 'New chat' })
      );
      conversations = [res.conversation, ...conversations];
      onclose?.();
      await goto(`/?c=${encodeURIComponent(res.conversation.id)}`);
    } catch (e) {
      app.toast(errorMessage(e), 'error');
    } finally {
      creating = false;
    }
  }

  async function deleteConversation(id: string, event: MouseEvent) {
    event.preventDefault();
    event.stopPropagation();
    if (!window.confirm('Delete this conversation and its plans/artifacts?')) return;
    try {
      await api(`/conversations/${id}`, deleteReq());
      conversations = conversations.filter((c) => c.id !== id);
      window.dispatchEvent(new Event('routerchat:conversations-changed'));
      if (currentConvId === id) {
        await goto('/');
      }
    } catch (e) {
      app.toast(errorMessage(e), 'error');
    }
  }

  function openConversation(id: string) {
    onclose?.();
    void goto(`/?c=${encodeURIComponent(id)}`);
  }

  const groups = $derived.by(() => {
    const buckets: { label: string; items: Conversation[] }[] = [
      { label: 'Today', items: [] },
      { label: 'Previous 7 days', items: [] },
      { label: 'Older', items: [] }
    ];
    const now = new Date();
    for (const conv of conversations) {
      const d = new Date(conv.updated_at);
      const dayDiff = Math.floor((now.getTime() - d.getTime()) / 86_400_000);
      if (dayDiff <= 0) buckets[0].items.push(conv);
      else if (dayDiff < 7) buckets[1].items.push(conv);
      else buckets[2].items.push(conv);
    }
    return buckets.filter((b) => b.items.length > 0);
  });
</script>

<aside class="sidebar" class:open>
  <div class="sidebar-head">
    <div class="brand">
      <span class="brand-mark"><Router size={17} /></span>
      <span>RouterChat</span>
    </div>
    <button class="btn btn-ghost btn-icon mobile-only" aria-label="Close sidebar" onclick={onclose}>
      ✕
    </button>
  </div>

  <div style="padding: 0 12px 8px">
    <button class="btn btn-primary btn-block" onclick={newChat} disabled={creating}>
      {#if creating}
        <span class="spinner"></span>
      {:else}
        <MessageSquarePlus size={15} />
      {/if}
      New chat
    </button>
  </div>

  <div class="sidebar-scroll">
    <div class="sidebar-section">
      <div class="sidebar-label row-between">
        <span>Conversations</span>
        <button
          class="icon-btn"
          aria-label="Refresh conversations"
          onclick={() => void loadConversations()}
        >
          {#if loading}<span class="spinner"></span>{:else}<RefreshCw size={12} />{/if}
        </button>
      </div>
      {#if error}
        <div class="banner banner-error" style="margin: 6px 0">{error}</div>
      {/if}
      {#if !loading && conversations.length === 0 && !error}
        <p class="faint small" style="padding: 6px 10px">
          No conversations yet. Start one to inspect or configure the firewall.
        </p>
      {/if}
      {#each groups as group}
        <div class="sidebar-label" style="margin-top: 8px">{group.label}</div>
        {#each group.items as conv (conv.id)}
          <div class="conv-row">
            <button
              class="conv-item"
              class:active={currentConvId === conv.id && relPath === '/'}
              onclick={() => openConversation(conv.id)}
              title={conv.title}
            >
              <MessagesSquare size={14} style="flex-shrink: 0" />
              <span class="conv-title">{conv.title}</span>
              {#if conv.mode === 'configure'}
                <span class="conv-mode">cfg</span>
              {/if}
            </button>
            {#if app.hasScope('configure')}
              <button
                class="conv-delete"
                aria-label={`Delete ${conv.title}`}
                title="Delete conversation"
                onclick={(e) => deleteConversation(conv.id, e)}
              >
                <Trash2 size={13} />
              </button>
            {/if}
          </div>
        {/each}
      {/each}
    </div>

    <div class="sidebar-section">
      <div class="sidebar-label">Workspace</div>
      <a
        class="nav-item"
        class:active={relPath.startsWith('/settings')}
        href={`${base}/settings`}
        onclick={onclose}
      >
        <Settings size={14} /> Settings
      </a>
      <a
        class="nav-item"
        class:active={relPath.startsWith('/activity')}
        href={`${base}/activity`}
        onclick={onclose}
      >
        <Activity size={14} /> Activity &amp; audit
      </a>
    </div>
  </div>

  <div class="sidebar-footer">
    <div class="row wrap">
      <span class="badge badge-accent">Rust daemon</span>
      <span class="badge">OPNsense</span>
    </div>
    <div class="row-between">
      <span>{app.user || 'unknown user'}</span>
      <span>{app.scopes.includes('configure') ? 'ask + configure' : 'ask only'}</span>
    </div>
    <div class="row-between">
      <a href="/" target="_top" style="color: inherit; text-decoration: none">← Back to OPNsense</a>
      <span title="RouterChat daemon version">v0.2.0</span>
    </div>
  </div>
</aside>
