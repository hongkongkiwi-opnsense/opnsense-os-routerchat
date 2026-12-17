#!/usr/bin/env python3
"""Render OPNsense Jinja2 templates and verify rendered output."""
import pathlib
import sys
import tomllib

ROOT = pathlib.Path(__file__).resolve().parent.parent

try:
    from jinja2 import Environment, Undefined
except Exception as exc:  # pragma: no cover
    print(f"test_templates: skipped (jinja2 not installed: {exc})")
    sys.exit(0)


def context(enabled="1", url="", ca_cert="", allow_http="0", proxy="", hostname="fw-test", domain="example.lan"):
    return {
        "OPNsense": {
            "system": {"hostname": hostname, "domain": domain},
            "RouterChat": {
                "general": {
                    "enabled": enabled,
                    "opnsense_url": url,
                    "opnsense_api_key": "test-api-key+/=",
                    "opnsense_api_secret": "test-api-secret+/=",
                    "ca_cert": ca_cert,
                    "allow_http": allow_http,
                    "outbound_proxy": proxy,
                    "token_ttl_secs": "1800",
                    "auto_revert_secs": "90",
                }
            },
        }
    }


env = Environment(undefined=Undefined)
failures = []


def check(cond, msg):
    if not cond:
        failures.append(msg)


def render(name, ctx):
    tmpl = env.from_string(
        (ROOT / "src/opnsense/service/templates/OPNsense/RouterChat" / name).read_text()
    )
    return tmpl.render(**ctx)


def main():
    cfg_text = render("routerchat_config.toml", context())
    cfg = tomllib.loads(cfg_text)
    check(cfg["server"]["data_dir"] == "/var/db/routerchat", "data_dir mismatch")
    check(cfg["server"]["web_dir"] == "/usr/local/share/routerchat/web", "web_dir mismatch")
    check(cfg["server"]["listen"] == "127.0.0.1:8610", "listen mismatch")
    check(cfg["server"]["internal_socket"] == "/var/run/routerchat/routerchat-internal.sock", "internal socket mismatch")
    check(cfg["server"]["token_ttl_secs"] == 1800, "token_ttl_secs not rendered")
    check(cfg["limits"]["auto_revert_secs"] == 90, "auto_revert_secs not rendered")
    check("test-api-key" not in cfg_text, "secret leaked into daemon config template")
    check("test-api-secret" not in cfg_text, "secret leaked into daemon config template")
    check("proxy" not in cfg_text, "outbound proxy belongs in root-only rc.conf.d, not daemon config")

    # Config template still parses with default/missing values.
    partial_ctx = {"OPNsense": {"system": {"hostname": "fw", "domain": ""}, "RouterChat": {"general": {}}}}
    cfg_default = tomllib.loads(render("routerchat_config.toml", partial_ctx))
    check(cfg_default["server"]["token_ttl_secs"] == 3600, "token_ttl default not applied")
    check(cfg_default["limits"]["auto_revert_secs"] == 120, "auto_revert default not applied")

    rc_text = render("routerchat_rc.conf.d", context())
    check('routerchat_enable="YES"' in rc_text, "enabled rc.conf.d missing YES")
    check('routerchat_opnsense_api_key="test-api-key+/="' in rc_text, "api key not rendered")
    check('routerchat_opnsense_api_secret="test-api-secret+/="' in rc_text, "api secret not rendered")
    check('routerchat_opnsense_url="https://fw-test.example.lan"' in rc_text,
          "auto URL from hostname/domain not rendered")
    check('routerchat_opnsense_allow_http="0"' in rc_text, "allow_http flag not rendered")
    check('routerchat_proxy=""' in rc_text, "empty proxy default not rendered")

    rc_override = render(
        "routerchat_rc.conf.d",
        context(
            enabled="0",
            url="https://127.0.0.1",
            ca_cert="/etc/cert.pem",
            allow_http="1",
            proxy="http://proxy.lan:3128",
        ),
    )
    check('routerchat_enable="NO"' in rc_override, "disabled rc.conf.d missing NO")
    check('routerchat_opnsense_url="https://127.0.0.1"' in rc_override, "url override not honored")
    check('routerchat_opnsense_ca_cert="/etc/cert.pem"' in rc_override, "ca_cert not rendered")
    check('routerchat_opnsense_allow_http="1"' in rc_override, "allow_http=1 not rendered")
    check('routerchat_proxy="http://proxy.lan:3128"' in rc_override, "outbound proxy not rendered")

    # No domain case: avoid trailing dot.
    no_domain = render("routerchat_rc.conf.d", context(domain=""))
    check('routerchat_opnsense_url="https://fw-test"' in no_domain, "hostname-only URL not rendered")
    check("fw-test.." not in no_domain, "double dot in auto URL")

    if failures:
        print("FAILURES:")
        for f in failures:
            print(" -", f)
        return 1
    print("test_templates: all checks passed")
    return 0


if __name__ == "__main__":
    sys.exit(main())
