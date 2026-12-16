//! The browser commands: Browser Login, opening an account in the browser,
//! signing in with username and password, signing in again, and the page
//! window used to join groups and follow users through the website.
//!
//! Rules every flow here keeps:
//!
//! * the debug port exists only while the app needs it, and only on the
//!   loopback; the window the person uses for an account opens without it;
//! * a cookie or a password never goes to a log or an error message;
//! * credentials and selectors enter page scripts only as JSON literals;
//! * the profile is anonymous by default (wiped when the window closes);
//! * a typed password is kept only with proof it belongs to the account of
//!   the cookie (CLAUDE.md, "Senha guardada nunca se perde").

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::Serialize;
use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, Manager, State};

use super::cdp::{persistent_cookie_expiry, spawn_chrome, CdpClient, BROWSER_DID_NOT_OPEN, READ_LOGIN_USER_SCRIPT};
use super::download::{ensure_chromium, is_installed, reinstall_chromium, resolve_browser_binary, with_download_hint};
use super::manager::{ChromiumManager, LOGIN_KEY};
use crate::api::auth::{is_moderated_account_error, validate_cookie};
use crate::data::{
    accounts::{Account, AccountStore},
    settings::SettingsStore,
};

pub(super) const ROBLOX_LOGIN_URL: &str = "https://www.roblox.com/login";
const ROBLOX_HOME_URL: &str = "https://www.roblox.com/home";
const ROBLOX_COMMUNITIES_URL: &str = "https://www.roblox.com/communities";
const ROBLOX_NOT_APPROVED_URL: &str = "https://www.roblox.com/not-approved";
const ROBLOX_APPEALS_URL: &str = "https://www.roblox.com/report-appeals";

/// The "Join Community" button of a group page.
const GROUP_JOIN_BUTTON_SELECTOR: &str = ".actions-btn-container .actions-btn";

/// The last value of the login form's password field.
const READ_LOGIN_PASSWORD_SCRIPT: &str =
    "(function () { var field = document.querySelector('#login-password'); return field ? field.value : null; })()";

/// Cadence and length of the wait for a sign-in (480 × 500 ms = 4 min).
const LOGIN_POLL: Duration = Duration::from_millis(500);
const LOGIN_POLL_TICKS: u32 = 480;
/// Reading who signed in, after the cookie appears: tries and pause.
const LOGIN_USER_READS: u32 = 8;
const LOGIN_USER_READ_PAUSE: Duration = Duration::from_millis(250);
/// Looks for the username field before filling the form.
const LOGIN_FORM_LOOKS: u32 = 40;
/// The sign-in ended because its window closed (by the person, or the Cancel of
/// the queue). The screen reads this text (`reloginWindowClosed` in
/// src/utils/actionReport.ts) to stop the queue.
const LOGIN_WINDOW_CLOSED: &str = "Login window was closed before sign-in completed";
/// Looks for the group join button (~20 s at 300 ms).
const JOIN_BUTTON_LOOKS: u32 = 66;
/// How long a window gets to close by itself before it is killed.
const GRACEFUL_CLOSE: Duration = Duration::from_secs(10);
/// Cadence of the anonymous-profile watcher, and its pause before wiping.
const PRIVATE_WATCH_EVERY: Duration = Duration::from_secs(2);
const PRIVATE_WIPE_DELAY: Duration = Duration::from_secs(1);

// ------------------------------------------------------------ settings

/// `Login.ManualBinaryPath`: the browser the person picked ("" = none).
pub(super) fn manual_binary_path(settings: &SettingsStore) -> String {
    settings.get_string("Login", "ManualBinaryPath")
}

/// `Login.PersistentProfile`: keep the browser data between uses. Off by
/// default: the profile is wiped when its window closes.
pub(crate) fn keeps_browser_data(settings: &SettingsStore) -> bool {
    settings.get_bool("Login", "PersistentProfile")
}

fn stealth_mode(settings: &SettingsStore) -> bool {
    settings.get_bool("Login", "StealthMode")
}

// ------------------------------------------------------------ pure rules

/// The token out of whatever was pasted: `.ROBLOSECURITY=` prefix, cookie
/// attributes after `;`, surrounding spaces and quotes all go.
pub(crate) fn normalize_security_token(raw: &str) -> String {
    let trimmed = raw.trim();
    let value = trimmed.strip_prefix(".ROBLOSECURITY=").unwrap_or(trimmed);
    let value = value.split(';').next().unwrap_or_default().trim();
    value.trim_matches('"').trim().to_string()
}

/// First page of an account window: a group by numeric id, else home. The UI
/// never chooses a URL for a signed-in window.
fn account_browser_start_url(group_id: Option<i64>) -> String {
    match group_id {
        Some(id) if id > 0 => format!("{ROBLOX_COMMUNITIES_URL}/{id}"),
        _ => ROBLOX_HOME_URL.to_string(),
    }
}

/// First page of the login window: blank when a script or a cookie has to be
/// dealt with before Roblox loads.
fn login_start_url(persistent: bool, stealth: bool) -> &'static str {
    if persistent || stealth {
        "about:blank"
    } else {
        ROBLOX_LOGIN_URL
    }
}

