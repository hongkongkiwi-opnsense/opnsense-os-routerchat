<script lang="ts">
  import { page } from '$app/state';
  import { base } from '$app/paths';
  import { app } from '$lib/state.svelte';
  import { stopSpeaking } from '$lib/audio';
  import {
    Menu,
    Moon,
    Sun,
    Volume2,
    VolumeX,
    UserRound,
    ExternalLink
  } from 'lucide-svelte';

  let { onmenu }: { onmenu: () => void } = $props();
  let pathname = $derived(
    base && base !== '/' && page.url.pathname.startsWith(base)
      ? page.url.pathname.slice(base.length) || '/'
      : page.url.pathname
  );

  let title = $derived(
    pathname.startsWith('/settings')
      ? 'Settings'
      : pathname.startsWith('/activity')
        ? 'Activity & audit'
        : 'Operations chat'
  );
</script>

<header class="topbar">
  <div class="topbar-left">
    <button class="btn btn-ghost btn-icon mobile-only" aria-label="Open sidebar" onclick={onmenu}>
      <Menu size={17} />
    </button>
    <span class="topbar-title">{title}</span>
  </div>
  <div class="topbar-right">
    <button
      class="btn btn-ghost btn-icon"
      aria-label="Toggle read-aloud"
      title={app.voice.autoSpeak ? 'Read replies aloud (on)' : 'Read replies aloud (off)'}
      onclick={() => {
        const next = !app.voice.autoSpeak;
        app.setVoice({ autoSpeak: next });
        if (!next) stopSpeaking();
      }}
      disabled={!app.voice.ttsEnabled}
    >
      {#if app.voice.autoSpeak}<Volume2 size={16} />{:else}<VolumeX size={16} />{/if}
    </button>
    <button
      class="btn btn-ghost btn-icon"
      aria-label="Toggle theme"
      title="Toggle dark/light theme"
      onclick={() => app.toggleTheme()}
    >
      {#if app.theme === 'dark'}<Sun size={16} />{:else}<Moon size={16} />{/if}
    </button>
    <span class="badge" title={`Signed in as ${app.user || 'unknown'}`}>
      <UserRound size={12} />
      {app.user || 'unknown'}
    </span>
    <a class="btn btn-ghost btn-sm" href="/" target="_top" title="Open the OPNsense web GUI">
      <ExternalLink size={13} /> OPNsense
    </a>
  </div>
</header>
