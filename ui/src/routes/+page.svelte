<script lang="ts">
  import { onMount } from 'svelte';
  import { page } from '$app/state';
  import { goto } from '$app/navigation';
  import { base } from '$app/paths';
  import {
    api,
    jsonBody,
    patchBody,
    errorMessage
  } from '$lib/api';
  import { app, displayModelName, formatTime } from '$lib/state.svelte';
  import { ConversationStream } from '$lib/events';
  import { speakText, speechOutputSupported } from '$lib/audio';
  import type {
    Conversation,
    ConversationDetail,
    MessageView,
    PlanView,
    ArtifactView,
    AttachmentMeta,
    ToolCallView,
    LiveTool,
    ProviderView
  } from '$lib/types';
  import MessageList from '$lib/components/MessageList.svelte';
  import Composer from '$lib/components/Composer.svelte';
  import ArtifactPanel from '$lib/components/ArtifactPanel.svelte';
  import ToolCallCard from '$lib/components/ToolCallCard.svelte';
  import {
    ShieldCheck,
    Eye,
    Wrench,
    Settings,
    Network,
    Server,
    RefreshCw,
    Wifi,
    FileDown,
    Sparkles,
    Activity,
    AlertTriangle,
    ChevronDown,
    ChevronUp,
    Layers
  } from 'lucide-svelte';

  let currentId = $derived(page.url.searchParams.get('c') || '');

  let conversation = $state<Conversation | null>(null);
  let messages = $state<MessageView[]>([]);
  let plans = $state<PlanView[]>([]);
  let artifacts = $state<ArtifactView[]>([]);
  let attachments = $state<AttachmentMeta[]>([]);
  let persistedTools = $state<ToolCallView[]>([]);
  let liveTools = $state<LiveTool[]>([]);

  let loading = $state(false);
  let loadError = $state('');
  let streaming = $state(false);
  let streamingText = $state('');
  let reasoning = $state('');
  let sending = $state(false);
  let streamState = $state<'connecting' | 'open' | 'closed'>('closed');
  let selectedArtifact = $state<ArtifactView | null>(null);
  let providers = $state<ProviderView[]>([]);
  let providersLoaded = $state(false);
  let showTools = $state(false);
  let quickBusy = $state(false);

  let stream: ConversationStream | null = null;
  let loadSeq = 0;
  let tokenReady = $state(false);

  onMount(() => {
    app.init();
  });

  let hasUsableProvider = $derived(
    providers.some((p) => p.enabled && p.transport === 'genai')
  );

  // Track token presence as a boolean so routine token refreshes do not tear
  // down an active conversation stream.
  $effect(() => {
    app.init();
    tokenReady = Boolean(app.token);
  });

  $effect(() => {
    const ready = tokenReady;
    const id = currentId;
    if (!ready) {
      conversation = null;
      messages = [];
      plans = [];
      artifacts = [];
      attachments = [];
      persistedTools = [];
      liveTools = [];
      streaming = false;
      loading = false;
      stream?.stop();
      stream = null;
      return;
    }
    void loadProviders();
    if (!id) {
      conversation = null;
      messages = [];
      plans = [];
      artifacts = [];
      attachments = [];
      persistedTools = [];
      liveTools = [];
      streaming = false;
      loading = false;
      loadError = '';
      stream?.stop();
      stream = null;
      return;
    }
    void openConversation(id);
    return () => {
      stream?.stop();
      stream = null;
    };
  });

  async function loadProviders() {
    try {
      const res = await api<{ providers: ProviderView[] }>('/providers');
      providers = res.providers;
    } catch {
      // ignore errors here; chat errors will describe auth issues
    } finally {
      providersLoaded = true;
    }
  }

  function applyDetail(detail: ConversationDetail) {
    conversation = detail.conversation;
    messages = detail.messages;
    plans = detail.plans;
    artifacts = detail.artifacts;
    attachments = detail.attachments || [];
    persistedTools = detail.tool_calls || [];
  }

  async function openConversation(id: string) {
    loadSeq += 1;
    const seq = loadSeq;
    loading = true;
    loadError = '';
    streaming = false;
    streamingText = '';
    reasoning = '';
    liveTools = [];
    selectedArtifact = null;
    attachments = [];
    stream?.stop();
    try {
      const detail = await api<ConversationDetail>(`/conversations/${encodeURIComponent(id)}`);
      if (seq !== loadSeq) return;
      applyDetail(detail);
      connectStream(id);
      const pending = sessionStorage.getItem('routerchat_pending_prompt');
      if (pending) {
        try {
          const p = JSON.parse(pending) as { conversationId?: string; prompt?: string };
          if (p.conversationId === id && p.prompt) {
            sessionStorage.removeItem('routerchat_pending_prompt');
            await sendMessage(p.prompt);
          }
        } catch {
          sessionStorage.removeItem('routerchat_pending_prompt');
        }
      }
    } catch (e) {
      if (seq !== loadSeq) return;
      loadError = errorMessage(e);
    } finally {
      if (seq === loadSeq) loading = false;
    }
  }

  function connectStream(id: string) {
    stream?.stop();
    stream = new ConversationStream(
      (event) => {
        void handleEvent(event);
      },
      (status) => {
        streamState = status;
        app.connected = status === 'open';
      }
    );
    stream.connect(id);
  }

  async function syncConversation() {
    if (!currentId) return;
    try {
      const detail = await api<ConversationDetail>(
        `/conversations/${encodeURIComponent(currentId)}`
      );
      applyDetail(detail);
    } catch {
      // SSE will reconnect; don't clobber visible state on transient sync failure.
    }
  }

  async function refreshPlan(planId: string) {
    try {
      const plan = await api<PlanView>(`/plans/${encodeURIComponent(planId)}`);
      upsertPlan(plan);
    } catch {
      // ignore transient refresh errors
    }
  }

  function upsertPlan(plan: PlanView) {
    const idx = plans.findIndex((p) => p.id === plan.id);
    if (idx === -1) {
      plans = [...plans, plan];
    } else {
      const next = [...plans];
      next[idx] = plan;
      plans = next;
    }
  }

  function onPlanUpdate(plan: PlanView) {
    upsertPlan(plan);
  }

  async function refreshArtifact(artifactId: string): Promise<ArtifactView | null> {
    try {
      const artifact = await api<ArtifactView>(`/artifacts/${encodeURIComponent(artifactId)}`);
      const idx = artifacts.findIndex((a) => a.id === artifact.id);
      if (idx === -1) artifacts = [...artifacts, artifact];
      else {
        const next = [...artifacts];
        next[idx] = artifact;
        artifacts = next;
      }
      return artifact;
    } catch {
      return null;
    }
  }

  async function handleEvent(event: Record<string, any>) {
    switch (event.type) {
      case 'turn_started':
        streaming = true;
        streamingText = '';
        reasoning = '';
        liveTools = [];
        loadError = '';
        void syncConversation();
        break;
      case 'message_delta':
        streamingText += String(event.delta ?? '');
        break;
      case 'reasoning_delta':
        reasoning += String(event.delta ?? '');
        break;
      case 'tool_started':
        liveTools = [
          ...liveTools,
          {
            call_id: String(event.tool_call_id ?? crypto.randomUUID()),
            tool_name: String(event.tool_name ?? 'tool'),
            args: (event.args as Record<string, unknown>) || {},
            status: 'running',
            started_at: new Date().toISOString()
          }
        ];
        break;
      case 'tool_completed':
        liveTools = liveTools.map((tool) =>
          tool.call_id === event.tool_call_id
            ? {
                ...tool,
                status: (event.status as LiveTool['status']) || 'ok',
                result: event.result
              }
            : tool
        );
        break;
      case 'plan_created':
        if (event.plan_id) await refreshPlan(String(event.plan_id));
        app.toast(`Plan ready for review: ${event.title || 'Proposed change'}`, 'info');
        break;
      case 'plan_approved':
      case 'plan_updated':
      case 'step_updated':
        if (event.plan_id) await refreshPlan(String(event.plan_id));
        break;
      case 'artifact_created':
        if (event.artifact_id) {
          const artifact = await refreshArtifact(String(event.artifact_id));
          // Auto-open visual artifacts (diagrams/widgets) so rich output is seen
          // immediately; truncated JSON dumps stay available via the strip.
          if (artifact && event.kind !== 'json') selectedArtifact = artifact;
        }
        break;
      case 'message_completed':
        streamingText = String(event.content ?? streamingText);
        if (app.voice.autoSpeak && app.voice.ttsEnabled && event.content) {
          speakText(String(event.content));
        }
        break;
      case 'turn_completed':
        streaming = false;
        streamingText = '';
        reasoning = '';
        liveTools = [];
        if (event.plan_id) await refreshPlan(String(event.plan_id));
        await syncConversation();
        window.dispatchEvent(new Event('routerchat:conversations-changed'));
        break;
      case 'turn_error':
        streaming = false;
        liveTools = [];
        loadError = String(event.error || 'The turn failed.');
        app.toast(loadError, 'error');
        void syncConversation();
        break;
      case 'notice':
        app.toast(String(event.message || ''), 'info');
        break;
      default:
        break;
    }
  }

  async function sendMessage(text: string, attachmentIds: string[] = []): Promise<boolean> {
    if (!app.token) {
      app.toast('Not authenticated', 'error');
      return false;
    }
    if (!currentId || !conversation) {
      await startConversation(text, 'ask');
      return true;
    }
    if (sending || streaming) return false;
    sending = true;
    streaming = true;
    streamingText = '';
    reasoning = '';
    liveTools = [];
    loadError = '';
    const optimistic: MessageView = {
      id: `local-${Date.now()}`,
      role: 'user',
      content: text.trim() || '(attached files)',
      parts: [],
      created_at: new Date().toISOString(),
      pending: true
    };
    messages = [...messages, optimistic];
    try {
      await api(
        `/conversations/${encodeURIComponent(currentId)}/messages`,
        jsonBody({ content: text, attachment_ids: attachmentIds })
      );
      sending = false;
      if (conversation && conversation.title === 'New chat') {
        const title = text.replace(/\s+/g, ' ').trim().slice(0, 70) || 'New chat';
        try {
          const res = await api<{ conversation: Conversation }>(
            `/conversations/${encodeURIComponent(currentId)}`,
            patchBody({ title })
          );
          conversation = res.conversation;
          window.dispatchEvent(new Event('routerchat:conversations-changed'));
        } catch {
          // non-fatal; SSE sync will still work
        }
      }
      return true;
    } catch (e) {
      sending = false;
      streaming = false;
      messages = messages.filter((m) => m.id !== optimistic.id);
      loadError = errorMessage(e);
      app.toast(loadError, 'error');
      return false;
    }
  }

  async function startConversation(prompt: string, mode: 'ask' | 'configure') {
    if (quickBusy) return;
    if (mode === 'configure' && !app.hasScope('configure')) {
      app.toast('Your session is read-only; configure scope is required for change plans.', 'error');
      return;
    }
    quickBusy = true;
    try {
      const title = prompt.replace(/\s+/g, ' ').trim().slice(0, 70) || 'New chat';
      const res = await api<{ conversation: Conversation }>(
        '/conversations',
        jsonBody({ mode, title })
      );
      const id = res.conversation.id;
      if (prompt) {
        sessionStorage.setItem(
          'routerchat_pending_prompt',
          JSON.stringify({ conversationId: id, prompt })
        );
      }
      window.dispatchEvent(new Event('routerchat:conversations-changed'));
      await goto(`/?c=${encodeURIComponent(id)}`);
    } catch (e) {
      app.toast(errorMessage(e), 'error');
    } finally {
      quickBusy = false;
    }
  }

  async function setMode(next: 'ask' | 'configure') {
    if (!conversation || conversation.mode === next) return;
    if (next === 'configure' && !app.hasScope('configure')) {
      app.toast('Your OPNsense session has read-only (ask) scope.', 'error');
      return;
    }
    try {
      const res = await api<{ conversation: Conversation }>(
        `/conversations/${encodeURIComponent(conversation.id)}`,
        patchBody({ mode: next })
      );
      conversation = res.conversation;
      window.dispatchEvent(new Event('routerchat:conversations-changed'));
      if (next === 'ask') {
        app.toast('Ask mode: read-only tools only.', 'info');
      } else {
        app.toast('Configure mode: changes are proposed as plans and require your approval.', 'info');
      }
    } catch (e) {
      app.toast(errorMessage(e), 'error');
    }
  }

  async function quickAction(prompt: string, mode: 'ask' | 'configure' = 'ask') {
    if (!currentId || !conversation) {
      await startConversation(prompt, mode);
      return;
    }
    if (mode !== conversation.mode) {
      await setMode(mode);
      if (conversation?.mode !== mode) return;
    }
    await sendMessage(prompt);
  }

  function openInlineMermaid(code: string) {
    selectedArtifact = {
      id: `inline-${Date.now()}`,
      kind: 'mermaid',
      title: 'Diagram',
      spec: { code },
      created_at: new Date().toISOString()
    };
  }

  function speakReply(text: string) {
    if (!speechOutputSupported()) {
      app.toast('Speech output is not supported in this browser.', 'error');
      return;
    }
    if (!app.voice.ttsEnabled) {
      app.toast('Read-aloud is disabled in Settings.', 'info');
      return;
    }
    speakText(text);
  }

  let streamLabel = $derived(
    streamState === 'open' ? 'Live' : streamState === 'connecting' ? 'Connecting' : 'Offline'
  );

  let busy = $derived(streaming || sending);
