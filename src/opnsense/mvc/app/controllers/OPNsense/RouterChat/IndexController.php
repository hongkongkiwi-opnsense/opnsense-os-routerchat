<?php

/*
 * Copyright (c) 2026 The os-routerchat contributors
 * All rights reserved.
 *
 * Redistribution and use in source and binary forms, with or without
 * modification, are permitted provided that the following conditions are met:
 *
 * 1. Redistributions of source code must retain the above copyright notice,
 *    this list of conditions and the following disclaimer.
 *
 * 2. Redistributions in binary form must reproduce the above copyright
 *    notice, this list of conditions and the following disclaimer in the
 *    documentation and/or other materials provided with the distribution.
 *
 * THIS SOFTWARE IS PROVIDED ``AS IS'' AND ANY EXPRESS OR IMPLIED WARRANTIES,
 * INCLUDING, BUT NOT LIMITED TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY
 * AND FITNESS FOR A PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL THE
 * AUTHOR BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY,
 * OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF
 * SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS
 * INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN
 * CONTRACT, STRICT LIABILITY, OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE)
 * ARISING IN ANY WAY OUT OF THE USE OF THIS SOFTWARE, EVEN IF ADVISED OF THE
 * POSSIBILITY OF SUCH DAMAGE.
 */

namespace OPNsense\RouterChat;

use OPNsense\Base\IndexController as BaseIndexController;
use OPNsense\Core\ACL;

class IndexController extends BaseIndexController
{
    public function indexAction()
    {
        $this->view->pick('OPNsense/RouterChat/index');
        $username = (string)($this->session->get('Username') ?? '');
        $scopes = ['ask'];
        try {
            if ($username !== '' && (new ACL())->hasPrivilege($username, 'page-services-routerchat-configure')) {
                $scopes[] = 'configure';
            }
        } catch (\Throwable $exception) {
            // keep read-only scope
        }

        $csrf = (string)($this->session->get('$PHALCON/CSRF$') ?? '');
        $result = (new Client())->mintToken($username, $scopes);
        if (!empty($result['ok']) && !empty($result['token'])) {
            $ttl = (int)($result['ttl_secs'] ?? 3600);
            $bootstrap = [
                'token' => (string)$result['token'],
                'apiBase' => '/routerchat-api',
                'user' => (string)($result['user'] ?? $username),
                'scopes' => $result['scopes'] ?? $scopes,
                'expiresAt' => time() + $ttl,
                'csrfToken' => $csrf,
            ];
            $this->view->bootstrap_json = json_encode(
                $bootstrap,
                JSON_UNESCAPED_SLASHES | JSON_HEX_TAG | JSON_HEX_AMP | JSON_HEX_APOS | JSON_HEX_QUOT
            );
            $this->view->mint_error = '';
        } else {
            $this->view->bootstrap_json = '{}';
            $this->view->mint_error = (string)($result['error'] ?? 'Could not mint a RouterChat session token. Is the service running and configured?');
        }
    }
}
