<script lang="ts">
  import { app } from '$lib/state.svelte';
  import { api, jsonBody, putBody, deleteReq, opnsenseApi, errorMessage } from '$lib/api';
  import type {
    ProviderView,
    ProviderTemplate,
    CatalogModel,
    RouterNote,
    SettingsResponse,
    OAuthConnectorInfo
  } from '$lib/types';
  import {
    Plus,
    Trash2,
    RefreshCw,
    KeyRound,
    AlertTriangle,
    Brain,
    BrainCircuit,
    Save,
    Search,
    Database,
    BookOpen,
    PlugZap,
    ShieldCheck,
    Check,
    X,
    LockKeyhole,
    Info,
    Sparkles,
    Volume2
  } from 'lucide-svelte';

  let providers = $state<ProviderView[]>([]);
  let templates = $state<ProviderTemplate[]>([]);
  let catalogModels = $state<CatalogModel[]>([]);
  let catalogSummary = $state<{ providers: number; models: number; refreshed_at?: string } | null>(null);
  let catalogQuery = $state('');
  let catalogProvider = $state('');
  let catalogLoading = $state(false);
  let catalogRefreshing = $state(false);
  let catalogError = $state('');

  let notes = $state<RouterNote[]>([]);
  let newNote = $state('');
  let connectors = $state<OAuthConnectorInfo[]>([]);
  let version = $state('');
  let loading = $state(true);
  let error = $state('');

  // Add provider form
  let templateKey = $state('');
  let formName = $state('');
  let formAdapter = $state('openai');
  let formBaseUrl = $state('');
  let formAuth = $state('api_key');
  let formApiKey = $state('');
  let formDefaultModel = $state('');
  let creating = $state(false);
  let createError = $state('');

  // Jev form
  let jevName = $state('Jev');
  let jevBaseUrl = $state('https://api.typesafe.ai');
  let jevApiKey = $state('');
  let jevModel = $state('jev-latest');
  let jevCreating = $state(false);

  // Jev test
  let jevInstructions = $state('Is the operator asking to change router configuration?');
  let jevState = $state('Create a guest VLAN with tag 30 and allow internet only.');
  let jevResult = $state<{ probability: number; latency_ms: number; model: string } | null>(null);
  let jevTesting = $state(false);
  let jevError = $state('');

  let actionError = $state('');
  let busyId = $state('');
  let savingVoice = $state(false);

  // OPNsense plugin settings (config.xml via PHP model API)
  let osEnabled = $state(true);
  let osUrl = $state('');
  let osApiKey = $state('');
  let osApiSecret = $state('');
  let osCaCert = $state('');
  let osAllowHttp = $state(false);
  let osTokenTtl = $state(3600);
  let osAutoRevert = $state(120);
  let osProxy = $state('');
  let osLoaded = $state(false);
  let osSaving = $state(false);
  let osError = $state('');
  let osSaved = $state('');

  // Token savers (Antigravity-style; default on)
  let tsCaveman = $state('lite');
  let tsCompactTools = $state(true);
  let tsRtkStyle = $state(true);
  let tsCompactHistory = $state(true);
  let tsToolOutputChars = $state(8000);
  let tsHistoryBudget = $state(120000);
  let tsKeepMessages = $state(24);
  let tsSaving = $state(false);
  let tsError = $state('');
  let tsSaved = $state('');

  // SOUL.md / system instructions override (empty = built-in SOUL.md)
  let soulMd = $state('');
  let soulSaving = $state(false);
  let soulError = $state('');
  let soulSaved = $state('');

  // Retention / storage stats
  let retEnabled = $state(true);
  let retMaxConvs = $state(100);
  let retMaxMessages = $state(400);
  let retMaxAudit = $state(5000);
  let retAuditDays = $state(90);
  let retToolDays = $state(30);
  let retAttachmentDays = $state(30);
  let retSaving = $state(false);
  let retPruning = $state(false);
  let retError = $state('');
  let retSaved = $state('');
  let storageStats = $state<{
    db_size_bytes: number;
    wal_size_bytes: number;
    conversations: number;
    messages: number;
    plans: number;
    artifacts: number;
    attachments: number;
    tool_calls: number;
    audit_rows: number;
  } | null>(null);

  let jevProviders = $derived(providers.filter((p) => p.transport === 'jev'));
  let genaiProviders = $derived(providers.filter((p) => p.transport === 'genai'));

  // MCP servers (Streamable HTTP; bearer token encrypted in secret vault)
  type McpServerView = { id: string; name: string; url: string; enabled: boolean; has_token: boolean };
  let mcpServers = $state<McpServerView[]>([]);
  let mcpName = $state('');
  let mcpUrl = $state('');
  let mcpToken = $state('');
  let mcpBusy = $state(false);
  let mcpBusyId = $state('');
  let mcpError = $state('');
  let mcpTest = $state<Record<string, string>>({});

  // Skills / playbooks
  type SkillViewLocal = { name: string; description: string; body: string; builtin: boolean; enabled?: boolean };
  let skills = $state<SkillViewLocal[]>([]);
  let skillName = $state('');
  let skillDesc = $state('');
  let skillBody = $state('');
  let skillBusy = $state(false);
  let skillError = $state('');

  // Memory provider (local SQLite default; optional Mem0/Zep)
  type MemoryConfigLocal = { provider: string; user_id: string; base_url: string | null; auto_recall: boolean; top_k: number };
  type MemoryItemLocal = { id: string; content: string; tags?: string; source?: string; score?: number };
  let memoryConfig = $state<MemoryConfigLocal>({ provider: 'local', user_id: 'routerchat', base_url: '', auto_recall: true, top_k: 5 });
  let memoryHasToken = $state(false);
  let memoryToken = $state('');
  let memoryItems = $state<Array<{ id: string; content: string; tags: string; source: string; created_at: string; updated_at: string }>>([]);
  let memoryBusy = $state(false);
  let memoryError = $state('');
  let memorySaved = $state('');
  let memoryTestQuery = $state('');
  let memoryTestResults = $state<MemoryItemLocal[]>([]);
  let memoryTesting = $state(false);

  // Server STT/TTS (OpenAI-compatible providers; browser Web Speech fallback)
  type AudioSettingsLocal = {
    stt: { enabled: boolean; base_url: string; model: string; language: string };
    tts: { enabled: boolean; base_url: string; model: string; voice: string; format: string; speed: number };
  };
  let audioConfig = $state<AudioSettingsLocal>({
    stt: { enabled: false, base_url: 'https://api.openai.com/v1', model: 'whisper-1', language: '' },
    tts: { enabled: false, base_url: 'https://api.openai.com/v1', model: 'tts-1', voice: 'alloy', format: 'mp3', speed: 1 }
  });
  let audioHasSttToken = $state(false);
  let audioHasTtsToken = $state(false);
  let audioSttToken = $state('');
  let audioTtsToken = $state('');
  let audioBusy = $state(false);
  let audioError = $state('');
  let audioSaved = $state('');
  let audioTestText = $state('RouterChat speech test ready.');
  let audioTestBusy = $state(false);
  let audioTestStatus = $state('');
  let sttPresetKey = $state('');
  let ttsPresetKey = $state('');
  const sttPresets = [
    { key: 'openai', label: 'OpenAI Whisper', base_url: 'https://api.openai.com/v1', model: 'whisper-1' },
    { key: 'groq', label: 'Groq Whisper', base_url: 'https://api.groq.com/openai/v1', model: 'whisper-large-v3' },
    { key: 'local', label: 'Local whisper.cpp / OpenAI-compatible', base_url: 'http://127.0.0.1:8080/v1', model: 'whisper-1' }
  ];
  const ttsPresets = [
    { key: 'openai', label: 'OpenAI TTS', base_url: 'https://api.openai.com/v1', model: 'tts-1', voice: 'alloy' },
    { key: 'local', label: 'Local OpenAI-compatible (Kokoro etc.)', base_url: 'http://127.0.0.1:8880/v1', model: 'kokoro', voice: 'af_heart' }
  ];

  $effect(() => {
    app.init();
    if (app.token) void loadAll();
  });

  async function loadAll() {
    loading = true;
    error = '';
    try {
      const [provRes, settingsRes, connRes] = await Promise.all([
        api<{ providers: ProviderView[] }>('/providers'),
        api<SettingsResponse>('/settings'),
        api<{ connectors: OAuthConnectorInfo[] }>('/oauth/connectors')
      ]);
      providers = provRes.providers;
      notes = settingsRes.notes || [];
      version = settingsRes.version || '';
      connectors = connRes.connectors || [];
      const voiceSetting = (settingsRes.settings || []).find((s) => s.key === 'voice')?.value;
      if (voiceSetting && typeof voiceSetting === 'object') {
        const v = voiceSetting as Record<string, unknown>;
        app.setVoice({
          autoSpeak: typeof v.autoSpeak === 'boolean' ? v.autoSpeak : app.voice.autoSpeak,
          ttsEnabled: typeof v.ttsEnabled === 'boolean' ? v.ttsEnabled : app.voice.ttsEnabled,
          language: typeof v.language === 'string' ? v.language : app.voice.language,
          rate: typeof v.rate === 'number' ? v.rate : app.voice.rate
        });
      }
      const retention = (settingsRes.settings || []).find((s) => s.key === 'retention')?.value;
      if (retention && typeof retention === 'object') {
        const r = retention as Record<string, unknown>;
        if (typeof r.enabled === 'boolean') retEnabled = r.enabled;
        if (typeof r.max_conversations === 'number') retMaxConvs = r.max_conversations;
        if (typeof r.max_messages_per_conversation === 'number') retMaxMessages = r.max_messages_per_conversation;
        if (typeof r.max_audit_rows === 'number') retMaxAudit = r.max_audit_rows;
        if (typeof r.audit_retention_days === 'number') retAuditDays = r.audit_retention_days;
        if (typeof r.tool_retention_days === 'number') retToolDays = r.tool_retention_days;
        if (typeof r.attachment_retention_days === 'number') retAttachmentDays = r.attachment_retention_days;
      }
      const soulSetting = (settingsRes.settings || []).find((s) => s.key === 'soul_md')?.value;
      if (typeof soulSetting === 'string') soulMd = soulSetting;
      else if (soulSetting && typeof soulSetting === 'object' && typeof (soulSetting as Record<string, unknown>).content === 'string') {
        soulMd = String((soulSetting as Record<string, unknown>).content);
      }
      const tokenSavers = (settingsRes.settings || []).find((s) => s.key === 'token_savers')?.value;
      if (tokenSavers && typeof tokenSavers === 'object') {
        const ts = tokenSavers as Record<string, unknown>;
        if (typeof ts.caveman === 'string') tsCaveman = ts.caveman;
        if (typeof ts.compact_tool_results === 'boolean') tsCompactTools = ts.compact_tool_results;
        if (typeof ts.rtk_style === 'boolean') tsRtkStyle = ts.rtk_style;
        if (typeof ts.compact_history === 'boolean') tsCompactHistory = ts.compact_history;
        if (typeof ts.tool_output_chars === 'number') tsToolOutputChars = ts.tool_output_chars;
        if (typeof ts.history_budget_chars === 'number') tsHistoryBudget = ts.history_budget_chars;
        if (typeof ts.keep_messages === 'number') tsKeepMessages = ts.keep_messages;
      }
      const catalogRes = await api<{
        models: CatalogModel[];
        summary: { providers: number; models: number; refreshed_at?: string } | null;
        templates?: ProviderTemplate[];
      }>('/catalog?limit=1');
      if (catalogRes.templates && !templates.length) templates = catalogRes.templates;
      catalogSummary = catalogRes.summary;
      if (!templates.length) {
        templates = [
          { adapter: 'openai', name: 'OpenAI', base_url: null, auth: 'api_key', default_model: 'gpt-5.2' },
          { adapter: 'anthropic', name: 'Anthropic', base_url: null, auth: 'api_key', default_model: 'claude-sonnet-4-6' },
          { adapter: 'gemini', name: 'Google Gemini', base_url: null, auth: 'api_key', default_model: 'gemini-2.5-flash' },
          { adapter: 'ollama', name: 'Ollama (local)', base_url: 'http://127.0.0.1:11434', auth: 'none', default_model: 'llama3.1' }
        ];
      }
      await searchCatalog();
      await loadOpnsenseSettings();
      if (app.hasScope('configure')) {
        void loadStorageStats();
        void loadMcpServers();
        void loadSkills();
        void loadMemory();
        void loadAudioConfig();
      }
    } catch (e) {
      error = errorMessage(e);
    } finally {
      loading = false;
    }
  }

  function asBool(value: unknown): boolean {
    return value === true || value === 1 || value === '1' || value === 'true' || value === 'on';
  }

  async function loadOpnsenseSettings() {
    if (!app.csrfToken) return;
    try {
      const res = await opnsenseApi<{ routerchat?: { general?: Record<string, unknown> } }>(
        '/api/routerchat/settings/get'
      );
      const g = res?.routerchat?.general || {};
      osEnabled = g.enabled === undefined ? true : asBool(g.enabled);
      osUrl = String(g.opnsense_url ?? '');
      osApiKey = String(g.opnsense_api_key ?? '');
      osApiSecret = String(g.opnsense_api_secret ?? '');
      osCaCert = String(g.ca_cert ?? '');
      osAllowHttp = asBool(g.allow_http ?? '0');
      osTokenTtl = Number(g.token_ttl_secs ?? 3600) || 3600;
      osAutoRevert = Number(g.auto_revert_secs ?? 120) || 120;
      osProxy = String(g.outbound_proxy ?? '');
      osLoaded = true;
      osError = '';
    } catch (e) {
      osError = errorMessage(e);
    }
  }

  async function saveOpnsenseSettings() {
    osError = '';
    osSaved = '';
    if (!app.csrfToken) {
      osError = 'Open RouterChat from OPNsense to edit plugin connection settings.';
      return;
    }
    osSaving = true;
    try {
      const payload = {
        routerchat: {
          general: {
            enabled: osEnabled ? '1' : '0',
            opnsense_url: osUrl.trim(),
            opnsense_api_key: osApiKey.trim(),
            opnsense_api_secret: osApiSecret.trim(),
            ca_cert: osCaCert.trim(),
            allow_http: osAllowHttp ? '1' : '0',
            token_ttl_secs: String(osTokenTtl),
            auto_revert_secs: String(osAutoRevert),
            outbound_proxy: osProxy.trim()
          }
        }
      };
      const res = await opnsenseApi<{ result?: string }>(
        '/api/routerchat/settings/set',
        jsonBody(payload)
      );
      if (res?.result !== 'saved') {
        osError = 'OPNsense rejected the settings (check validation messages).';
      } else {
        osSaved = 'Saved. Template reloaded and service restart requested.';
        app.toast('RouterChat OPNsense settings saved.', 'success');
      }
    } catch (e) {
      osError = errorMessage(e);
    } finally {
      osSaving = false;
    }
  }

  async function refreshProviders() {
    const res = await api<{ providers: ProviderView[] }>('/providers');
    providers = res.providers;
  }

  function applyTemplate() {
    const tpl = templates.find((t) => t.adapter + '|' + t.name === templateKey);
    if (!tpl) return;
    formName = tpl.name;
    formAdapter = tpl.adapter;
    formBaseUrl = tpl.base_url || '';
    formAuth = tpl.auth;
    formDefaultModel = tpl.default_model || '';
    formApiKey = '';
    createError = '';
  }

  async function createProvider() {
    createError = '';
    if (!formName.trim()) {
      createError = 'Give the provider a name.';
      return;
    }
    if (!formAdapter.trim()) {
      createError = 'Adapter is required (for example openai, anthropic, gemini, ollama).';
      return;
    }
    if (formAuth === 'api_key' && !formApiKey.trim()) {
      createError = 'API key is required for API-key auth.';
      return;
    }
    creating = true;
    try {
      await api(
        '/providers',
        jsonBody({
          name: formName.trim(),
          transport: 'genai',
          adapter: formAdapter.trim().toLowerCase(),
          base_url: formBaseUrl.trim() || null,
          auth_type: formAuth,
          api_key: formAuth === 'api_key' ? formApiKey.trim() : undefined,
          default_model: formDefaultModel.trim() || undefined,
          config: {}
        })
      );
      app.toast('Provider added.', 'success');
      formName = '';
      formApiKey = '';
      formBaseUrl = '';
      formDefaultModel = '';
      templateKey = '';
      await refreshProviders();
    } catch (e) {
      createError = errorMessage(e);
    } finally {
      creating = false;
    }
  }

  async function toggleProvider(provider: ProviderView) {
    actionError = '';
    busyId = provider.id;
    try {
      await api(`/providers/${provider.id}/enable`, jsonBody({ enabled: !provider.enabled }));
      await refreshProviders();
    } catch (e) {
      actionError = errorMessage(e);
    } finally {
      busyId = '';
    }
  }

  async function removeProvider(provider: ProviderView) {
    if (!window.confirm(`Remove provider "${provider.name}" and its encrypted key?`)) return;
    actionError = '';
    busyId = provider.id;
    try {
      await api(`/providers/${provider.id}`, deleteReq());
      app.toast('Provider removed.', 'info');
      await refreshProviders();
    } catch (e) {
      actionError = errorMessage(e);
    } finally {
      busyId = '';
    }
  }

  async function createJev() {
    jevError = '';
    if (!jevApiKey.trim()) {
      jevError = 'Jev API key is required.';
      return;
    }
    jevCreating = true;
    try {
      await api(
        '/providers',
        jsonBody({
          name: jevName.trim() || 'Jev',
          transport: 'jev',
          auth_type: 'api_key',
          api_key: jevApiKey.trim(),
          base_url: jevBaseUrl.trim() || null,
          config: {
            base_url: jevBaseUrl.trim() || 'https://api.typesafe.ai',
            model: jevModel.trim() || 'jev-latest',
            timeout_ms: 2000
          }
        })
      );
      app.toast('Jev provider added.', 'success');
      jevApiKey = '';
      await refreshProviders();
    } catch (e) {
      jevError = errorMessage(e);
    } finally {
      jevCreating = false;
    }
  }

  async function testJev() {
    jevError = '';
    jevResult = null;
    if (!jevInstructions.trim()) {
      jevError = 'Instructions are required.';
      return;
    }
    jevTesting = true;
    try {
      const res = await api<{ probability: number; latency_ms: number; model: string }>(
        '/jev/test',
        jsonBody({
          instructions: jevInstructions.trim(),
          state: { text: jevState }
        })
      );
      jevResult = res;
    } catch (e) {
      jevError = errorMessage(e);
    } finally {
      jevTesting = false;
    }
  }

  async function loadMcpServers() {
    if (!app.hasScope('configure')) return;
    try {
      const res = await api<{ servers: McpServerView[] }>('/mcp/servers');
      mcpServers = res.servers || [];
    } catch (e) {
      mcpError = errorMessage(e);
    }
  }

  async function createMcpServer() {
    mcpError = '';
    if (!mcpName.trim() || !mcpUrl.trim()) {
      mcpError = 'Name and server URL are required.';
      return;
    }
    mcpBusy = true;
    try {
      await api('/mcp/servers', jsonBody({
        name: mcpName.trim(),
        url: mcpUrl.trim(),
        token: mcpToken.trim() || undefined,
        enabled: true
      }));
      mcpName = '';
      mcpUrl = '';
      mcpToken = '';
      app.toast('MCP server added.', 'success');
      await loadMcpServers();
    } catch (e) {
      mcpError = errorMessage(e);
    } finally {
      mcpBusy = false;
    }
  }

  async function toggleMcp(server: McpServerView) {
    mcpError = '';
    mcpBusyId = server.id;
    try {
      await api(`/mcp/servers/${encodeURIComponent(server.id)}/enable`, jsonBody({ enabled: !server.enabled }));
      await loadMcpServers();
    } catch (e) {
      mcpError = errorMessage(e);
    } finally {
      mcpBusyId = '';
    }
  }

  async function removeMcp(server: McpServerView) {
    if (!window.confirm(`Remove MCP server "${server.name}" and its encrypted token?`)) return;
    mcpError = '';
    mcpBusyId = server.id;
    try {
      await api(`/mcp/servers/${encodeURIComponent(server.id)}`, deleteReq());
      app.toast('MCP server removed.', 'info');
      await loadMcpServers();
    } catch (e) {
      mcpError = errorMessage(e);
    } finally {
      mcpBusyId = '';
    }
  }

  async function testMcp(server: McpServerView) {
    mcpError = '';
    mcpBusyId = server.id;
    mcpTest = { ...mcpTest, [server.id]: 'Testing…' };
    try {
      const res = await api<{ result: { servers?: Array<{ server?: string; tools?: unknown[]; error?: string }> } }>(
        `/mcp/servers/${encodeURIComponent(server.id)}/test`,
        jsonBody({})
      );
      const first = res.result?.servers?.[0];
      const text = first?.error
        ? `Error: ${first.error}`
        : `${first?.tools?.length ?? 0} tool(s): ${(first?.tools || []).slice(0, 6).map((t: any) => t.name).join(', ')}`;
      mcpTest = { ...mcpTest, [server.id]: text };
    } catch (e) {
      mcpTest = { ...mcpTest, [server.id]: `Error: ${errorMessage(e)}` };
    } finally {
      mcpBusyId = '';
    }
  }

  async function loadSkills() {
    if (!app.hasScope('configure')) return;
    try {
      const res = await api<{ skills: SkillViewLocal[] }>('/skills');
      skills = res.skills || [];
    } catch (e) {
      skillError = errorMessage(e);
    }
  }

  async function addSkill() {
    skillError = '';
    if (!skillName.trim() || !skillDesc.trim() || !skillBody.trim()) {
      skillError = 'Name, description and body are required.';
      return;
    }
    skillBusy = true;
    try {
      const res = await api<{ skill: SkillViewLocal }>('/skills', jsonBody({
        name: skillName.trim(),
        description: skillDesc.trim(),
        body: skillBody.trim()
      }));
      skillName = '';
      skillDesc = '';
      skillBody = '';
      app.toast(`Skill "${res.skill.name}" saved.`, 'success');
      await loadSkills();
    } catch (e) {
      skillError = errorMessage(e);
    } finally {
      skillBusy = false;
    }
  }

  async function removeSkill(name: string) {
    if (!window.confirm(`Delete custom skill "${name}"?`)) return;
    skillError = '';
    try {
      await api(`/skills/${encodeURIComponent(name)}`, deleteReq());
      await loadSkills();
    } catch (e) {
      skillError = errorMessage(e);
    }
  }

  async function loadMemory() {
    if (!app.hasScope('configure')) return;
    try {
      const res = await api<{ config: MemoryConfigLocal; has_token: boolean; items: Array<{ id: string; content: string; tags: string; source: string; created_at: string; updated_at: string }> }>('/memory');
      memoryConfig = {
        provider: res.config?.provider || 'local',
        user_id: res.config?.user_id || 'routerchat',
        base_url: res.config?.base_url || '',
        auto_recall: res.config?.auto_recall !== false,
        top_k: Number(res.config?.top_k ?? 5) || 5
      };
      memoryHasToken = Boolean(res.has_token);
      memoryItems = res.items || [];
    } catch (e) {
      memoryError = errorMessage(e);
    }
  }

  async function saveMemory() {
    memoryError = '';
    memorySaved = '';
    memoryBusy = true;
    try {
      const res = await api<{ config: MemoryConfigLocal; has_token: boolean }>('/memory', putBody({
        provider: memoryConfig.provider,
        user_id: memoryConfig.user_id.trim() || 'routerchat',
        base_url: (memoryConfig.base_url || '').trim() || null,
        auto_recall: memoryConfig.auto_recall,
        top_k: Number(memoryConfig.top_k) || 5,
        token: memoryToken.trim() || undefined
      }));
      memoryHasToken = Boolean(res.has_token);
      memoryToken = '';
      memorySaved = memoryConfig.provider === 'local'
        ? 'Saved. Local SQLite memory is active (no external calls).'
        : `Saved. ${memoryConfig.provider} is configured; failures fall back to local memory.`;
      app.toast('Memory settings saved.', 'success');
      await loadMemory();
    } catch (e) {
      memoryError = errorMessage(e);
    } finally {
      memoryBusy = false;
    }
  }

  async function testMemory() {
    memoryError = '';
    memoryTestResults = [];
    if (!memoryTestQuery.trim()) {
      memoryError = 'Enter a search query to test memory.';
      return;
    }
    memoryTesting = true;
    try {
      const res = await api<{ memories: MemoryItemLocal[] }>('/memory/test', jsonBody({ query: memoryTestQuery.trim() }));
      memoryTestResults = res.memories || [];
    } catch (e) {
      memoryError = errorMessage(e);
    } finally {
      memoryTesting = false;
    }
  }

  async function deleteMemoryItem(id: string) {
    memoryError = '';
    try {
      await api(`/memory/items/${encodeURIComponent(id)}`, deleteReq());
      memoryItems = memoryItems.filter((m) => m.id !== id);
    } catch (e) {
      memoryError = errorMessage(e);
    }
  }

  async function loadAudioConfig() {
    if (!app.hasScope('configure')) return;
    try {
      const res = await api<{
        config: { stt?: Partial<AudioSettingsLocal['stt']>; tts?: Partial<AudioSettingsLocal['tts']> };
        has_stt_token: boolean;
        has_tts_token: boolean;
      }>('/audio/config');
      const s = res.config?.stt || {};
      const t = res.config?.tts || {};
      audioConfig = {
        stt: {
          enabled: Boolean(s.enabled),
          base_url: String(s.base_url ?? 'https://api.openai.com/v1'),
          model: String(s.model ?? 'whisper-1'),
          language: String(s.language ?? '')
        },
        tts: {
          enabled: Boolean(t.enabled),
          base_url: String(t.base_url ?? 'https://api.openai.com/v1'),
          model: String(t.model ?? 'tts-1'),
          voice: String(t.voice ?? 'alloy'),
          format: String(t.format ?? 'mp3'),
          speed: Number(t.speed ?? 1) || 1
        }
      };
      audioHasSttToken = Boolean(res.has_stt_token);
      audioHasTtsToken = Boolean(res.has_tts_token);
    } catch (e) {
      audioError = errorMessage(e);
    }
  }

  function applySttPreset() {
    const p = sttPresets.find((x) => x.key === sttPresetKey);
    if (!p) return;
    audioConfig.stt.base_url = p.base_url;
    audioConfig.stt.model = p.model;
  }

  function applyTtsPreset() {
    const p = ttsPresets.find((x) => x.key === ttsPresetKey);
    if (!p) return;
    audioConfig.tts.base_url = p.base_url;
    audioConfig.tts.model = p.model;
    audioConfig.tts.voice = p.voice;
  }

  async function saveAudioConfig() {
    audioError = '';
    audioSaved = '';
    audioBusy = true;
    try {
      const res = await api<{ config: AudioSettingsLocal; has_stt_token: boolean; has_tts_token: boolean }>(
        '/audio/config',
        putBody({
          stt: {
            enabled: audioConfig.stt.enabled,
            base_url: audioConfig.stt.base_url.trim(),
            model: audioConfig.stt.model.trim(),
            language: audioConfig.stt.language.trim() || null
          },
          tts: {
            enabled: audioConfig.tts.enabled,
            base_url: audioConfig.tts.base_url.trim(),
            model: audioConfig.tts.model.trim(),
            voice: audioConfig.tts.voice.trim(),
            format: audioConfig.tts.format,
            speed: Number(audioConfig.tts.speed) || 1
          },
          stt_token: audioSttToken.trim() || undefined,
          tts_token: audioTtsToken.trim() || undefined
        })
      );
      audioHasSttToken = Boolean(res.has_stt_token);
      audioHasTtsToken = Boolean(res.has_tts_token);
      audioSttToken = '';
      audioTtsToken = '';
      audioSaved = 'Saved. Server audio providers are now available to chat, dictation and Live mode.';
      app.toast('Audio provider settings saved.', 'success');
    } catch (e) {
      audioError = errorMessage(e);
    } finally {
      audioBusy = false;
    }
  }

  async function testServerTts() {
    audioError = '';
    audioTestStatus = '';
    if (!audioTestText.trim()) {
      audioError = 'Enter text to synthesize.';
      return;
    }
    audioTestBusy = true;
    audioTestStatus = 'Synthesizing…';
    try {
      const blob = await (await import('$lib/audio')).serverTts(audioTestText.trim());
      audioTestStatus = `Received ${blob.size} bytes (${blob.type || 'audio'})`;
      const url = URL.createObjectURL(blob);
      const audio = new Audio(url);
      audio.onended = () => URL.revokeObjectURL(url);
      audio.onerror = () => URL.revokeObjectURL(url);
      await audio.play();
    } catch (e) {
      audioTestStatus = '';
      audioError = errorMessage(e);
    } finally {
      audioTestBusy = false;
    }
  }

  async function loadStorageStats() {
    try {
      const res = await api<{ stats: NonNullable<typeof storageStats> }>('/maintenance/stats');
      storageStats = res.stats;
    } catch {
      // stats are optional UI detail
    }
  }

  async function saveRetention() {
    retError = '';
    retSaved = '';
    if (!app.hasScope('configure')) {
      retError = 'Configure scope is required to change retention settings.';
      return;
    }
    retSaving = true;
    try {
      await api('/settings/retention', putBody({
        value: {
          enabled: retEnabled,
          max_conversations: Number(retMaxConvs) || 100,
          max_messages_per_conversation: Number(retMaxMessages) || 400,
          max_audit_rows: Number(retMaxAudit) || 5000,
          audit_retention_days: Number(retAuditDays) || 90,
          tool_retention_days: Number(retToolDays) || 30,
          attachment_retention_days: Number(retAttachmentDays) || 30
        }
      }));
      retSaved = 'Saved. Pruning runs at startup, every 6 hours, and when you click Prune now.';
      app.toast('Retention settings saved.', 'success');
      await loadStorageStats();
    } catch (e) {
      retError = errorMessage(e);
    } finally {
      retSaving = false;
    }
  }

  async function pruneNow() {
    retError = '';
    retSaved = '';
    if (busyId) return;
    busyId = 'prune';
    retPruning = true;
    try {
      const res = await api<{ report: { total_deleted?: number; conversations_deleted?: number; messages_deleted?: number; tool_calls_deleted?: number; audit_rows_deleted?: number; orphan_rows_deleted?: number } }>(
        '/maintenance/prune',
        jsonBody({})
      );
      const r = res.report || {};
      const total = r.total_deleted ?? ((r.conversations_deleted || 0) + (r.messages_deleted || 0) + (r.tool_calls_deleted || 0) + (r.audit_rows_deleted || 0) + (r.orphan_rows_deleted || 0) + ((r as any).attachments_deleted || 0));
      retSaved = `Pruned ${total} old row(s): conversations ${r.conversations_deleted || 0}, messages ${r.messages_deleted || 0}, tool calls ${r.tool_calls_deleted || 0}, audit ${r.audit_rows_deleted || 0}, attachments ${(r as any).attachments_deleted || 0}.`;
      app.toast('Storage pruned.', 'success');
      await loadStorageStats();
    } catch (e) {
      retError = errorMessage(e);
    } finally {
      busyId = '';
      retPruning = false;
    }
  }

  function fmtBytes(bytes: number): string {
    if (!bytes) return '0 B';
    if (bytes < 1024) return `${bytes} B`;
    if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
    return `${(bytes / 1024 / 1024).toFixed(2)} MB`;
  }

  async function saveSoul() {
    soulError = '';
    soulSaved = '';
    if (!app.hasScope('configure')) {
      soulError = 'Configure scope is required to change system instructions.';
      return;
    }
    soulSaving = true;
    try {
      await api('/settings/soul_md', putBody({ value: { content: soulMd.trim() } }));
      soulSaved = soulMd.trim()
        ? 'Saved. Custom instructions apply to future turns.'
        : 'Custom override cleared. Built-in SOUL.md applies to future turns.';
      app.toast('System instructions saved.', 'success');
    } catch (e) {
      soulError = errorMessage(e);
    } finally {
      soulSaving = false;
    }
  }

  async function saveTokenSavers() {
    tsError = '';
    tsSaved = '';
    if (!app.hasScope('configure')) {
      tsError = 'Configure scope is required to change token saver settings.';
      return;
    }
    tsSaving = true;
    try {
      await api('/settings/token_savers', putBody({
        value: {
          caveman: tsCaveman,
          compact_tool_results: tsCompactTools,
          rtk_style: tsRtkStyle,
          compact_history: tsCompactHistory,
          tool_output_chars: Number(tsToolOutputChars) || 8000,
          history_budget_chars: Number(tsHistoryBudget) || 120000,
          keep_messages: Number(tsKeepMessages) || 24
        }
      }));
      tsSaved = 'Saved. Applies immediately to the next turn.';
      app.toast('Token saver settings saved.', 'success');
    } catch (e) {
      tsError = errorMessage(e);
    } finally {
      tsSaving = false;
    }
  }

  async function searchCatalog() {
    catalogLoading = true;
    catalogError = '';
    try {
      const params = new URLSearchParams();
      params.set('limit', '80');
      if (catalogQuery.trim()) params.set('q', catalogQuery.trim());
      if (catalogProvider) params.set('provider', catalogProvider);
      const res = await api<{
        models: CatalogModel[];
        summary: { providers: number; models: number; refreshed_at?: string } | null;
        templates?: ProviderTemplate[];
      }>(`/catalog?${params.toString()}`);
      catalogModels = res.models;
      catalogSummary = res.summary;
      if (res.templates && !templates.length) templates = res.templates;
    } catch (e) {
      catalogError = errorMessage(e);
    } finally {
      catalogLoading = false;
    }
  }

  async function refreshCatalog() {
    catalogRefreshing = true;
    catalogError = '';
    try {
      const summary = await api<{ providers: number; models: number; refreshed_at?: string }>(
        '/catalog/refresh',
        jsonBody({})
      );
      catalogSummary = summary;
      app.toast(`Catalog refreshed: ${summary.providers} providers, ${summary.models} models.`, 'success');
      await searchCatalog();
    } catch (e) {
      catalogError = errorMessage(e);
    } finally {
      catalogRefreshing = false;
    }
  }

  function onCatalogProviderKey(event: KeyboardEvent) {
    if (event.key === 'Enter') {
      event.preventDefault();
      void searchCatalog();
    }
  }

  async function addNote() {
    actionError = '';
    if (!newNote.trim()) return;
    try {
      const res = await api<{ note: RouterNote }>('/notes', jsonBody({ content: newNote.trim() }));
      notes = [res.note, ...notes];
      newNote = '';
      app.toast('Router note saved.', 'success');
    } catch (e) {
      actionError = errorMessage(e);
    }
  }

  async function deleteNote(id: string) {
    actionError = '';
    try {
      await api(`/notes/${id}`, deleteReq());
      notes = notes.filter((n) => n.id !== id);
    } catch (e) {
      actionError = errorMessage(e);
    }
  }

  async function saveVoice() {
    savingVoice = true;
    actionError = '';
    try {
      await api('/settings/voice', putBody({ value: app.voice }));
      app.toast('Voice preferences saved.', 'success');
    } catch (e) {
      actionError = errorMessage(e);
    } finally {
      savingVoice = false;
    }
  }

  function formatNumber(n: number | undefined): string {
    if (n === undefined || n === null) return '—';
    if (n >= 1_000_000) return `${(n / 1_000_000).toFixed(1)}M`;
    if (n >= 1000) return `${Math.round(n / 1000)}k`;
    return String(n);
  }

  function cost(m?: number): string {
    if (m === undefined || m === null) return '—';
    return `$${m}`;
  }
