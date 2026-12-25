// Auto Rejoin ("botting" inside the code: INI keys, commands, events and file
// names keep the old word so nobody loses their settings). Each alt of the
// session is closed and opened again every interval; a main is opened once and
// never touched again. Behaviour: docs/features/botting.md and
// docs/gpl-rewrite/specs/B06-autorejoin-watcher-afk.md.
//
// Safety rule of this file: the only clients it ever closes are the tracked
// client of the account it is reopening, and on Stop + Close the alts of this
// session. Every close goes through the process tracker with one account id.

/// What the live list of the Auto Rejoin tab can do to one account. The names
/// on the wire are the camelCase the screen sends; anything else is refused.
#[derive(Clone, Debug, serde::Deserialize)] #[serde(rename_all = "camelCase")]
enum BottingAccountAction {
    Disconnect,
    Close,
    CloseDisconnect,
    RestartClient,
    RestartLoop,
}

/// Wait before reopening an alt whose client went away on its own.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
const BOTTING_CRASH_RESTART_MS: i64 = 10_000;
/// The same wait when the client had been up for a short time only: a client
/// that keeps dying must not be reopened in a tight loop.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
const BOTTING_CRASH_LOOP_RESTART_MS: i64 = 60_000;
/// Below this lifetime a closed client counts as "keeps dying".
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
const BOTTING_CRASH_LOOP_LIVED_MS: i64 = 300_000;

/// A pid the loop saw open disappeared: was it a crash? Not when the app (or
/// the person, through the app) closed it, unless the Watcher closed it for
/// being unhealthy. A pid never seen open may still be starting.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn botting_client_died(seen_pid: Option<u32>, closed_by_app: bool, closed_as_unhealthy: bool) -> bool {
    seen_pid.is_some() && (closed_as_unhealthy || !closed_by_app)
}

/// Por que um cliente visto aberto sumiu, para a linha do console dizer o que
/// aconteceu: o Watcher fecha "como doente" (D2 do B06) e isso também conta
/// como queda, mas não é "fechou sozinho".
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BottingDropCause {
    ClosedByItself,
    ClosedByWatcher,
}

/// `Some` exatamente quando `botting_client_died` diz que houve queda.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn botting_drop_cause(seen_pid: Option<u32>, closed_by_app: bool, closed_as_unhealthy: bool) -> Option<BottingDropCause> {
    if !botting_client_died(seen_pid, closed_by_app, closed_as_unhealthy) {
        None
    } else if closed_as_unhealthy {
        Some(BottingDropCause::ClosedByWatcher)
    } else {
        Some(BottingDropCause::ClosedByItself)
    }
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn botting_crash_restart_delay_ms(lived_ms: i64) -> i64 {
    if lived_ms < BOTTING_CRASH_LOOP_LIVED_MS {
        BOTTING_CRASH_LOOP_RESTART_MS
    } else {
        BOTTING_CRASH_RESTART_MS
    }
}

/// Repeated ids collapse into the first one; the order the person picked
/// stays. Nothing is filtered out here (membership is checked by the caller).
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn dedupe_preserving_order(ids: Vec<i64>) -> Vec<i64> {
    let mut seen = HashSet::with_capacity(ids.len());
    ids.into_iter().filter(|id| seen.insert(*id)).collect()
}

/// The accounts a session runs on. A single account is enough: it becomes an
/// alt that is reopened every interval.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn botting_selection(user_ids: Vec<i64>) -> Result<Vec<i64>, String> {
    let picked = dedupe_preserving_order(user_ids);
    if picked.is_empty() {
        Err("Select at least one account for Auto Rejoin".to_string())
    } else {
        Ok(picked)
    }
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn clamp_botting_interval_minutes(minutes: i64) -> u64 {
    minutes.clamp(10, 480) as u64
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn clamp_botting_launch_delay_seconds(seconds: i64) -> u64 {
    seconds.clamp(5, 120) as u64
}

/// Top of a Random range: `0` (fixed time) unless a positive top, once put in
/// the same limits as the minimum, ends up above it.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn botting_random_top(requested: Option<i64>, minimum: u64, limits: fn(i64) -> u64) -> u64 {
    let Some(raw) = requested.filter(|v| *v > 0) else {
        return 0;
    };
    let top = limits(raw);
    if top > minimum {
        top
    } else {
        0
    }
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn botting_interval_max_minutes(requested: Option<i64>, min_minutes: u64) -> u64 {
    botting_random_top(requested, min_minutes, clamp_botting_interval_minutes)
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn botting_launch_delay_max_seconds(requested: Option<i64>, min_seconds: u64) -> u64 {
    botting_random_top(requested, min_seconds, clamp_botting_launch_delay_seconds)
}

/// D3 (owner, 15/11/2026): a client the cycle opened after Stop is closed, so
/// Stop never leaves a fresh client behind. A main is the exception: Auto
/// Rejoin never closes a main.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn botting_keeps_new_client(stopped: bool, is_main: bool) -> bool {
    is_main || !stopped
}

// ---- Windows: timing, roles and pure decisions --------------------------------------

/// The mains of a session (each id once). A main outside the selection would
/// be marked but never launched, so it is refused.
#[cfg(target_os = "windows")]
fn botting_player_set(selected: &[i64], player_user_ids: Vec<i64>) -> Result<HashSet<i64>, String> {
    let mut mains = HashSet::new();
    for id in player_user_ids {
        if !selected.contains(&id) {
            return Err("Main Account must be one of the selected accounts".to_string());
        }
        mains.insert(id);
    }
    Ok(mains)
}

/// `(retry max, retry base seconds, default main grace minutes)` from the INI.
/// A value that is not a whole number falls back to the default.
#[cfg(target_os = "windows")]
fn botting_retry_config(settings: &SettingsStore) -> (u32, u64, i64) {
    let read = |key: &str, fallback: i64, low: i64, high: i64| {
        settings.get_int("General", key).unwrap_or(fallback).clamp(low, high)
    };
    let retry_max = read("BottingRetryMax", 6, 1, 20) as u32;
    let retry_base = read("BottingRetryBaseSeconds", 8, 5, 120) as u64;
    let grace = read("BottingPlayerGraceMinutes", 15, 1, 90);
    (retry_max, retry_base, grace)
}

#[cfg(target_os = "windows")]
fn resolve_player_grace_minutes(requested: i64, default_minutes: i64) -> u64 {
    let minutes = if requested > 0 { requested } else { default_minutes };
    minutes.clamp(1, 90) as u64
}

/// Wait after a rate-limited launch: the backoff, but never under 45 s nor
/// under two launch slots.
#[cfg(target_os = "windows")]
fn botting_429_delay_seconds(delay: i64, launch_delay_seconds: u64) -> i64 {
    let two_slots = (launch_delay_seconds as i64).saturating_mul(2);
    delay.max(45).max(two_slots)
}

/// Wait after the previous client of an account refused to close.
#[cfg(target_os = "windows")]
fn botting_close_failure_delay_seconds(
    retry_base_seconds: u64,
    retry_count: u32,
    retry_max: u32,
    launch_delay_seconds: u64,
) -> u64 {
    let backoff = backoff_delay_seconds(retry_base_seconds, retry_count, retry_max);
    backoff.max(launch_delay_seconds.saturating_mul(2)).clamp(6, 300)
}

/// Phase and first rejoin of an account added to a running session: an open
/// client gets a whole interval, an idle account one launch slot.
#[cfg(target_os = "windows")]
fn botting_add_schedule(
    has_running_client: bool,
    now: i64,
    interval_ms: i64,
    launch_delay_ms: i64,
) -> (&'static str, Option<i64>) {
    if has_running_client {
        ("running", Some(now.saturating_add(interval_ms)))
    } else {
        ("queued", Some(now.saturating_add(launch_delay_ms)))
    }
}

/// What the first pass does with one account.
#[cfg(target_os = "windows")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BottingFirstPass {
    /// Taken out of the cycle by the person: left as it is.
    Disconnected,
    /// Already playing and the session adopts: kept open, rejoins later.
    Adopt,
    Launch,
}

#[cfg(target_os = "windows")]
fn botting_first_pass(adopt_running: bool, has_running_client: bool, disconnected: bool) -> BottingFirstPass {
    match (disconnected, adopt_running && has_running_client) {
        (true, _) => BottingFirstPass::Disconnected,
        (false, true) => BottingFirstPass::Adopt,
        (false, false) => BottingFirstPass::Launch,
    }
}

/// Primeira passagem sem adoção: a alt que já tem cliente rastreado troca o
/// PRÓPRIO cliente (fecha e abre o do ciclo), como o laço faz em cada
/// reinício. Sem isso o velho tomava "joined from another device" do Roblox e
/// ficava aberto sem dono (teste real de 20/11/2026). Main nunca é fechada.
#[cfg(target_os = "windows")]
fn botting_first_pass_replaces_own_client(is_main: bool, has_own_client: bool) -> bool {
    !is_main && has_own_client
}

/// `(disconnect, close, restart keeping the schedule, restart the loop)`.
#[cfg(target_os = "windows")]
fn botting_action_flags(action: &BottingAccountAction) -> (bool, bool, bool, bool) {
    use BottingAccountAction as A;
    let disconnect = matches!(action, A::Disconnect | A::CloseDisconnect);
    let close = !matches!(action, A::Disconnect);
    let restart_client = matches!(action, A::RestartClient);
    let restart_loop = matches!(action, A::RestartLoop);
    (disconnect, close, restart_client, restart_loop)
}

/// The build the tracker is told about. Old join opens the resolved folder;
/// the protocol always opens production, so it reports no version at all.
#[cfg(target_os = "windows")]
fn botting_tracked_version(use_old_join: bool, resolved_version_id: Option<String>) -> Option<String> {
    resolved_version_id.filter(|_| use_old_join)
}

/// The accounts Stop + Close closes: this session's accounts that are not
/// mains, in session order.
#[cfg(target_os = "windows")]
fn botting_alts_to_close(user_ids: &[i64], player_user_ids: &HashSet<i64>) -> Vec<i64> {
    user_ids.iter().copied().filter(|id| !player_user_ids.contains(id)).collect()
}

#[cfg(target_os = "windows")]
impl BottingConfig {
    /// This configuration as the file of the last start keeps it. Running it
    /// again gives the same session (the values are already clamped).
    fn to_saved(&self) -> data::botting_last::SavedRejoin {
        data::botting_last::SavedRejoin {
            user_ids: self.user_ids.clone(),
            player_user_ids: self.user_ids.iter().copied().filter(|id| self.player_user_ids.contains(id)).collect(),
            place_id: self.place_id,
            job_id: self.job_id.clone(),
            launch_data: self.launch_data.clone(),
            interval_minutes: self.interval_minutes as i64,
            interval_max_minutes: self.interval_max_minutes as i64,
            launch_delay_seconds: self.launch_delay_seconds as i64,
            launch_delay_max_seconds: self.launch_delay_max_seconds as i64,
            player_grace_minutes: self.player_grace_minutes as i64,
            adopt_running: self.adopt_running,
        }
    }

    /// A fresh draw for each rejoin, in whole minutes.
    fn roll_interval_ms(&self) -> i64 {
        let span = random_timing::Span::new(self.interval_minutes, Some(self.interval_max_minutes));
        i64::try_from(span.pick()).unwrap_or(i64::MAX).saturating_mul(60_000)
    }

