#!/bin/sh
# Run every offline check for the plugin. Needs python3, php, node/npm and cargo.
# Usage: ./scripts/dev-check.sh
set -eu
cd "$(dirname "$0")/.."
status=0
PYTHON="${ROUTERCHAT_PYTHON:-python3}"
if [ -x .venv/bin/python ]; then
    PYTHON=".venv/bin/python"
fi

echo "== php lint"
if command -v php >/dev/null 2>&1; then
    for file in $(find src -name '*.php' | sort); do
        if ! php -l "$file" > /dev/null; then
            echo "FAIL $file"
            status=1
        fi
    done
    [ "$status" -eq 0 ] && echo "ok"
else
    echo "skipped: php not installed"
fi

echo "== shell syntax"
for script in scripts/*.sh src/usr/local/etc/rc.d/routerchat; do
    if ! sh -n "$script"; then
        echo "FAIL $script"
        status=1
    fi
done
[ "$status" -eq 0 ] && echo "ok"

echo "== python helper syntax"
"$PYTHON" -m py_compile src/opnsense/scripts/OPNsense/RouterChat/routerchat-ctl.py || status=1

echo "== xml / json validation"
"$PYTHON" - <<'PY' || status=1
import json, pathlib, xml.etree.ElementTree as ET
for p in pathlib.Path("src").rglob("*.xml"):
    ET.parse(p)
json.loads(pathlib.Path("src/opnsense/version/routerchat").read_text())
print("ok")
PY

echo "== rust build + tests"
if command -v cargo >/dev/null 2>&1; then
    if (cd daemon && cargo test --locked --quiet); then
        echo "ok"
    else
        echo "FAIL cargo test"
        status=1
    fi
else
    echo "skipped: cargo not installed"
fi

echo "== ui check + build"
if command -v npm >/dev/null 2>&1; then
    if (cd ui && NODE_ENV=development sh -c '[ -d node_modules/@sveltejs/kit ] || npm ci --include=dev --no-audit --no-fund; npm run check && npm run build'); then
        echo "ok"
    else
        echo "FAIL ui check/build"
        status=1
    fi
else
    echo "skipped: node/npm not installed"
fi

if ! "$PYTHON" -c 'import jinja2' >/dev/null 2>&1; then
    echo "WARNING: jinja2 missing; template render checks will be skipped (pip install jinja2)"
fi

for suite in tests/test_packaging.py tests/test_templates.py tests/test_routerchat_ctl.py tests/test_pkg_builder.py; do
    echo "== $suite"
    if ! "$PYTHON" "$suite"; then
        status=1
    fi
done

if [ "$status" -eq 0 ]; then
    echo "all checks passed"
else
    echo "some checks failed"
    exit 1
fi
