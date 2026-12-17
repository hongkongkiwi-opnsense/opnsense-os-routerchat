import { app } from './state.svelte';
import { api, apiFetch, jsonBody } from './api';

interface SpeechRecognitionAlternativeLike {
  transcript: string;
}

interface SpeechRecognitionResultLike {
  0: SpeechRecognitionAlternativeLike;
  isFinal: boolean;
}

interface SpeechRecognitionEventLike {
  resultIndex: number;
  results: ArrayLike<SpeechRecognitionResultLike>;
}

interface SpeechRecognitionLike {
  lang: string;
  continuous: boolean;
  interimResults: boolean;
  onresult: ((event: SpeechRecognitionEventLike) => void) | null;
  onerror: ((event: { error?: string }) => void) | null;
  onend: (() => void) | null;
  start(): void;
  stop(): void;
}

type SpeechRecognitionCtor = new () => SpeechRecognitionLike;

function getRecognitionCtor(): SpeechRecognitionCtor | null {
  if (typeof window === 'undefined') return null;
  const w = window as unknown as {
    SpeechRecognition?: SpeechRecognitionCtor;
    webkitSpeechRecognition?: SpeechRecognitionCtor;
  };
  return w.SpeechRecognition || w.webkitSpeechRecognition || null;
}

export function speechInputSupported(): boolean {
  return getRecognitionCtor() !== null;
}

export function speechOutputSupported(): boolean {
  return typeof window !== 'undefined' && 'speechSynthesis' in window;
}

export interface DictationHandle {
  stop(): void;
}

export function startDictation(options: {
  onTranscript: (text: string, isFinal: boolean) => void;
  onError?: (message: string) => void;
  onEnd?: () => void;
}): DictationHandle | null {
  const Ctor = getRecognitionCtor();
  if (!Ctor) {
    options.onError?.('Speech recognition is not supported in this browser.');
    return null;
  }
  const recognition = new Ctor();
  recognition.lang = app.voice.language || 'en-US';
  recognition.continuous = false;
  recognition.interimResults = true;
  let finalText = '';
  recognition.onresult = (event) => {
    let interim = '';
    for (let i = event.resultIndex; i < event.results.length; i++) {
      const result = event.results[i];
      if (result.isFinal) finalText += result[0].transcript;
      else interim += result[0].transcript;
    }
    options.onTranscript((finalText + ' ' + interim).trim(), false);
  };
  recognition.onerror = (event) => {
    options.onError?.(`Microphone error: ${event.error || 'unknown'}`);
  };
  recognition.onend = () => {
    if (finalText.trim()) options.onTranscript(finalText.trim(), true);
    options.onEnd?.();
  };
  try {
    recognition.start();
  } catch (e) {
    options.onError?.((e as Error).message);
    return null;
  }
  return {
    stop() {
      try {
        recognition.stop();
      } catch {
        // ignore
      }
    }
  };
}

