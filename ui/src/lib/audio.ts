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
