# Reporting security issues in Pryce

## Supported versions

Pryce is currently in pre-release development on the `main` branch (no tagged public release yet). Security reports are welcome for the design specifications and upcoming Rust CLI, launchers, proxy/credential handling, and optional `observe` feature on `main`.

## Report privately

Do **not** disclose vulnerabilities, credential leaks, secret-file permission bypasses, unsafe path/symlink writes, or command-injection issues in public GitHub issues, pull requests, or discussions.

Use **Report a vulnerability** on the [Security tab](https://github.com/poryatlas/pryce/security) if available. Otherwise, contact [Pory Atlas](https://github.com/poryatlas) privately. If you need a private channel, open an [issue](https://github.com/poryatlas/pryce/issues/new) asking only for a way to get in touch. Keep all details of the report private.

Include:
- Affected component, commit hash, or version (CLI, launcher, host adapter, proxy probe, or `observe` feature);
- Environment (OS, WSL2/shell/orchestrator context) and clear reproduction steps;
- Expected vs. observed behavior and potential impact.

Use synthetic test data only. **Always redact and exclude**:
- Local config and secret files (`config.local.toml`, `profiles/*.local.toml`, `secrets.toml`, `projects/*.toml`, `playbooks/**/*.local.md`);
- Native host runtime state (`roots/`, `auth.json`, `sessions/`, native logs);
- T3 provider settings, service environment files, private references, real instance IDs and recovery snapshots;
- API keys, OAuth tokens, private gateway URLs, proxy URLs containing credentials, and machine-local usernames or absolute paths.

## Shared settings

The [T3 Code Playbook](library/playbooks/orchestrators/t3-code.md) is read-only. Compare only selected non-sensitive fields and use sanitized excerpts when needed. Mark hidden values as unknown. Never ask for a full settings dump or suggest overwriting a credential to resolve a missing observation. The Skills provide instructions and never modify T3 settings, restart services or change active threads. No Pryce operation should delete native logins or session history.

## If a secret is accidentally exposed

1. **Revoke and rotate immediately** at the upstream model provider or gateway.
2. **Verify local permissions**: ensure `secrets.toml` is owned by your user with mode `0600` and private config directories are protected (`0700` on Unix).
3. **Purge Git history** if committed to a synced config or code repository before pushing or sharing.