/// The typed password, only when the login response's account exists and is
/// the account of the cookie.
fn browser_login_password(typed: Option<String>, login_user_id: Option<i64>, cookie_user_id: i64) -> Option<String> {
    let proven = login_user_id == Some(cookie_user_id);
    typed.filter(|password| proven && !password.is_empty())
}

/// The password `import_userpass` stores (D7). The one in the field when the
/// sign-in finished wins over the one received (rule 4), but only when the
/// login response says the account that signed in is the account of the
/// cookie (rule 3). Without that proof nothing may be saved.
fn import_password(
    typed_in_field: Option<String>,
    received: &str,
    login_user_id: Option<i64>,
    cookie_user_id: i64,
    cookie_name: &str,
) -> Result<String, String> {
    match login_user_id {
        Some(id) if id == cookie_user_id => Ok(typed_in_field
            .filter(|password| !password.is_empty())
            .unwrap_or_else(|| received.to_string())),
        Some(_) => Err(format!(
            "The browser ended up signed in to {cookie_name}, not to the account the password was typed for. \
             Nothing was saved — try again and sign in with the username and password you entered."
        )),
        None => Err("Could not confirm which account the password belongs to, so nothing was saved. \
             Try again and finish the sign-in with the username and password in the browser window."
            .to_string()),
    }
}

/// "Sign in again" has to land in the account it was asked for.
fn relogin_identity_check(expected_id: i64, expected_name: &str, got_id: i64, got_name: &str) -> Result<(), String> {
    if got_id == expected_id {
        return Ok(());
    }
    Err(format!(
        "You signed in as {got_name}, not {expected_name}. Nothing was changed — sign in to {expected_name} instead."
    ))
}

/// One look of the anonymous-profile watcher.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PrivateWatch {
    /// Its window is still open.
    Wait,
    /// Its window is gone: wipe the profile.
    Wipe,
    /// Another window took the profile over: leave it alone.
    Stop,
}

fn private_watch_step(tracked_pid: Option<u32>, watched_pid: u32, alive: bool) -> PrivateWatch {
    match tracked_pid {
        Some(pid) if pid != watched_pid => PrivateWatch::Stop,
        Some(_) if alive => PrivateWatch::Wait,
        _ => PrivateWatch::Wipe,
    }
}

/// Clicks the group's join button; `true` when it was there.
fn group_join_click_script() -> String {
    let selector = serde_json::to_string(GROUP_JOIN_BUTTON_SELECTOR).unwrap_or_default();
    format!(
        "(function () {{ var button = document.querySelector({selector}); if (!button) {{ return false; }} button.click(); return true; }})()"
    )
}

/// What the Browser Login watcher does after one look at the window (D8).
#[derive(Debug, Clone, PartialEq, Eq)]
enum LoginWatch {
    /// The person closed the window: stop quietly.
    Closed,
    /// The session cookie appeared.
    Captured(String),
    /// Nothing yet; look again.
    Waiting,
    /// Out of time: close everything and tell the UI.
    GaveUp,
}

fn login_watch_step(tick: u32, window_alive: bool, cookie: Option<String>) -> LoginWatch {
    if !window_alive {
        return LoginWatch::Closed;
    }
    if let Some(cookie) = cookie.filter(|c| !c.is_empty()) {
        return LoginWatch::Captured(cookie);
    }
    if tick + 1 >= LOGIN_POLL_TICKS {
        LoginWatch::GaveUp
    } else {
        LoginWatch::Waiting
    }
}

/// The end of a Browser Login that timed out (D8): the window and its debug
/// port go away, nothing captured is kept, and an anonymous profile is wiped.
/// The caller then emits `browser-login-detected`, and the UI's usual
/// "no cookie found" path tells the person.
fn end_timed_out_login(manager: &ChromiumManager, private_profile: Option<&Path>) {
    manager.close_login_session();
    if let Some(profile) = private_profile {
        let _ = wipe_profile_dir(profile);
    }
}

// ------------------------------------------------------------ profiles on disk

/// Deletes a browser profile; one that does not exist is already gone.
pub(super) fn wipe_profile_dir(profile: &Path) -> Result<(), String> {
    match std::fs::remove_dir_all(profile) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("Could not clear login profile at {}: {e}", profile.display())),
    }
}

/// Deletes every profile folder under `root` (loose files stay). Run when the
/// app opens with anonymous profiles: leftovers from a persistent period or
/// from a window closed while the app was off.
pub(crate) fn wipe_private_profiles(root: &Path) {
    let Ok(entries) = std::fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        if entry.file_type().map(|kind| kind.is_dir()).unwrap_or(false) {
            std::fs::remove_dir_all(entry.path()).ok();
        }
    }
}

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

fn now_secs() -> f64 {
    now_ms() as f64 / 1000.0
}

/// Waits up to `limit` for the tracked window `key` (with pid `pid`) to exit.
async fn wait_for_exit(manager: &ChromiumManager, key: i64, pid: u32, limit: Duration) {
    let step = Duration::from_millis(200);
    let mut waited = Duration::ZERO;
    while waited < limit && manager.pid_of(key) == Some(pid) && manager.is_alive(key) {
        tokio::time::sleep(step).await;
        waited += step;
    }
}

