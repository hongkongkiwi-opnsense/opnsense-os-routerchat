#!/bin/sh
# Uninstall os-routerchat from an OPNsense box (run as root).
# Stops the daemon, removes plugin files, config and state.
set -eu
echo "==> Stopping RouterChat daemon..."
if [ -x /usr/local/etc/rc.d/routerchat ]; then
    /usr/local/etc/rc.d/routerchat onestop >/dev/null 2>&1 || true
fi

echo "==> Removing plugin files..."
rm -rf /usr/local/opnsense/scripts/OPNsense/RouterChat \
       /usr/local/opnsense/version/routerchat \
       /usr/local/opnsense/mvc/app/controllers/OPNsense/RouterChat \
       /usr/local/opnsense/mvc/app/models/OPNsense/RouterChat \
       /usr/local/opnsense/mvc/app/views/OPNsense/RouterChat \
       /usr/local/opnsense/mvc/app/library/OPNsense/RouterChat \
       /usr/local/opnsense/service/conf/actions.d/actions_routerchat.conf \
       /usr/local/opnsense/service/templates/OPNsense/RouterChat \
       /usr/local/etc/rc.d/routerchat \
       /usr/local/etc/lighttpd_webgui/conf.d/90-routerchat.conf \
       /usr/local/etc/routerchat \
       /usr/local/share/routerchat \
       /etc/rc.conf.d/routerchat \
       /var/run/routerchat

echo "==> Removing config and encrypted state..."
rm -rf /var/db/routerchat

echo "==> Reloading services..."
if [ -f /usr/local/etc/rc.d/configd ]; then
    /usr/local/etc/rc.d/configd restart
fi
rm -f /tmp/opnsense_menu_cache.xml /tmp/opnsense_acl_cache.json
if [ -f /usr/local/etc/rc.d/lighttpd ]; then
    /usr/local/etc/rc.d/lighttpd restart >/dev/null 2>&1 || true
fi
if [ -f /usr/local/etc/rc.configure_plugins ]; then
    /usr/local/etc/rc.configure_plugins POST_DEINSTALL
fi
if pw usershow routerchat >/dev/null 2>&1; then
    if [ "${ROUTERCHAT_KEEP_USER:-0}" != "1" ]; then
        pw userdel routerchat >/dev/null 2>&1 || true
        pw groupdel routerchat >/dev/null 2>&1 || true
    fi
fi
echo "==> Uninstalled. The OPNsense/RouterChat config.xml node is inert and kept by core."
