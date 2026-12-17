export type ToastKind = 'info' | 'success' | 'error';

export interface Toast {
  id: number;
  message: string;
  kind: ToastKind;
}

export interface Bootstrap {
  token: string;
  apiBase?: string;
  user?: string;
  scopes?: string[];
  expiresAt?: number;
  csrfToken?: string;
}

export interface VoiceSettings {
  autoSpeak: boolean;
  ttsEnabled: boolean;
  language: string;
  rate: number;
}

function parseBootstrap(value: unknown): Bootstrap | null {
  if (!value || typeof value !== 'object') return null;
  const v = value as Record<string, unknown>;
  if (typeof v.token !== 'string' || !v.token) return null;
  return {
    token: v.token,
    apiBase: typeof v.apiBase === 'string' ? v.apiBase : undefined,
    user: typeof v.user === 'string' ? v.user : undefined,
    scopes: Array.isArray(v.scopes) ? v.scopes.filter((s): s is string => typeof s === 'string') : undefined,
    expiresAt: typeof v.expiresAt === 'number' ? v.expiresAt : undefined,
    csrfToken: typeof v.csrfToken === 'string' ? v.csrfToken : undefined
  };
}

export function readBootstrap(): Bootstrap | null {
  try {
    const parentBootstrap = parseBootstrap(
      (window.parent as unknown as { ROUTERCHAT_BOOTSTRAP?: unknown })?.ROUTERCHAT_BOOTSTRAP
    );
    if (parentBootstrap) return parentBootstrap;
  } catch {
    // Cross-origin parent; ignore.
  }
  try {
    const own = parseBootstrap(
      (window as unknown as { ROUTERCHAT_BOOTSTRAP?: unknown }).ROUTERCHAT_BOOTSTRAP
    );
    if (own) return own;
  } catch {
    // ignore
  }
  const qp = new URLSearchParams(window.location.search);
  const queryToken = qp.get('token');
  if (queryToken) {
    try {
      localStorage.setItem('routerchat_dev_token', queryToken);
    } catch {
      // ignore storage failures
    }
    return { token: queryToken, apiBase: '/routerchat-api', user: 'dev', scopes: ['ask', 'configure'] };
  }
  try {
    const stored = localStorage.getItem('routerchat_dev_token');
    if (stored) {
      return { token: stored, apiBase: '/routerchat-api', user: 'dev', scopes: ['ask', 'configure'] };
    }
  } catch {
    // ignore
  }
  return null;
}

class AppState {
  token = $state('');
  apiBase = $state('/routerchat-api');
  user = $state('');
  scopes = $state<string[]>([]);
  expiresAt = $state<number | null>(null);
  csrfToken = $state('');
  bootstrapped = $state(false);
  connected = $state(false);
  toasts = $state<Toast[]>([]);
  theme = $state<'dark' | 'light'>('dark');
  voice = $state<VoiceSettings>({
    autoSpeak: false,
    ttsEnabled: true,
    language: 'en-US',
    rate: 1
  });
  private toastSeq = 0;
  private initialized = false;

  init() {
    if (this.initialized) return;
    this.initialized = true;
    this.loadTheme();
    this.loadVoice();
    const b = readBootstrap();
    if (b) this.applyBootstrap(b);
    this.bootstrapped = true;
    window.addEventListener('message', (event) => {
      if (event.origin !== window.location.origin) return;
      const data = event.data as { type?: string; bootstrap?: unknown } | null;
      if (data?.type === 'routerchat:token') {
        const next = parseBootstrap(data.bootstrap);
        if (next) this.applyBootstrap(next);
      } else if (data?.type === 'routerchat:show-conversation') {
        // handled by chat page via hash-free navigation; ignore here
      }
    });
  }

  applyBootstrap(b: Bootstrap) {
    this.token = b.token;
    this.apiBase = (b.apiBase || '/routerchat-api').replace(/\/$/, '');
    if (b.user) this.user = b.user;
    if (b.scopes) this.scopes = b.scopes;
    if (b.expiresAt) this.expiresAt = b.expiresAt;
    if (b.csrfToken) this.csrfToken = b.csrfToken;
  }