/** Remove markdown/code noise before reading a response aloud. */
export function speakableText(markdown: string): string {
  return markdown
    .replace(/```[\s\S]*?```/g, ' code block omitted. ')
    .replace(/`([^`]+)`/g, '$1')
    .replace(/!\[[^\]]*\]\([^)]*\)/g, '')
    .replace(/\[([^\]]+)\]\([^)]*\)/g, '$1')
    .replace(/^#{1,6}\s+/gm, '')
    .replace(/^\s*[-*+]\s+/gm, '')
    .replace(/[*_>|]/g, '')
    .replace(/\s+/g, ' ')
    .trim();
}

let currentUtterance: SpeechSynthesisUtterance | null = null;

export function stopSpeaking() {
  if (typeof window === 'undefined') return;
  window.speechSynthesis?.cancel();
  currentUtterance = null;
}

export function speakText(markdown: string): boolean {
  if (!speechOutputSupported() || !app.voice.ttsEnabled) return false;
  const text = speakableText(markdown);
  if (!text) return false;
  try {
    window.speechSynthesis.cancel();
    const utterance = new SpeechSynthesisUtterance(text);
    utterance.lang = app.voice.language || 'en-US';
    utterance.rate = app.voice.rate || 1;
    currentUtterance = utterance;
    window.speechSynthesis.speak(utterance);
    return true;
  } catch {
    return false;
  }
}

export function speakingNow(): boolean {
  return typeof window !== 'undefined' && Boolean(window.speechSynthesis?.speaking);
}

export { currentUtterance };

/** Server-side speech-to-text via OpenAI-compatible /audio/transcriptions. */
export async function serverStt(blob: Blob, language?: string): Promise<string> {
  const bytes = new Uint8Array(await blob.arrayBuffer());
  let binary = '';
  const chunk = 0x8000;
  for (let i = 0; i < bytes.length; i += chunk) {
    binary += String.fromCharCode(...bytes.subarray(i, i + chunk));
  }
  const data_base64 = btoa(binary);
  const ext = blob.type.includes('wav')
    ? 'wav'
    : blob.type.includes('ogg')
      ? 'ogg'
      : blob.type.includes('mp4')
        ? 'mp4'
        : 'webm';
  const res = await api<{ text: string }>(
    '/audio/stt',
    jsonBody({
      data_base64,
      filename: `recording.${ext}`,
      mime: blob.type || 'audio/webm',
      language: language || undefined
    })
  );
  return String(res.text || '').trim();
}

/** Server-side text-to-speech via OpenAI-compatible /audio/speech. */
export async function serverTts(text: string, voice?: string): Promise<Blob> {
  const response = await apiFetch('/audio/tts', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ text, voice: voice || undefined })
  });
  return response.blob();
}

/**
 * Record a single spoken utterance using MediaRecorder + simple energy VAD.
 * Resolves with an empty Blob if no speech was detected before maxWaitMs.
 */
export async function recordUtterance(options: {
  maxWaitMs?: number;
  maxSpeechMs?: number;
  silenceMs?: number;
  signal?: AbortSignal;
  onState?: (state: 'listening' | 'speech' | 'silence') => void;
} = {}): Promise<Blob> {
  const maxWaitMs = options.maxWaitMs ?? 15000;
  const maxSpeechMs = options.maxSpeechMs ?? 15000;
  const silenceMs = options.silenceMs ?? 900;
  if (typeof navigator === 'undefined' || !navigator.mediaDevices?.getUserMedia || typeof MediaRecorder === 'undefined') {
    throw new Error('Microphone recording is not supported in this browser');
  }
  const stream = await navigator.mediaDevices.getUserMedia({ audio: true });
  const preferred = ['audio/webm;codecs=opus', 'audio/webm', 'audio/ogg;codecs=opus', 'audio/mp4'];
  const mimeType = preferred.find((m) => MediaRecorder.isTypeSupported(m)) || '';
  const recorder = mimeType ? new MediaRecorder(stream, { mimeType }) : new MediaRecorder(stream);
  const chunks: BlobPart[] = [];
  recorder.ondataavailable = (e) => {
    if (e.data && e.data.size > 0) chunks.push(e.data);
  };
  const stopped = new Promise<void>((resolve) => {
    recorder.onstop = () => resolve();
  });
  const AudioCtxCtor = (window as unknown as { AudioContext?: typeof AudioContext; webkitAudioContext?: typeof AudioContext }).AudioContext
    || (window as unknown as { webkitAudioContext?: typeof AudioContext }).webkitAudioContext;
  if (!AudioCtxCtor) {
    stream.getTracks().forEach((t) => t.stop());
    throw new Error('Audio analysis is not supported in this browser');
  }
  const audioCtx = new AudioCtxCtor();
  const source = audioCtx.createMediaStreamSource(stream);
  const analyser = audioCtx.createAnalyser();
  analyser.fftSize = 512;
  source.connect(analyser);
  const samples = new Uint8Array(analyser.fftSize);
  const cleanup = () => {
    try { source.disconnect(); } catch { /* ignore */ }
    try { void audioCtx.close(); } catch { /* ignore */ }
    stream.getTracks().forEach((t) => t.stop());
  };
  try {
    recorder.start(200);
    const started = Date.now();
    let speechStartedAt = 0;
    let lastVoiceAt = 0;
    await new Promise<void>((resolve) => {
      const timer = window.setInterval(() => {
        if (options.signal?.aborted) {
          window.clearInterval(timer);
          resolve();
          return;
        }
        const now = Date.now();
        analyser.getByteTimeDomainData(samples);
        let sum = 0;
        for (let i = 0; i < samples.length; i++) {
          const centered = (samples[i] - 128) / 128;
          sum += centered * centered;
        }
        const rms = Math.sqrt(sum / samples.length);
        const voiced = rms > 0.035;
        if (voiced) {
          if (!speechStartedAt) {
            speechStartedAt = now;
            options.onState?.('speech');
          }
          lastVoiceAt = now;
        } else if (speechStartedAt) {
          options.onState?.('silence');
        }
        const waitedTooLong = !speechStartedAt && now - started > maxWaitMs;
        const spokeAndPaused = speechStartedAt > 0 && now - lastVoiceAt > silenceMs;
        const spokeTooLong = speechStartedAt > 0 && now - speechStartedAt > maxSpeechMs;
        if (waitedTooLong || spokeAndPaused || spokeTooLong) {
          window.clearInterval(timer);
          resolve();
        }
      }, 100);
    });
    if (recorder.state !== 'inactive') recorder.stop();
    await stopped;
    if (!speechStartedAt || !chunks.length) return new Blob([], { type: recorder.mimeType || 'audio/webm' });
    return new Blob(chunks, { type: recorder.mimeType || 'audio/webm' });
  } finally {
    if (recorder.state !== 'inactive') {
      try { recorder.stop(); } catch { /* ignore */ }
    }
    cleanup();
  }
}
