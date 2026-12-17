<script lang="ts">
  import '../app.css';
  import { onMount } from 'svelte';
  import { page } from '$app/state';
  import { app } from '$lib/state.svelte';
  import { api } from '$lib/api';
  import { ShieldAlert, X } from 'lucide-svelte';
  import Sidebar from '$lib/components/Sidebar.svelte';
  import TopBar from '$lib/components/TopBar.svelte';

  let sidebarOpen = $state(false);
  let pathname = $derived(page.url.pathname);
  let { children } = $props();

  onMount(() => {
    app.init();
  });

  $effect(() => {
    // Close the mobile drawer whenever the route changes.
    void pathname;
    sidebarOpen = false;
  });

  $effect(() => {
    const token = app.token;
    if (!token) return;
    let cancelled = false;
    (async () => {
      try {
        const me = await api<{ user: string; scopes: string[] }>('/me');
        if (!cancelled) {
          app.user = me.user;
          app.scopes = me.scopes;
        }
      } catch {
        // Auth errors are surfaced by API calls and the chat page.
      }
    })();
    return () => {
      cancelled = true;
    };
  });
</script>

<svelte:head>
  <title>RouterChat</title>
</svelte:head>

{#if !app.bootstrapped}
  <div class="auth-screen">
    <div class="auth-card">
      <div class="auth-icon"><span class="spinner"></span></div>
      <h1>Starting RouterChat</h1>
      <p>Loading the on-router operations console…</p>
    </div>
  </div>
{:else if !app.token}
  <div class="auth-screen">
    <div class="auth-card">
      <div class="auth-icon"><ShieldAlert size={24} /></div>
      <h1>Authentication required</h1>
      <p>
        RouterChat verifies your OPNsense session and mints a short-lived scoped token. Open it from
        <strong>Services → RouterChat</strong> in the OPNsense menu.
      </p>
      <p class="faint small">
        For local development, mint a token with <code>routerchatd mint-token --user dev --scopes ask,configure</code>
        and append <code>?token=…</code> to the URL.
      </p>
    </div>
  </div>
{:else}
  <div class="app-shell">
    <Sidebar open={sidebarOpen} onclose={() => (sidebarOpen = false)} />
    {#if sidebarOpen}
      <button
        class="sidebar-backdrop"
        aria-label="Close sidebar"
        onclick={() => (sidebarOpen = false)}
      ></button>
    {/if}
    <div class="main">
      <TopBar onmenu={() => (sidebarOpen = !sidebarOpen)} />
      {@render children()}
    </div>
  </div>
{/if}

{#if app.toasts.length}
  <div class="toast-stack" aria-live="polite">
    {#each app.toasts as toast (toast.id)}
      <div class="toast toast-{toast.kind}">
        <span>{toast.message}</span>
        <button aria-label="Dismiss" onclick={() => app.dismissToast(toast.id)}>
          <X size={14} />
        </button>
      </div>
    {/each}
  </div>
{/if}