/// Plants the account's session in the browser, for `.roblox.com` and
/// `www.roblox.com`, valid one year.
async fn plant_session(cdp: &mut CdpClient, token: &str) -> Result<(), String> {
    let expires = persistent_cookie_expiry(now_secs());
    for domain in [".roblox.com", "www.roblox.com"] {
        cdp.set_roblosecurity(token, domain, Some(expires)).await?;
    }
    Ok(())
}

/// Sets the window of the page to `state` (`minimized`, `normal`).
pub(super) async fn set_window_state(cdp: &mut CdpClient, state: &str) {
    if let Ok(window) = cdp.send("Browser.getWindowForTarget", json!({})).await {
        if let Some(id) = window.get("windowId").and_then(Value::as_i64) {
            let _ = cdp
                .send("Browser.setWindowBounds", json!({ "windowId": id, "bounds": { "windowState": state } }))
                .await;
        }
    }
}

/// Who signed in, per the login hook (a few tries: the response may still be
/// arriving when the cookie shows up).
async fn read_login_user(cdp: &mut CdpClient, since_ms: i64) -> Option<(i64, String)> {
    for read in 0..LOGIN_USER_READS {
        if read > 0 {
            tokio::time::sleep(LOGIN_USER_READ_PAUSE).await;
        }
        if let Ok(stored) = cdp.eval(READ_LOGIN_USER_SCRIPT).await {
            if let Some(user) = super::cdp::parse_login_user(&stored, since_ms) {
                return Some(user);
            }
        }
    }
    None
}

/// What is in the password field right now, if anything.
async fn read_password_field(cdp: &mut CdpClient) -> Option<String> {
    match cdp.eval(READ_LOGIN_PASSWORD_SCRIPT).await {
        Ok(Value::String(value)) if !value.is_empty() => Some(value),
        _ => None,
    }
}

/// Gets the login window ready: stealth script, no stale session in a
/// persistent profile, then the login page (when it did not start there).
async fn setup_login_session(cdp: &mut CdpClient, persistent: bool, stealth: bool) -> Result<(), String> {
    if stealth {
        let _ = cdp.inject_stealth().await;
    }
    if persistent {
        // The cookie left by the last login would look like a new sign-in.
        cdp.delete_roblosecurity(".roblox.com").await?;
        cdp.delete_roblosecurity("www.roblox.com").await?;
    }
    if persistent || stealth {
        cdp.navigate(ROBLOX_LOGIN_URL).await?;
    }
    Ok(())
}

/// `error`, plus the profile cleanup's own error when that failed too.
fn with_cleanup_error(error: String, cleanup: Result<(), String>) -> String {
    match cleanup {
        Ok(()) => error,
        Err(cleanup_error) => format!("{error}; {cleanup_error}"),
    }
}

// ------------------------------------------------------------ account window

/// A Roblox page open in an account's browser, minimized, with the debug port
/// kept for the whole visit: joining a group, following a user.
pub(crate) struct AccountPageBrowser {
    app: AppHandle,
    user_id: i64,
    pid: u32,
    cdp: CdpClient,
    profile: PathBuf,
    private: bool,
}

impl AccountPageBrowser {
    /// The account's window, minimized, on a group page.
    pub(crate) async fn open(app: &AppHandle, user_id: i64, raw_token: &str, group_id: i64) -> Result<Self, String> {
        Self::open_at(app, user_id, raw_token, &account_browser_start_url(Some(group_id))).await
    }

    async fn open_at(app: &AppHandle, user_id: i64, raw_token: &str, url: &str) -> Result<Self, String> {
        let token = normalize_security_token(raw_token);
        if token.is_empty() {
            return Err("Account has no .ROBLOSECURITY token".to_string());
        }
        let settings = app.state::<SettingsStore>();
        let manager = app.state::<ChromiumManager>();
        let (binary, _) = resolve_browser_binary(app, Some(&manual_binary_path(&settings))).await?;
        let private = !keeps_browser_data(&settings);
        let stealth = stealth_mode(&settings);

        manager.kill(user_id);
        let profile = ChromiumManager::account_profile(app, user_id)?;
        if private {
            wipe_profile_dir(&profile)?;
        }
        let (process, port) = spawn_chrome(&binary, &profile, "about:blank", true, stealth).await?;
        let pid = process.id();
        manager.track(user_id, process);
        let Some(port) = port else {
            manager.kill(user_id);
            return Err(BROWSER_DID_NOT_OPEN.to_string());
        };
        let mut cdp = match CdpClient::connect(port).await {
            Ok(cdp) => cdp,
            Err(e) => {
                manager.kill(user_id);
                return Err(e);
            }
        };
        set_window_state(&mut cdp, "minimized").await;
        if stealth {
            let _ = cdp.inject_stealth().await;
        }
        let ready = async {
            plant_session(&mut cdp, &token).await?;
            cdp.navigate(url).await
        }
        .await;
        if let Err(e) = ready {
            manager.kill(user_id);
            return Err(e);
        }
        Ok(Self { app: app.clone(), user_id, pid, cdp, profile, private })
    }

    /// Clicks "Join Community" once it shows up; `Ok(false)` if it never did.
    pub(crate) async fn click_join(&mut self) -> Result<bool, String> {
        if !self.cdp.wait_for_selector(GROUP_JOIN_BUTTON_SELECTOR, JOIN_BUTTON_LOOKS).await {
            return Ok(false);
        }
        Ok(self.cdp.eval(&group_join_click_script()).await? == Value::Bool(true))
    }

