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

use OPNsense\Core\Backend;

/**
 * Bridge from PHP to the configd actions in actions_routerchat.conf.
 * PHP never talks to the daemon socket directly; configd runs the helper as
 * root so the 0600 internal token-mint socket stays private to the service.
 */
class Client
{
    protected static $actions = ['mint_token', 'ctl_status', 'reload_service'];

    public static function isScopeString($value)
    {
        if (!is_string($value) || $value === '') {
            return false;
        }
        $parts = explode(',', $value);
        foreach ($parts as $part) {
            if (!in_array($part, ['ask', 'configure'], true)) {
                return false;
            }
        }
        return true;
    }

    public static function isUsername($value)
    {
        return is_string($value) && preg_match('/^[A-Za-z0-9_][A-Za-z0-9_.@+-]{0,63}$/', $value) === 1;
    }

    public function call($action, array $params = [])
    {
        if (!in_array($action, self::$actions, true)) {
            return ['ok' => false, 'error' => 'unsupported action ' . $action];
        }
        foreach ($params as $param) {
            if (!is_string($param) || $param === '' || preg_match('/^[A-Za-z0-9_.@,:+-]+$/', $param) !== 1) {
                return ['ok' => false, 'error' => 'invalid argument'];
            }
        }
        $command = 'routerchat ' . $action;
        if (!empty($params)) {
            $command .= ' ' . implode(' ', $params);
        }
        try {
            $output = (new Backend())->configdRun($command);
        } catch (\Throwable $exception) {
            return ['ok' => false, 'error' => $exception->getMessage()];
        }
        $decoded = json_decode(trim((string)$output), true);
        if (!is_array($decoded)) {
            return [
                'ok' => false,
                'error' => 'RouterChat helper returned no usable output',
                'output' => trim((string)$output),
            ];
        }
        return $decoded;
    }

    public function mintToken($username, array $scopes)
    {
        if (!self::isUsername($username)) {
            return ['ok' => false, 'error' => 'invalid username'];
        }
        $scopes = array_values(array_unique(array_intersect($scopes, ['ask', 'configure'])));
        if (empty($scopes)) {
            $scopes = ['ask'];
        }
        return $this->call('mint_token', [$username, implode(',', $scopes)]);
    }

    public function reloadService()
    {
        return $this->call('reload_service');
    }

    public function status()
    {
        return $this->call('ctl_status');
    }
}
