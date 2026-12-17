import { app } from './state.svelte';
import type { AttachmentMeta } from './types';

export class ApiError extends Error {
  status: number;
  detail: unknown;
  constructor(status: number, message: string, detail?: unknown) {
    super(message);
    this.name = 'ApiError';
    this.status = status;
    this.detail = detail;
  }
}

export async function apiFetch(path: string, init: RequestInit = {}): Promise<Response> {
  if (!app.token) {
    throw new ApiError(401, 'Not authenticated. Open RouterChat from the OPNsense menu.');
  }
  const headers = new Headers(init.headers);
  headers.set('Authorization', `Bearer ${app.token}`);
  if (init.body && !headers.has('Content-Type')) {
    headers.set('Content-Type', 'application/json');
  }
  let response: Response;
  try {
    response = await fetch(`${app.apiBase}/api/v1${path}`, { ...init, headers });
  } catch (e) {
    throw new ApiError(0, `Network error: ${(e as Error).message}`);
  }
  if (response.status === 401) {
    app.requestTokenRefresh();
    throw new ApiError(401, 'Session expired. Re-open RouterChat from OPNsense or reload.');
  }
  if (!response.ok) {
    let message = `${response.status} ${response.statusText}`;
    let detail: unknown = null;
    try {
      const data = await response.json();
      detail = data;
      if (data && typeof data === 'object') {
        const obj = data as Record<string, unknown>;
        if (typeof obj.error === 'string') message = obj.error;
        else if (typeof obj.message === 'string') message = obj.message;
      }
    } catch {
      // ignore body parse errors
    }
    throw new ApiError(response.status, message, detail);
  }
  return response;
}

export async function api<T = unknown>(path: string, init: RequestInit = {}): Promise<T> {
  const response = await apiFetch(path, init);
  return (await response.json()) as T;
}

/**
 * Call the PHP OPNsense MVC API under /api/routerchat/* using the existing
 * OPNsense session cookie and CSRF token. Used for the plugin's own
 * connection settings (API key/secret) which live in config.xml.
 */
export async function opnsenseApi<T = unknown>(path: string, init: RequestInit = {}): Promise<T> {
  const headers = new Headers(init.headers);
  if (app.csrfToken) headers.set('X-CSRF-Token', app.csrfToken);
  if (init.body && !headers.has('Content-Type')) headers.set('Content-Type', 'application/json');
  let response: Response;
  try {
    response = await fetch(path, { ...init, headers, credentials: 'same-origin' });
  } catch (e) {
    throw new ApiError(0, `Network error: ${(e as Error).message}`);
  }
  let data: unknown = null;
  try {
    data = await response.json();
  } catch {
    // ignore non-JSON bodies
  }
  if (!response.ok) {
    let message = `${response.status} ${response.statusText}`;
    if (data && typeof data === 'object') {
      const obj = data as Record<string, unknown>;
      if (typeof obj.message === 'string') message = obj.message;
      else if (typeof obj.error === 'string') message = obj.error;
    }
    throw new ApiError(response.status, message, data);
  }
  return data as T;
}

export function jsonBody(value: unknown): RequestInit {
  return {
    method: 'POST',
    body: JSON.stringify(value)
  };
}

export function patchBody(value: unknown): RequestInit {
  return {
    method: 'PATCH',
    body: JSON.stringify(value)
  };
}

export function putBody(value: unknown): RequestInit {
  return {
    method: 'PUT',
    body: JSON.stringify(value)
  };
}

export function deleteReq(): RequestInit {
  return { method: 'DELETE' };
}

export async function uploadAttachment(conversationId: string, file: File): Promise<AttachmentMeta> {
  const bytes = new Uint8Array(await file.arrayBuffer());
  let binary = '';
  const chunk = 0x8000;
  for (let i = 0; i < bytes.length; i += chunk) {
    binary += String.fromCharCode(...bytes.subarray(i, i + chunk));
  }
  const data_base64 = btoa(binary);
  const res = await api<{ attachment: AttachmentMeta }>(
    `/conversations/${encodeURIComponent(conversationId)}/attachments`,
    jsonBody({
      filename: file.name || 'attachment',
      mime: file.type || 'application/octet-stream',
      data_base64
    })
  );
  return res.attachment;
}

export async function fetchAttachmentBlob(id: string): Promise<Blob> {
  const response = await apiFetch(`/attachments/${encodeURIComponent(id)}`);
  return response.blob();
}

export function errorMessage(e: unknown): string {
  if (e instanceof ApiError) return e.message;
  if (e instanceof Error) return e.message;
  return String(e);
}