    /// A fresh draw for each launch, in whole seconds.
    fn roll_launch_delay_seconds(&self) -> u64 {
        random_timing::Span::new(self.launch_delay_seconds, Some(self.launch_delay_max_seconds)).pick()
    }
}

// ---- Windows: stopping a launch that is under way (D3) ------------------------------

#[cfg(target_os = "windows")]
tokio::task_local! {
    /// The stop switch of the session loop that is running the current launch.
    static BOTTING_LAUNCH_STOP: Arc<AtomicBool>;
}

/// Error of a launch the Stop button cancelled before any client opened. The
/// loop leaves quietly after it, so the text never reaches the screen.
#[cfg(target_os = "windows")]
const BOTTING_LAUNCH_CANCELLED: &str = "Auto Rejoin stopped before the client opened";

#[cfg(target_os = "windows")]
fn botting_launch_cancelled() -> bool {
    BOTTING_LAUNCH_STOP
        .try_with(|stop| stop.load(Ordering::SeqCst))
        .unwrap_or(false)
}

/// Runs `work` until it finishes or the session is stopped (`None`). Used for
/// the waits of the loop, so Stop never sits behind a long sleep.
#[cfg(target_os = "windows")]
async fn botting_until_stopped<T>(stop: &AtomicBool, work: impl std::future::Future<Output = T>) -> Option<T> {
    tokio::pin!(work);
    loop {
        if stop.load(Ordering::SeqCst) {
            return None;
        }
        tokio::select! {
            out = &mut work => return Some(out),
            _ = tokio::time::sleep(Duration::from_millis(200)) => {}
        }
    }
}

/// The Console line for a process list that could not be read 10 times in a
/// row: Auto Rejoin decides nothing meanwhile and keeps trying.
fn botting_warn_process_list(app: &tauri::AppHandle) {
    emit_session_log(
        app,
        "warn",
        "rejoin",
        log_msg!("Auto Rejoin could not read the list of open Roblox clients and is waiting. It keeps trying and decides nothing until it can."),
    );
}

/// The list of open clients, for a decision. A failed process snapshot is
/// "unknown", never "no clients": it is read again after `pause` until it works,
/// and `None` only means Stop was pressed. `warn` hears about it once, after
/// `WARN_AFTER` failed reads in a row.
async fn botting_read_running_pids(
    stop: &AtomicBool,
    mut read: impl FnMut() -> Option<Vec<u32>>,
    pause: Duration,
    mut warn: impl FnMut(),
) -> Option<Vec<u32>> {
    const WARN_AFTER: u32 = 10;
    let mut failed = 0u32;
    loop {
        if stop.load(Ordering::SeqCst) {
            return None;
        }
        if let Some(pids) = read() {
            return Some(pids);
        }
        failed += 1;
        if failed == WARN_AFTER {
            warn();
        }
        botting_until_stopped(stop, tokio::time::sleep(pause)).await?;
    }
}

/// Memory gate before a launch. An account that still has a client skips it
/// (the old client gives its memory back when it is replaced). Nobody is in
/// front of the screen: it never asks, and it opens with a warning once the
/// bounded wait is over (rule nº 1). `false` = the session was stopped.
#[cfg(target_os = "windows")]
async fn botting_memory_wait(app: &tauri::AppHandle, user_id: i64, stop_flag: &Arc<AtomicBool>) -> bool {
    if platform::windows::tracker().get_pid(user_id).is_some() {
        return true;
    }
    let watch = stop_flag.clone();
    let outcome = wait_for_launch_memory(app, user_id, None, false, move || watch.load(Ordering::SeqCst)).await;
    matches!(outcome, LowMemoryOutcome::Open) && !stop_flag.load(Ordering::SeqCst)
}

// ---- Windows: opening one account of the cycle -------------------------------------

