# Contributing

1. Run the full offline check before opening a PR:
   ```sh
   ./scripts/dev-check.sh
   ```
   It covers PHP lint, shell/XML/JSON checks, Rust `cargo test`, UI `svelte-check`
   + static build, and the Python packaging/template/configd-helper suites.
   Template tests need `jinja2` (create a local `.venv` or `pip install jinja2`).
2. Keep the safety invariants intact:
   - write tools are captured as plan steps and never execute during planning;
   - approval binds the SHA-256 plan hash and takes a snapshot first;
   - high-risk plans require typed confirmation and auto-revert unless kept;
   - secrets use `$secret` placeholders and never enter chat/model/audit;
   - OPNsense endpoints are chosen by the typed registry, not model-supplied URLs.
3. Update tests when adding tools: `tools/mod.rs` registry metadata, validation/
   preview/execution in `tools/executor.rs`, plan/hash tests as needed, and
   packaging checks if you add plugin files.
4. Version bump: move `Makefile` `PLUGIN_VERSION`, `daemon/Cargo.toml`,
   `src/opnsense/version/routerchat` and `CHANGELOG.md` together.
5. Never commit secrets, API keys, `dist/`, `target/`, `ui/build/`, `node_modules/`,
   `.venv/` or generated runtime files.
6. UI checks: `cd ui && npm run check && npm run build`. Use
   `NODE_ENV=development npm ci --include=dev` if `NODE_ENV=production` is set in
   your shell.
7. Update `CHANGELOG.md` for user-visible changes and keep README/AGENTS/llms in
   sync when architecture or paths change.
8. FreeBSD package builds run natively in the FreeBSD 14.2 and 15.1 CI VMs; if
   you change packaging, run `scripts/build-pkg.sh` there (or verify the staged
   `+MANIFEST` and `plist` locally).
