**English** | [Português](README.pt-BR.md)

# MultiAlt — Roblox Account Manager
![MultiAlt (Roblox Account Manager): every Roblox account in one list, with the account checks on the side](Images/screens/accounts.png)

<p align="center">
  <a href="https://multialt.net/get/readme/"><img src="Images/download-button.svg" alt="Download for Windows (.msi installer)" width="380"></a>
  &nbsp;
  <a href="https://github.com/luanmacea/MultiAlt/releases/latest/download/MultiAlt-Full-Setup.msi"><img src="Images/download-full-button.svg" alt="Download full version (Nexus and web server)" width="380"></a>
  <br>
  <sub>Windows 10/11 · <a href="https://multialt.net/">🌐 website</a> · <a href="https://www.youtube.com/@MultiAltApp">▶ YouTube</a> · <a href="https://www.instagram.com/multialt.app/">📷 Instagram</a> · <a href="https://www.tiktok.com/@multialt.app">🎵 TikTok</a> · <a href="https://discord.gg/NPvyWgKbfH">💬 Discord</a></sub>
</p>

[![Total Downloads](https://img.shields.io/endpoint?url=https://api.multialt.net/badge/downloads.json&label=Total%20Downloads&color=2ea043)](https://github.com/luanmacea/MultiAlt/releases) [![Latest Release Downloads](https://img.shields.io/github/downloads/luanmacea/MultiAlt/latest/total?label=Latest%20Release%20Downloads&color=1f6feb)](https://github.com/luanmacea/MultiAlt/releases/latest) [![Latest Release](https://img.shields.io/github/v/release/luanmacea/MultiAlt?include_prereleases&label=Latest%20Release&color=e36209)](https://github.com/luanmacea/MultiAlt/releases/latest) [![GitHub stars](https://img.shields.io/github/stars/luanmacea/MultiAlt?style=social)](https://github.com/luanmacea/MultiAlt/stargazers)

**⭐ Like MultiAlt? [Star the repo](https://github.com/luanmacea/MultiAlt)** (top right of this page). It's free and made by one person, and every star helps more people find it and keeps the updates coming.

**MultiAlt is a free, open-source Roblox account manager and multi-instance launcher for Windows.** Run many Roblox clients at once, send a group of accounts to the best-fitting server, keep them in game with AFK mode, Auto Rejoin and auto-reconnect, tile every window in a grid, and cap FPS, memory and CPU per client. An optional PRO pass adds the MultiAlt Live view, an overlay, Discord alerts, AFK recordings and Python automation. It is a maintained successor to the original Roblox Account Manager (RAM), not affiliated with or endorsed by its authors, and imports its account file.

*MultiAlt began as a fork of [Roblox Account Manager](https://github.com/ic3w0lf22/Roblox-Account-Manager), originally created by ic3w0lf22, and has since been rewritten. Not affiliated with or endorsed by its authors.*

Fast and lightweight: rewritten from scratch in **Rust + TypeScript** with [Tauri](https://tauri.app/). No .NET, no VC++ to install.

*MultiAlt was called **RAM — Roblox Account Manager** until v0.1.8: same app, same data, it updates itself to the new name.*

Coming from RAM? **Add → Bring in an old account file** brings your accounts over.

Found a bug or have an idea? Open an [issue](https://github.com/luanmacea/MultiAlt/issues) or talk to us on [Discord](https://discord.gg/NPvyWgKbfH).

# ⚠️ Warning
Never generate an "rbx-player link" because someone asked you to — anyone holding that link can join any game (or even Roblox Studio) as you, spend your Robux or get your account banned.

# Download
**[⬇ Download the installer (.msi)](https://github.com/luanmacea/MultiAlt/releases/latest/download/MultiAlt-Setup.msi)** — that's all most people need. It comes out 0/75 on VirusTotal, installs for your user only (**no administrator prompt**) and updates itself.

Only download from this repository. The `zz-…sig` files on the [releases page](https://github.com/luanmacea/MultiAlt/releases/latest) are for the auto-updater: you don't need them.

> Installed with the old `-setup.exe`? It is no longer published, so it won't update anymore. Uninstall it from Windows Settings → Apps and install the `.msi` once — your accounts and settings are kept.

# Features

Everything below is free, except the items marked **PRO** (an optional pass: [free vs PRO](https://multialt.net/compare/)). Full list on the [features page](https://multialt.net/features/).

## Play with many accounts at once

### Multi Roblox (multi-instance)
Run as many Roblox clients as you want at the same time.

### Batch launch (Multi Launch)
Launch a whole selection of accounts into the same game or server, one at a time. The next one can start as soon as the previous one is in the game, instead of waiting a fixed time.

### Server finder
Scans the game's servers and picks the best one for your group: *Best fit* (fullest server where everyone still fits), fullest, emptiest or random. Region filter and "no permission" check.

### Join any link, private servers included
Paste any link (game, private/VIP server, share link, invite, deep link) and everyone joins.

### Join friends and follow players
See each account's online friends and send the whole group to a friend's server. Follow a player by username.

### Favorite games and recent servers
Save games with several VIP links each; recent games and servers.

### Named windows
Each Roblox window is named after its account ("account - Roblox"), so you can tell them apart in the taskbar.

### Roblox website in the app
Browse roblox.com inside the app, signed in as the selected account.

## Keep accounts in the game

### AFK mode
Sends a key **or a mouse click** to each account's window every few minutes to keep each session active while you are away: no rejoin, no lost progress. Click point set once for all accounts or per account.

### Auto Rejoin
Keeps your alts inside a server: every N minutes each alt is closed and relaunched, while your main accounts stay open and are never restarted.

### Session panel
Launch queue (cancel anytime), open clients (focus, close), why an account dropped and a live console explaining every launch, rejoin and watcher action.

### Watcher
Flags a Roblox window that stops responding, and closes a client that lost connection, ran low on memory or changed title (beta detection).

### Keep the PC awake
The PC doesn't go to sleep while AFK mode, Auto Rejoin or auto reconnect are running.

### Auto reconnect when an account drops
Opens a dropped, kicked or crashed account again in the same game, private servers included.

### Restart clients that leak memory
Restarts a client whose memory keeps growing and puts it back in the same server.

### AFK recordings `PRO`

### Full session history and drop report `PRO`

## Performance and windows

### FPS cap and graphics profiles
FPS cap, graphics, window size, process priority and FastFlags: one profile for normal play and separate ones for Auto Rejoin mains and alts.

### Window grid (tiling)
Arrange every Roblox window in a grid across the monitors you choose, with the best window size for each monitor.

### Roblox version manager
Install Roblox builds side by side and choose the one to launch. Finds Bloxstrap, Fishstrap and Voidstrap installs.

### Pre-launch isolation
Clears Roblox's cache and logs before each launch, and can change this PC's MachineGuid and MAC address with a backup you can restore, so accounts stay separate (Windows, only when no client is open).

### One-click optimization
Easy setup checks your PC and applies a lighter setup to every client in one click, with one click to undo.

### Ready-made graphics profiles
Add a set of lighter graphics FastFlags in one click.

### Per-account settings
Give each account its own FPS, volume, graphics quality and screen mode.

### Memory and CPU limits
Set a memory ceiling and a CPU priority for each client, and a hard CPU cap for AFK alts.

### How many accounts your PC can run

### Background windows `PRO`

## Accounts

### Many ways to add accounts
Browser login, cookie, `user:pass`, `user:pass:cookie`, drag & drop a cookie, or import the old RAM `AccountData.json`.

### Import from Roblox Account Manager (RAM)
**Add → Bring in an old account file** brings your RAM accounts over.

### Encrypted storage
Accounts are always encrypted on disk: with your password, or with a device key if you don't set one. Optional "remember password".

### Groups and ordering
Drag & drop, groups, manual ordering that survives restarts, aliases up to 240 characters, descriptions, custom fields.

### Live status
See who is online, in game or in Studio, whose session expired and which accounts have been idle for 20+ days.

### Account utilities
Display name, privacy, change password/e-mail, PIN, sign out of other sessions, blocks, outfits, avatar JSON, Quick Login code.

### Account check
One click shows whether an account has a ban or warning, its session and its terms.

### Make Friends
Friend all your accounts with each other (mesh) or with one account (star), with a configurable delay.

### Free avatars
Build outfits from free official Roblox items and dress many accounts in them. Never spends Robux.

### Streamer mode
Hide usernames in the list to record or stream.

### Export your accounts
Save all your accounts to a file, protected by a password or not, and bring them back with Import.

### Backups (create and restore) `PRO`

### Sign-up autofill `PRO`

### Batch actions `PRO`

### Roblox groups `PRO`

## Automation

### JavaScript scripts
JavaScript automation inside the manager (sandboxed, with per-script permissions) using the `ram.*` API.

### Local Web API / Nexus
Local HTTP API and a WebSocket server for external tools and `Nexus.lua` (in the full installer only).

### Python automation `PRO`

## Streaming and alerts

### MultiAlt Live: live view of every window `PRO`

### Overlay `PRO`

### Discord alerts `PRO`

## App

### Themes
Built-in theme editor: colors, button style and fonts, with exportable presets.

### 20 languages
English, Portuguese, Spanish, German, French, Russian, Turkish, Indonesian, Arabic, Chinese, Japanese, Korean and more.

### Auto-update
Checks for new versions and updates itself.

### Safe video mode
If the window ever opens blank, the app recovers by itself (or hold **Shift** while opening).

### Gradient finish `PRO`

# FAQ

**Is the download safe?**
Every release is verified on VirusTotal. The code is public (Rust + Tauri) — you can audit it and build it yourself. Only download from the official GitHub releases.

**How do I turn on Multi Roblox?**
Settings → `General` → `Multi Roblox` (with Roblox closed).

**Why is Multi Roblox off by default?**
Roblox may treat several clients at once differently from normal play, so it stays off until you turn it on.

**Can I get banned for using this?**
It doesn't break Roblox's Terms of Service, but some games forbid alts — check the game's rules first.

**How do I back up my accounts?**
Free: Settings → `Backups` → `Export accounts` saves your accounts to a file, with a password or without (without one, **anyone with the file can log in to them**), and **Add → Bring in an old account file** brings them back. Creating and restoring full backups is **PRO**. That zip includes `AccountData.key` — the backup can't be restored without it — so **if you have no password in the app, anyone with the zip can open your accounts**. If you keep backups in the cloud, set a password first (Settings → `Privacy & security` → `Change Encryption Method` → `Open` → `Pass Lock`).

**The app opened with a blank (or black) window. What now?**
The UI is drawn by Microsoft Edge WebView2 Runtime, so reinstalling the app doesn't help. The app tries to recover: if the UI doesn't show up in 25 s it reopens with video acceleration off. To force that mode, **hold Shift** while the app opens (or add `--safe-mode` to the shortcut's *Target*). If it's still blank, repair **Microsoft Edge WebView2 Runtime** in Windows Settings → Apps → Installed apps → Modify → Repair, restart Windows and update your graphics driver.

**How do I leave safe video mode?**
A yellow bar at the top of the app has a **Back to normal mode** button. If it doesn't show up, delete the `webview.safemode` file next to `RAMSettings.ini` (by default in `%LOCALAPPDATA%\Roblox Account Manager`) and open the app again.

**Does it work on Mac?**
Not yet — macOS support is partial.

# Roadmap
MultiAlt is actively maintained. What is planned next:

- **FAQ inside the app** — quick answers without leaving MultiAlt.
- **Your ideas** — suggestions with the most votes in [Discussions › Ideas](https://github.com/luanmacea/MultiAlt/discussions/categories/ideas) are the next candidates.

What MultiAlt will **not** do: anything that breaks Roblox's rules, or spend Robux for you.

# Community
- **Chat, help and ideas:** join the [Discord server](https://discord.gg/NPvyWgKbfH).
- **Questions and ideas:** [Discussions](https://github.com/luanmacea/MultiAlt/discussions).
- **Found a bug?** Use **Send feedback** in the app, or open an [issue](https://github.com/luanmacea/MultiAlt/issues/new/choose).
- **Security problem?** Report it privately — see the [security policy](SECURITY.md).

# Development

```bash
bun install              # frontend dependencies
bun run tauri dev        # run the app in dev mode (hot reload)
bun run tauri build      # production build (installer)
bun run check            # typecheck + all tests (vitest + cargo test)
```

The first `tauri dev`/`tauri build` compiles every Rust crate from scratch and can take a few minutes; later builds are incremental. How to contribute: [CONTRIBUTING.md](CONTRIBUTING.md).

# Preview
Screenshots of the app with test accounts. Click one to see it full size.

<table>
  <tr><td width="50%"><a href="Images/screens/accounts.png"><img src="Images/screens/accounts.png" alt="MultiAlt (Roblox Account Manager): Accounts"></a><br><sub><b>Accounts</b></sub></td><td width="50%"><a href="Images/screens/choose-game.png"><img src="Images/screens/choose-game.png" alt="MultiAlt (Roblox Account Manager): Choose game"></a><br><sub><b>Choose game</b></sub></td></tr>
  <tr><td width="50%"><a href="Images/screens/servers.png"><img src="Images/screens/servers.png" alt="MultiAlt (Roblox Account Manager): Servers"></a><br><sub><b>Servers</b></sub></td><td width="50%"><a href="Images/screens/session.png"><img src="Images/screens/session.png" alt="MultiAlt (Roblox Account Manager): Session"></a><br><sub><b>Session</b></sub></td></tr>
  <tr><td width="50%"><a href="Images/screens/afk-clicks.png"><img src="Images/screens/afk-clicks.png" alt="MultiAlt (Roblox Account Manager): AFK clicks"></a><br><sub><b>AFK clicks</b></sub></td><td width="50%"><a href="Images/screens/auto-rejoin.png"><img src="Images/screens/auto-rejoin.png" alt="MultiAlt (Roblox Account Manager): Auto Rejoin"></a><br><sub><b>Auto Rejoin</b></sub></td></tr>
  <tr><td width="50%"><a href="Images/screens/windows.png"><img src="Images/screens/windows.png" alt="MultiAlt (Roblox Account Manager): Windows"></a><br><sub><b>Windows</b></sub></td><td width="50%"><a href="Images/screens/live.png"><img src="Images/screens/live.png" alt="MultiAlt (Roblox Account Manager): MultiAlt Live"></a><br><sub><b>MultiAlt Live</b></sub></td></tr>
  <tr><td width="50%"><a href="Images/screens/overlay.png"><img src="Images/screens/overlay.png" alt="MultiAlt (Roblox Account Manager): Overlay"></a><br><sub><b>Overlay</b></sub></td><td width="50%"><a href="Images/screens/discord.png"><img src="Images/screens/discord.png" alt="MultiAlt (Roblox Account Manager): Discord alerts"></a><br><sub><b>Discord alerts</b></sub></td></tr>
  <tr><td width="50%"><a href="Images/screens/scripts.png"><img src="Images/screens/scripts.png" alt="MultiAlt (Roblox Account Manager): Scripts"></a><br><sub><b>Scripts</b></sub></td><td width="50%"><a href="Images/screens/groups.png"><img src="Images/screens/groups.png" alt="MultiAlt (Roblox Account Manager): Groups"></a><br><sub><b>Groups</b></sub></td></tr>
  <tr><td width="50%"><a href="Images/screens/avatars.png"><img src="Images/screens/avatars.png" alt="MultiAlt (Roblox Account Manager): Avatars"></a><br><sub><b>Avatars</b></sub></td><td width="50%"><a href="Images/screens/theme.png"><img src="Images/screens/theme.png" alt="MultiAlt (Roblox Account Manager): Theme"></a><br><sub><b>Theme</b></sub></td></tr>
  <tr><td width="50%"><a href="Images/screens/settings.png"><img src="Images/screens/settings.png" alt="MultiAlt (Roblox Account Manager): Settings"></a><br><sub><b>Settings</b></sub></td><td width="50%"></td></tr>
</table>