/// Opens `user_id` for the cycle. Nobody is watching: it never asks anything,
/// and the only client it may close is this account's own previous one.
#[cfg(target_os = "windows")]
async fn launch_account_for_cycle(
    app: &tauri::AppHandle,
    user_id: i64,
    place_id: i64,
    job_id: &str,
    launch_data: &str,
    is_player: bool,
) -> Result<(), String> {
    use platform::windows;

    let account_store = app.state::<AccountStore>();
    let settings = app.state::<SettingsStore>();
    let catalog = app.state::<data::versions::VersionsCatalogStore>();

    let profile = if botting_uses_shared_client_profile(&settings) {
        LaunchClientProfile::Normal
    } else if is_player {
        LaunchClientProfile::BottingPlayer
    } else {
        LaunchClientProfile::BottingBot
    };

    let teleport = settings.get_bool("Developer", "IsTeleport");
    let old_join_setting = settings.get_bool("Developer", "UseOldJoin");
    let close_previous = settings.get_bool("General", "AutoCloseLastProcess");
    let multi_roblox_on = settings.get_bool("General", "EnableMultiRbx");
    let close_for_multi = settings.get_bool("General", "AutoCloseRobloxForMultiRbx");
    let reserve_event = settings.get_bool("General", "ReserveSingletonEvent");
    let fields: HashMap<String, String> = account_store
        .get_all()?
        .into_iter()
        .find(|a| a.user_id == user_id)
        // Com os padrões do grupo da conta por baixo (group_defaults.rs).
        .map(|a| data::accounts::effective_account_fields(&a, &settings))
        .unwrap_or_default();
    let overrides = account_client_overrides(&fields);
    let start_minimized = overrides
        .as_ref()
        .and_then(|o| o.start_minimized)
        .unwrap_or_else(|| start_minimized_for_profile(&settings, profile));

    // Version of the account. `false`: an automatic cycle opens the current
    // build instead of asking about an outdated one.
    let wanted_version = fields
        .get("RobloxVersion")
        .map(|raw| raw.trim().to_owned())
        .filter(|v| !v.is_empty());
    let (base_path, version_id) =
        resolve_launch_install(
            app,
            user_id,
            wanted_version.as_deref(),
            &settings,
            &catalog,
            OutdatedPrompt::Unattended { can_ask: false, attempt: 1 },
        )
        .await;
    // The cycle never runs isolation, so the install is never wiped under it.
    let old_join = resolve_use_old_join(false, old_join_setting, version_id.as_deref());
    let job = resolve_launch_job(job_id, false, "");

    if multi_roblox_on {
        if let Some(notice) = ensure_multi_roblox_enabled(close_for_multi, reserve_event, None, QuestionOwner::Pc).await? {
            emit_launch_log(app, user_id, "warn", "multi-roblox", multi_roblox_notice_log(notice));
        }
    } else {
        let _ = windows::disable_multi_roblox();
    }

    // One folder for the patch and for the spawn (channel rules in CLAUDE.md).
    let (old_join, client_dir) =
        resolve_client_dir(app, user_id, old_join, version_id.as_deref(), &base_path).await;
    windows::refresh_production_version().await;

    if botting_launch_cancelled() {
        return Err(BOTTING_LAUNCH_CANCELLED.to_string());
    }

    let tracker = windows::tracker();
    if close_previous && tracker.get_pid(user_id).is_some() {
        if !tracker.kill_for_user_graceful_async(user_id, 4500).await {
            return Err("Previous Roblox instance did not close before relaunch".to_string());
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }

    let browser_tracker_id = account_browser_tracker_id(&account_store, user_id);
    // A dead session is never renewed here (it asks for a new login). Only a rate limit is
    // worth another try, 4 s more each time.
    let mut ticket = None;
    let mut ticket_error = String::new();
    // Até 5 tentativas no 429 — menos com o limite de tentativas.
    let retry_limit = launch_retry_limit(&settings);
    let attempts = rejoin_ticket_attempts(retry_limit);
    for attempt in 1..=attempts {
        let result = run_with_session_retry(account_store.inner(), user_id, |cookie| async move {
            api::auth::get_auth_ticket(&cookie).await
        })
        .await;
        match result {
            Ok(value) => {
                ticket = Some(value);
                break;
            }
            Err(e) if api::auth::is_plain_ticket_refusal(&e) => {
                // 403 seco: nova tentativa com token novo, sem refresh.
                let retries = ticket_403_retries(retry_limit);
                match recover_ticket_403(app, account_store.inner(), user_id, e, retries, botting_launch_cancelled).await {
                    Ok(value) => {
                        ticket = Some(value);
                    }
                    Err(e) => ticket_error = e,
                }
                break;
            }
            Err(e) => {
                let try_again = attempt < attempts && is_429_related_error(&e);
                ticket_error = e;
                if !try_again {
                    break;
                }
                tokio::time::sleep(Duration::from_secs(4 * attempt)).await;
            }
        }
    }
    let Some(ticket) = ticket else {
        return Err(format!("Failed to get auth ticket for launch: {ticket_error}"));
    };
    let private_join = run_with_session_retry(account_store.inner(), user_id, |cookie| {
        let job = job.clone();
        async move { resolve_private_join(&cookie, place_id, &job).await }
    })
    .await?;

    if botting_launch_cancelled() {
        return Err(BOTTING_LAUNCH_CANCELLED.to_string());
    }

    // The shared XML is patched last, right before the spawn, so no open
    // client gets the time to write over it.
    let window = patch_client_settings_for_launch(&settings, profile, overrides.as_ref(), Some(&client_dir));
    warn_client_settings_not_applied(app, user_id, &window);

    clear_roblox_sign_in_before_launch(app, &settings, user_id);
    let pids_before = windows::get_roblox_pids_before_launch();

    // Never a "follow user" join here: the cycle always goes to its place.
    let (place, vip, access, link) = (
        private_join.place_id,
        private_join.use_private_join,
        private_join.access_code.as_str(),
        private_join.link_code.as_str(),
    );
    let job_text = job.job_id.as_str();
    let fallbacks_before = windows::protocol_fallback_count();
    let spawned = match old_join {
        true => windows::launch_old_join_from(&client_dir, &ticket, place, job_text, launch_data, false, vip, access, link, teleport),
        false => {
            let url = windows::build_launch_url(&ticket, place, job_text, &browser_tracker_id, launch_data, false, vip, access, link, teleport);
            windows::launch_url(&url).await
        }
    };
    if windows::protocol_fallback_count() != fallbacks_before && spawned.is_ok() {
        warn_player_protocol_fallback(app, user_id);
    }
    if let Err(e) = spawned {
        return Err(format!("Launch failed: {e}"));
    }
    let _ = account_store.mark_used(user_id);

    let Some(pid) = wait_for_new_roblox_pid(&pids_before, Duration::from_secs(client_start_wait_seconds())).await else {
        return Err("Timed out waiting for Roblox process after launch".to_string());
    };
    // With its build, so the launch queue's version guard sees this client.
    remember_browser_tracker_id(&account_store, user_id, &browser_tracker_id);
    tracker.track_with_version(user_id, pid, browser_tracker_id, botting_tracked_version(old_join, version_id));
    arm_recording_after_launch(user_id, now_ms());
    apply_windows_post_launch_profile(Some(app), &settings, profile, pid).await;

    if detect_auth_failure_window(pid).await {
        // The client that just opened, of this account, showing Roblox's error.
        tracker.kill_for_user_async(user_id).await;
        return Err("Roblox authentication failed (429) while joining".to_string());
    }

    spawn_client_window_enforcement(
        app,
        pid,
        client_window_plan(ClientWindowInputs {
            fullscreen: window.fullscreen,
            window_size: window.window_size,
            maximized: window.maximized,
            keeps_own_window: overrides.as_ref().is_some_and(|o| o.keeps_own_window()),
            start_minimized,
            auto_arrange_grid: auto_arrange_grid_enabled(&settings),
            saved_rect: None,
        }),
    );
    if start_minimized {
        tauri::async_runtime::spawn(minimize_new_roblox_windows(pids_before, Duration::from_secs(14)));
    }
    Ok(())
}

// ---- Windows: the session ------------------------------------------------------------

#[cfg(target_os = "windows")]
fn botting_snapshot(session: &BottingSession) -> Option<BottingConfig> {
    session.config.lock().ok().map(|cfg| cfg.clone())
}

#[cfg(target_os = "windows")]
fn botting_entry(session: &BottingSession, user_id: i64) -> Option<BottingAccountRuntime> {
    session.accounts.lock().ok()?.get(&user_id).cloned()
}

/// Changes one account of the session; `false` when it is not there.
#[cfg(target_os = "windows")]
fn botting_edit(session: &BottingSession, user_id: i64, change: impl FnOnce(&mut BottingAccountRuntime)) -> bool {
    let Ok(mut map) = session.accounts.lock() else {
        return false;
    };
    match map.get_mut(&user_id) {
        Some(entry) => {
            change(entry);
            true
        }
        None => false,
    }
}

#[cfg(target_os = "windows")]
fn botting_new_entry(user_id: i64, is_player: bool, phase: &'static str, next: Option<i64>) -> BottingAccountRuntime {
    BottingAccountRuntime {
        user_id,
        phase,
        is_player,
        next_restart_at_ms: next,
        retry_count: 0,
        last_error: None,
        player_grace_until_ms: None,
        // Nothing pending from the live list yet.
        disconnected: false,
        manual_restart_saved_next_restart_at_ms: None,
        manual_restart_keep_schedule: false,
        manual_restart_pending: false,
    }
}

/// The tracked client of an account, if it is still a running Roblox process.
#[cfg(target_os = "windows")]
fn botting_live_pid(user_id: i64, roblox_pids: &[u32]) -> Option<u32> {
    platform::windows::tracker()
        .get_pid(user_id)
        .filter(|pid| roblox_pids.contains(pid))
}

/// When a failed attempt will be tried again.
#[cfg(target_os = "windows")]
struct BottingRetry {
    attempt: u32,
    seconds: i64,
    rate_limited: bool,
}

/// The end of one launch attempt: the event the screen listens to and one line
/// in the console.
#[cfg(target_os = "windows")]
fn botting_report_attempt(app: &tauri::AppHandle, user_id: i64, result: &Result<(), String>, retry: Option<&BottingRetry>) {
    let error = result.as_ref().err().cloned();
    let _ = app.emit(
        "botting-account-cycle",
        serde_json::json!({ "userId": user_id, "ok": error.is_none(), "error": error }),
    );
    let Some(text) = error else {
        emit_launch_log(app, user_id, "success", "rejoin", "Joined the game through the Auto Rejoin cycle");
        return;
    };
    let reason: serde_json::Value = if text.trim().is_empty() {
        log_msg!("unknown error").into()
    } else {
        text.into()
    };
    match retry {
        Some(r) if r.rate_limited => emit_launch_log(
            app,
            user_id,
            "warn",
            "rejoin-retry",
            log_msg!(
                "Roblox rate limit (attempt {{attempt}}) — trying again in {{seconds}}s: {{reason}}",
                attempt = r.attempt,
                seconds = r.seconds,
                reason = reason
            ),
        ),
        Some(r) => emit_launch_log(
            app,
            user_id,
            "error",
            "rejoin-retry",
            log_msg!(
                "Cycle failed (attempt {{attempt}}) — trying again in {{seconds}}s: {{reason}}",
                attempt = r.attempt,
                seconds = r.seconds,
                reason = reason
            ),
        ),
        None => emit_launch_log(app, user_id, "error", "rejoin", log_msg!("Cycle failed: {{reason}}", reason = reason)),
    }
}

/// Limite de tentativas (`General.LaunchRetryLimit`, commands/launch_retry.rs):
/// a conta que falhou `failures` vezes seguidas sai do ciclo como
/// "disconnected" (o mesmo estado do Disconnect; "Restart loop" a traz de
/// volta), com a linha no log. Sem limite (o padrão), nunca. `true`: desistiu.
#[cfg(target_os = "windows")]
fn botting_give_up_if_limit(
    app: &tauri::AppHandle,
    session: &BottingSession,
    user_id: i64,
    failures: u32,
    error: &str,
) -> bool {
    let limit = launch_retry_limit(&app.state::<SettingsStore>());
    if !retry_limit_reached(failures, limit) {
        return false;
    }
    let has_client = platform::windows::tracker().get_pid(user_id).is_some();
    botting_edit(session, user_id, |a| {
        a.disconnected = true;
        a.phase = if has_client { "disconnected-running" } else { "disconnected" };
        a.next_restart_at_ms = None;
        a.last_error = Some(error.to_string());
    });
    emit_launch_log(
        app,
        user_id,
        "error",
        "rejoin",
        log_msg!(
            "Stopped trying after {{attempts}} attempts in a row (retry limit {{limit}}). Use Restart loop to try again: {{reason}}",
            attempts = failures,
            limit = limit,
            reason = error.to_string()
        ),
    );
    true
}

/// Books the result of a launch attempt on the account, reports it and pushes
/// the status. `kept_schedule`: the rejoin time saved by "Restart client".
#[cfg(target_os = "windows")]
fn botting_settle_attempt(
    app: &tauri::AppHandle,
    session: &BottingSession,
    cfg: &BottingConfig,
    user_id: i64,
    result: Result<(), String>,
    kept_schedule: Option<i64>,
    cooldowns: &mut HashMap<i64, i64>,
) {
    let now = now_ms();
    let is_main = cfg.player_user_ids.contains(&user_id);
    let mut retry = None;
    match &result {
        Ok(()) => {
            cooldowns.remove(&user_id);
            let next = (!is_main).then(|| kept_schedule.unwrap_or_else(|| now.saturating_add(cfg.roll_interval_ms())));
            botting_edit(session, user_id, |a| {
                a.retry_count = 0;
                a.last_error = None;
                a.player_grace_until_ms = None;
                a.disconnected = false;
                a.manual_restart_pending = false;
                a.manual_restart_keep_schedule = false;
                a.manual_restart_saved_next_restart_at_ms = None;
                a.phase = if is_main { "running-player" } else { "running" };
                a.next_restart_at_ms = next;
            });
        }
        Err(e) => {
            let rate_limited = is_429_related_error(e);
            let mut attempt = 0;
            let found = botting_edit(session, user_id, |a| {
                a.retry_count = a.retry_count.saturating_add(1);
                attempt = a.retry_count;
            });
            if found && botting_give_up_if_limit(app, session, user_id, attempt, e) {
                emit_botting_status(app);
                return;
            }
            if found {
                let backoff = backoff_delay_seconds(cfg.retry_base_seconds, attempt, cfg.retry_max) as i64;
                let seconds = if rate_limited {
                    botting_429_delay_seconds(backoff, cfg.launch_delay_seconds)
                } else {
                    backoff
                };
                let due = now.saturating_add(seconds.saturating_mul(1000));
                if rate_limited {
                    cooldowns.insert(user_id, due);
                }
                botting_edit(session, user_id, |a| {
                    a.phase = "retry-backoff";
                    a.last_error = Some(e.clone());
                    a.next_restart_at_ms = Some(due);
                });
                retry = Some(BottingRetry { attempt, seconds, rate_limited });
            }
        }
    }
    botting_report_attempt(app, user_id, &result, retry.as_ref());
    emit_botting_status(app);
}

/// Fecha o cliente rastreado DA PRÓPRIA conta antes de ela reabrir (primeira
/// passagem e laço). Só pelo tracker, nunca varrendo processos: cliente de
/// outra conta ou do site sem dono não entra. Sem cliente rastreado não há o
/// que fechar (`true`). Não fechou a tempo: a conta vai para `retry-backoff`
/// com a espera do §3.5 e a linha do console, e quem chamou não abre agora.
#[cfg(target_os = "windows")]
async fn botting_close_own_client(app: &tauri::AppHandle, session: &BottingSession, cfg: &BottingConfig, uid: i64) -> bool {
    let tracker = platform::windows::tracker();
    if tracker.kill_for_user_graceful_async(uid, 4500).await {
        return true;
    }
    let still = tracker.get_pid(uid);
    let pid_hint = still.map(|pid| format!(" (pid {pid})")).unwrap_or_default();
    let mut attempt = 0;
    botting_edit(session, uid, |a| {
        a.retry_count = a.retry_count.saturating_add(1);
        attempt = a.retry_count;
    });
    let message = format!("Previous Roblox instance did not close before relaunch{pid_hint}");
    if botting_give_up_if_limit(app, session, uid, attempt, &message) {
        emit_botting_status(app);
        return false;
    }
    let seconds =
        botting_close_failure_delay_seconds(cfg.retry_base_seconds, attempt, cfg.retry_max, cfg.launch_delay_seconds);
    botting_edit(session, uid, |a| {
        a.phase = "retry-backoff";
        a.last_error = Some(message);
        a.next_restart_at_ms = Some(now_ms().saturating_add(seconds as i64 * 1000));
    });
    emit_launch_log(
        app,
        uid,
        "warn",
        "rejoin-retry",
        log_msg!(
            "The previous client did not close in time{{pidHint}} — trying again in {{seconds}}s",
            pidHint = pid_hint,
            seconds = seconds
        ),
    );
    emit_botting_status(app);
    false
}

/// One launch of the cycle under the loop's stop switch, and what happens to
/// the client when Stop came in the middle of it (D3). `None`: stopped.
#[cfg(target_os = "windows")]
async fn botting_launch_once(
    app: &tauri::AppHandle,
    session: &BottingSession,
    cfg: &BottingConfig,
    uid: i64,
    is_main: bool,
) -> Option<Result<(), String>> {
    let stop = session.stop_flag.clone();
    let launch = launch_account_for_cycle(app, uid, cfg.place_id, &cfg.job_id, &cfg.launch_data, is_main);
    let result = BOTTING_LAUNCH_STOP.scope(stop.clone(), launch).await;
    if !stop.load(Ordering::SeqCst) {
        return Some(result);
    }
    if result.is_ok() && !botting_keeps_new_client(true, is_main) {
        platform::windows::tracker().kill_for_user_async(uid).await;
    }
    None
}

/// The task of a session: the first pass, then the loop until Stop.
#[cfg(target_os = "windows")]
async fn run_botting_session(app: tauri::AppHandle, session: BottingSession) {
    let stop = session.stop_flag.clone();
    let mut last_launch: Option<std::time::Instant> = None;
    let mut cooldowns: HashMap<i64, i64> = HashMap::new();
    let mut restarts: HashMap<i64, u32> = HashMap::new();
    let mut seen: HashMap<i64, (u32, i64)> = HashMap::new();
    // Seconds in a row without a readable process list (the Console hears of it at 10).
    let mut snapshot_failures = 0u32;

    'session: {
        // First pass: every account once, in the order picked.
        let Some(cfg) = botting_snapshot(&session) else {
            break 'session;
        };
        // With no process snapshot nothing is known about the open clients:
        // wait for one instead of launching a second client next to a live one.
        let Some(running_pids) = botting_read_running_pids(
            &stop,
            platform::windows::try_get_roblox_pids,
            Duration::from_secs(1),
            || botting_warn_process_list(&app),
        )
        .await
        else {
            break 'session;
        };
        for &uid in &cfg.user_ids {
            if stop.load(Ordering::SeqCst) {
                break 'session;
            }
            let is_main = cfg.player_user_ids.contains(&uid);
            let has_client = botting_live_pid(uid, &running_pids).is_some();
            let disconnected = botting_entry(&session, uid).is_some_and(|a| a.disconnected);
            match botting_first_pass(cfg.adopt_running, has_client, disconnected) {
                BottingFirstPass::Disconnected => {
                    botting_edit(&session, uid, |a| {
                        a.phase = if has_client { "disconnected-running" } else { "disconnected" };
                        a.next_restart_at_ms = None;
                    });
                    emit_botting_status(&app);
                }
                BottingFirstPass::Adopt => {
                    let next = (!is_main).then(|| now_ms().saturating_add(cfg.roll_interval_ms()));
                    botting_edit(&session, uid, |a| {
                        a.retry_count = 0;
                        a.last_error = None;
                        a.phase = if is_main { "running-player" } else { "running" };
                        a.next_restart_at_ms = next;
                    });
                    emit_botting_status(&app);
                }
                BottingFirstPass::Launch => {
                    botting_edit(&session, uid, |a| a.phase = "launching");
                    emit_botting_status(&app);
                    let spacing = cfg.roll_launch_delay_seconds();
                    if botting_until_stopped(&stop, wait_for_launch_slot(&mut last_launch, spacing)).await.is_none() {
                        break 'session;
                    }
                    // Sem adoção, a alt que já tinha cliente troca o PRÓPRIO
                    // (como no laço); main nunca é fechada.
                    if botting_first_pass_replaces_own_client(is_main, has_client) {
                        if !botting_close_own_client(&app, &session, &cfg, uid).await {
                            continue;
                        }
                        tokio::time::sleep(Duration::from_millis(450)).await;
                        if stop.load(Ordering::SeqCst) {
                            break 'session;
                        }
                    }
                    if !botting_memory_wait(&app, uid, &stop).await {
                        break 'session;
                    }
                    let Some(result) = botting_launch_once(&app, &session, &cfg, uid, is_main).await else {
                        break 'session;
                    };
                    botting_settle_attempt(&app, &session, &cfg, uid, result, None, &mut cooldowns);
                }
            }
        }

        // The loop: once a second, each account in turn.
        while !stop.load(Ordering::SeqCst) {
            let Some(cfg) = botting_snapshot(&session) else {
                break;
            };
            // A failed snapshot is "unknown", not "every client closed": this
            // second decides nothing (no restart is scheduled, nothing is
            // closed or launched) and the next one reads again.
            let Some(running_pids) = platform::windows::try_get_roblox_pids() else {
                snapshot_failures += 1;
                if snapshot_failures == 10 {
                    botting_warn_process_list(&app);
                }
                if botting_until_stopped(&stop, tokio::time::sleep(Duration::from_secs(1))).await.is_none() {
                    break;
                }
                continue;
            };
            snapshot_failures = 0;
            let mut changed = false;
            for &uid in &cfg.user_ids {
                if stop.load(Ordering::SeqCst) {
                    break 'session;
                }
                let Some(entry) = botting_entry(&session, uid) else {
                    continue;
                };
                let is_main = cfg.player_user_ids.contains(&uid);
                let live_pid = botting_live_pid(uid, &running_pids);
                let now = now_ms();

                // An alt client that went away on its own comes back soon.
                if let Some(&(pid, since)) = seen.get(&uid) {
                    if live_pid != Some(pid) {
                        seen.remove(&uid);
                        let cause = botting_drop_cause(
                            Some(pid),
                            platform::windows::was_terminated_by_app(pid),
                            platform::windows::was_closed_as_unhealthy(pid),
                        );
                        let eligible =
                            !is_main && entry.phase == "running" && !entry.disconnected && !entry.manual_restart_pending;
                        if let (Some(cause), true) = (cause, eligible) {
                            let wait_ms = botting_crash_restart_delay_ms(now.saturating_sub(since));
                            let at = now.saturating_add(wait_ms);
                            if entry.next_restart_at_ms.map_or(true, |due| at < due) {
                                botting_edit(&session, uid, |a| a.next_restart_at_ms = Some(at));
                                let seconds = wait_ms / 1000;
                                let message = match cause {
                                    BottingDropCause::ClosedByWatcher => log_msg!(
                                        "Client closed by the Watcher: restarting the account in {{seconds}}s",
                                        seconds = seconds
                                    ),
                                    BottingDropCause::ClosedByItself => log_msg!(
                                        "The client closed by itself: restarting the account in {{seconds}}s",
                                        seconds = seconds
                                    ),
                                };
                                emit_launch_log(&app, uid, "warn", "rejoin", message);
                                emit_botting_status(&app);
                            }
                        }
                    }
                }
                if let Some(pid) = live_pid {
                    if seen.get(&uid).map(|&(p, _)| p) != Some(pid) {
                        seen.insert(uid, (pid, now));
                    }
                }
                let Some(entry) = botting_entry(&session, uid) else {
                    continue;
                };
                let has_client = live_pid.is_some();

                if entry.disconnected {
                    let phase = if has_client { "disconnected-running" } else { "disconnected" };
                    if entry.phase != phase || entry.manual_restart_pending || entry.next_restart_at_ms.is_some() {
                        botting_edit(&session, uid, |a| {
                            a.phase = phase;
                            a.manual_restart_pending = false;
                            a.next_restart_at_ms = None;
                        });
                        changed = true;
                    }
                    continue;
                }
                let due = entry.next_restart_at_ms.map_or(true, |at| now >= at);
                if !entry.manual_restart_pending {
                    if is_main {
                        let phase = if has_client {
                            "running-player"
                        } else if matches!(entry.phase, "queued-player" | "launching") {
                            entry.phase
                        } else {
                            "queued-player"
                        };
                        if entry.phase != phase || entry.next_restart_at_ms.is_some() {
                            botting_edit(&session, uid, |a| {
                                a.phase = phase;
                                a.next_restart_at_ms = None;
                            });
                            changed = true;
                        }
                        continue;
                    }
                    if entry.next_restart_at_ms.is_none() {
                        let next = now.saturating_add(cfg.roll_interval_ms());
                        botting_edit(&session, uid, |a| a.next_restart_at_ms = Some(next));
                        changed = true;
                        continue;
                    }
                }
                if !due {
                    continue;
                }

                // Time to reopen this account. A 429 cooldown waits first.
                if let Some(&until) = cooldowns.get(&uid) {
                    if now < until {
                        if entry.phase != "retry-backoff" || entry.next_restart_at_ms != Some(until) {
                            botting_edit(&session, uid, |a| {
                                a.phase = "retry-backoff";
                                a.next_restart_at_ms = Some(until);
                            });
                            changed = true;
                        }
                        continue;
                    }
                }
                botting_edit(&session, uid, |a| a.phase = "restarting");
                emit_botting_status(&app);
                let spacing = cfg.roll_launch_delay_seconds();
                if botting_until_stopped(&stop, wait_for_launch_slot(&mut last_launch, spacing)).await.is_none() {
                    break 'session;
                }
                let count = restarts.entry(uid).or_insert(0);
                *count += 1;
                emit_launch_log(
                    &app,
                    uid,
                    "info",
                    "rejoin",
                    log_msg!("Restarting the account (restart #{{number}} this session)", number = *count),
                );
                let kept_schedule = if entry.manual_restart_keep_schedule && !is_main {
                    entry.manual_restart_saved_next_restart_at_ms
                } else {
                    None
                };

                // Only this account's own client is closed before it reopens.
                if !botting_close_own_client(&app, &session, &cfg, uid).await {
                    continue;
                }
                tokio::time::sleep(Duration::from_millis(450)).await;
                if stop.load(Ordering::SeqCst) || !botting_memory_wait(&app, uid, &stop).await {
                    break 'session;
                }
                let Some(result) = botting_launch_once(&app, &session, &cfg, uid, is_main).await else {
                    break 'session;
                };
                botting_settle_attempt(&app, &session, &cfg, uid, result, kept_schedule, &mut cooldowns);
            }
            if changed {
                emit_botting_status(&app);
            }
            if botting_until_stopped(&stop, tokio::time::sleep(Duration::from_secs(1))).await.is_none() {
                break;
            }
        }
    }

    let ours = BOTTING_MANAGER.get_session().is_some_and(|s| s.id == session.id);
    if ours {
        BOTTING_MANAGER.replace_session(None);
    }
    tokio::sync::Notify::notify_waiters(&session.stopped_notify);
    emit_session_log(&app, "info", "rejoin", "Auto Rejoin is now off");
    // A session started right after this Stop is not told it stopped.
    if BOTTING_MANAGER.get_session().is_none() {
        let _ = app.emit("botting-stopped", serde_json::json!({}));
    }
    emit_botting_status(&app);
}