    /// Brings the window up for the person (Roblox asked for something).
    pub(crate) async fn show(&mut self) {
        set_window_state(&mut self.cdp, "normal").await;
        let _ = self.cdp.send("Page.bringToFront", json!({})).await;
    }

    /// The window is gone (closed by the person, or replaced).
    pub(crate) fn is_closed(&mut self) -> bool {
        let manager = self.app.state::<ChromiumManager>();
        manager.pid_of(self.user_id) != Some(self.pid) || !manager.is_alive(self.user_id)
    }

    pub(crate) async fn close(mut self) {
        let _ = self.cdp.close_browser().await;
        let manager = self.app.state::<ChromiumManager>();
        wait_for_exit(&manager, self.user_id, self.pid, GRACEFUL_CLOSE).await;
        if manager.pid_of(self.user_id) == Some(self.pid) {
            manager.kill(self.user_id);
        }
        if self.private {
            tokio::time::sleep(Duration::from_millis(500)).await;
            let _ = wipe_profile_dir(&self.profile);
        }
    }
}

// ------------------------------------------------------------ commands

#[derive(Serialize)]
pub struct ImportedAccount {
    pub user_id: i64,
    pub name: String,
    pub moderated: bool,
}

#[tauri::command]
pub fn is_browser_ready(app: AppHandle) -> bool {
    is_installed(&app)
}

/// Downloads MultiAlt's browser (`force`: throw the current copy away first).
/// Never the custom path nor the PC's browser: this is the button that fixes
/// the download.
#[tauri::command]
pub async fn ensure_browser(handle: AppHandle, force: Option<bool>) -> Result<(), String> {
    // `force` joga a cópia atual fora antes de baixar
    let installed = match force {
        Some(true) => reinstall_chromium(&handle).await,
        _ => ensure_chromium(&handle).await,
    };
    installed.map(|_| ()).map_err(with_download_hint)
}

/// Opens the account signed in, in its own browser window.
///
/// Planting the cookie needs the debug port, and the window the person uses
/// must not have one. So: a first window with the port plants the cookie
/// (valid one year, so it is written to the profile) and closes; then the
/// real window opens on the same profile without the port.
#[tauri::command]
pub async fn open_account_browser(
    app: AppHandle,
    accounts: State<'_, AccountStore>,
    settings: State<'_, SettingsStore>,
    chromium: State<'_, ChromiumManager>,
    user_id: i64,
    group_id: Option<i64>,
    appeals: Option<bool>,
    restriction: Option<bool>,
) -> Result<(), String> {
    let account = accounts
        .get_all()?
        .into_iter()
        .find(|a| a.user_id == user_id)
        .ok_or_else(|| "Account not found".to_string())?;
    let token = normalize_security_token(&account.security_token);
    if token.is_empty() {
        return Err("Account has no .ROBLOSECURITY token".to_string());
    }
    let (binary, _) = resolve_browser_binary(&app, Some(&manual_binary_path(&settings))).await?;
    let private = !keeps_browser_data(&settings);
    let stealth = stealth_mode(&settings);

    chromium.kill(user_id);
    let profile = ChromiumManager::account_profile(&app, user_id)?;
    if private {
        wipe_profile_dir(&profile)?;
    }

    // Window 1: debug port on, plant the session, close.
    let (mut planter, port) = spawn_chrome(&binary, &profile, "about:blank", true, stealth).await?;
    let stop_planter = |mut process: std::process::Child| {
        let _ = process.kill();
        let _ = process.wait();
    };
    let Some(port) = port else {
        stop_planter(planter);
        return Err("Could not attach to the browser".to_string());
    };
    let mut cdp = match CdpClient::connect(port).await {
        Ok(cdp) => cdp,
        Err(e) => {
            stop_planter(planter);
            return Err(e);
        }
    };
    if stealth {
        let _ = cdp.inject_stealth().await;
    }
    if let Err(e) = plant_session(&mut cdp, &token).await {
        stop_planter(planter);
        return Err(e);
    }
    let _ = cdp.close_browser().await;
    drop(cdp);
    let mut waited = Duration::ZERO;
    while waited < GRACEFUL_CLOSE && matches!(planter.try_wait(), Ok(None)) {
        tokio::time::sleep(Duration::from_millis(200)).await;
        waited += Duration::from_millis(200);
    }
    stop_planter(planter);

    // Window 2: the one the person uses, without a debug port.
    let start_url = if restriction.unwrap_or(false) {
        ROBLOX_NOT_APPROVED_URL.to_string()
    } else if appeals.unwrap_or(false) {
        // "See violations" do relatório da conta (grátis desde 03/12/2026).
        ROBLOX_APPEALS_URL.to_string()
    } else {
        account_browser_start_url(group_id)
    };
    let (window, _) = spawn_chrome(&binary, &profile, &start_url, false, stealth).await?;
    let pid = window.id();
    chromium.track(user_id, window);
    if private {
        watch_private_window(app.clone(), user_id, pid, profile);
    }
    Ok(())
}

