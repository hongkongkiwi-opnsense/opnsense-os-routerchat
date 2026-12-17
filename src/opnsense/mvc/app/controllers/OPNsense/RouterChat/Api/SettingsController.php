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

use OPNsense\Base\ApiMutableModelControllerBase;
use OPNsense\Core\Backend;

/**
 * Settings for the RouterChat plugin (OPNsense API credentials, service
 * enable flag, token TTL, auto-revert delay). These live in config.xml;
 * LLM provider keys and chat settings live encrypted inside the daemon.
 */
class SettingsController extends ApiMutableModelControllerBase
{
    protected static $internalModelName = 'routerchat';
    protected static $internalModelClass = '\OPNsense\RouterChat\RouterChat';

    public function setAction()
    {
        $result = parent::setAction();
        if (is_array($result) && isset($result['result']) && $result['result'] === 'saved') {
            $backend = new Backend();
            $backend->configdRun('template reload OPNsense/RouterChat');
            $backend->configdRun('routerchat reload_service');
        }
        return $result;
    }

    /**
     * Current daemon status for the settings page (read through configd as
     * root -> internal socket). Never exposes credentials.
     */
    public function statusAction()
    {
        $result = (new \OPNsense\RouterChat\Client())->status();
        return ['status' => !empty($result['ok']) ? 'ok' : 'failed', 'data' => $result];
    }
}