// ---- Windows: commands -----------------------------------------------------------------

#[cfg(target_os = "windows")]
#[tauri::command]
async fn start_botting_mode(
    app: tauri::AppHandle,
    _accounts: tauri::State<'_, AccountStore>,
    ini: tauri::State<'_, SettingsStore>,
    user_ids: Vec<i64>,
    place_id: i64,
    job_id: String,
    launch_data: String,
    player_user_ids: Vec<i64>,
    interval_minutes: i64,
    launch_delay_seconds: i64,
    player_grace_minutes: i64,
    adopt_running: Option<bool>,
    interval_max_minutes: Option<i64>,
    launch_delay_max_seconds: Option<i64>,
) -> Result<BottingStatusPayload, String> {
    let wanted = data::botting_last::SavedRejoin {
        user_ids,
        player_user_ids,
        place_id,
        job_id,
        launch_data,
        interval_minutes,
        interval_max_minutes: interval_max_minutes.unwrap_or(0),
        launch_delay_seconds,
        launch_delay_max_seconds: launch_delay_max_seconds.unwrap_or(0),
        player_grace_minutes,
        adopt_running: adopt_running.unwrap_or(false),
    };
    start_botting_with(app, ini.inner(), wanted, false).await
}

/// The whole start, shared by the screen's command and the phone. With
/// `only_if_idle` (the phone) a running session is never replaced: starting
/// stops the previous one, and the phone must not end a session it did not
/// begin. On success the configuration is saved as the last one (Q10).
#[cfg(target_os = "windows")]
async fn start_botting_with(
    app: tauri::AppHandle,
    ini: &SettingsStore,
    wanted: data::botting_last::SavedRejoin,
    only_if_idle: bool,
) -> Result<BottingStatusPayload, String> {
    let data::botting_last::SavedRejoin {
        user_ids,
        player_user_ids,
        place_id,
        job_id,
        launch_data,
        interval_minutes,
        interval_max_minutes,
        launch_delay_seconds,
        launch_delay_max_seconds,
        player_grace_minutes,
        adopt_running,
    } = wanted;
    let (interval_max_minutes, launch_delay_max_seconds, adopt_running) = (Some(interval_max_minutes), Some(launch_delay_max_seconds), Some(adopt_running));
    if only_if_idle && BOTTING_MANAGER.get_session().is_some() {
        return Err("Auto Rejoin is already running".to_string());
    }
    let selection = botting_selection(user_ids)?;
    if place_id <= 0 {
        return Err("Place ID must be greater than 0".to_string());
    }
    // Rule nº 1: Multi Roblox off is turned on, never a reason to refuse.
    if !ini.get_bool("General", "EnableMultiRbx") {
        let _ = ini.set("General", "EnableMultiRbx", "true");
    }
    let mains = botting_player_set(&selection, player_user_ids)?;

    // One session at a time: the previous one is asked to stop and given up
    // to 2 s to say it did.
    if let Some(previous) = BOTTING_MANAGER.get_session() {
        let finished = previous.stopped_notify.notified();
        tokio::pin!(finished);
        finished.as_mut().enable();
        previous.stop_flag.store(true, Ordering::SeqCst);
        let _ = tokio::time::timeout(Duration::from_secs(2), finished).await;
        if BOTTING_MANAGER.get_session().is_some_and(|s| s.id == previous.id) {
            BOTTING_MANAGER.replace_session(None);
        }
    }

    let (retry_max, retry_base_seconds, default_grace) = botting_retry_config(&ini);
    let interval = clamp_botting_interval_minutes(interval_minutes);
    let spacing = clamp_botting_launch_delay_seconds(launch_delay_seconds);
    let entries: HashMap<i64, BottingAccountRuntime> = selection
        .iter()
        .map(|&uid| {
            let is_main = mains.contains(&uid);
            let phase = if is_main { "queued-player" } else { "queued" };
            (uid, botting_new_entry(uid, is_main, phase, None))
        })
        .collect();
    let account_count = selection.len();
    let config = BottingConfig {
        user_ids: selection,
        place_id,
        job_id,
        launch_data,
        player_user_ids: mains,
        interval_minutes: interval,
        interval_max_minutes: botting_interval_max_minutes(interval_max_minutes, interval),
        launch_delay_seconds: spacing,
        launch_delay_max_seconds: botting_launch_delay_max_seconds(launch_delay_max_seconds, spacing),
        retry_max,
        retry_base_seconds,
        player_grace_minutes: resolve_player_grace_minutes(player_grace_minutes, default_grace),
        adopt_running: adopt_running.unwrap_or(false),
    };
    // The last start, as the session really runs it: the phone reuses exactly this.
    data::botting_last::save(&data::settings::get_runtime_data_dir(), &config.to_saved());
    let session = BottingSession {
        id: BOTTING_MANAGER.next_session_id(),
        stop_flag: Arc::new(AtomicBool::new(false)),
        stopped_notify: Arc::new(tokio::sync::Notify::new()),
        started_at_ms: now_ms(),
        config: Arc::new(Mutex::new(config)),
        accounts: Arc::new(Mutex::new(entries)),
    };
    BOTTING_MANAGER.replace_session(Some(session.clone()));
    emit_session_log(
        &app,
        "info",
        "rejoin",
        log_msg!(
            "Auto Rejoin started — {{accounts}} account(s), place {{placeId}}, {{minutes}} min cycle, {{seconds}}s between launches",
            accounts = account_count,
            placeId = place_id,
            minutes = interval,
            seconds = spacing
        ),
    );
    emit_botting_status(&app);
    tauri::async_runtime::spawn(run_botting_session(app.clone(), session));
    Ok(current_botting_status())
}