/// Wipes an anonymous profile once its window closes (checked every 2 s).
fn watch_private_window(app: AppHandle, user_id: i64, pid: u32, profile: PathBuf) {
    tauri::async_runtime::spawn(async move {
        loop {
            tokio::time::sleep(PRIVATE_WATCH_EVERY).await;
            let manager = app.state::<ChromiumManager>();
            match private_watch_step(manager.pid_of(user_id), pid, manager.is_alive(user_id)) {
                PrivateWatch::Wait => continue,
                PrivateWatch::Stop => return,
                PrivateWatch::Wipe => {
                    tokio::time::sleep(PRIVATE_WIPE_DELAY).await;
                    let _ = wipe_profile_dir(&profile);
                    return;
                }
            }
        }
    });
}

/// Browser Login: opens the login window and returns at once. A background
/// task watches for the session cookie and emits `browser-login-detected`.
#[tauri::command]
pub async fn open_login_browser(
    app: AppHandle,
    settings: State<'_, SettingsStore>,
    chromium: State<'_, ChromiumManager>,
) -> Result<(), String> {
    let (binary, _) = resolve_browser_binary(&app, Some(&manual_binary_path(&settings))).await?;
    chromium.close_login_session();
    let persistent = keeps_browser_data(&settings);
    let stealth = stealth_mode(&settings);
    let profile = ChromiumManager::login_profile(&app)?;
    if !persistent {
        wipe_profile_dir(&profile)?;
    }
    let private_profile = (!persistent).then(|| profile.clone());
    let fail = |error: String| {
        chromium.close_login_session();
        let cleanup = private_profile.as_deref().map(wipe_profile_dir).unwrap_or(Ok(()));
        with_cleanup_error(error, cleanup)
    };

    let (window, port) = spawn_chrome(&binary, &profile, login_start_url(persistent, stealth), true, stealth).await?;
    chromium.track(LOGIN_KEY, window);
    let Some(port) = port else {
        return Err(fail(BROWSER_DID_NOT_OPEN.to_string()));
    };
    let mut cdp = match CdpClient::connect(port).await {
        Ok(cdp) => cdp,
        Err(e) => return Err(fail(e)),
    };
    let since = now_ms() - 1000;
    let _ = cdp.watch_login_response().await;
    if let Err(e) = setup_login_session(&mut cdp, persistent, stealth).await {
        return Err(fail(e));
    }

    let task_app = app.clone();
    tauri::async_runtime::spawn(async move {
        watch_browser_login(task_app, cdp, since, private_profile).await;
    });
    Ok(())
}

/// The background half of the Browser Login.
async fn watch_browser_login(app: AppHandle, mut cdp: CdpClient, since_ms: i64, private_profile: Option<PathBuf>) {
    let manager = app.state::<ChromiumManager>();
    let mut typed_password: Option<String> = None;
    let mut tick = 0u32;
    loop {
        let alive = manager.is_alive(LOGIN_KEY);
        let cookie = if alive { cdp.get_roblosecurity().await.ok().flatten() } else { None };
        match login_watch_step(tick, alive, cookie) {
            LoginWatch::Closed => return,
            LoginWatch::Captured(cookie) => {
                let login_user = read_login_user(&mut cdp, since_ms).await;
                manager.set_login_cookie(Some(cookie.clone()));
                // The debug port must not live alongside a signed-in session.
                let _ = cdp.close_browser().await;
                manager.close_login_window();
                if let Some(profile) = private_profile.as_deref() {
                    let _ = wipe_profile_dir(profile);
                }
                if typed_password.is_some() {
                    if let Ok(info) = validate_cookie(&cookie).await {
                        let proven = browser_login_password(typed_password, login_user.map(|(id, _)| id), info.user_id);
                        manager.set_login_password(proven);
                    }
                }
                let _ = app.emit("browser-login-detected", ());
                return;
            }
            LoginWatch::GaveUp => {
                let _ = cdp.close_browser().await;
                end_timed_out_login(&manager, private_profile.as_deref());
                let _ = app.emit("browser-login-detected", ());
                return;
            }
            LoginWatch::Waiting => {}
        }
        if let Some(value) = read_password_field(&mut cdp).await {
            typed_password = Some(value);
        }
        tokio::time::sleep(LOGIN_POLL).await;
        tick += 1;
    }
}

#[tauri::command]
pub fn extract_browser_cookie(chromium: State<'_, ChromiumManager>) -> Result<String, String> {
    chromium
        .login_cookie()
        .filter(|cookie| !cookie.is_empty())
        .ok_or_else(|| "No .ROBLOSECURITY cookie found. Make sure you completed the login.".to_string())
}

#[tauri::command]
pub fn extract_browser_login_password(chromium: State<'_, ChromiumManager>) -> Option<String> {
    chromium.take_login_password()
}

#[tauri::command]
pub fn close_login_browser(
    app: AppHandle,
    settings: State<'_, SettingsStore>,
    chromium: State<'_, ChromiumManager>,
) -> Result<(), String> {
    // Counted as a cancel: a sign-in whose window is still opening stops too.
    chromium.cancel_login();
    if !keeps_browser_data(&settings) {
        wipe_profile_dir(&ChromiumManager::login_profile(&app)?)?;
    }
    Ok(())
}

/// What a sign-in in the browser produced.
struct BrowserSignIn {
    cookie: String,
    /// Last non-empty value seen in the password field.
    typed_password: Option<String>,
    /// Who the login response says signed in.
    login_user: Option<(i64, String)>,
}

