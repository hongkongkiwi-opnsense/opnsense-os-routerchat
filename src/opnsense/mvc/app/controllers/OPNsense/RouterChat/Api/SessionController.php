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

namespace OPNsense\RouterChat\Api;

use OPNsense\Base\ApiControllerBase;
use OPNsense\Core\ACL;
use OPNsense\RouterChat\Client;

class SessionController extends ApiControllerBase
{
    /**
     * Mint a fresh short-lived token for the chat SPA. POST only and CSRF
     * protected by ApiControllerBase. Scope is derived from the OPNsense ACL
     * privilege, so the browser cannot ask for configure permission.
     */
    public function tokenAction()
    {
        if (!$this->request->isPost()) {
            return ['status' => 'failed', 'message' => 'POST required'];
        }
        $username = (string)($this->session->get('Username') ?? '');
        if ($username === '') {
            return ['status' => 'failed', 'message' => 'not authenticated'];
        }
        $scopes = ['ask'];
        if ((new ACL())->hasPrivilege($username, 'page-services-routerchat-configure')) {
            $scopes[] = 'configure';
        }
        $result = (new Client())->mintToken($username, $scopes);
        if (empty($result['ok']) || empty($result['token'])) {
            return [
                'status' => 'failed',
                'message' => (string)($result['error'] ?? 'token mint failed'),
            ];
        }
        $ttl = (int)($result['ttl_secs'] ?? 3600);
        return [
            'status' => 'ok',
            'token' => (string)$result['token'],
            'user' => (string)($result['user'] ?? $username),
            'scopes' => $result['scopes'] ?? $scopes,
            'ttl_secs' => $ttl,
            'expiresAt' => time() + $ttl,
        ];
    }
}
