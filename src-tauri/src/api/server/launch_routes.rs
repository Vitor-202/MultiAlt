//! `LaunchAccount` and `FollowUser`: open a Roblox client for an account.
//!
//! The API launch is the short path: no launch queue, no isolation, no version
//! catalog, no launch log. The product rules still hold:
//! - the build that opens matches the channel the client will ask for (old
//!   join → the registry channel's build; protocol → production);
//! - nothing here closes another account's client (with
//!   `AutoCloseLastProcess`, only this account's own one);
//! - the Multi Roblox lock that cannot be taken is reported, never forced
//!   (the API has no way to ask "open anyway?").
//!
//! Not compiled into test binaries (see `api/server.rs`).

use super::answer;
use super::gate::check_password;
use super::reply::{Answer, Outcome};
use super::request::{ApiState, Ctx, FOLLOW_USER, JOB_ID, JOIN_VIP, PLACE_ID, USERNAME};
use crate::data::accounts::Account;
use axum::routing::{get, MethodRouter};

pub(super) fn routes() -> Vec<(&'static str, MethodRouter<ApiState>)> {
    vec![
        ("LaunchAccount", get(answer!(launch_account))),
        ("FollowUser", get(answer!(follow_user))),
    ]
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
struct LaunchRequest {
    /// The place, or the user id being followed.
    target: i64,
    job_id: String,
    follow: bool,
    join_vip: bool,
}

async fn launch_account(ctx: Ctx) -> Outcome {
    ctx.require_switch("AllowLaunchAccount")?;
    check_password(&ctx)?;
    let name = ctx.account_name()?;
    let place_id = ctx.required_number(PLACE_ID, "PlaceId")?;
    let account = ctx.find_account(&name)?;
    let request = LaunchRequest {
        target: place_id,
        job_id: ctx.params.raw(JOB_ID).unwrap_or("").to_string(),
        follow: ctx.params.flag(FOLLOW_USER),
        join_vip: ctx.params.flag(JOIN_VIP),
    };
    launch(&ctx, &account, request).await?;
    Ok(Answer::ok(format!("Launched {} to {}", account.username, place_id)))
}

async fn follow_user(ctx: Ctx) -> Outcome {
    ctx.require_switch("AllowLaunchAccount")?;
    check_password(&ctx)?;
    let name = ctx.account_name()?;
    let username = ctx.required(USERNAME, "Username")?;
    let account = ctx.find_account(&name)?;
    let followed = crate::api::roblox::get_user_id(Some(&account.security_token), &username)
        .await
        .map_err(Answer::bad_request)?;
    let request = LaunchRequest { target: followed.id, job_id: String::new(), follow: true, join_vip: false };
    launch(&ctx, &account, request).await?;
    Ok(Answer::ok(format!("Following {} to {}", account.username, username)))
}

#[cfg(not(target_os = "windows"))]
async fn launch(_ctx: &Ctx, _account: &Account, _request: LaunchRequest) -> Result<(), Answer> {
    Err(Answer::server_error("Launching is only supported on Windows"))
}

/// The private-server code inside a link pasted as JobId: the first of
/// `privateServerLinkCode=`, `linkCode=`, `code=` found, up to the next `&`.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn link_code_in(job_id: &str) -> Option<String> {
    ["privateServerLinkCode=", "linkCode=", "code="].iter().find_map(|key| {
        let start = job_id.find(key)? + key.len();
        let code = job_id[start..].split('&').next().unwrap_or("");
        (!code.is_empty()).then(|| code.to_string())
    })
}

/// `(access code, link code)` for a VIP join. A link whose code cannot be
/// exchanged still goes through, with the JobId as the access code.
#[cfg(target_os = "windows")]
async fn private_server_codes(token: &str, place_id: i64, job_id: &str) -> (String, String) {
    match link_code_in(job_id) {
        Some(link) => {
            let access = crate::api::roblox::parse_private_server_link_code(token, place_id, &link)
                .await
                .unwrap_or_else(|_| job_id.to_string());
            (access, link)
        }
        None => (job_id.to_string(), String::new()),
    }
}