/// Opens the login window (filling the form when `credentials` are given) and
/// waits here for the session. The window is always closed at the end.
async fn sign_in_in_browser(
    app: &AppHandle,
    manager: &ChromiumManager,
    settings: &SettingsStore,
    credentials: Option<(&str, &str)>,
    press_sign_in: bool,
) -> Result<BrowserSignIn, String> {
    // Before any wait: a Cancel from here on stops this sign-in, even while its
    // window is still opening (auditoria N1, 03/12/2026).
    let cancel_mark = manager.login_cancel_mark();
    let (binary, _) = resolve_browser_binary(app, Some(&manual_binary_path(settings))).await?;
    if manager.login_cancelled_since(cancel_mark) {
        return Err(LOGIN_WINDOW_CLOSED.to_string());
    }
    manager.close_login_session();
    let persistent = keeps_browser_data(settings);
    let stealth = stealth_mode(settings);
    let profile = ChromiumManager::login_profile(app)?;
    if !persistent {
        wipe_profile_dir(&profile)?;
    }
    let private_profile = (!persistent).then(|| profile.clone());
    let finish = |result: Result<BrowserSignIn, String>| {
        manager.close_login_session();
        let cleanup = private_profile.as_deref().map(wipe_profile_dir).unwrap_or(Ok(()));
        result.map_err(|e| with_cleanup_error(e, cleanup))
    };

    let (window, port) = spawn_chrome(&binary, &profile, login_start_url(persistent, stealth), true, stealth).await?;
    manager.track(LOGIN_KEY, window);
    // Cancelled while the window was opening: nothing was there to close then.
    if manager.login_cancelled_since(cancel_mark) {
        return finish(Err(LOGIN_WINDOW_CLOSED.to_string()));
    }
    let Some(port) = port else {
        return finish(Err(BROWSER_DID_NOT_OPEN.to_string()));
    };
    let mut cdp = match CdpClient::connect(port).await {
        Ok(cdp) => cdp,
        Err(e) => return finish(Err(e)),
    };
    let since = now_ms() - 1000;
    let _ = cdp.watch_login_response().await;
    if let Err(e) = setup_login_session(&mut cdp, persistent, stealth).await {
        return finish(Err(e));
    }
    if let Some((username, password)) = credentials {
        if cdp.wait_for_selector("#login-username", LOGIN_FORM_LOOKS).await {
            // "Sign in again" só preenche: a pessoa aperta Entrar (06/12/2026).
            if press_sign_in {
                let _ = cdp.fill_login(username, password).await;
            } else {
                let _ = cdp.fill_login_only(username, password).await;
            }
        }
    }

    let mut typed_password: Option<String> = None;
    let mut outcome: Result<BrowserSignIn, String> = Err("Timed out waiting for sign-in".to_string());
    for _ in 0..LOGIN_POLL_TICKS {
        if !manager.is_alive(LOGIN_KEY) || manager.login_cancelled_since(cancel_mark) {
            outcome = Err(LOGIN_WINDOW_CLOSED.to_string());
            break;
        }
        if let Ok(Some(cookie)) = cdp.get_roblosecurity().await {
            let login_user = read_login_user(&mut cdp, since).await;
            outcome = Ok(BrowserSignIn { cookie, typed_password: typed_password.clone(), login_user });
            break;
        }
        if let Some(value) = read_password_field(&mut cdp).await {
            typed_password = Some(value);
        }
        tokio::time::sleep(LOGIN_POLL).await;
    }
    let _ = cdp.close_browser().await;
    finish(outcome)
}

/// Adds an account by signing in with its username and password in the
/// browser. The password is saved only with proof it belongs to the account
/// that signed in (D7); without it nothing is saved.
#[tauri::command]
pub async fn import_userpass(
    app: AppHandle,
    accounts: State<'_, AccountStore>,
    settings: State<'_, SettingsStore>,
    chromium: State<'_, ChromiumManager>,
    username: String,
    password: String,
) -> Result<ImportedAccount, String> {
    let login_name = username.trim();
    if login_name.is_empty() || password.is_empty() {
        return Err("Enter a username and password".to_string());
    }
    let signed = sign_in_in_browser(&app, &chromium, &settings, Some((login_name, &password)), true).await?;
    let info = validate_cookie(&signed.cookie).await?;
    let to_save = import_password(
        signed.typed_password,
        &password,
        signed.login_user.as_ref().map(|(id, _)| *id),
        info.user_id,
        &info.name,
    )?;
    let mut account = Account::new(signed.cookie, info.name.clone(), info.user_id);
    account.replace_password(&to_save);
    accounts.add(account)?;
    Ok(ImportedAccount { user_id: info.user_id, name: info.name, moderated: false })
}