</script>

<div class="page">
  <div class="page-pad">
    <div class="section-title">
      <h2>Settings</h2>
      <div class="row">
        {#if version}<span class="badge">daemon v{version}</span>{/if}
        <button class="btn btn-sm" onclick={() => void loadAll()} disabled={loading}>
          {#if loading}<span class="spinner"></span>{:else}<RefreshCw size={13} />{/if} Refresh
        </button>
      </div>
    </div>

    {#if error}
      <div class="banner banner-error" style="margin-bottom: 14px">{error}</div>
    {/if}
    {#if actionError}
      <div class="banner banner-error" style="margin-bottom: 14px">{actionError}</div>
    {/if}
    {#if !app.hasScope('configure')}
      <div class="banner banner-warn" style="margin-bottom: 14px">
        <AlertTriangle size={15} />
        Your OPNsense session is read-only (ask scope). Provider, note and voice edits require
        configure permission.
      </div>
    {/if}

    <div class="settings-grid">
      <!-- OPNsense connection -->
      <section class="card card-pad">
        <div class="section-title">
          <h2><ShieldCheck size={17} style="display:inline; vertical-align:-3px" /> OPNsense connection</h2>
          <div class="row">
            {#if osLoaded}<span class="badge badge-success">loaded</span>{/if}
            <button class="btn btn-sm" onclick={loadOpnsenseSettings} disabled={!app.csrfToken}>Reload</button>
          </div>
        </div>
        <p class="muted small" style="margin-top: -4px">
          Stored in OPNsense <code>config.xml</code> (never in the LLM provider store). Create a local
          OPNsense user and API key under <strong>System → Access → Users</strong> with the privileges
          the assistant needs for the endpoints you want it to use. The secret is sent to the daemon
          through root-only <code>rc.conf.d</code> environment variables; the daemon runs as
          <code>routerchat</code>.
        </p>
        {#if !app.csrfToken}
          <div class="banner banner-warn" style="margin-top: 10px">
            <AlertTriangle size={15} />
            Plugin connection settings are only available when RouterChat is opened from OPNsense
            (session + CSRF token required).
          </div>
        {/if}
        <div class="form-grid" style="margin-top: 10px">
          <label class="row" style="gap: 9px; cursor: pointer">
            <input type="checkbox" checked={osEnabled} onchange={(e) => (osEnabled = (e.currentTarget as HTMLInputElement).checked)} />
            <div>
              <strong>Enable daemon</strong>
              <div class="faint small">Starts RouterChat at boot and on save.</div>
            </div>
          </label>
          <div class="field">
            <label for="os-url">OPNsense URL override (optional)</label>
            <input id="os-url" type="text" bind:value={osUrl} placeholder="https://firewall.example.lan" />
            <span class="help">Leave empty to use the system hostname/domain from OPNsense.</span>
          </div>
          <div class="field">
            <label for="os-key">API key</label>
            <input id="os-key" type="password" bind:value={osApiKey} placeholder="OPNsense API key" autocomplete="new-password" />
          </div>
          <div class="field">
            <label for="os-secret">API secret</label>
            <input id="os-secret" type="password" bind:value={osApiSecret} placeholder="OPNsense API secret" autocomplete="new-password" />
          </div>
          <div class="field">
            <label for="os-ca">CA certificate PEM (optional)</label>
            <input id="os-ca" type="text" bind:value={osCaCert} placeholder="/usr/local/etc/routerchat/webgui.pem" />
            <span class="help">Path to a trusted CA/self-signed certificate if the WebGUI certificate is not in the system trust store.</span>
          </div>
          <div class="field">
            <label for="os-proxy">Outbound HTTP proxy (optional)</label>
            <input id="os-proxy" type="text" bind:value={osProxy} placeholder="http://proxy.lan:3128" />
            <span class="help">Used for LLM provider, model catalog and Jev requests. Loopback (127.0.0.1/localhost) is always bypassed; OPNsense API calls stay direct.</span>
          </div>
          <div class="field">
            <label for="os-ttl">Session token lifetime (seconds)</label>
            <input id="os-ttl" type="number" min="300" max="86400" bind:value={osTokenTtl} />
          </div>
          <div class="field">
            <label for="os-revert">High-risk auto-revert delay (seconds)</label>
            <input id="os-revert" type="number" min="15" max="3600" bind:value={osAutoRevert} />
          </div>
          <label class="row" style="gap: 9px; cursor: pointer; align-self: end">
            <input type="checkbox" checked={osAllowHttp} onchange={(e) => (osAllowHttp = (e.currentTarget as HTMLInputElement).checked)} />
            <div>
              <strong>Allow plain HTTP to OPNsense</strong>
              <div class="faint small">Labs only; credentials travel unencrypted.</div>
            </div>
          </label>
        </div>
        {#if osError}
          <div class="banner banner-error" style="margin-top: 10px">{osError}</div>
        {/if}
        {#if osSaved}
          <div class="banner banner-success" style="margin-top: 10px">{osSaved}</div>
        {/if}
        <div class="row" style="margin-top: 12px">
          <button class="btn btn-primary" onclick={saveOpnsenseSettings} disabled={osSaving || !app.csrfToken || !app.hasScope('configure')}>
            {#if osSaving}<span class="spinner"></span>{:else}<Save size={14} />{/if} Save &amp; apply
          </button>
          <span class="faint small">Saving renders the daemon config and restarts the service.</span>
        </div>
      </section>

      <!-- SOUL / system instructions -->
      <section class="card card-pad">
        <div class="section-title">
          <h2><BookOpen size={17} style="display:inline; vertical-align:-3px" /> Soul &amp; system instructions</h2>
          <span class="badge">SOUL.md</span>
        </div>
        <p class="muted small" style="margin-top: -4px">
          Persona and operating rules injected at the top of every turn. Leave empty to use the
          built-in <code>SOUL.md</code> (router self-preservation, operator-first truthfulness, tool
          grounding, safety and presentation rules). Custom text overrides it; never include keys or
          secrets here.
        </p>
        <div class="field" style="margin-top: 10px">
          <label for="soul-md">Custom system instructions (optional)</label>
          <textarea id="soul-md" rows="7" maxlength="16000" bind:value={soulMd}
            placeholder="Leave empty for built-in SOUL.md, or add site-specific house rules and persona…"></textarea>
          <span class="help">{soulMd.length} / 16000 characters</span>
        </div>
        {#if soulError}
          <div class="banner banner-error" style="margin-top: 10px">{soulError}</div>
        {/if}
        {#if soulSaved}
          <div class="banner banner-success" style="margin-top: 10px">{soulSaved}</div>
        {/if}
        <div class="row wrap" style="margin-top: 12px">
          <button class="btn btn-primary" onclick={saveSoul} disabled={soulSaving || !app.hasScope('configure')}>
            {#if soulSaving}<span class="spinner"></span>{:else}<Save size={14} />{/if} Save instructions
          </button>
          <button class="btn" onclick={() => (soulMd = '')} disabled={soulSaving || !soulMd}>Clear override</button>
          <span class="faint small">Stored in daemon settings; built-in SOUL.md is compiled into the daemon.</span>
        </div>
      </section>

      <!-- Retention / storage -->
      <section class="card card-pad">
        <div class="section-title">
          <h2><Database size={17} style="display:inline; vertical-align:-3px" /> Storage &amp; retention</h2>
          <div class="row">
            {#if storageStats}
              <span class="badge">DB {fmtBytes(storageStats.db_size_bytes + storageStats.wal_size_bytes)}</span>
            {/if}
            <button class="btn btn-sm" onclick={loadStorageStats} disabled={!app.hasScope('configure')}>
              <RefreshCw size={13} /> Refresh
            </button>
          </div>
        </div>
        <p class="muted small" style="margin-top: -4px">
          Keep the router's SQLite database and logs bounded. Retention runs at startup and every 6 hours;
          conversations with pending/awaiting plans are never pruned. Visible context is compacted separately
          by Token savers.
        </p>
        {#if storageStats}
          <div class="row wrap" style="margin-top: 10px">
            <span class="badge">conversations {storageStats.conversations}</span>
            <span class="badge">messages {storageStats.messages}</span>
            <span class="badge">plans {storageStats.plans}</span>
            <span class="badge">artifacts {storageStats.artifacts}</span>
            <span class="badge">attachments {storageStats.attachments ?? 0}</span>
            <span class="badge">tool calls {storageStats.tool_calls}</span>
            <span class="badge">audit {storageStats.audit_rows}</span>
            <span class="badge mono">WAL {fmtBytes(storageStats.wal_size_bytes)}</span>
          </div>
        {/if}
        <div class="form-grid" style="margin-top: 10px">
          <label class="row" style="gap: 9px; cursor: pointer">
            <input type="checkbox" bind:checked={retEnabled} />
            <div>
              <strong>Enable automatic retention</strong>
              <div class="faint small">Prune old conversations, messages, tool calls and audit rows.</div>
            </div>
          </label>
          <div class="field">
            <label for="ret-max-convs">Max conversations kept</label>
            <input id="ret-max-convs" type="number" min="5" max="5000" bind:value={retMaxConvs} />
          </div>
          <div class="field">
            <label for="ret-max-msgs">Max messages per conversation</label>
            <input id="ret-max-msgs" type="number" min="10" max="10000" bind:value={retMaxMessages} />
          </div>
          <div class="field">
            <label for="ret-max-audit">Max audit rows</label>
            <input id="ret-max-audit" type="number" min="100" max="50000" bind:value={retMaxAudit} />
          </div>
          <div class="field">
            <label for="ret-audit-days">Audit retention (days)</label>
            <input id="ret-audit-days" type="number" min="1" max="3650" bind:value={retAuditDays} />
          </div>
          <div class="field">
            <label for="ret-tool-days">Tool-call retention (days)</label>
            <input id="ret-tool-days" type="number" min="1" max="3650" bind:value={retToolDays} />
          </div>
          <div class="field">
            <label for="ret-attach-days">Attachment retention (days)</label>
            <input id="ret-attach-days" type="number" min="1" max="3650" bind:value={retAttachmentDays} />
          </div>
        </div>
        {#if retError}
          <div class="banner banner-error" style="margin-top: 10px">{retError}</div>
        {/if}
        {#if retSaved}
          <div class="banner banner-success" style="margin-top: 10px">{retSaved}</div>
        {/if}
        <div class="row wrap" style="margin-top: 12px">
          <button class="btn btn-primary" onclick={saveRetention} disabled={retSaving || !app.hasScope('configure')}>
            {#if retSaving}<span class="spinner"></span>{:else}<Save size={14} />{/if} Save retention
          </button>
          <button class="btn" onclick={pruneNow} disabled={retPruning || busyId === 'prune' || !app.hasScope('configure')}>
            {#if retPruning || busyId === 'prune'}<span class="spinner"></span>{:else}<Trash2 size={14} />{/if} Prune now
          </button>
          <span class="faint small">Log file rotates at 5 MiB; rc.d also sends logs to syslog.</span>
        </div>
      </section>

      <!-- Token savers -->
      <section class="card card-pad">
        <div class="section-title">
          <h2><Sparkles size={17} style="display:inline; vertical-align:-3px" /> Token savers</h2>
          <span class="badge badge-success">default on</span>
        </div>
        <p class="muted small" style="margin-top: -4px">
          Antigravity-style context hygiene adapted for RouterChat. Caveman controls reply style; compact
          tools shortens tool results (oversized output is preserved in an artifact); RTK-style compaction
          drops null fields; history compaction trims older turns to the budget. Security warnings,
          approval steps and questions always stay in plain language.
        </p>
        <div class="form-grid" style="margin-top: 10px">
          <div class="field">
            <label for="ts-caveman">Caveman response style</label>
            <select id="ts-caveman" bind:value={tsCaveman}>
              <option value="off">Off — normal prose</option>
              <option value="lite">Lite — answer first, concise grammar (default)</option>
              <option value="full">Full — caveman fragments, technical terms exact</option>
              <option value="ultra">Ultra — telegraphic, one point per line</option>
            </select>
            <span class="help">Can also be switched per chat with <code>/caveman off|lite|full|ultra</code> or <code>/caveman status</code>.</span>
          </div>
          <label class="row" style="gap: 9px; cursor: pointer">
            <input type="checkbox" bind:checked={tsCompactTools} />
            <div>
              <strong>Compact tool results</strong>
              <div class="faint small">Use the shorter output budget; recover full results from artifacts.</div>
            </div>
          </label>
          <label class="row" style="gap: 9px; cursor: pointer">
            <input type="checkbox" bind:checked={tsRtkStyle} />
            <div>
              <strong>RTK-style compaction</strong>
              <div class="faint small">Drop null/empty object fields and pass compact JSON to the model.</div>
            </div>
          </label>
          <label class="row" style="gap: 9px; cursor: pointer">
            <input type="checkbox" bind:checked={tsCompactHistory} />
            <div>
              <strong>Compact history</strong>
              <div class="faint small">Trim older turns beyond the message/char budget (no silent data loss in storage).</div>
            </div>
          </label>
          <div class="field">
            <label for="ts-tool-chars">Tool output budget (characters)</label>
            <input id="ts-tool-chars" type="number" min="1500" max="60000" bind:value={tsToolOutputChars} />
          </div>
          <div class="field">
            <label for="ts-history-chars">History budget (characters)</label>
            <input id="ts-history-chars" type="number" min="8000" max="2000000" bind:value={tsHistoryBudget} />
          </div>
          <div class="field">
            <label for="ts-keep">Max history messages</label>
            <input id="ts-keep" type="number" min="4" max="200" bind:value={tsKeepMessages} />
          </div>
        </div>
        {#if tsError}
          <div class="banner banner-error" style="margin-top: 10px">{tsError}</div>
        {/if}
        {#if tsSaved}
          <div class="banner banner-success" style="margin-top: 10px">{tsSaved}</div>
        {/if}
        <div class="row" style="margin-top: 12px">
          <button class="btn btn-primary" onclick={saveTokenSavers} disabled={tsSaving || !app.hasScope('configure')}>
            {#if tsSaving}<span class="spinner"></span>{:else}<Save size={14} />{/if} Save token savers
          </button>
          <span class="faint small">Stored in the daemon settings table; applies to future turns.</span>
        </div>
      </section>

      <!-- Providers -->
      <section class="card card-pad">
        <div class="section-title">
          <h2><PlugZap size={17} style="display:inline; vertical-align:-3px" /> LLM providers</h2>
          <span class="badge">{genaiProviders.length} genai · {jevProviders.length} Jev</span>
        </div>
        <p class="muted small" style="margin-top: -4px">
          API keys and provider credentials are encrypted at rest with a local master key and never
          returned to the browser or sent to the model. Most providers use <code>genai</code> native
          protocols; custom OpenAI-compatible endpoints use the <code>openai</code> adapter with a
          base URL.
        </p>

        {#if genaiProviders.length === 0}
          <div class="banner banner-info" style="margin: 10px 0">
            No genai provider yet. Add one below — for example an OpenAI-compatible endpoint, Anthropic,
            Gemini or local Ollama.
          </div>
        {/if}
        <div class="stack" style="margin-top: 10px">
          {#each genaiProviders as provider (provider.id)}
            <div class="card provider-card" style="background: var(--bg-elevated)">
              <div class="provider-head">
                <div class="row">
                  <strong>{provider.name}</strong>
                  {#if provider.enabled}
                    <span class="badge badge-success"><Check size={11} /> enabled</span>
                  {:else}
                    <span class="badge"><X size={11} /> disabled</span>
                  {/if}
                </div>
                <div class="row">
                  <button
                    class="btn btn-sm"
                    onclick={() => toggleProvider(provider)}
                    disabled={busyId === provider.id || !app.hasScope('configure')}
                  >
                    {provider.enabled ? 'Disable' : 'Enable'}
                  </button>
                  <button
                    class="btn btn-sm btn-danger"
                    onclick={() => removeProvider(provider)}
                    disabled={busyId === provider.id || !app.hasScope('configure')}
                  >
                    <Trash2 size={13} /> Remove
                  </button>
                </div>
              </div>
              <div class="provider-meta">
                <span class="badge badge-accent">adapter: {provider.adapter || 'auto'}</span>
                <span class="badge">auth: {provider.auth_type}</span>
                {#if provider.has_secret}<span class="badge badge-success"><LockKeyhole size={11} /> key stored</span>{/if}
                {#if provider.base_url}<span class="badge mono">{provider.base_url}</span>{/if}
                {#if provider.config?.default_model}
                  <span class="badge">default: {String(provider.config.default_model)}</span>
                {/if}
              </div>
              {#if provider.auth_type === 'oauth' || provider.auth_type === 'iam'}
                <div class="banner banner-warn small">
                  This provider uses {provider.auth_type} auth, which is scaffolded but not yet
                  implemented for requests. Use API-key or local endpoints for now.
                </div>
              {/if}
            </div>
          {/each}
        </div>

        <div class="card card-pad" style="margin-top: 14px; background: var(--bg-elevated)">
          <h3><Plus size={15} style="display:inline; vertical-align:-2px" /> Add provider</h3>
          <div class="form-grid" style="margin-top: 10px">
            <div class="field">
              <label for="provider-template">Template</label>
              <select id="provider-template" bind:value={templateKey} onchange={applyTemplate}>
                <option value="">Custom / choose a template…</option>
                {#each templates as tpl, i (i)}
                  <option value={tpl.adapter + '|' + tpl.name}>
                    {tpl.name} ({tpl.adapter})
                  </option>
                {/each}
              </select>
            </div>
            <div class="field">
              <label for="provider-name">Display name</label>
              <input id="provider-name" type="text" bind:value={formName} placeholder="My provider" />
            </div>
            <div class="field">
              <label for="provider-adapter">Adapter namespace</label>
              <input id="provider-adapter" type="text" bind:value={formAdapter} placeholder="openai, anthropic, gemini, ollama…" />
              <span class="help">genai adapter namespace (e.g. <code>openai</code>, <code>anthropic</code>, <code>gemini</code>, <code>groq</code>, <code>open_router</code>, <code>ollama</code>).</span>
            </div>
            <div class="field">
              <label for="provider-base-url">Base URL (optional)</label>
              <input id="provider-base-url" type="text" bind:value={formBaseUrl} placeholder="https://llm.example.lan/v1" />
              <span class="help">Leave empty for the provider default. Include the API version path (usually <code>/v1</code>) for custom endpoints.</span>
            </div>
            <div class="field">
              <label for="provider-auth">Auth method</label>
              <select id="provider-auth" bind:value={formAuth}>
                <option value="api_key">API key</option>
                <option value="none">None (local endpoint)</option>
              </select>
            </div>
            <div class="field">
              <label for="provider-key"><KeyRound size={12} style="display:inline; vertical-align:-1px" /> API key</label>
              <input id="provider-key" type="password" bind:value={formApiKey} placeholder="sk-…" autocomplete="new-password" disabled={formAuth === 'none'} />
            </div>
            <div class="field">
              <label for="provider-model">Default model</label>
              <input id="provider-model" type="text" bind:value={formDefaultModel} placeholder="gpt-4o-mini, claude-sonnet-4-6…" />
            </div>
          </div>
          {#if createError}
            <div class="banner banner-error" style="margin-top: 10px">{createError}</div>
          {/if}
          <div class="row" style="margin-top: 12px">
            <button class="btn btn-primary" onclick={createProvider} disabled={creating || !app.hasScope('configure')}>
              {#if creating}<span class="spinner"></span>{:else}<Plus size={14} />{/if} Add provider
            </button>
            <span class="faint small">Keys are write-only; the API returns only a “key stored” badge.</span>
          </div>
        </div>
      </section>

      <!-- Jev -->
      <section class="card card-pad">
        <div class="section-title">
          <h2><BrainCircuit size={17} style="display:inline; vertical-align:-3px" /> Jev fast decisions</h2>
          <span class="badge badge-violet">optional</span>
        </div>
        <p class="muted small" style="margin-top: -4px">
          <a href="https://docs.typesafe.ai/api/system-one" target="_blank" rel="noreferrer">TypeSafe System One</a>
          (<code>/v1/systemone</code>) evaluates typed yes/no questions in tens of milliseconds. RouterChat
          uses it only as an optional advisory pre-router for intent/risk hints, with deterministic
          fallbacks; it never approves actions.
        </p>

        {#if jevProviders.length === 0}
          <div class="banner banner-info" style="margin: 10px 0">
            Jev is optional. Add a Jev provider to enable fast intent hints and the test endpoint.
          </div>
        {/if}
        <div class="stack" style="margin-top: 10px">
          {#each jevProviders as provider (provider.id)}
            <div class="card provider-card" style="background: var(--bg-elevated)">
              <div class="provider-head">
                <div class="row">
                  <strong>{provider.name}</strong>
                  {#if provider.enabled}
                    <span class="badge badge-success"><Check size={11} /> enabled</span>
                  {:else}
                    <span class="badge"><X size={11} /> disabled</span>
                  {/if}
                </div>
                <div class="row">
                  <button class="btn btn-sm" onclick={() => toggleProvider(provider)} disabled={busyId === provider.id || !app.hasScope('configure')}>
                    {provider.enabled ? 'Disable' : 'Enable'}
                  </button>
                  <button class="btn btn-sm btn-danger" onclick={() => removeProvider(provider)} disabled={busyId === provider.id || !app.hasScope('configure')}>
                    <Trash2 size={13} /> Remove
                  </button>
                </div>
              </div>
              <div class="provider-meta">
                <span class="badge badge-violet">transport: jev</span>
                {#if provider.has_secret}<span class="badge badge-success"><LockKeyhole size={11} /> key stored</span>{/if}
                {#if provider.base_url}<span class="badge mono">{provider.base_url}</span>{/if}
                {#if provider.config?.model}<span class="badge">model: {String(provider.config.model)}</span>{/if}
              </div>
            </div>
          {/each}
        </div>

        <div class="form-grid" style="margin-top: 12px">
          <div class="field">
            <label for="jev-name">Display name</label>
            <input id="jev-name" type="text" bind:value={jevName} />
          </div>
          <div class="field">
            <label for="jev-url">Base URL</label>
            <input id="jev-url" type="text" bind:value={jevBaseUrl} />
          </div>
          <div class="field">
            <label for="jev-model">Model</label>
            <input id="jev-model" type="text" bind:value={jevModel} />
          </div>
          <div class="field">
            <label for="jev-key">API key</label>
            <input id="jev-key" type="password" bind:value={jevApiKey} placeholder="TypeSafe API token" autocomplete="new-password" />
          </div>
        </div>
        {#if jevError}
          <div class="banner banner-error" style="margin-top: 10px">{jevError}</div>
        {/if}
        <div class="row" style="margin-top: 10px">
          <button class="btn btn-primary" onclick={createJev} disabled={jevCreating || !app.hasScope('configure')}>
            {#if jevCreating}<span class="spinner"></span>{:else}<Brain size={14} />{/if} Add Jev provider
          </button>
        </div>

        {#if jevProviders.some((p) => p.enabled)}
          <div class="card card-pad" style="margin-top: 14px; background: var(--bg-elevated)">
            <h3>Test a decision</h3>
            <div class="stack-sm" style="margin-top: 8px">
              <div class="field">
                <label for="jev-instructions">Question (noul / yes-no)</label>
                <input id="jev-instructions" type="text" bind:value={jevInstructions} />
              </div>
              <div class="field">
                <label for="jev-state">State</label>
                <textarea id="jev-state" bind:value={jevState} rows="2"></textarea>
              </div>
            </div>
            <div class="row wrap" style="margin-top: 10px">
              <button class="btn btn-primary" onclick={testJev} disabled={jevTesting || !app.hasScope('configure')}>
                {#if jevTesting}<span class="spinner"></span>{:else}<Sparkles size={14} />{/if} Evaluate
              </button>
              {#if jevResult}
                <span class="badge badge-accent">probability {(jevResult.probability * 100).toFixed(1)}%</span>
                <span class="badge">latency {jevResult.latency_ms} ms</span>
                <span class="badge mono">{jevResult.model}</span>
              {/if}
            </div>
          </div>
        {/if}
      </section>

      <!-- Catalog -->
      <section class="card card-pad">
        <div class="section-title">
          <h2><Database size={17} style="display:inline; vertical-align:-3px" /> Model catalog</h2>
          <div class="row">
            {#if catalogSummary}
              <span class="badge">{catalogSummary.providers} providers · {catalogSummary.models} models</span>
            {/if}
            <button class="btn btn-sm" onclick={refreshCatalog} disabled={catalogRefreshing || !app.hasScope('configure')}>
              {#if catalogRefreshing}<span class="spinner"></span>{:else}<RefreshCw size={13} />{/if} Refresh
            </button>
          </div>
        </div>
        <p class="muted small" style="margin-top: -4px">
          Metadata comes from <a href="https://models.dev" target="_blank" rel="noreferrer">models.dev</a> (the same
          source OpenCode uses) and is cached locally. Search below to find model IDs and capabilities.
        </p>
        <div class="input-row" style="margin-top: 10px">
          <div class="field" style="flex: 1 1 240px">
            <label for="catalog-q">Search models or providers</label>
            <input id="catalog-q" type="search" bind:value={catalogQuery} placeholder="claude, gemini, ollama…" onkeydown={onCatalogProviderKey} />
          </div>
          <div class="field" style="flex: 0 1 190px">
            <label for="catalog-provider">Provider filter</label>
            <input id="catalog-provider" type="text" bind:value={catalogProvider} placeholder="anthropic" onkeydown={onCatalogProviderKey} />
          </div>
          <button class="btn" onclick={searchCatalog} disabled={catalogLoading}>
            {#if catalogLoading}<span class="spinner"></span>{:else}<Search size={14} />{/if} Search
          </button>
        </div>
        {#if catalogError}
          <div class="banner banner-error" style="margin-top: 10px">{catalogError}</div>
        {/if}
        {#if catalogModels.length > 0}
          <div class="table-wrap" style="margin-top: 12px; max-height: 380px; overflow-y: auto">
            <table class="data">
              <thead>
                <tr>
                  <th>Provider</th>
                  <th>Model</th>
                  <th>Context</th>
                  <th>Tools</th>
                  <th>Vision</th>
                  <th>Reasoning</th>
                  <th>$/M in → out</th>
                </tr>
              </thead>
              <tbody>
                {#each catalogModels as model (`${model.provider}/${model.id}`)}
                  <tr>
                    <td>{model.provider_name}</td>
                    <td>
                      <strong>{model.name}</strong>
                      <div class="faint mono small">{model.id}</div>
                    </td>
                    <td>{formatNumber(model.context)}</td>
                    <td>{model.tool_call ? '✓' : '—'}</td>
                    <td>{model.attachment ? '✓' : '—'}</td>
                    <td>{model.reasoning ? '✓' : '—'}</td>
                    <td>{cost(model.cost_input)} → {cost(model.cost_output)}</td>
                  </tr>
                {/each}
              </tbody>
            </table>
          </div>
        {:else if !catalogLoading && catalogSummary?.models === 0}
          <div class="banner banner-info" style="margin-top: 10px">
            The catalog cache is empty. Click Refresh to download models.dev (internet access from the
            firewall is required).
          </div>
        {:else if !catalogLoading && catalogModels.length === 0 && catalogSummary}
          <p class="faint small" style="margin-top: 10px">No models match that filter.</p>
        {/if}
      </section>

      <!-- Skills / playbooks -->
      <section class="card card-pad">
        <div class="section-title">
          <h2><BookOpen size={17} style="display:inline; vertical-align:-3px" /> Skills &amp; playbooks</h2>
          <span class="badge">{skills.length} available</span>
        </div>
        <p class="muted small" style="margin-top: -4px">
          Built-in and custom instruction packs. The model sees each skill's name/description and calls
          <code>skill.load</code> on demand for the full playbook. Custom skills are stored in daemon
          settings (never include keys or secrets).
        </p>
        {#if skillError}
          <div class="banner banner-error" style="margin-top: 10px">{skillError}</div>
        {/if}
        <div class="stack-sm" style="margin-top: 10px">
          {#each skills as skill (skill.name)}
            <details class="card" style="padding: 9px 11px; background: var(--bg-elevated)">
              <summary style="cursor: pointer; display: flex; gap: 8px; align-items: center; flex-wrap: wrap">
                <strong>{skill.name}</strong>
                {#if skill.builtin}
                  <span class="badge">built-in</span>
                {:else}
                  <span class="badge badge-accent">custom</span>
                {/if}
                <span class="faint small" style="flex: 1 1 200px">{skill.description}</span>
              </summary>
              <div class="small" style="white-space: pre-wrap; margin-top: 8px">{skill.body}</div>
              {#if !skill.builtin}
                <button class="btn btn-sm btn-danger" style="margin-top: 8px" onclick={() => removeSkill(skill.name)}>
                  <Trash2 size={12} /> Delete custom skill
                </button>
              {/if}
            </details>
          {/each}
          {#if skills.length === 0}
            <p class="faint small">No skills loaded.</p>
          {/if}
        </div>
        <div class="form-grid" style="margin-top: 14px">
          <div class="field">
            <label for="skill-name">Custom skill name</label>
            <input id="skill-name" type="text" bind:value={skillName} placeholder="house-rules" />
            <span class="help">Lowercase letters, digits, hyphen/underscore; built-in names reserved.</span>
          </div>
          <div class="field">
            <label for="skill-desc">Short description</label>
            <input id="skill-desc" type="text" bind:value={skillDesc} maxlength="240" placeholder="Site-specific VLAN naming rules" />
          </div>
          <div class="field" style="grid-column: 1 / -1">
            <label for="skill-body">Playbook body (Markdown / steps)</label>
            <textarea id="skill-body" rows="4" maxlength="8000" bind:value={skillBody}></textarea>
          </div>
        </div>
        <div class="row wrap" style="margin-top: 10px">
          <button class="btn btn-primary" onclick={addSkill} disabled={skillBusy || !app.hasScope('configure')}>
            {#if skillBusy}<span class="spinner"></span>{:else}<Plus size={14} />{/if} Save custom skill
          </button>
          <span class="faint small">Call <code>skill.load</code> in chat to test a playbook.</span>
        </div>
      </section>

      <!-- Memory providers -->
      <section class="card card-pad">
        <div class="section-title">
          <h2><Brain size={17} style="display:inline; vertical-align:-3px" /> Memory</h2>
          <span class="badge badge-accent">{memoryConfig.provider}</span>
        </div>
        <p class="muted small" style="margin-top: -4px">
          Durable operator facts/preferences. Default is local encrypted-at-rest SQLite (no external calls).
          Optional Mem0 (v3 REST API) and Zep (v4 graph API) adapters use encrypted tokens; remote errors
          fall back to local memory. The model can use <code>memory.search</code>/<code>memory.save</code>, and
          top memories are auto-recalled into the prompt when enabled.
        </p>
        <div class="form-grid" style="margin-top: 10px">
          <div class="field">
            <label for="mem-provider">Provider</label>
            <select id="mem-provider" bind:value={memoryConfig.provider}>
              <option value="local">Local SQLite (default)</option>
              <option value="mem0">Mem0 Cloud / OSS REST</option>
              <option value="zep">Zep Cloud (v4 graph)</option>
            </select>
          </div>
          <div class="field">
            <label for="mem-user">{memoryConfig.provider === 'zep' ? 'Graph UUID (user_id)' : 'User ID'}</label>
            <input id="mem-user" type="text" bind:value={memoryConfig.user_id} placeholder={memoryConfig.provider === 'zep' ? 'graph UUID' : 'routerchat'} />
          </div>
          <div class="field">
            <label for="mem-base">Base URL (optional)</label>
            <input id="mem-base" type="url" bind:value={memoryConfig.base_url} placeholder={memoryConfig.provider === 'mem0' ? 'https://api.mem0.ai' : memoryConfig.provider === 'zep' ? 'https://api.getzep.com' : 'not used for local'} />
          </div>
          <div class="field">
            <label for="mem-token">
              {memoryConfig.provider === 'mem0' ? 'Mem0 API key (Token)' : memoryConfig.provider === 'zep' ? 'Zep API key (Api-Key)' : 'API token (unused for local)'}
              {#if memoryHasToken}<span class="badge badge-success" style="margin-left: 6px"><LockKeyhole size={10} /> stored</span>{/if}
            </label>
            <input id="mem-token" type="password" bind:value={memoryToken} placeholder="write-only, encrypted at rest" autocomplete="new-password" disabled={memoryConfig.provider === 'local'} />
          </div>
          <div class="field">
            <label for="mem-topk">Auto-recall results (top K)</label>
            <input id="mem-topk" type="number" min="1" max="20" bind:value={memoryConfig.top_k} />
          </div>
          <label class="row" style="gap: 9px; cursor: pointer; align-self: end">
            <input type="checkbox" bind:checked={memoryConfig.auto_recall} />
            <div>
              <strong>Auto-recall memory</strong>
              <div class="faint small">Inject relevant memories into each turn's system context.</div>
            </div>
          </label>
        </div>
        {#if memoryError}
          <div class="banner banner-error" style="margin-top: 10px">{memoryError}</div>
        {/if}
        {#if memorySaved}
          <div class="banner banner-success" style="margin-top: 10px">{memorySaved}</div>
        {/if}
        <div class="row wrap" style="margin-top: 12px">
          <button class="btn btn-primary" onclick={saveMemory} disabled={memoryBusy || !app.hasScope('configure')}>
            {#if memoryBusy}<span class="spinner"></span>{:else}<Save size={14} />{/if} Save memory settings
          </button>
          <input type="text" style="flex: 1 1 180px; min-width: 140px" bind:value={memoryTestQuery} placeholder="Test query, e.g. guest vlan" aria-label="Memory test query" />
          <button class="btn" onclick={testMemory} disabled={memoryTesting || !app.hasScope('configure')}>
            {#if memoryTesting}<span class="spinner"></span>{:else}<Sparkles size={14} />{/if} Test search
          </button>
        </div>
        {#if memoryTestResults.length > 0}
          <div class="stack-sm" style="margin-top: 10px">
            {#each memoryTestResults as hit, i (hit.id || i)}
              <div class="card" style="padding: 8px 10px; background: var(--bg-elevated)">
                <div class="small">{hit.content}</div>
                <div class="faint small">
                  {hit.source || 'memory'}{#if hit.tags} · {hit.tags}{/if}{#if typeof hit.score === 'number'} · score {hit.score.toFixed(2)}{/if}
                </div>
              </div>
            {/each}
          </div>
        {:else if memoryTestQuery && !memoryTesting && memorySaved}
          <p class="faint small" style="margin-top: 8px">No matching memories.</p>
        {/if}
        <div class="stack-sm" style="margin-top: 14px">
          <div class="row-between">
            <strong class="small">Local memory ({memoryItems.length})</strong>
            <button class="btn btn-sm btn-ghost" onclick={loadMemory} disabled={!app.hasScope('configure')}>
              <RefreshCw size={12} /> Refresh
            </button>
          </div>
          {#each memoryItems.slice(0, 20) as item (item.id)}
            <div class="card" style="padding: 8px 10px; background: var(--bg-elevated); display: flex; gap: 8px; align-items: flex-start">
              <div class="grow small">
                <div style="white-space: pre-wrap">{item.content}</div>
                <div class="faint small">{item.source}{#if item.tags} · {item.tags}{/if}</div>
              </div>
              <button class="icon-btn" aria-label="Delete memory" onclick={() => deleteMemoryItem(item.id)} disabled={!app.hasScope('configure')}>
                <Trash2 size={13} />
              </button>
            </div>
          {/each}
          {#if memoryItems.length === 0}
            <p class="faint small">No local memories yet. Ask the assistant to remember a router preference or fact.</p>
          {/if}
        </div>
      </section>

      <!-- MCP servers -->
      <section class="card card-pad">
        <div class="section-title">
          <h2><PlugZap size={17} style="display:inline; vertical-align:-3px" /> MCP servers</h2>
          <span class="badge">{mcpServers.length} configured</span>
        </div>
        <p class="muted small" style="margin-top: -4px">
          Connect external Model Context Protocol servers over Streamable HTTP. RouterChat discovers
          tools via <code>mcp.list_tools</code>; every MCP tool call is plan-gated (approval required)
          and results are untrusted/redacted. Bearer tokens are encrypted in the secret vault and only
          sent in the Authorization header.
        </p>
        {#if mcpError}
          <div class="banner banner-error" style="margin-top: 10px">{mcpError}</div>
        {/if}
        <div class="stack" style="margin-top: 10px">
          {#each mcpServers as server (server.id)}
            <div class="card provider-card" style="background: var(--bg-elevated)">
              <div class="provider-head">
                <div class="row" style="min-width:0">
                  <strong>{server.name}</strong>
                  {#if server.enabled}
                    <span class="badge badge-success"><Check size={11} /> enabled</span>
                  {:else}
                    <span class="badge"><X size={11} /> disabled</span>
                  {/if}
                  {#if server.has_token}<span class="badge badge-success"><LockKeyhole size={11} /> token stored</span>{/if}
                </div>
                <div class="row wrap">
                  <button class="btn btn-sm" onclick={() => testMcp(server)} disabled={mcpBusyId === server.id || !app.hasScope('configure')}>
                    {#if mcpBusyId === server.id}<span class="spinner"></span>{:else}<Sparkles size={13} />{/if} Test
                  </button>
                  <button class="btn btn-sm" onclick={() => toggleMcp(server)} disabled={mcpBusyId === server.id}>
                    {server.enabled ? 'Disable' : 'Enable'}
                  </button>
                  <button class="btn btn-sm btn-danger" onclick={() => removeMcp(server)} disabled={mcpBusyId === server.id}>
                    <Trash2 size={13} />
                  </button>
                </div>
              </div>
              <div class="provider-meta">
                <span class="badge mono" style="max-width:100%; overflow:hidden; text-overflow:ellipsis">{server.url}</span>
                {#if mcpTest[server.id]}<span class="badge badge-accent">{mcpTest[server.id]}</span>{/if}
              </div>
            </div>
          {/each}
          {#if mcpServers.length === 0}
            <p class="faint small">No MCP servers configured yet. Add one below if you use MCP tools (for example a UniFi or docs MCP server).</p>
          {/if}
        </div>
        <div class="form-grid" style="margin-top: 14px">
          <div class="field">
            <label for="mcp-name">Display name</label>
            <input id="mcp-name" type="text" bind:value={mcpName} placeholder="UniFi MCP" />
          </div>
          <div class="field">
            <label for="mcp-url">Streamable HTTP URL</label>
            <input id="mcp-url" type="url" bind:value={mcpUrl} placeholder="https://mcp.example.lan/mcp" />
          </div>
          <div class="field">
            <label for="mcp-token">Bearer token (optional)</label>
            <input id="mcp-token" type="password" bind:value={mcpToken} placeholder="write-only, encrypted at rest" autocomplete="new-password" />
          </div>
        </div>
        <div class="row wrap" style="margin-top: 10px">
          <button class="btn btn-primary" onclick={createMcpServer} disabled={mcpBusy || !app.hasScope('configure')}>
            {#if mcpBusy}<span class="spinner"></span>{:else}<Plus size={14} />{/if} Add MCP server
          </button>
          <span class="faint small">Call <code>mcp.list_tools</code> in chat to inspect discovered tools.</span>
        </div>
      </section>

      <!-- OAuth connectors -->
      <section class="card card-pad">
        <div class="section-title">
          <h2><KeyRound size={17} style="display:inline; vertical-align:-3px" /> Subscription OAuth connectors</h2>
          <span class="badge">foundation</span>
        </div>
        <p class="muted small">
          OAuth/PKCE primitives and encrypted token storage foundations are in place; provider-specific
          device/PKCE flows are not wired to buttons yet. API-key and local providers are fully
          functional today. On a headless router, device-code flows are preferred and loopback PKCE
          needs a callback tunnel.
        </p>
        <div class="stack-sm" style="margin-top: 10px">
          {#each connectors as connector (connector.id)}
            <div class="row-between" style="padding: 8px 10px; border: 1px solid var(--border-soft); border-radius: 9px">
              <div>
                <strong>{connector.display_name}</strong>
                <div class="faint small">{connector.flow} · {connector.notes}</div>
              </div>
              <span class="badge" class:badge-success={connector.implemented}>
                {connector.implemented ? 'available' : 'planned'}
              </span>
            </div>
          {/each}
        </div>
      </section>

      <!-- Router notes -->
      <section class="card card-pad">
        <div class="section-title">
          <h2><BookOpen size={17} style="display:inline; vertical-align:-3px" /> Router notes / memory</h2>
          <span class="badge">{notes.length}</span>
        </div>
        <p class="muted small" style="margin-top: -4px">
          Trusted operator context injected into future chats: naming conventions, VLAN plan, allowed
          subnets, preferred provider. Never put passwords or keys here.
        </p>
        <div class="input-row" style="margin-top: 10px; align-items: stretch">
          <div class="field" style="flex: 1 1 300px">
            <label for="new-note">Add a note</label>
            <textarea id="new-note" bind:value={newNote} rows="2" placeholder="Guest VLANs use 192.168.30.0/24+. APs are UniFi on VLAN 1 management."></textarea>
          </div>
          <button class="btn btn-primary" onclick={addNote} disabled={!newNote.trim() || !app.hasScope('configure')} style="align-self: flex-end">
            <Plus size={14} /> Add note
          </button>
        </div>
        <div class="stack-sm" style="margin-top: 12px">
          {#each notes as note (note.id)}
            <div class="card" style="padding: 9px 11px; background: var(--bg-elevated); display: flex; gap: 8px; align-items: flex-start">
              <div class="grow small" style="white-space: pre-wrap">{note.content}</div>
              <button class="icon-btn" aria-label="Delete note" onclick={() => deleteNote(note.id)} disabled={!app.hasScope('configure')}>
                <Trash2 size={13} />
              </button>
            </div>
          {/each}
          {#if notes.length === 0}
            <p class="faint small">No router notes yet.</p>
          {/if}
        </div>
      </section>

      <!-- Server audio providers -->
      <section class="card card-pad">
        <div class="section-title">
          <h2><BrainCircuit size={17} style="display:inline; vertical-align:-3px" /> Server STT &amp; TTS</h2>
          <span class="badge">OpenAI-compatible</span>
        </div>
        <p class="muted small" style="margin-top: -4px">
          Optional server-side speech providers used by chat dictation, read-aloud and Live voice mode
          (<code>/audio/transcriptions</code> and <code>/audio/speech</code>). Works with OpenAI, Groq
          Whisper, local whisper.cpp and OpenAI-compatible TTS gateways. Tokens are encrypted and never
          returned; browser Web Speech remains a fallback when a provider is not configured.
        </p>
        {#if audioError}
          <div class="banner banner-error" style="margin-top: 10px">{audioError}</div>
        {/if}
        {#if audioSaved}
          <div class="banner banner-success" style="margin-top: 10px">{audioSaved}</div>
        {/if}

        <div class="card card-pad" style="margin-top: 12px; background: var(--bg-elevated)">
          <div class="section-title" style="margin-bottom: 8px">
            <h3>Speech-to-text</h3>
            <span class="badge" class:badge-success={audioConfig.stt.enabled} class:badge={!audioConfig.stt.enabled}>
              {audioConfig.stt.enabled ? 'enabled' : 'disabled'}
            </span>
          </div>
          <div class="form-grid">
            <label class="row" style="gap: 9px; cursor: pointer">
              <input type="checkbox" bind:checked={audioConfig.stt.enabled} />
              <div><strong>Enable server STT</strong><div class="faint small">Transcribe recordings through the configured endpoint.</div></div>
            </label>
            <div class="field">
              <label for="stt-preset">Preset</label>
              <select id="stt-preset" bind:value={sttPresetKey} onchange={applySttPreset}>
                <option value="">Choose a preset…</option>
                {#each sttPresets as p (p.key)}<option value={p.key}>{p.label}</option>{/each}
              </select>
            </div>
            <div class="field">
              <label for="stt-url">Base URL</label>
              <input id="stt-url" type="url" bind:value={audioConfig.stt.base_url} placeholder="https://api.openai.com/v1" />
            </div>
            <div class="field">
              <label for="stt-model">Model</label>
              <input id="stt-model" type="text" bind:value={audioConfig.stt.model} placeholder="whisper-1" />
            </div>
            <div class="field">
              <label for="stt-lang">Language (optional)</label>
              <input id="stt-lang" type="text" bind:value={audioConfig.stt.language} placeholder="en" />
            </div>
            <div class="field">
              <label for="stt-token">
                API token (optional for local) {#if audioHasSttToken}<span class="badge badge-success"><LockKeyhole size={10} /> stored</span>{/if}
              </label>
              <input id="stt-token" type="password" bind:value={audioSttToken} placeholder="write-only, encrypted at rest" autocomplete="new-password" />
            </div>
          </div>
        </div>

        <div class="card card-pad" style="margin-top: 12px; background: var(--bg-elevated)">
          <div class="section-title" style="margin-bottom: 8px">
            <h3>Text-to-speech</h3>
            <span class="badge" class:badge-success={audioConfig.tts.enabled} class:badge={!audioConfig.tts.enabled}>
              {audioConfig.tts.enabled ? 'enabled' : 'disabled'}
            </span>
          </div>
          <div class="form-grid">
            <label class="row" style="gap: 9px; cursor: pointer">
              <input type="checkbox" bind:checked={audioConfig.tts.enabled} />
              <div><strong>Enable server TTS</strong><div class="faint small">Speak replies and Live mode responses via the configured endpoint.</div></div>
            </label>
            <div class="field">
              <label for="tts-preset">Preset</label>
              <select id="tts-preset" bind:value={ttsPresetKey} onchange={applyTtsPreset}>
                <option value="">Choose a preset…</option>
                {#each ttsPresets as p (p.key)}<option value={p.key}>{p.label}</option>{/each}
              </select>
            </div>
            <div class="field">
              <label for="tts-url">Base URL</label>
              <input id="tts-url" type="url" bind:value={audioConfig.tts.base_url} placeholder="https://api.openai.com/v1" />
            </div>
            <div class="field">
              <label for="tts-model">Model</label>
              <input id="tts-model" type="text" bind:value={audioConfig.tts.model} placeholder="tts-1" />
            </div>
            <div class="field">
              <label for="tts-voice">Voice</label>
              <input id="tts-voice" type="text" bind:value={audioConfig.tts.voice} placeholder="alloy" />
            </div>
            <div class="field">
              <label for="tts-format">Format</label>
              <select id="tts-format" bind:value={audioConfig.tts.format}>
                <option value="mp3">mp3</option>
                <option value="wav">wav</option>
                <option value="opus">opus</option>
                <option value="aac">aac</option>
                <option value="flac">flac</option>
              </select>
            </div>
            <div class="field">
              <label for="tts-speed">Speed ({Number(audioConfig.tts.speed).toFixed(2)}×)</label>
              <input id="tts-speed" type="number" min="0.25" max="4" step="0.05" bind:value={audioConfig.tts.speed} />
            </div>
            <div class="field">
              <label for="tts-token">
                API token (optional for local) {#if audioHasTtsToken}<span class="badge badge-success"><LockKeyhole size={10} /> stored</span>{/if}
              </label>
              <input id="tts-token" type="password" bind:value={audioTtsToken} placeholder="write-only, encrypted at rest" autocomplete="new-password" />
            </div>
          </div>
        </div>

        <div class="row wrap" style="margin-top: 12px">
          <button class="btn btn-primary" onclick={saveAudioConfig} disabled={audioBusy || !app.hasScope('configure')}>
            {#if audioBusy}<span class="spinner"></span>{:else}<Save size={14} />{/if} Save audio providers
          </button>
        </div>
        <div class="input-row" style="margin-top: 12px; align-items: flex-end">
          <div class="field" style="flex: 1 1 260px">
            <label for="audio-test-text">Test TTS playback</label>
            <input id="audio-test-text" type="text" bind:value={audioTestText} placeholder="RouterChat speech test ready." />
          </div>
          <button class="btn" onclick={testServerTts} disabled={audioTestBusy || !audioHasTtsToken && audioConfig.tts.base_url.startsWith('https://api.openai')}>
            {#if audioTestBusy}<span class="spinner"></span>{:else}<Volume2 size={14} />{/if} Test playback
          </button>
          {#if audioTestStatus}<span class="badge badge-accent">{audioTestStatus}</span>{/if}
        </div>
      </section>

      <!-- Voice -->
      <section class="card card-pad">
        <div class="section-title">
          <h2>Audio input &amp; output</h2>
          <span class="badge">optional</span>
        </div>
        <p class="muted small" style="margin-top: -4px">
          Browser Web Speech is used for zero-backend dictation and read-aloud (availability depends on
          the browser). Configure server STT/TTS above to use provider-backed transcription/speech in
          dictation, read-aloud and Live voice mode.</p>
        <div class="form-grid" style="margin-top: 10px">
          <label class="row" style="gap: 9px; cursor: pointer">
            <input type="checkbox" checked={app.voice.ttsEnabled} onchange={(e) => app.setVoice({ ttsEnabled: (e.currentTarget as HTMLInputElement).checked })} />
            <div>
              <strong>Enable read-aloud</strong>
              <div class="faint small">Allow speaking assistant replies.</div>
            </div>
          </label>
          <label class="row" style="gap: 9px; cursor: pointer">
            <input type="checkbox" checked={app.voice.autoSpeak} onchange={(e) => app.setVoice({ autoSpeak: (e.currentTarget as HTMLInputElement).checked })} />
            <div>
              <strong>Auto-speak replies</strong>
              <div class="faint small">Read completed assistant responses automatically.</div>
            </div>
          </label>
          <div class="field">
            <label for="voice-lang">Speech language</label>
            <input id="voice-lang" type="text" value={app.voice.language} oninput={(e) => app.setVoice({ language: (e.currentTarget as HTMLInputElement).value || 'en-US' })} />
          </div>
          <div class="field">
            <label for="voice-rate">Speech rate ({app.voice.rate.toFixed(2)}×)</label>
            <input id="voice-rate" type="range" min="0.5" max="2" step="0.05" value={app.voice.rate} oninput={(e) => app.setVoice({ rate: Number((e.currentTarget as HTMLInputElement).value) })} />
          </div>
        </div>
        <div class="row" style="margin-top: 12px">
          <button class="btn btn-primary" onclick={saveVoice} disabled={savingVoice || !app.hasScope('configure')}>
            {#if savingVoice}<span class="spinner"></span>{:else}<Save size={14} />{/if} Save voice preferences
          </button>
          <span class="faint small">Also stored locally in this browser for instant use.</span>
        </div>
      </section>

      <!-- About / security -->
      <section class="card card-pad">
        <div class="section-title">
          <h2><ShieldCheck size={17} style="display:inline; vertical-align:-3px" /> About &amp; safety</h2>
        </div>
        <div class="stack-sm small">
          <div class="row-between">
            <span class="muted">Daemon version</span><span class="mono">{version || 'unknown'}</span>
          </div>
          <div class="row-between">
            <span class="muted">Signed in as</span><span>{app.user || 'unknown'}</span>
          </div>
          <div class="row-between">
            <span class="muted">Session scopes</span><span>{app.scopes.join(', ') || 'none'}</span>
          </div>
          <div class="banner banner-info" style="margin-top: 8px">
            <Info size={15} style="flex-shrink: 0" />
            <div>
              Writes are only proposed in Configure mode. Approval binds the exact step hash, takes a
              configuration snapshot, runs steps sequentially, and leaves rollback available. High-risk
              plans require typed confirmation and auto-revert unless kept.
            </div>
          </div>
        </div>
      </section>
    </div>
  </div>
</div>