/// Stops the session right away. With `close_bot_accounts`, closes the alts of
/// this session one by one through the tracker, off the screen's thread (D4):
/// never a main, never a client outside the session.
#[cfg(target_os = "windows")]
#[tauri::command]
async fn stop_botting_mode(app: tauri::AppHandle, close_bot_accounts: bool) -> Result<(), String> {
    stop_botting_with(app, close_bot_accounts, None).await.map_err(|_| "Auto Rejoin was not stopped".to_string())
}

/// The whole stop, shared by the screen's command and the phone. With `only_if`
/// (the phone) the session is stopped only when **every** account in it passes;
/// otherwise nothing is stopped and nothing is closed (`Err`). The check, the
/// stop switch and the list of alts to close are all read under the session's
/// own lock, so an account added from the PC cannot slip in between.
#[cfg(target_os = "windows")]
async fn stop_botting_with(app: tauri::AppHandle, close_bot_accounts: bool, only_if: Option<&(dyn Fn(i64) -> bool + Sync)>) -> Result<(), ()> {
    let Some(session) = BOTTING_MANAGER.get_session() else {
        let _ = app.emit("botting-stopped", serde_json::json!({}));
        emit_botting_status(&app);
        return Ok(());
    };
    let alts = match session.config.lock() {
        Ok(cfg) => {
            if only_if.is_some_and(|ok| !cfg.user_ids.iter().all(|id| ok(*id))) {
                return Err(());
            }
            session.stop_flag.store(true, Ordering::SeqCst);
            if close_bot_accounts {
                botting_alts_to_close(&cfg.user_ids, &cfg.player_user_ids)
            } else {
                Vec::new()
            }
        }
        Err(_) => {
            if only_if.is_some() {
                return Err(());
            }
            session.stop_flag.store(true, Ordering::SeqCst);
            Vec::new()
        }
    };
    if BOTTING_MANAGER.get_session().is_some_and(|s| s.id == session.id) {
        BOTTING_MANAGER.replace_session(None);
    }
    let _ = app.emit("botting-stopped", serde_json::json!({}));
    emit_botting_status(&app);
    if !alts.is_empty() {
        let closer = tauri::async_runtime::spawn_blocking(move || {
            let tracker = platform::windows::tracker();
            for uid in alts {
                tracker.kill_for_user(uid);
            }
            tracker.cleanup_dead_processes();
        });
        let _ = closer.await;
    }
    Ok(())
}

#[cfg(target_os = "windows")]
#[tauri::command]
fn get_botting_mode_status() -> Result<BottingStatusPayload, String> {
    Ok(current_botting_status())
}

/// Puts more accounts into the running session, always as alts at the end of
/// the order. Nobody is closed or reopened now.
#[cfg(target_os = "windows")]
#[tauri::command]
fn add_botting_accounts(
    app: tauri::AppHandle,
    accounts: tauri::State<'_, AccountStore>,
    user_ids: Vec<i64>,
) -> Result<BottingStatusPayload, String> {
    let session = BOTTING_MANAGER.get_session().ok_or("Auto Rejoin is off")?;
    let wanted = dedupe_preserving_order(user_ids);
    if wanted.is_empty() {
        return Err("Select at least one account to add".to_string());
    }
    let known: HashSet<i64> = accounts.get_all()?.iter().map(|a| a.user_id).collect();
    if let Some(missing) = wanted.iter().find(|id| !known.contains(id)) {
        return Err(format!("Account {missing} not found"));
    }
    {
        let mut cfg = session.config.lock().map_err(|e| e.to_string())?;
        let fresh: Vec<i64> = wanted.into_iter().filter(|id| !cfg.user_ids.contains(id)).collect();
        if fresh.is_empty() {
            return Err("Auto Rejoin already has every selected account".to_string());
        }
        let tracker = platform::windows::tracker();
        let now = now_ms();
        let slot_ms = (cfg.launch_delay_seconds as i64).saturating_mul(1000);
        let mut map = session.accounts.lock().map_err(|e| e.to_string())?;
        for uid in fresh {
            let (phase, next) = botting_add_schedule(tracker.get_pid(uid).is_some(), now, cfg.roll_interval_ms(), slot_ms);
            cfg.user_ids.push(uid);
            map.insert(uid, botting_new_entry(uid, false, phase, next));
        }
    }
    emit_botting_status(&app);
    Ok(current_botting_status())
}

/// Replaces the set of mains of the running session.
#[cfg(target_os = "windows")]
#[tauri::command]
fn set_botting_player_accounts(app: tauri::AppHandle, player_user_ids: Vec<i64>) -> Result<BottingStatusPayload, String> {
    let session = BOTTING_MANAGER.get_session().ok_or("Auto Rejoin is off")?;
    {
        let mut cfg = session.config.lock().map_err(|e| e.to_string())?;
        if player_user_ids.iter().any(|id| !cfg.user_ids.contains(id)) {
            return Err("Main Account must be one of the Auto Rejoin accounts".to_string());
        }
        let mains: HashSet<i64> = player_user_ids.into_iter().collect();
        cfg.player_user_ids = mains.clone();
        let grace_ms = (cfg.player_grace_minutes as i64).saturating_mul(60_000);
        let tracker = platform::windows::tracker();
        let now = now_ms();
        let mut map = session.accounts.lock().map_err(|e| e.to_string())?;
        for (uid, a) in map.iter_mut() {
            let has_client = tracker.get_pid(*uid).is_some();
            if mains.contains(uid) {
                a.is_player = true;
                a.disconnected = false;
                a.manual_restart_pending = false;
                a.manual_restart_keep_schedule = false;
                a.manual_restart_saved_next_restart_at_ms = None;
                a.retry_count = 0;
                a.last_error = None;
                a.player_grace_until_ms = None;
                a.next_restart_at_ms = None;
                a.phase = if has_client { "running-player" } else { "queued-player" };
            } else if a.is_player {
                a.is_player = false;
                a.manual_restart_pending = false;
                a.manual_restart_keep_schedule = false;
                a.manual_restart_saved_next_restart_at_ms = None;
                a.retry_count = 0;
                a.last_error = None;
                if has_client {
                    let until = now.saturating_add(grace_ms);
                    a.phase = "player-grace";
                    a.player_grace_until_ms = Some(until);
                    a.next_restart_at_ms = Some(until);
                } else {
                    a.phase = "queued";
                    a.player_grace_until_ms = None;
                    a.next_restart_at_ms = Some(now);
                }
            }
        }
    }
    emit_botting_status(&app);
    Ok(current_botting_status())
}

/// One action from a row of the live list. Closing, when the action closes,
/// is this account's tracked client only.
#[cfg(target_os = "windows")]
#[tauri::command]
async fn botting_account_action(
    app: tauri::AppHandle,
    user_id: i64,
    action: BottingAccountAction,
) -> Result<BottingStatusPayload, String> {
    let session = BOTTING_MANAGER.get_session().ok_or("Auto Rejoin is off")?;
    let cfg = botting_snapshot(&session).ok_or("Auto Rejoin is off")?;
    if !cfg.user_ids.contains(&user_id) {
        return Err("Account is not part of the current Auto Rejoin session".to_string());
    }
    let (disconnect, close, restart_client, restart_loop) = botting_action_flags(&action);
    let main_refusal = "Main accounts cannot be disconnected; remove them from Main Accounts first";
    if disconnect && cfg.player_user_ids.contains(&user_id) {
        return Err(main_refusal.to_string());
    }
    let before = botting_entry(&session, user_id)
        .ok_or("Account runtime is missing for the current Auto Rejoin session")?;
    if disconnect && before.is_player {
        return Err(main_refusal.to_string());
    }

    let tracker = platform::windows::tracker();
    if close {
        tracker.kill_for_user_async(user_id).await;
    }
    let has_client = tracker.get_pid(user_id).is_some();
    let open_after = !close && has_client;
    let now = now_ms();
    let fallback_next = now.saturating_add(cfg.roll_interval_ms());
    let found = botting_edit(&session, user_id, |a| {
        a.retry_count = 0;
        a.last_error = None;
        a.player_grace_until_ms = None;
        a.disconnected = disconnect;
        a.manual_restart_pending = restart_client || restart_loop;
        a.manual_restart_keep_schedule = restart_client && !a.is_player;
        a.manual_restart_saved_next_restart_at_ms = if a.manual_restart_keep_schedule { a.next_restart_at_ms } else { None };
        if a.disconnected {
            a.next_restart_at_ms = None;
            a.phase = if open_after { "disconnected-running" } else { "disconnected" };
        } else if a.manual_restart_pending {
            a.next_restart_at_ms = Some(now);
            a.phase = "restarting";
        } else if a.is_player {
            a.next_restart_at_ms = None;
            a.phase = if open_after { "running-player" } else { "queued-player" };
        } else if close && before.disconnected {
            a.next_restart_at_ms = Some(now);
            a.phase = "restarting";
        } else {
            let next = a.next_restart_at_ms.unwrap_or(fallback_next);
            a.next_restart_at_ms = Some(next);
            a.phase = if next <= now { "queued" } else { "waiting-rejoin" };
        }
    });
    if !found {
        return Err("Account runtime is missing for the current Auto Rejoin session".to_string());
    }
    emit_botting_status(&app);
    Ok(current_botting_status())
}