/// "Sign in again" for an account whose session died: a new login in the
/// browser (form filled when the account has a saved username and password),
/// and the new session goes into the same account only if it is that account.
#[tauri::command]
pub async fn relogin_account(
    app: AppHandle,
    accounts: State<'_, AccountStore>,
    settings: State<'_, SettingsStore>,
    chromium: State<'_, ChromiumManager>,
    user_id: i64,
) -> Result<ImportedAccount, String> {
    let account = accounts
        .get_all()?
        .into_iter()
        .find(|a| a.user_id == user_id)
        .ok_or_else(|| "This account is no longer in the list.".to_string())?;
    let has_credentials = !account.username.trim().is_empty() && !account.password.is_empty();
    let credentials = has_credentials.then(|| (account.username.trim(), account.password.as_str()));
    if has_credentials {
        crate::emit_launch_log(
            &app,
            user_id,
            "info",
            "relogin",
            "Sign in again: browser opened with the username and password filled in",
        );
    } else {
        crate::emit_launch_log(
            &app,
            user_id,
            "info",
            "relogin",
            "Sign in again: browser opened (no saved password to fill in)",
        );
    }

    let signed = match sign_in_in_browser(&app, &chromium, &settings, credentials, false).await {
        Ok(signed) => signed,
        Err(e) => {
            crate::emit_launch_log(&app, user_id, "warn", "relogin", log_msg!("The sign-in did not finish: {{error}}", error = e.clone()));
            return Err(e);
        }
    };
    crate::emit_launch_log(&app, user_id, "info", "relogin", "Session captured in the browser; checking whose it is");

    let (got_id, got_name, moderated) = match validate_cookie(&signed.cookie).await {
        Ok(info) => (info.user_id, info.name, false),
        Err(e) if is_moderated_account_error(&e) => {
            let from_moderation = match signed.login_user.clone() {
                Some(user) => Some(user),
                None => crate::api::roblox::punished_user_id(&signed.cookie, &crate::api::http_client::client())
                    .await
                    .ok()
                    .flatten()
                    .map(|id| (id, id.to_string())),
            };
            match from_moderation {
                Some((id, name)) => (id, name, true),
                None => {
                    crate::emit_launch_log(
                        &app,
                        user_id,
                        "error",
                        "relogin",
                        log_msg!(
                            "Roblox is restricting the account and it was not possible to tell whose session this is; nothing was saved: {{error}}",
                            error = e.clone()
                        ),
                    );
                    return Err(e);
                }
            }
        }
        Err(e) => {
            crate::emit_launch_log(
                &app,
                user_id,
                "error",
                "relogin",
                log_msg!("Roblox did not accept the captured session: {{error}}", error = e.clone()),
            );
            return Err(e);
        }
    };

    if let Err(e) = relogin_identity_check(user_id, &account.username, got_id, &got_name) {
        crate::emit_launch_log(
            &app,
            user_id,
            "warn",
            "relogin",
            log_msg!(
                "The captured session belongs to {{name}} (ID {{userId}}), not to this account; nothing was saved",
                name = got_name.clone(),
                userId = got_id
            ),
        );
        return Err(e);
    }

    let typed = signed.typed_password.as_deref().filter(|p| !p.is_empty());
    let password_changes = typed.is_some_and(|p| p != account.password);
    if !accounts.relogin(user_id, &signed.cookie, typed)? {
        return Err("This account is no longer in the list.".to_string());
    }
    if moderated {
        crate::emit_launch_log(
            &app,
            user_id,
            "warn",
            "relogin",
            "Signed in: new session saved, but Roblox is restricting the account (banned, warned or under review). See roblox.com/not-approved",
        );
    } else if password_changes {
        crate::emit_launch_log(
            &app,
            user_id,
            "success",
            "relogin",
            "Signed in: new session saved and the saved password updated (the previous one stayed in the history)",
        );
    } else {
        crate::emit_launch_log(&app, user_id, "success", "relogin", "Signed in: new session saved");
    }
    let name = if got_name.is_empty() || got_name == got_id.to_string() { account.username.clone() } else { got_name };
    Ok(ImportedAccount { user_id, name, moderated })
}

#[cfg(test)]
mod chromium_login_rules_tests {
    use super::*;

    /// Investigação das contas trancadas (06/12/2026): o "Sign in again"
    /// preenche e deixa o botão Entrar com a pessoa; o login novo de uma conta
    /// (usuário e senha) continua apertando, como antes.
    #[test]
    fn sign_in_again_fills_the_form_and_leaves_sign_in_to_the_person() {
        let src = include_str!("commands.rs");
        let relogin = &src[src.find("pub async fn relogin_account(").unwrap()..];
        let relogin = &relogin[..relogin.find("\n}\n").unwrap()];
        assert!(relogin.contains("sign_in_in_browser(&app, &chromium, &settings, credentials, false)"), "{relogin}");
        let import = &src[src.find("pub async fn import_userpass(").unwrap()..];
        let import = &import[..import.find("\n}\n").unwrap()];
        assert!(import.contains("Some((login_name, &password)), true)"), "{import}");
        let sign_in = &src[src.find("async fn sign_in_in_browser(").unwrap()..];
        let sign_in = &sign_in[..sign_in.find("\n}\n").unwrap()];
        assert!(sign_in.contains("cdp.fill_login_only(username, password)"), "{sign_in}");
        let cdp = include_str!("cdp.rs");
        let only = &cdp[cdp.find("pub async fn fill_login_only(").unwrap()..];
        let only = &only[..only.find("\n    }\n").unwrap()];
        assert!(only.contains("fill_login_with(username, password, false)"), "{only}");
        let with = &cdp[cdp.find("async fn fill_login_with(").unwrap()..];
        let with = &with[..with.find("\n    }\n").unwrap()];
        assert!(with.contains("if !press"), "the button is pressed only when asked: {with}");
    }

