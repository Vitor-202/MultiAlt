# Security Policy

## Supported versions

Only the latest release gets fixes. The app updates itself; you can also download it again from the [latest release](https://github.com/luanmacea/MultiAlt/releases/latest).

## Reporting a vulnerability

Please **do not** open a public issue for security problems.

Report it privately through GitHub: on the repository's **Security** tab, choose **Report a vulnerability** ([direct link](https://github.com/luanmacea/MultiAlt/security/advisories/new)). Include what you found, how to reproduce it and which version you used. Never include real cookies or passwords — a description of where a secret leaks is enough.

You will get an answer as soon as possible, and you will be credited in the fix's release notes unless you prefer not to be.

## What MultiAlt does with your data

- Your accounts are stored only on your computer, encrypted (`AccountData.json`, in `%LOCALAPPDATA%\Roblox Account Manager`).
- The app sends no analytics. It reads short announcements from `api.multialt.net` (a plain request that carries nothing about you or your PC; turn it off in Settings › App › Show announcements), and the PRO edition also talks to `api.multialt.net` for its license and updates. Beyond that, the app talks to Roblox, to this GitHub repository (update checks and release notes), and to a few public services only when you use the feature that needs them: the list of Roblox versions in Settings › Versions (from Roblox), the server region lookup (ipwho.is) and the browser used for signing in (Google's Chrome for Testing). Your cookies and passwords go only to Roblox.
- The optional local web server is off by default.

## Downloading safely

Download MultiAlt only from this repository's [Releases](https://github.com/luanmacea/MultiAlt/releases) or from the official site linked in the README. Copies from other places may be modified.