#[cfg(target_os = "windows")]
async fn launch(ctx: &Ctx, account: &Account, request: LaunchRequest) -> Result<(), Answer> {
    use crate::platform::windows;
    use std::time::Duration;

    let settings = ctx.state.settings;
    let accounts = ctx.state.accounts;
    let user_id = account.user_id;

    crate::apply_roblox_build_source(settings);
    windows::refresh_production_version().await;

    let is_teleport = settings.get_bool("Developer", "IsTeleport");
    let use_old_join = settings.get_bool("Developer", "UseOldJoin");
    // The folder the client will open from; empty = unknown.
    let dir = windows::client_dir(windows::client_source(use_old_join, false), "").await;
    let known_dir = (!dir.trim().is_empty()).then_some(dir.as_str());
    // Only the global "Normal" profile: per-account exceptions do not apply here.
    let window = crate::patch_client_settings_for_launch(settings, crate::LaunchClientProfile::Normal, None, known_dir);
    crate::report_web_launch_settings(user_id, &window);

    if settings.get_bool("General", "EnableMultiRbx") {
        windows::set_singleton_reservation_enabled(settings.get_bool("General", "ReserveSingletonEvent"));
        // May sleep for a few seconds: kept off the async worker.
        match crate::run_off_worker("Multi Roblox", windows::enable_multi_roblox).await {
            Ok(Ok(true)) => {}
            Ok(Ok(false)) => {
                return Err(Answer::server_error(
                    "Failed to enable Multi Roblox. Close all Roblox processes and try again.",
                ))
            }
            Ok(Err(e)) | Err(e) => return Err(Answer::server_error(e)),
        }
    } else {
        let _ = windows::disable_multi_roblox();
    }

    let tracker = windows::tracker();
    if settings.get_bool("General", "AutoCloseLastProcess") && tracker.get_pid(user_id).is_some() {
        tracker.kill_for_user(user_id);
        tokio::time::sleep(Duration::from_secs(1)).await;
    }

    let browser_tracker = crate::account_browser_tracker_id(accounts, user_id);
    let ticket = crate::api::auth::get_auth_ticket(&account.security_token)
        .await
        .map_err(|e| Answer::bad_request(format!("Failed to get auth ticket: {e}")))?;
    let pids_before = windows::get_roblox_pids_before_launch();

    let (access_code, link_code) = if request.join_vip && !request.job_id.is_empty() {
        private_server_codes(&account.security_token, request.target, &request.job_id).await
    } else {
        (String::new(), String::new())
    };

    let opened = if use_old_join {
        match known_dir {
            Some(dir) => windows::launch_old_join_from(
                dir,
                &ticket,
                request.target,
                &request.job_id,
                "",
                request.follow,
                request.join_vip,
                &access_code,
                &link_code,
                is_teleport,
            ),
            None => Err("Could not find the Roblox installation".to_string()),
        }
    } else {
        let url = windows::build_launch_url(
            &ticket,
            request.target,
            &request.job_id,
            &browser_tracker,
            "",
            request.follow,
            request.join_vip,
            &access_code,
            &link_code,
            is_teleport,
        );
        let fallbacks_before = windows::protocol_fallback_count();
        let opened = windows::launch_url(&url).await;
        if opened.is_ok() && windows::protocol_fallback_count() != fallbacks_before {
            crate::record_client_settings_notes(Some(user_id), &[crate::ClientSettingsNote::RobloxPlayerFallback]);
        }
        opened
    };
    opened.map_err(|e| Answer::server_error(format!("Failed to launch: {e}")))?;

    if let Some(pid) = crate::wait_for_new_roblox_pid(&pids_before, Duration::from_secs(crate::client_start_wait_seconds())).await {
        crate::remember_browser_tracker_id(accounts, user_id, &browser_tracker);
        tracker.track(user_id, pid, browser_tracker.clone());
        crate::arm_recording_after_launch(user_id, chrono::Utc::now().timestamp_millis());
        crate::apply_windows_post_launch_profile(None, settings, crate::LaunchClientProfile::Normal, pid).await;
    }
    let _ = accounts.mark_used(user_id);
    Ok(())
}
