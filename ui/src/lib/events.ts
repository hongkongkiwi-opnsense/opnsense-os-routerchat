import { app } from './state.svelte';

export type ServerEvent = { type: string; [key: string]: any };

export interface EventEnvelope {
  seq: number;
  ts: string;
  event: ServerEvent;
}

export type StreamStatus = 'connecting' | 'open' | 'closed';

export class ConversationStream {
  private controller: AbortController | null = null;
  private stopped = false;
  private lastSeq = 0;
  private conversationId = '';
  private onEvent: (event: ServerEvent, envelope: EventEnvelope) => void;
  private onStatus: (status: StreamStatus) => void;

  constructor(
    onEvent: (event: ServerEvent, envelope: EventEnvelope) => void,
    onStatus: (status: StreamStatus) => void
  ) {
    this.onEvent = onEvent;
    this.onStatus = onStatus;
  }

  connect(conversationId: string) {
    this.stop();
    this.stopped = false;
    this.lastSeq = 0;
    this.conversationId = conversationId;
    void this.loop();
  }

  stop() {
    this.stopped = true;
    if (this.controller) {
      this.controller.abort();
      this.controller = null;
    }
    this.onStatus('closed');
  }

  private async loop() {
    while (!this.stopped) {
      this.onStatus('connecting');
      this.controller = new AbortController();
      try {
        const headers: Record<string, string> = {
          Accept: 'text/event-stream',
          Authorization: `Bearer ${app.token}`
        };
        const url = `${app.apiBase}/api/v1/conversations/${encodeURIComponent(
          this.conversationId
        )}/events?after=${this.lastSeq}`;
        const response = await fetch(url, {
          headers,
          signal: this.controller.signal,
          cache: 'no-store'
        });
        if (!response.ok || !response.body) {
          throw new Error(`SSE connection failed (${response.status})`);
        }
        this.onStatus('open');
        await this.readStream(response.body);
        if (!this.stopped) {
          await sleep(1000);
        }
      } catch (e) {
        if (this.stopped || (e instanceof DOMException && e.name === 'AbortError')) {
          break;
        }
        this.onStatus('closed');
        await sleep(2000);
      }
    }
  }

  private async readStream(body: ReadableStream<Uint8Array>) {
    const reader = body.getReader();
    const decoder = new TextDecoder();
    let buffer = '';
    while (!this.stopped) {
      const { value, done } = await reader.read();
      if (done) break;
      buffer += decoder.decode(value, { stream: true });
      // Accept LF, CRLF and CR line endings in SSE frames.
      buffer = buffer.replace(/\r\n|\r/g, '\n');
      let sep = buffer.indexOf('\n\n');
      while (sep !== -1) {
        const frame = buffer.slice(0, sep);
        buffer = buffer.slice(sep + 2);
        this.handleFrame(frame);
        sep = buffer.indexOf('\n\n');
      }
    }
  }

  private handleFrame(frame: string) {
    const lines = frame.split(/\r?\n/);
    let dataLines: string[] = [];
    let id: number | null = null;
    for (const line of lines) {
      if (!line || line.startsWith(':')) continue;
      if (line.startsWith('data:')) {
        dataLines.push(line.slice(5).trimStart());
      } else if (line.startsWith('id:') || line.startsWith('ID:')) {
        const parsed = Number(line.slice(3).trim());
        if (Number.isFinite(parsed)) id = parsed;
      }
    }
    if (!dataLines.length) return;
    const raw = dataLines.join('\n');
    try {
      const envelope = JSON.parse(raw) as EventEnvelope;
      if (typeof envelope.seq === 'number') {
        if (envelope.seq <= this.lastSeq) return;
        this.lastSeq = envelope.seq;
      } else if (id !== null) {
        if (id <= this.lastSeq) return;
        this.lastSeq = id;
      }
      if (envelope.event && typeof envelope.event.type === 'string') {
        this.onEvent(envelope.event, envelope);
      }
    } catch {
      // Ignore malformed frames; heartbeats have no data.
    }
  }
}

function sleep(ms: number): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, ms));
}
