#!/usr/bin/env python3
"""Static packaging/format checks for the os-routerchat plugin."""
import json
import pathlib
import re
import sys
import xml.etree.ElementTree as ET

ROOT = pathlib.Path(__file__).resolve().parent.parent


def read(rel):
    return (ROOT / rel).read_text()


def main():
    failures = []

    def check(cond, msg):
        if not cond:
            failures.append(msg)

    makefile = read("Makefile")
    version = re.search(r"^PLUGIN_VERSION=\s*([^\s]+)", makefile, re.M).group(1)
    check("PLUGIN_NAME=\t\trouterchat" in makefile or "PLUGIN_NAME=" in makefile, "Makefile PLUGIN_NAME missing")
    check("opnsense-os-routerchat" in makefile, "Makefile PLUGIN_WWW missing")

    ver = json.loads(read("src/opnsense/version/routerchat"))
    check(ver.get("product_id") == "os-routerchat", "version product_id mismatch")
    check(ver.get("product_version") == version, "version JSON != Makefile PLUGIN_VERSION")

    cargo = read("daemon/Cargo.toml")
    cargo_version = re.search(r'^version = "([^"]+)"', cargo, re.M).group(1)
    check(cargo_version == version, "daemon Cargo.toml version != Makefile version")

    descr = read("pkg-descr")
    check("WWW: https://github.com/hongkongkiwi-selfhosted/opnsense-os-routerchat" in descr, "pkg-descr WWW missing")
    check("routerchat" in descr.lower(), "pkg-descr does not describe RouterChat")

    required = [
        "src/opnsense/mvc/app/controllers/OPNsense/RouterChat/IndexController.php",
        "src/opnsense/mvc/app/controllers/OPNsense/RouterChat/Api/SessionController.php",
        "src/opnsense/mvc/app/controllers/OPNsense/RouterChat/Api/SettingsController.php",
        "src/opnsense/mvc/app/models/OPNsense/RouterChat/RouterChat.php",
        "src/opnsense/mvc/app/models/OPNsense/RouterChat/RouterChat.xml",
        "src/opnsense/mvc/app/models/OPNsense/RouterChat/ACL/ACL.xml",
        "src/opnsense/mvc/app/models/OPNsense/RouterChat/Menu/Menu.xml",
        "src/opnsense/mvc/app/views/OPNsense/RouterChat/index.volt",
        "src/opnsense/mvc/app/library/OPNsense/RouterChat/Client.php",
        "src/opnsense/scripts/OPNsense/RouterChat/routerchat-ctl.py",
        "src/opnsense/service/conf/actions.d/actions_routerchat.conf",
        "src/opnsense/service/templates/OPNsense/RouterChat/+TARGETS",
        "src/opnsense/service/templates/OPNsense/RouterChat/routerchat_config.toml",
        "src/opnsense/service/templates/OPNsense/RouterChat/routerchat_rc.conf.d",
        "src/usr/local/etc/rc.d/routerchat",
        "src/usr/local/etc/lighttpd_webgui/conf.d/90-routerchat.conf",
    ]
    for rel in required:
        check((ROOT / rel).is_file(), f"missing plugin file: {rel}")

    # XML well-formedness and content expectations.
    for rel in [p for p in ROOT.joinpath("src").rglob("*.xml")]:
        ET.parse(rel)
    acl = ET.parse(ROOT / "src/opnsense/mvc/app/models/OPNsense/RouterChat/ACL/ACL.xml").getroot()
    patterns = {p.text for p in acl.iter("pattern")}
    check("ui/routerchat/*" in patterns, "ACL missing ui/routerchat/*")
    check("api/routerchat/session/*" in patterns, "ACL missing session pattern")
    check("api/routerchat/settings/*" in patterns, "ACL missing settings pattern")
    check(acl.find("page-services-routerchat-configure") is not None, "ACL missing configure privilege")

    menu = ET.parse(ROOT / "src/opnsense/mvc/app/models/OPNsense/RouterChat/Menu/Menu.xml").getroot()
    urls = [e.attrib.get("url") for e in menu.iter() if e.attrib.get("url")]
    check("/ui/routerchat/" in urls, "Menu.xml missing RouterChat UI URL")

    model = ET.parse(ROOT / "src/opnsense/mvc/app/models/OPNsense/RouterChat/RouterChat.xml").getroot()
    mount = model.findtext("mount")
    check(mount == "//OPNsense/RouterChat", "model mount mismatch")
    model_fields = {e.tag for e in model.iter()}
    for field in ["enabled", "opnsense_api_key", "opnsense_api_secret", "token_ttl_secs", "auto_revert_secs", "outbound_proxy"]:
        check(field in model_fields, f"model missing field {field}")

    index_php = read("src/opnsense/mvc/app/controllers/OPNsense/RouterChat/IndexController.php")
    check("hasPrivilege" in index_php and "page-services-routerchat-configure" in index_php,
          "IndexController does not derive configure scope from ACL")
    check("mintToken" in index_php, "IndexController does not mint a token")
    session_php = read("src/opnsense/mvc/app/controllers/OPNsense/RouterChat/Api/SessionController.php")
    check("isPost()" in session_php, "SessionController tokenAction must be POST-only")
    check("page-services-routerchat-configure" in session_php, "SessionController must derive scope from ACL")

    ctl_path = ROOT / "src/opnsense/scripts/OPNsense/RouterChat/routerchat-ctl.py"
    gitignore = read(".gitignore")
    check("routerchat-ctl.py" not in gitignore,
          ".gitignore must not ignore the required routerchat-ctl.py source helper")
    ctl = ctl_path.read_text()
    check("routerchat-internal.sock" in ctl, "ctl helper missing internal socket path")
    check("/conf/config.xml" in ctl, "ctl helper missing config.xml read")
    check("onestart" in ctl or "onerestart" in ctl, "ctl helper must use rc.d one* commands")

    rc = read("src/usr/local/etc/rc.d/routerchat")
    for needle in ["-u routerchat", "ROUTERCHAT_OPNSENSE_URL", "ROUTERCHAT_OPNSENSE_API_KEY",
                   "ROUTERCHAT_OPNSENSE_API_SECRET", "ROUTERCHAT_PROXY", "routerchatd", "serve --config",
                   'start_cmd="routerchat_start"', 'stop_cmd="routerchat_stop"',
                   'stop_postcmd="routerchat_stop_postcmd"', "-P ${supervisor_pidfile}",
                   "supervisor_pidfile="]:
        check(needle in rc, f"rc.d missing {needle}")

    lighttpd = read("src/usr/local/etc/lighttpd_webgui/conf.d/90-routerchat.conf")
    check("mod_proxy" in lighttpd, "lighttpd config does not enable mod_proxy")
    check('"host" => "127.0.0.1"' in lighttpd and '"port" => 8610' in lighttpd,
          "lighttpd config missing loopback upstream")
    check("stream-response-body = 2" in lighttpd, "lighttpd config missing SSE streaming")

    targets = read("src/opnsense/service/templates/OPNsense/RouterChat/+TARGETS")
    check("/usr/local/etc/routerchat/config.toml" in targets, "+TARGETS missing daemon config")
    check("/etc/rc.conf.d/routerchat" in targets and "0600" in targets,
          "+TARGETS must render rc.conf.d with mode 0600")
    cfg_tpl = read("src/opnsense/service/templates/OPNsense/RouterChat/routerchat_config.toml")
    check("api_key" not in cfg_tpl and "api_secret" not in cfg_tpl,
          "daemon config template must not contain OPNsense API secrets")
    check('listen = "127.0.0.1:8610"' in cfg_tpl, "daemon config template must bind loopback 8610")
    rc_tpl = read("src/opnsense/service/templates/OPNsense/RouterChat/routerchat_rc.conf.d")
    check("opnsense_api_key" in rc_tpl and "opnsense_api_secret" in rc_tpl,
          "rc.conf.d template must render OPNsense credentials")
    check("routerchat_proxy" in rc_tpl and "outbound_proxy" in rc_tpl,
          "rc.conf.d template must render outbound proxy")
    check("routerchat_enable" in rc_tpl, "rc.conf.d template missing enable flag")
    build_pkg = read("scripts/build-pkg.sh")
    check("make_pkg.py" in build_pkg, "build-pkg.sh must use scripts/make_pkg.py (cross-platform .pkg)")
    check((ROOT / "scripts/make_pkg.py").is_file(), "scripts/make_pkg.py missing")

    # Actions map to existing helper commands.
    actions = read("src/opnsense/service/conf/actions.d/actions_routerchat.conf")
    for action in ["[mint_token]", "[ctl_status]", "[reload_service]"]:
        check(action in actions, f"actions_routerchat.conf missing {action}")
    check("routerchat-ctl.py" in actions, "actions file must call routerchat-ctl.py")

    # Executable bits (git index is checked in CI).
    for rel in [
        "src/opnsense/scripts/OPNsense/RouterChat/routerchat-ctl.py",
        "src/usr/local/etc/rc.d/routerchat",
        "scripts/build-freebsd.sh",
        "scripts/build-pkg.sh",
        "scripts/make_pkg.py",
        "scripts/build-ui.sh",
        "scripts/deploy.sh",
        "scripts/dev-check.sh",
        "scripts/install.sh",
        "scripts/uninstall.sh",
    ]:
        mode = (ROOT / rel).stat().st_mode
        check(bool(mode & 0o111), f"not executable: {rel}")

    if failures:
        print("FAILURES:")
        for f in failures:
            print(" -", f)
        return 1
    print("test_packaging: all checks passed")
    return 0


if __name__ == "__main__":
    sys.exit(main())
