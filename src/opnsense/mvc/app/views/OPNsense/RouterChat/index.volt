{#
 # Copyright (c) 2026 The os-routerchat contributors
 # BSD-2-Clause license; see LICENSE at the repository root.
 #}
<style>
#routerchat-frame {
    position: fixed;
    inset: 0;
    width: 100vw;
    height: 100vh;
    border: 0;
    background: #0b1020;
    z-index: 10000;
}
#routerchat-mint-error {
    position: fixed;
    inset: 0;
    z-index: 10001;
    display: flex;
    align-items: center;
    justify-content: center;
    padding: 24px;
    background: #0b1020;
    color: #e7ecf7;
    font: 14px/1.5 system-ui, sans-serif;
}
#routerchat-mint-error .box {
    max-width: 520px;
    padding: 24px;
    border: 1px solid #253252;
    border-radius: 14px;
    background: #151d33;
}
#routerchat-mint-error h1 {
    margin: 0 0 8px;
    font-size: 18px;
}
#routerchat-mint-error code {
    color: #93a1bf;
    background: #0a1020;
    padding: 2px 6px;
    border-radius: 5px;
}
</style>

<div id="routerchat-bootstrap" hidden data-bootstrap='{{ bootstrap_json }}' data-csrf='{{ csrf_token }}'></div>

{#if mint_error}
<div id="routerchat-mint-error">
    <div class="box">
        <h1>RouterChat is not ready</h1>
        <p>{{ mint_error }}</p>
        <p style="color:#93a1bf;font-size:12px">
            Check that the RouterChat service is enabled and that the OPNsense API key/secret are set
            in the RouterChat settings inside the app. The helper output is visible in configd logs.
        </p>
    </div>
</div>
{#else}
<iframe id="routerchat-frame" src="/routerchat/" title="RouterChat" allow="microphone"></iframe>
<script>
(function () {
    var bootstrapEl = document.getElementById('routerchat-bootstrap');
    var bootstrap = {};
    try { bootstrap = JSON.parse(bootstrapEl.getAttribute('data-bootstrap') || '{}'); } catch (e) { bootstrap = {}; }
    var csrf = bootstrapEl.getAttribute('data-csrf') || bootstrap.csrfToken || '';
    window.ROUTERCHAT_BOOTSTRAP = bootstrap;

    var frame = document.getElementById('routerchat-frame');
    frame.addEventListener('load', function () {
        try { frame.contentWindow.postMessage({ type: 'routerchat:token', bootstrap: bootstrap }, window.location.origin); } catch (e) {}
    });

    var refreshing = false;
    function refreshToken() {
        if (refreshing || !csrf) return;
        refreshing = true;
        fetch('/api/routerchat/session/token', {
            method: 'POST',
            credentials: 'same-origin',
            headers: { 'Content-Type': 'application/json', 'X-CSRF-Token': csrf },
            body: '{}'
        }).then(function (r) { return r.json(); }).then(function (data) {
            if (data && data.status === 'ok' && data.token) {
                bootstrap = {
                    token: data.token,
                    apiBase: '/routerchat-api',
                    user: data.user || bootstrap.user,
                    scopes: data.scopes || bootstrap.scopes,
                    expiresAt: data.expiresAt,
                    csrfToken: csrf
                };
                window.ROUTERCHAT_BOOTSTRAP = bootstrap;
                try { frame.contentWindow.postMessage({ type: 'routerchat:token', bootstrap: bootstrap }, window.location.origin); } catch (e) {}
            }
        }).catch(function () {}).finally(function () { refreshing = false; });
    }

    window.addEventListener('message', function (event) {
        if (event.origin !== window.location.origin) return;
        if (event.data && event.data.type === 'routerchat:refresh') refreshToken();
    });
    // Refresh proactively so an open chat survives token TTL expiry.
    setInterval(refreshToken, 15 * 60 * 1000);
})();
</script>
{#/if}
