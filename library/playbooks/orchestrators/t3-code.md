# T3 Code provider settings

Use `env-audit` for read-only checks and `configure-env` for guidance. This Playbook only advises. Never write provider or service settings, restart a service or change an active thread.

Check the machine running the provider, including the selected distribution on WSL2. Use the [provider setup guide](https://github.com/pingdotgg/t3code/blob/main/docs/user/install.md) and [Pi settings](https://github.com/pingdotgg/t3code/blob/main/docs/user/providers-pi.md) as references. If the available UI or version does not expose a field, report `UNKNOWN`.

## targets

No instances are selected by default. Use the user's explicit selection or the local companion's server, provider instance IDs, shared non-sensitive keys and individual exceptions. Keep unrelated instances out of the inspection.

## command

Check the selected environment and instance under **Settings → Providers**. For Pi managed by Pryce, compare **Command** with the absolute launcher path on the server running Pi. In WSL2 this means the selected distribution. Preserve the final launcher name such as `pi-work`. A path ending in `pryce` bypasses Profile selection. Leave T3's mode, session and transport arguments alone.

## environment

Compare the specified provider variables with the declared shared values and per-instance exceptions. For managed Profiles check for overrides that duplicate or conflict with the launcher's policy. A variable supplied by the launcher need not appear in the instance. For other providers, a Pryce `[env]` value is only a reference for comparison. Do not assume T3 inherited it.

Compare upper/lowercase HTTP, HTTPS, ALL and NO proxy names where selected, including conflicting spellings and any requested Node proxy flag. Report conflicting visible declarations as `DIFF`. Keep dynamic proxy selection on the launcher. Avoid copying a probe result as a fixed endpoint. Never inspect secret stores, expose credentials, or treat a hidden value as missing.

## guidance

List common corrections once and name the affected instances. Include only relevant exceptions. For a wrong launcher, direct the user to **Command**. For a fixed instance override, point to its environment variables. Only discuss the background service's `service.env` when the user intends service-wide defaults. Explain the wider scope and restart requirement without performing it.

## recheck

Use a read-only settings view or a sanitized excerpt. A provider catalog alone cannot establish Command or environment values. Mark inaccessible fields `UNKNOWN` and identify what the user can inspect. After the user changes settings, compare the same keys again. Report saved configuration separately from model discovery and behavior in a fresh thread.