</script>

<div class="chat-layout">
  {#if !app.bootstrapped}
    <div class="empty-state">
      <span class="spinner"></span>
      <p>Starting RouterChat…</p>
    </div>
  {:else if !app.token}
    <div class="empty-state">
      <h1>Not authenticated</h1>
      <p>Open RouterChat from the OPNsense menu to obtain a scoped session token.</p>
    </div>
  {:else if !currentId}
    <div class="page" style="overflow-y: auto">
      <div class="empty-state" style="margin-top: 28px">
        <div class="brand-mark" style="width: 46px; height: 46px; border-radius: 14px">
          <ShieldCheck size={24} />
        </div>
        <h1>What should we do on the router?</h1>
        <p>
          Ask how the firewall is configured, troubleshoot from real state, or switch to Configure
          mode to propose a reviewed, reversible change plan. Nothing is applied without your
          approval.
        </p>

        {#if providersLoaded && !hasUsableProvider}
          <div class="banner banner-warn" style="max-width: 640px; text-align: left">
            <AlertTriangle size={16} style="flex-shrink: 0; margin-top: 1px" />
            <div class="grow">
              No LLM provider is configured yet. Add a provider (API key or local Ollama) in
              Settings before chatting.
              <div style="margin-top: 6px">
                <a class="btn btn-sm btn-primary" href={`${base}/settings`}>
                  <Settings size={13} /> Open provider settings
                </a>
              </div>
            </div>
          </div>
        {/if}

        <div class="quick-grid">
          <button class="quick-card" onclick={() => quickAction('Give me a concise overview of the router: interfaces, gateways and firewall rule count.', 'ask')} disabled={quickBusy}>
            <strong><Server size={14} style="display:inline; vertical-align: -2px" /> Router overview</strong>
            <span>Read interface, gateway and service status.</span>
          </button>
          <button class="quick-card" onclick={() => quickAction('Review the current firewall rules as a rich table artifact, explain what they allow, and flag anything risky or overly broad. Call system.inventory first if you need installed-plugin context.', 'ask')} disabled={quickBusy}>
            <strong><Eye size={14} style="display:inline; vertical-align: -2px" /> Review firewall rules</strong>
            <span>Inspect rules and explain what they allow.</span>
          </button>
          <button class="quick-card" onclick={() => quickAction('Set up a new guest VLAN with an isolated subnet, DHCP and a firewall rule that only allows internet access. Ask me for any missing details.', 'configure')} disabled={quickBusy}>
            <strong><Wifi size={14} style="display:inline; vertical-align: -2px" /> Guest network plan</strong>
            <span>Propose VLAN, DHCP and isolation rules for review.</span>
          </button>
          <button class="quick-card" onclick={() => quickAction('Use artifact.create to draw the current network topology from live interfaces and gateways (topology or Mermaid diagram), then summarize the path from internet to LAN.', 'ask')} disabled={quickBusy}>
            <strong><Network size={14} style="display:inline; vertical-align: -2px" /> Network diagram</strong>
            <span>Ask for a diagram of the default path.</span>
          </button>
          <button class="quick-card" onclick={() => quickAction('Check whether firmware or plugin updates are available and summarize any changelog highlights.', 'ask')} disabled={quickBusy}>
            <strong><FileDown size={14} style="display:inline; vertical-align: -2px" /> Check updates</strong>
            <span>Inspect firmware status and changelog.</span>
          </button>
          <button class="quick-card" onclick={() => quickAction('Inspect current router health and services, and create a metrics artifact summarizing uptime, services and any issues.', 'ask')} disabled={quickBusy}>
            <strong><Activity size={14} style="display:inline; vertical-align: -2px" /> Service health</strong>
            <span>List services and their state.</span>
          </button>
        </div>
      </div>
    </div>
    <Composer
      send={(text) => sendMessage(text)}
      disabled={!app.token || quickBusy}
      streaming={busy}
      conversationId=""
      placeholder="Describe what you want to know or change on the firewall…"
    />
  {:else}
    <div class="chat-header">
      <div class="row" style="min-width: 0; flex: 1 1 280px">
        <div style="min-width: 0">
          <div class="row" style="min-width: 0">
            <strong style="overflow: hidden; text-overflow: ellipsis; white-space: nowrap">
              {conversation?.title || 'Conversation'}
            </strong>
            <span
              class="badge"
              class:badge-success={streamState === 'open'}
              class:badge-warn={streamState === 'connecting'}
              class:badge-danger={streamState === 'closed'}
              title="Events stream status"
            >
              {streamState === 'open' ? '●' : '○'} {streamLabel}
            </span>
          </div>
          <div class="faint small" style="margin-top: 2px">
            Model: {displayModelName(conversation?.model)} · {app.scopes.includes('configure') ? 'configure allowed' : 'read-only session'}
          </div>
        </div>
      </div>
      <div class="row wrap">
        <div class="segmented" role="group" aria-label="Conversation mode">
          <button
            class:active={conversation?.mode === 'ask'}
            onclick={() => setMode('ask')}
            title="Read-only: inspect and explain only"
          >
            <Eye size={13} /> Ask
          </button>
          <button
            class:active={conversation?.mode === 'configure'}
            onclick={() => setMode('configure')}
            disabled={!app.hasScope('configure')}
            title={
              app.hasScope('configure')
                ? 'Propose changes as plans that require approval'
                : 'Read-only session'
            }
          >
            <Wrench size={13} /> Configure
          </button>
        </div>
        {#if artifacts.length > 0}
          <button class="btn btn-sm" onclick={() => (selectedArtifact = artifacts[artifacts.length - 1])}>
            <Layers size={13} /> Artifacts ({artifacts.length})
          </button>
        {/if}

        {#if persistedTools.length > 0}
          <button class="btn btn-sm" onclick={() => (showTools = !showTools)}>
            <Wrench size={13} /> Tools ({persistedTools.length})
            {#if showTools}<ChevronUp size={13} />{:else}<ChevronDown size={13} />{/if}
          </button>
        {/if}
        <button class="btn btn-ghost btn-icon" title="Resync conversation" onclick={() => void syncConversation()}>
          <RefreshCw size={14} />
        </button>
      </div>
    </div>

    {#if artifacts.length > 0}
      <div class="artifact-strip" aria-label="Conversation artifacts">
        {#each artifacts as artifact (artifact.id)}
          <button class="artifact-chip" onclick={() => (selectedArtifact = artifact)} title={artifact.title}>
            <Layers size={12} />
            <span>{artifact.title}</span>
            <span class="artifact-chip-kind">{artifact.kind}</span>
          </button>
        {/each}
      </div>
    {/if}

    {#if providersLoaded && !hasUsableProvider}
      <div style="padding: 10px 20px 0">
        <div class="banner banner-warn">
          <AlertTriangle size={15} style="flex-shrink: 0; margin-top: 1px" />
          <div class="grow">
            No enabled LLM provider. <a href={`${base}/settings`}>Configure one in Settings</a> to start chatting.
          </div>
        </div>
      </div>
    {/if}

    {#if showTools && persistedTools.length > 0}
      <div style="padding: 10px 20px 0">
        <div class="stack-sm" style="max-height: 300px; overflow-y: auto">
          {#each persistedTools.slice(-25) as tool (tool.id)}
            <ToolCallCard call={tool} />
          {/each}
        </div>
      </div>
    {/if}

    {#if loadError && messages.length === 0 && !loading}
      <div style="padding: 14px 20px 0">
        <div class="banner banner-error">{loadError}</div>
      </div>
    {/if}

    {#if loading && messages.length === 0}
      <div class="messages">
        <div class="messages-inner">
          <div class="empty-state">
            <span class="spinner"></span>
            <p class="muted">Loading conversation…</p>
          </div>
        </div>
      </div>
    {:else if messages.length === 0 && !streaming && artifacts.length === 0}
      <div class="messages">
        <div class="messages-inner">
          <div class="empty-state">
            <h1>{conversation?.mode === 'configure' ? 'Configure the router, safely' : 'Ask about this router'}</h1>
            <p>
              {conversation?.mode === 'configure'
                ? 'Describe the outcome you want. RouterChat will inspect the current state, ask for missing details, and propose a reviewed plan. Nothing runs until you approve it.'
                : 'Ask about interfaces, firewall rules, DHCP, DNS, gateways or services. Switch to Configure mode when you want a change plan.'}
            </p>
            <div class="quick-grid">
              <button class="quick-card" onclick={() => quickAction('Give me a concise overview of the router and any obvious issues.', 'ask')}>
                <strong><Server size={14} style="display:inline; vertical-align: -2px" /> Router overview</strong>
                <span>Summarize live system and interface state.</span>
              </button>
              <button class="quick-card" onclick={() => quickAction('Show the current firewall rules as a table and explain the risky ones.', 'ask')}>
                <strong><Eye size={14} style="display:inline; vertical-align: -2px" /> Review rules</strong>
                <span>Explain what current rules allow.</span>
              </button>
              <button class="quick-card" onclick={() => quickAction('Create a plan to add a guest VLAN 30 on igc1 with an isolated subnet 192.168.30.0/24, DHCP, internet-only firewall rule and a firewall alias guest_net. Ask me for anything missing.', 'configure')}>
                <strong><Sparkles size={14} style="display:inline; vertical-align: -2px" /> Guest VLAN plan</strong>
                <span>Propose VLAN, alias and firewall rule.</span>
              </button>
            </div>
          </div>
        </div>
      </div>
    {:else}
      <MessageList
        {messages}
        {streaming}
        {streamingText}
        {reasoning}
        {liveTools}
        {plans}
        {attachments}
        onopenmermaid={openInlineMermaid}
        onplanupdate={onPlanUpdate}
        onspeak={speakReply}
      />
    {/if}

    <Composer
      send={(text, attachmentIds) => sendMessage(text, attachmentIds)}
      disabled={loading || !conversation}
      streaming={busy}
      conversationId={currentId}
      placeholder={
        conversation?.mode === 'configure'
          ? 'Describe the change you want; it becomes an approvable plan…'
          : 'Ask about the firewall, interfaces, rules or services…'
      }
    />
  {/if}

  {#if selectedArtifact}
    <ArtifactPanel artifact={selectedArtifact} onclose={() => (selectedArtifact = null)} />
  {/if}
</div>