// ---- other platforms: Auto Rejoin is Windows-only -------------------------------------

#[cfg(not(target_os = "windows"))]
#[tauri::command]
async fn start_botting_mode(
    _user_ids: Vec<i64>,
    _place_id: i64,
    _job_id: String,
    _launch_data: String,
    _player_user_ids: Vec<i64>,
    _interval_minutes: i64,
    _launch_delay_seconds: i64,
    _player_grace_minutes: i64,
    _adopt_running: Option<bool>,
    _interval_max_minutes: Option<i64>,
    _launch_delay_max_seconds: Option<i64>,
) -> Result<BottingStatusPayload, String> {
    Err("Auto Rejoin is only supported on Windows".to_string())
}

#[cfg(not(target_os = "windows"))]
#[tauri::command]
async fn stop_botting_mode(_close_bot_accounts: bool) -> Result<(), String> {
    Ok(())
}

#[cfg(not(target_os = "windows"))]
#[tauri::command]
fn get_botting_mode_status() -> Result<BottingStatusPayload, String> {
    Ok(BottingStatusPayload::default())
}

#[cfg(not(target_os = "windows"))]
#[tauri::command]
fn add_botting_accounts(_user_ids: Vec<i64>) -> Result<BottingStatusPayload, String> {
    Err("Auto Rejoin is only supported on Windows".to_string())
}

#[cfg(not(target_os = "windows"))]
#[tauri::command]
fn set_botting_player_accounts(_player_user_ids: Vec<i64>) -> Result<BottingStatusPayload, String> {
    Ok(BottingStatusPayload::default())
}

#[cfg(not(target_os = "windows"))]
#[tauri::command]
async fn botting_account_action(_user_id: i64, _action: BottingAccountAction) -> Result<BottingStatusPayload, String> {
    Ok(BottingStatusPayload::default())
}


#[cfg(test)]
mod botting_crash_tests {
    use super::*;

    /// Relatos de 08/11/2026: cliente de alt que fechava sozinho só voltava no
    /// próximo ciclo do Auto Rejoin, que pode ser horas depois.
    #[test]
    fn a_client_that_died_alone_is_restarted() {
        // Nunca foi visto aberto: pode estar abrindo ainda.
        assert!(!botting_client_died(None, false, false));
        assert!(botting_client_died(Some(10), false, false));
        // O próprio Auto Rejoin, ou a pessoa, fechou.
        assert!(!botting_client_died(Some(10), true, false));
        // Fechado por doente (travado, memória): conta como queda.
        assert!(botting_client_died(Some(10), true, true));
    }

    #[test]
    fn a_client_that_keeps_dying_waits_longer() {
        assert_eq!(botting_crash_restart_delay_ms(10 * 60_000), BOTTING_CRASH_RESTART_MS);
        assert_eq!(botting_crash_restart_delay_ms(30_000), BOTTING_CRASH_LOOP_RESTART_MS);
    }

    /// Teste real de 20/11/2026: a regra de título do Watcher fechou duas alts
    /// (fechamento "como doente", D2) e o console disse "The client closed by
    /// itself". A volta em 10–60 s é a decisão D2; a frase é que mentia.
    #[test]
    fn a_client_the_watcher_closed_is_not_reported_as_closed_by_itself() {
        assert_eq!(botting_drop_cause(None, false, false), None);
        assert_eq!(botting_drop_cause(None, true, true), None);
        assert_eq!(botting_drop_cause(Some(10), true, false), None);
        assert_eq!(botting_drop_cause(Some(10), false, false), Some(BottingDropCause::ClosedByItself));
        assert_eq!(botting_drop_cause(Some(10), true, true), Some(BottingDropCause::ClosedByWatcher));
        // O fechamento "como doente" passa pelo kill do app, mas mesmo sem a
        // marca de "fechado pelo app" quem manda é a marca do Watcher.
        assert_eq!(botting_drop_cause(Some(10), false, true), Some(BottingDropCause::ClosedByWatcher));
        // Mesma regra de queda de antes: a causa só existe quando houve queda.
        for seen in [None, Some(10)] {
            for by_app in [false, true] {
                for unhealthy in [false, true] {
                    assert_eq!(
                        botting_drop_cause(seen, by_app, unhealthy).is_some(),
                        botting_client_died(seen, by_app, unhealthy)
                    );
                }
            }
        }
        let src = include_str!("botting.rs");
        let prod = &src[..src.find("#[cfg(test)]\nmod botting_crash_tests").unwrap()];
        assert!(prod.contains("\"Client closed by the Watcher: restarting the account in {{seconds}}s\""));
        assert!(prod.contains("\"The client closed by itself: restarting the account in {{seconds}}s\""));
    }

    /// Teste real de 20/11/2026: com "A game I pick" (sem adoção) a primeira
    /// passagem abria um cliente novo para cada alt sem fechar o que ela já
    /// tinha aberto; o velho tomava "joined from another device" e ficava
    /// aberto, sem dono. Só a alt troca o PRÓPRIO cliente; main nunca é fechada.
    #[cfg(target_os = "windows")]
    /// Foto de processos que falha não é "nenhum cliente aberto": a primeira
    /// passada espera a foto boa em vez de lançar um segundo cliente.
    #[tokio::test]
    async fn the_first_pass_waits_for_a_readable_process_list() {
        let stop = AtomicBool::new(false);
        let mut reads = 0;
        let mut warned = 0;
        let pids = botting_read_running_pids(
            &stop,
            || {
                reads += 1;
                (reads == 12).then(|| vec![4242])
            },
            Duration::from_millis(1),
            || warned += 1,
        )
        .await;
        assert_eq!(pids, Some(vec![4242]));
        assert_eq!(reads, 12);
        assert_eq!(warned, 1, "the warning is given once, not at every failed read");
    }

    #[tokio::test]
    async fn stop_ends_the_wait_for_the_process_list() {
        let stop = AtomicBool::new(false);
        let mut reads = 0;
        let pids = botting_read_running_pids(
            &stop,
            || {
                reads += 1;
                if reads == 3 {
                    stop.store(true, Ordering::SeqCst);
                }
                None
            },
            Duration::from_millis(1),
            || {},
        )
        .await;
        assert_eq!(pids, None);
    }

    /// O laço de cada segundo: sem foto, a passada não mexe em ninguém (nem
    /// agenda reinício de "fechou sozinho"), dorme e tenta de novo.
    #[test]
    fn the_loop_skips_a_second_without_a_process_snapshot() {
        let src = include_str!("botting.rs");
        let prod = &src[..src.find("mod botting_crash_tests").unwrap()];
        let session = &prod[prod.find("async fn run_botting_session(").unwrap()..];
        assert!(!session.contains("platform::windows::get_roblox_pids()"), "the session decides on try_get_roblox_pids");
        let guard = session
            .find("let Some(running_pids) = platform::windows::try_get_roblox_pids() else")
            .expect("the loop reads the list with try_get_roblox_pids");
        let first_use = session.find("botting_drop_cause(").unwrap();
        assert!(guard < first_use, "the guard comes before any drop decision");
        let arm = &session[guard..guard + session[guard..].find("snapshot_failures = 0;").unwrap()];
        assert!(arm.contains("botting_warn_process_list(&app)"), "the Console hears of 10 failed reads in a row");
        assert!(arm.contains("tokio::time::sleep(Duration::from_secs(1))"), "no busy loop");
        assert!(arm.contains("continue;"));
        assert!(!arm.contains("seen.remove"), "no decision on a failed snapshot");
    }

    #[test]
    fn the_first_pass_replaces_only_an_alts_own_client() {
        assert!(botting_first_pass_replaces_own_client(false, true));
        assert!(!botting_first_pass_replaces_own_client(false, false));
        assert!(!botting_first_pass_replaces_own_client(true, true), "a main is never closed");
        assert!(!botting_first_pass_replaces_own_client(true, false));

        let src = include_str!("botting.rs");
        let prod = &src[..src.find("#[cfg(test)]\nmod botting_crash_tests").unwrap()];
        let start = prod.find("async fn run_botting_session(").unwrap();
        let session = &prod[start..];
        let session = &session[..session.find("\n}\n").unwrap()];
        let launch_arm = &session[session.find("BottingFirstPass::Launch =>").unwrap()..];
        let launch_arm = &launch_arm[..launch_arm.find("// The loop:").unwrap()];
        let replace = launch_arm
            .find("botting_first_pass_replaces_own_client(")
            .expect("the first pass decides whether to replace the alt's client");
        let close = launch_arm.find("botting_close_own_client(").expect("the first pass closes the alt's own client");
        let launch = launch_arm.find("botting_launch_once(").unwrap();
        assert!(replace < close && close < launch, "closed before the new one opens");
        // Primeira passagem e laço fecham pelo mesmo caminho.
        assert_eq!(session.matches("botting_close_own_client(").count(), 2);
        let helper_at = prod.find("async fn botting_close_own_client(").unwrap();
        let helper = &prod[helper_at..];
        let helper = &helper[..helper.find("\n}\n").unwrap()];
        // Só a própria conta, pelo tracker: nada de varrer processos.
        assert!(helper.contains("kill_for_user_graceful_async(uid, 4500)"));
        for forbidden in ["get_roblox_pids", "kill_process", "kill_all", "close_all"] {
            assert!(!helper.contains(forbidden), "the helper must not use {forbidden}");
        }
    }
}

#[cfg(test)]
mod botting_command_tests {
    use super::*;

    #[allow(dead_code)]
    fn temp_settings(tag: &str) -> SettingsStore {
        // Process, a counter and the time: two tests of the same run never share
        // a file, nor does a later run pick up one left behind.
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let unique = format!("{}-{n}-{}", std::process::id(), now_ms());
        SettingsStore::new(std::env::temp_dir().join(format!("ram-botting-{tag}-{unique}.ini")))
    }

    // ---- dedupe_preserving_order -------------------------------------------

    #[test]
    fn dedupe_preserving_order_keeps_the_first_occurrence_in_order() {
        assert_eq!(
            dedupe_preserving_order(vec![30, 10, 30, 20, 10]),
            vec![30, 10, 20]
        );
    }

    #[test]
    fn botting_selection_accepts_a_single_account() {
        // Antes o mínimo era duas contas: quem tinha uma alt só não ligava o
        // Auto Rejoin. Uma conta = uma alt que é reaberta no intervalo.
        assert_eq!(botting_selection(vec![7]), Ok(vec![7]));
        assert_eq!(botting_selection(vec![7, 7]), Ok(vec![7]));
        assert_eq!(botting_selection(vec![3, 7, 3]), Ok(vec![3, 7]));
        assert!(botting_selection(vec![]).is_err());
    }