    /// Auditoria N1 (03/12/2026): o Cancelar que chega com a janela ainda
    /// abrindo para esse login também. A marca é tirada antes da primeira
    /// espera, conferida logo depois do `track` e a cada volta da espera.
    #[test]
    fn a_cancel_while_the_window_opens_still_stops_the_sign_in() {
        let src = include_str!("commands.rs");
        let body = &src[src.find("async fn sign_in_in_browser(").unwrap()..];
        let body = &body[..body.find("
}
").unwrap()];
        let mark = body.find("let cancel_mark = manager.login_cancel_mark();").expect("mark");
        assert!(mark < body.find(".await").unwrap(), "the mark comes before any wait");
        let track = body.find("manager.track(LOGIN_KEY, window);").unwrap();
        let check = body[track..].find("manager.login_cancelled_since(cancel_mark)").expect("checked after track");
        assert!(check < body[track..].find("CdpClient::connect").unwrap());
        assert!(body.contains("!manager.is_alive(LOGIN_KEY) || manager.login_cancelled_since(cancel_mark)"));
        let close = &src[src.find("pub fn close_login_browser(").unwrap()..];
        assert!(close[..close.find("
}
").unwrap()].contains("chromium.cancel_login();"));
    }

    fn sleeper() -> std::process::Child {
        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            std::process::Command::new("powershell")
                .args(["-NoProfile", "-NonInteractive", "-Command", "Start-Sleep -Seconds 60"])
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .creation_flags(0x0800_0000)
                .spawn()
                .unwrap()
        }
        #[cfg(not(target_os = "windows"))]
        {
            std::process::Command::new("sleep").arg("60").spawn().unwrap()
        }
    }

    /// D7: the password is saved only when the login response proves the
    /// account that signed in is the account of the cookie.
    #[test]
    fn import_saves_the_password_only_for_the_account_that_signed_in() {
        assert_eq!(
            import_password(Some("field".into()), "given", Some(9095500), 9095500, "me").unwrap(),
            "field"
        );
        assert_eq!(import_password(None, "given", Some(9095500), 9095500, "me").unwrap(), "given");
        assert_eq!(import_password(Some(String::new()), "given", Some(9095500), 9095500, "me").unwrap(), "given");

        let other = import_password(Some("field".into()), "given", Some(9095501), 9095500, "me").unwrap_err();
        assert!(other.contains("Nothing was saved"), "{other}");
        assert!(other.contains("me"), "{other}");
        assert!(!other.contains("field") && !other.contains("given"), "a password never goes into a message");

        let unknown = import_password(Some("field".into()), "given", None, 9095500, "me").unwrap_err();
        assert!(unknown.contains("nothing was saved"), "{unknown}");
    }

    /// D7: the import writes the stored password through `replace_password`
    /// only, never by assigning the field.
    #[test]
    fn import_writes_the_password_through_replace_password() {
        let source = include_str!("commands.rs");
        let production = source.split("#[cfg(test)]").next().unwrap();
        assert!(production.contains("account.replace_password(&to_save)"));
        assert!(!production.contains(&[".password", " = "].concat()));
    }

    /// D8: the Browser Login watcher gives up on its last look, not before.
    #[test]
    fn the_login_watch_gives_up_after_its_last_look() {
        assert_eq!(login_watch_step(0, true, None), LoginWatch::Waiting);
        assert_eq!(login_watch_step(LOGIN_POLL_TICKS - 2, true, None), LoginWatch::Waiting);
        assert_eq!(login_watch_step(LOGIN_POLL_TICKS - 1, true, None), LoginWatch::GaveUp);
        assert_eq!(login_watch_step(LOGIN_POLL_TICKS - 1, false, None), LoginWatch::Closed);
        assert_eq!(login_watch_step(3, true, Some(String::new())), LoginWatch::Waiting);
        assert_eq!(login_watch_step(3, true, Some("C".into())), LoginWatch::Captured("C".into()));
        assert_eq!(login_watch_step(3, false, Some("C".into())), LoginWatch::Closed);
    }

    /// D8: giving up closes the window, forgets what was captured and wipes
    /// the anonymous profile, so the UI's "no cookie" path can tell the person.
    #[test]
    fn a_timed_out_login_closes_the_window_and_keeps_nothing() {
        let root = std::env::temp_dir().join(format!("b09-timeout-{}", std::process::id()));
        let profile = root.join("_login");
        std::fs::create_dir_all(profile.join("Default")).unwrap();

        let manager = ChromiumManager::new();
        manager.track(LOGIN_KEY, sleeper());
        manager.set_login_cookie(Some("B09-STALE".into()));
        manager.set_login_password(Some("B09-PW".into()));

        end_timed_out_login(&manager, Some(&profile));

        assert!(!manager.is_alive(LOGIN_KEY));
        assert_eq!(manager.pid_of(LOGIN_KEY), None);
        assert_eq!(manager.login_cookie(), None);
        assert_eq!(manager.take_login_password(), None);
        assert!(!profile.exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_cleanup_error_rides_along_with_the_main_one() {
        assert_eq!(with_cleanup_error("main".into(), Ok(())), "main");
        assert_eq!(with_cleanup_error("main".into(), Err("wipe".into())), "main; wipe");
    }
}

#[cfg(test)]
#[path = "__contract__/b09_commands_contract_tests.rs"]
mod b09_commands_contract_tests;