  hasScope(scope: string): boolean {
    return this.scopes.includes(scope);
  }

  toast(message: string, kind: ToastKind = 'info') {
    const id = ++this.toastSeq;
    this.toasts = [...this.toasts, { id, message, kind }];
    setTimeout(() => this.dismissToast(id), 6000);
  }

  dismissToast(id: number) {
    this.toasts = this.toasts.filter((t) => t.id !== id);
  }

  requestTokenRefresh() {
    if (window.parent !== window) {
      window.parent.postMessage({ type: 'routerchat:refresh' }, window.location.origin);
    }
  }

  loadTheme() {
    try {
      const stored = localStorage.getItem('routerchat_theme');
      if (stored === 'light' || stored === 'dark') this.theme = stored;
    } catch {
      // ignore
    }
    this.applyTheme();
  }

  toggleTheme() {
    this.theme = this.theme === 'dark' ? 'light' : 'dark';
    try {
      localStorage.setItem('routerchat_theme', this.theme);
    } catch {
      // ignore
    }
    this.applyTheme();
  }

  private applyTheme() {
    if (typeof document !== 'undefined') {
      document.documentElement.dataset.theme = this.theme;
    }
  }

  loadVoice() {
    try {
      const raw = localStorage.getItem('routerchat_voice');
      if (raw) {
        const parsed = JSON.parse(raw) as Partial<VoiceSettings>;
        this.voice = {
          autoSpeak: Boolean(parsed.autoSpeak),
          ttsEnabled: parsed.ttsEnabled !== false,
          language: typeof parsed.language === 'string' ? parsed.language : 'en-US',
          rate: typeof parsed.rate === 'number' && parsed.rate >= 0.5 && parsed.rate <= 2 ? parsed.rate : 1
        };
      }
    } catch {
      // ignore
    }
  }

  setVoice(patch: Partial<VoiceSettings>) {
    this.voice = { ...this.voice, ...patch };
    try {
      localStorage.setItem('routerchat_voice', JSON.stringify(this.voice));
    } catch {
      // ignore
    }
  }
}

export const app = new AppState();

export function formatTime(iso: string | null | undefined): string {
  if (!iso) return '';
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return iso;
  const now = new Date();
  const sameDay = d.toDateString() === now.toDateString();
  if (sameDay) {
    return d.toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' });
  }
  return d.toLocaleDateString([], { month: 'short', day: 'numeric', hour: '2-digit', minute: '2-digit' });
}

export function prettyJson(value: unknown): string {
  try {
    return JSON.stringify(value, null, 2);
  } catch {
    return String(value);
  }
}

export function displayModelName(model: string | null | undefined): string {
  if (!model) return 'default model';
  const parts = model.split('::');
  if (parts.length === 2) return `${parts[1]} · ${parts[0].slice(0, 8)}`;
  return model;
}

export function riskLabel(risk: string): string {
  switch (risk) {
    case 'read':
      return 'Read only';
    case 'plan_write':
      return 'Needs approval';
    case 'high_risk':
      return 'High risk';
    case 'forbidden':
      return 'Forbidden';
    default:
      return risk;
  }
}

export function riskClass(risk: string): string {
  switch (risk) {
    case 'high_risk':
      return 'risk-high';
    case 'plan_write':
      return 'risk-write';
    case 'read':
      return 'risk-read';
    default:
      return 'risk-forbidden';
  }
}

export function statusLabel(status: string): string {
  switch (status) {
    case 'pending_approval':
      return 'Awaiting approval';
    case 'awaiting_confirmation':
      return 'Confirm changes';
    case 'approved':
      return 'Approved';
    case 'executing':
      return 'Executing';
    case 'completed':
      return 'Completed';
    case 'failed':
      return 'Failed';
    case 'rejected':
      return 'Rejected';
    case 'rolled_back':
      return 'Rolled back';
    default:
      return status.replaceAll('_', ' ');
  }
}