    #[test]
    fn dedupe_preserving_order_handles_empty_and_single_selections() {
        assert_eq!(dedupe_preserving_order(vec![]), Vec::<i64>::new());
        assert_eq!(dedupe_preserving_order(vec![7]), vec![7]);
        assert_eq!(dedupe_preserving_order(vec![7, 7, 7]), vec![7]);
    }

    #[test]
    fn dedupe_preserving_order_does_not_filter_out_odd_ids() {
        // Filtering non-positive ids is not this helper's job; Botting Mode
        // validates membership separately.
        assert_eq!(
            dedupe_preserving_order(vec![0, -1, i64::MIN, i64::MAX, 0]),
            vec![0, -1, i64::MIN, i64::MAX]
        );
    }

    #[test]
    fn dedupe_preserving_order_scales_to_a_large_selection() {
        let mut input: Vec<i64> = (1..=500).collect();
        input.extend(1..=500);
        let deduped = dedupe_preserving_order(input);
        assert_eq!(deduped.len(), 500);
        assert_eq!(deduped[0], 1);
        assert_eq!(deduped[499], 500);
    }

    // ---- botting_player_set -------------------------------------------------

    #[cfg(target_os = "windows")]
    #[test]
    fn botting_player_set_accepts_players_inside_the_selection() {
        let set = botting_player_set(&[1, 2, 3], vec![1, 3]).unwrap();
        assert_eq!(set.len(), 2);
        assert!(set.contains(&1));
        assert!(set.contains(&3));
        assert!(!set.contains(&2));
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn botting_player_set_is_empty_when_no_player_is_chosen() {
        assert!(botting_player_set(&[1, 2], vec![]).unwrap().is_empty());
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn botting_player_set_dedupes_repeated_player_ids() {
        let set = botting_player_set(&[1, 2], vec![2, 2, 2]).unwrap();
        assert_eq!(set.len(), 1);
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn botting_player_set_rejects_a_player_outside_the_selection() {
        // Otherwise the account would be marked "player" but never launched.
        assert_eq!(
            botting_player_set(&[1, 2], vec![9]).unwrap_err(),
            "Main Account must be one of the selected accounts"
        );
        assert!(botting_player_set(&[], vec![1]).is_err());
    }

    // ---- botting_retry_config -----------------------------------------------

    #[cfg(target_os = "windows")]
    #[test]
    fn botting_retry_config_uses_the_shipped_defaults() {
        let settings = temp_settings("retry-defaults");
        assert_eq!(botting_retry_config(&settings), (6, 8, 15));
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn botting_retry_config_clamps_each_value_into_its_range() {
        let settings = temp_settings("retry-clamp-high");
        settings.set("General", "BottingRetryMax", "9999").unwrap();
        settings
            .set("General", "BottingRetryBaseSeconds", "9999")
            .unwrap();
        settings
            .set("General", "BottingPlayerGraceMinutes", "9999")
            .unwrap();
        assert_eq!(botting_retry_config(&settings), (20, 120, 90));

        let settings = temp_settings("retry-clamp-low");
        settings.set("General", "BottingRetryMax", "-5").unwrap();
        settings
            .set("General", "BottingRetryBaseSeconds", "0")
            .unwrap();
        settings
            .set("General", "BottingPlayerGraceMinutes", "-1")
            .unwrap();
        assert_eq!(botting_retry_config(&settings), (1, 5, 1));
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn botting_retry_config_falls_back_to_defaults_for_unparsable_values() {
        let settings = temp_settings("retry-garbage");
        settings.set("General", "BottingRetryMax", "many").unwrap();
        settings
            .set("General", "BottingRetryBaseSeconds", "8.5")
            .unwrap();
        assert_eq!(botting_retry_config(&settings), (6, 8, 15));
    }

    // ---- clamps -------------------------------------------------------------

    #[cfg(target_os = "windows")]
    #[test]
    fn clamp_botting_interval_minutes_keeps_10_to_480() {
        assert_eq!(clamp_botting_interval_minutes(19), 19);
        assert_eq!(clamp_botting_interval_minutes(10), 10);
        assert_eq!(clamp_botting_interval_minutes(120), 120);
        assert_eq!(clamp_botting_interval_minutes(480), 480);
        assert_eq!(clamp_botting_interval_minutes(481), 480);
        assert_eq!(clamp_botting_interval_minutes(9), 10);
        assert_eq!(clamp_botting_interval_minutes(0), 10);
        assert_eq!(clamp_botting_interval_minutes(-100), 10);
        assert_eq!(clamp_botting_interval_minutes(100_000), 480);
        assert_eq!(clamp_botting_interval_minutes(i64::MAX), 480);
        assert_eq!(clamp_botting_interval_minutes(i64::MIN), 10);
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn clamp_botting_launch_delay_seconds_keeps_5_to_120() {
        assert_eq!(clamp_botting_launch_delay_seconds(20), 20);
        assert_eq!(clamp_botting_launch_delay_seconds(5), 5);
        assert_eq!(clamp_botting_launch_delay_seconds(120), 120);
        assert_eq!(clamp_botting_launch_delay_seconds(0), 5);
        assert_eq!(clamp_botting_launch_delay_seconds(-1), 5);
        assert_eq!(clamp_botting_launch_delay_seconds(i64::MAX), 120);
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn resolve_player_grace_minutes_uses_the_default_for_zero_or_negative() {
        assert_eq!(resolve_player_grace_minutes(0, 15), 15);
        assert_eq!(resolve_player_grace_minutes(-30, 15), 15);
        assert_eq!(resolve_player_grace_minutes(i64::MIN, 42), 42);
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn resolve_player_grace_minutes_clamps_an_explicit_request() {
        assert_eq!(resolve_player_grace_minutes(30, 15), 30);
        assert_eq!(resolve_player_grace_minutes(1, 15), 1);
        assert_eq!(resolve_player_grace_minutes(90, 15), 90);
        assert_eq!(resolve_player_grace_minutes(9999, 15), 90);
        assert_eq!(resolve_player_grace_minutes(i64::MAX, 15), 90);
    }

    // ---- 429 backoff --------------------------------------------------------

    #[cfg(target_os = "windows")]
    #[test]
    fn botting_429_delay_seconds_enforces_the_45_second_floor() {
        assert_eq!(botting_429_delay_seconds(5, 20), 45);
        assert_eq!(botting_429_delay_seconds(0, 5), 45);
        assert_eq!(botting_429_delay_seconds(-100, 5), 45);
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn botting_429_delay_seconds_also_enforces_two_launch_slots() {
        // With a 120s launch delay the retry must wait at least 240s, well past
        // the 45s floor.
        assert_eq!(botting_429_delay_seconds(45, 120), 240);
        assert_eq!(botting_429_delay_seconds(300, 120), 300);
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn botting_429_delay_seconds_does_not_overflow_on_absurd_input() {
        assert_eq!(botting_429_delay_seconds(i64::MAX, 10), i64::MAX);
        // A launch delay past `i64::MAX` wraps negative on the cast and the
        // 45s floor takes over, so the result stays sane instead of panicking.
        // Unreachable in practice: the delay is clamped to 5..=120 on start.
        assert_eq!(botting_429_delay_seconds(1, u64::MAX), 45);
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn botting_close_failure_delay_seconds_stays_between_6_and_300() {
        // Small base, small launch delay -> the 6s floor.
        assert_eq!(botting_close_failure_delay_seconds(5, 1, 6, 1), 6);
        // Two launch slots win over the exponential backoff.
        assert_eq!(botting_close_failure_delay_seconds(5, 1, 6, 60), 120);
        // Ceiling holds even with a huge launch delay.
        assert_eq!(botting_close_failure_delay_seconds(120, 20, 20, 120), 300);
        assert_eq!(botting_close_failure_delay_seconds(5, 1, 6, u64::MAX), 300);
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn botting_close_failure_delay_seconds_grows_with_the_retry_count() {
        let first = botting_close_failure_delay_seconds(8, 1, 6, 5);
        let third = botting_close_failure_delay_seconds(8, 3, 6, 5);
        assert!(third > first, "{third} should be larger than {first}");
    }

    // ---- botting_add_schedule ----------------------------------------------

    #[cfg(target_os = "windows")]
    #[test]
    fn botting_add_schedule_gives_a_running_client_a_full_interval() {
        let (phase, due) = botting_add_schedule(true, 1_000, 60_000, 5_000);
        assert_eq!(phase, "running");
        assert_eq!(due, Some(61_000));
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn botting_add_schedule_queues_an_idle_account_after_one_launch_slot() {
        let (phase, due) = botting_add_schedule(false, 1_000, 60_000, 5_000);
        assert_eq!(phase, "queued");
        assert_eq!(due, Some(6_000));
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn botting_add_schedule_saturates_instead_of_overflowing() {
        let (_, due) = botting_add_schedule(true, i64::MAX, 60_000, 5_000);
        assert_eq!(due, Some(i64::MAX));
        let (_, due) = botting_add_schedule(false, i64::MAX, 60_000, i64::MAX);
        assert_eq!(due, Some(i64::MAX));
    }

    // ---- adocao de conta ja em jogo -----------------------------------------

    /// Ligar o Botting em contas que ja estavam jogando derrubava todas elas:
    /// a primeira passagem fecha o cliente e abre outro no place da sessao. Em
    /// modo adocao, quem ja esta em jogo fica de pe e so entra no ciclo no
    /// primeiro vencimento do intervalo.
    #[cfg(target_os = "windows")]
    #[test]
    fn adopting_keeps_the_client_that_is_already_running() {
        assert_eq!(botting_first_pass(true, true, false), BottingFirstPass::Adopt);
        // Sem cliente aberto nao ha o que adotar: lanca como sempre.
        assert_eq!(botting_first_pass(true, false, false), BottingFirstPass::Launch);
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn without_adoption_the_old_behaviour_is_untouched() {
        assert_eq!(botting_first_pass(false, true, false), BottingFirstPass::Launch);
        assert_eq!(botting_first_pass(false, false, false), BottingFirstPass::Launch);
    }

    /// Conta desconectada fica fora do ciclo, adotando ou nao — senao o modo
    /// adocao ressuscitaria quem o usuario tirou de proposito.
    #[cfg(target_os = "windows")]
    #[test]
    fn a_disconnected_account_is_never_launched_nor_adopted() {
        for adopt in [true, false] {
            for running in [true, false] {
                assert_eq!(
                    botting_first_pass(adopt, running, true),
                    BottingFirstPass::Disconnected,
                    "adopt={adopt} running={running}"
                );
            }
        }
    }

    // ---- botting_action_flags ----------------------------------------------

    #[cfg(target_os = "windows")]
    #[test]
    fn botting_action_flags_disconnect_only_disconnects() {
        assert_eq!(
            botting_action_flags(&BottingAccountAction::Disconnect),
            (true, false, false, false)
        );
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn botting_action_flags_close_only_closes() {
        assert_eq!(
            botting_action_flags(&BottingAccountAction::Close),
            (false, true, false, false)
        );
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn botting_action_flags_close_disconnect_does_both() {
        assert_eq!(
            botting_action_flags(&BottingAccountAction::CloseDisconnect),
            (true, true, false, false)
        );
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn botting_action_flags_restart_actions_close_but_never_disconnect() {
        assert_eq!(
            botting_action_flags(&BottingAccountAction::RestartClient),
            (false, true, true, false)
        );
        assert_eq!(
            botting_action_flags(&BottingAccountAction::RestartLoop),
            (false, true, false, true)
        );
    }

    // ---- BottingAccountAction wire format ----------------------------------

    #[test]
    fn botting_account_action_deserializes_the_camel_case_names_the_ui_sends() {
        let parse = |s: &str| serde_json::from_str::<BottingAccountAction>(s).is_ok();
        assert!(parse("\"disconnect\""));
        assert!(parse("\"close\""));
        assert!(parse("\"closeDisconnect\""));
        assert!(parse("\"restartClient\""));
        assert!(parse("\"restartLoop\""));
        // Anything else must be rejected rather than silently mapped.
        assert!(!parse("\"CloseDisconnect\""));
        assert!(!parse("\"close_disconnect\""));
        assert!(!parse("\"\""));
        assert!(!parse("null"));
    }

    // ---- botting_tracked_version ---------------------------------------------

    /// Caso normal: old join realmente abriu a versão resolvida, e é ela que
    /// `has_version_conflict` (na fila de launch) precisa enxergar.
    #[cfg(target_os = "windows")]
    #[test]
    fn botting_tracked_version_reports_the_resolved_version_on_old_join() {
        assert_eq!(
            botting_tracked_version(true, Some("LIVE:version-aaa".to_string())),
            Some("LIVE:version-aaa".to_string())
        );
        // Old join sem versão resolvida (nem da conta, nem do catálogo): o
        // registro decide o canal, e "instalação do sistema" já é a chave
        // `None` que o tracker usa para isso.
        assert_eq!(botting_tracked_version(true, None), None);
    }

    /// A Global Constraint do plano de sync com o upstream (`CLAUDE.md`): pelo
    /// protocolo o cliente sempre abre a build de produção, então reportar uma
    /// versão de conta aqui mentiria para a guarda de conflito. Na prática
    /// `resolve_use_old_join` nunca deixa `resolved_version_id` ser `Some`
    /// junto de `use_old_join = false`, mas a função não confia nisso.
    #[cfg(target_os = "windows")]
    #[test]
    fn botting_tracked_version_never_reports_a_version_when_going_by_url() {
        assert_eq!(
            botting_tracked_version(false, Some("LIVE:version-aaa".to_string())),
            None
        );
        assert_eq!(botting_tracked_version(false, None), None);
    }

    // ---- status payload ------------------------------------------------------

    #[test]
    fn get_botting_mode_status_reports_no_session_by_default() {
        let status = get_botting_mode_status().expect("status should be readable");
        assert!(!status.active);
        assert!(status.user_ids.is_empty());
        assert!(status.accounts.is_empty());
        assert_eq!(status.started_at_ms, None);
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn current_botting_status_matches_get_botting_mode_status() {
        let direct = current_botting_status();
        let via_command = get_botting_mode_status().unwrap();
        assert_eq!(direct.active, via_command.active);
        assert_eq!(direct.user_ids, via_command.user_ids);
    }
}


/// O recurso se chama **Auto Rejoin** na tela. Por dentro tudo continua
/// `botting` — chave do `RAMSettings.ini`, comando Tauri, evento, nome de
/// arquivo, de módulo e de função — porque renomear isso apagaria a
/// configuração de quem já usa o app.
///
/// O backend também escreve texto que o usuário lê: erro que sobe para a tela
/// (`Err("...")`) e linha do console (`emit_launch_log` / `emit_session_log`).
/// É por ali que o nome antigo volta sem ninguém notar, porque nada no
/// frontend cobre string que nasce no Rust. Esta varredura fecha esse lado.
#[cfg(test)]
mod auto_rejoin_naming_tests {
    /// Só o código de produção de cada arquivo: o módulo de teste cita os
    /// nomes de propósito e contaria como vazamento.
    fn producao(fonte: &'static str) -> &'static str {
        let fim = fonte.find("\n#[cfg(test)]").unwrap_or(fonte.len());
        &fonte[..fim]
    }

    /// Strings literais do fonte, com comentário de fora: em comentário o nome
    /// interno é o nome certo, e reprovar por ele forçaria a reescrever a
    /// explicação de código que continua se chamando `botting`.
    fn literais(fonte: &str) -> Vec<String> {
        let cs: Vec<char> = fonte.chars().collect();
        let mut out = Vec::new();
        let mut i = 0usize;
        while i < cs.len() {
            // Comentário de linha.
            if cs[i] == '/' && cs.get(i + 1) == Some(&'/') {
                while i < cs.len() && cs[i] != '\n' {
                    i += 1;
                }
                continue;
            }
            // Comentário de bloco.
            if cs[i] == '/' && cs.get(i + 1) == Some(&'*') {
                i += 2;
                while i + 1 < cs.len() && !(cs[i] == '*' && cs[i + 1] == '/') {
                    i += 1;
                }
                i = (i + 2).min(cs.len());
                continue;
            }
            // Literal de caractere (`'"'` enganaria o scanner de string).
            if cs[i] == '\'' && cs.get(i + 2) == Some(&'\'') && cs.get(i + 1) != Some(&'\\') {
                i += 3;
                continue;
            }
            if cs[i] == '"' {
                i += 1;
                let mut s = String::new();
                while i < cs.len() && cs[i] != '"' {
                    if cs[i] == '\\' {
                        i += 1;
                        if i < cs.len() {
                            s.push(cs[i]);
                            i += 1;
                        }
                        continue;
                    }
                    s.push(cs[i]);
                    i += 1;
                }
                i += 1;
                out.push(s);
                continue;
            }
            i += 1;
        }
        out
    }

    /// `needle` como palavra inteira: `BottingPlayer` e `supportsBotting` são
    /// nome interno legítimo e não podem reprovar a varredura.
    fn palavra_inteira(texto: &str, needle: &str) -> bool {
        let mut de = 0usize;
        while let Some(pos) = texto[de..].find(needle) {
            let ini = de + pos;
            let fim = ini + needle.len();
            let colado = |c: char| c.is_alphanumeric() || c == '_';
            let antes_livre = texto[..ini].chars().next_back().map_or(true, |c| !colado(c));
            let depois_livre = texto[fim..].chars().next().map_or(true, |c| !colado(c));
            if antes_livre && depois_livre {
                return true;
            }
            de = fim;
        }
        false
    }

    fn fontes() -> [(&'static str, &'static str); 2] {
        [
            ("botting.rs", producao(include_str!("botting.rs"))),
            ("platform_info.rs", producao(include_str!("platform_info.rs"))),
        ]
    }

    #[test]
    fn nenhuma_frase_do_backend_diz_o_nome_antigo() {
        let mut vazamentos: Vec<String> = Vec::new();
        for (arquivo, fonte) in fontes() {
            for literal in literais(fonte) {
                let frase = literal.contains(' ');
                // Fora de frase o nome minúsculo é identificador (`botting-status`,
                // `start_botting_mode`); dentro dela é texto que o usuário lê.
                let vazou = palavra_inteira(&literal, "Botting")
                    || (frase && palavra_inteira(&literal.to_lowercase(), "botting"));
                if vazou {
                    vazamentos.push(format!("{arquivo}: {literal:?}"));
                }
            }
        }
        assert!(
            vazamentos.is_empty(),
            "texto de tela ainda diz o nome antigo: {vazamentos:#?}"
        );
    }

    #[test]
    fn a_varredura_enxerga_o_fonte_e_poupa_o_nome_interno() {
        let (_, botting) = fontes()[0];
        let achados = literais(botting);
        assert!(
            achados.len() > 50,
            "sem literais a varredura passaria sempre: {}",
            achados.len()
        );
        assert!(palavra_inteira("Turn on Auto Rejoin", "Rejoin"));
        assert!(!palavra_inteira("BottingPlayerGraceMinutes", "Botting"));
        assert!(!palavra_inteira("supportsBotting", "Botting"));
        // Comentário não conta: é onde o nome interno continua valendo.
        assert!(literais("// o ciclo do Botting\nlet a = \"ok\";") == vec!["ok".to_string()]);
    }
}

// Opção Aleatório do Auto Rejoin (docs/features/random-timing.md).
#[cfg(test)]
mod botting_random_tests {
    use super::*;

    #[test]
    fn no_max_means_a_fixed_interval_and_a_fixed_delay() {
        assert_eq!(botting_interval_max_minutes(None, 19), 0);
        assert_eq!(botting_interval_max_minutes(Some(0), 19), 0);
        assert_eq!(botting_interval_max_minutes(Some(-5), 19), 0);
        assert_eq!(botting_launch_delay_max_seconds(None, 20), 0);
        assert_eq!(botting_launch_delay_max_seconds(Some(0), 20), 0);
    }

    #[test]
    fn a_max_not_above_the_minimum_is_fixed() {
        assert_eq!(botting_interval_max_minutes(Some(19), 19), 0);
        assert_eq!(botting_interval_max_minutes(Some(12), 19), 0);
        assert_eq!(botting_launch_delay_max_seconds(Some(20), 20), 0);
        assert_eq!(botting_launch_delay_max_seconds(Some(7), 20), 0);
    }

    #[test]
    fn the_max_uses_the_same_limits_as_the_minimum() {
        assert_eq!(botting_interval_max_minutes(Some(30), 19), 30);
        assert_eq!(botting_interval_max_minutes(Some(9_999), 19), 480);
        assert_eq!(botting_launch_delay_max_seconds(Some(45), 20), 45);
        assert_eq!(botting_launch_delay_max_seconds(Some(9_999), 20), 120);
    }

    #[cfg(target_os = "windows")]
    fn config(interval: u64, interval_max: u64, delay: u64, delay_max: u64) -> BottingConfig {
        BottingConfig {
            user_ids: vec![1],
            place_id: 1,
            job_id: String::new(),
            launch_data: String::new(),
            player_user_ids: HashSet::new(),
            interval_minutes: interval,
            interval_max_minutes: interval_max,
            launch_delay_seconds: delay,
            launch_delay_max_seconds: delay_max,
            retry_max: 6,
            retry_base_seconds: 8,
            player_grace_minutes: 15,
            adopt_running: false,
        }
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn a_fixed_session_rolls_exactly_the_saved_numbers() {
        let cfg = config(19, 0, 20, 0);
        for _ in 0..50 {
            assert_eq!(cfg.roll_interval_ms(), 19 * 60_000);
            assert_eq!(cfg.roll_launch_delay_seconds(), 20);
        }
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn a_random_session_rolls_inside_the_range_and_varies() {
        let cfg = config(10, 480, 5, 120);
        let intervals: Vec<i64> = (0..300).map(|_| cfg.roll_interval_ms()).collect();
        assert!(intervals.iter().all(|v| (10 * 60_000..=480 * 60_000).contains(v)));
        assert!(intervals.iter().any(|v| *v != intervals[0]));
        let delays: Vec<u64> = (0..300).map(|_| cfg.roll_launch_delay_seconds()).collect();
        assert!(delays.iter().all(|v| (5..=120).contains(v)));
        assert!(delays.iter().any(|v| *v != delays[0]));
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn the_status_tells_the_screen_the_top_of_the_range() {
        let status = BottingStatusPayload {
            interval_max_minutes: 30,
            launch_delay_max_seconds: 60,
            ..Default::default()
        };
        let json = serde_json::to_value(&status).unwrap();
        assert_eq!(json["intervalMaxMinutes"], 30);
        assert_eq!(json["launchDelayMaxSeconds"], 60);
    }
}

// Contrato do lote B06 (docs/gpl-rewrite/specs/B06-autorejoin-watcher-afk.md, §12).
#[cfg(test)]
#[path = "__contract__/b06_botting_contract_tests.rs"]
mod b06_botting_contract_tests;
