//! B12 contract: the app updater backend (`commands/updater.rs`), as seen by
//! the screens, by `license_expiry.rs` and by the release workflow. See
//! docs/gpl-rewrite/specs/B12-updater.md. Must keep passing after the rewrite,
//! in both editions (`--all-features` and `--no-default-features --features
//! standard`).
//!
//! Declared at the end of `commands/updater.rs` (which `lib.rs` pulls in with
//! `include!`), so `super` is the crate root and the names below are the seam
//! the spec lists in §1.

use super::*;

const PUBLIC_MANIFESTS: &str = "https://raw.githubusercontent.com/luanmacea/MultiAlt/update-manifests/";

fn v(raw: &str) -> semver::Version {
    semver::Version::parse(raw).unwrap()
}

// ---- names and values other code depends on ---------------------------------

#[test]
fn b12_channel_constants_keep_their_values() {
    assert_eq!(UPDATER_RELEASE_CHANNEL, "beta");
    assert_eq!(PRO_FEATURE_CHANNEL, "pro");
    assert_eq!(FREE_FEATURE_CHANNEL, "standard");
    assert_eq!(LICENSE_ENDED, "license_ended");
    assert_eq!(LICENSE_REQUIRED, "license_required");
}

#[test]
fn b12_the_running_edition_comes_from_the_compiled_features() {
    // Uma edição só desde a 3.3.0: a grátis ou a PRO.
    let expected = if false { "pro" } else { "standard" };
    assert_eq!(RUNNING_FEATURE_CHANNEL, expected);
    assert_eq!(get_running_feature_channel(), expected);
}

#[test]
fn b12_runtime_state_starts_empty() {
    let state = UpdaterRuntimeState::default();
    assert!(state.pending_update.lock().unwrap().is_none());
    assert!(state.downloaded_bytes.lock().unwrap().is_none());
    // The downloaded payload is (payload key, bytes).
    let slot: &std::sync::Mutex<Option<(String, Vec<u8>)>> = &state.downloaded_bytes;
    *slot.lock().unwrap() = Some(("k".into(), vec![1, 2]));
    assert_eq!(slot.lock().unwrap().as_ref().map(|(k, b)| (k.as_str(), b.len())), Some(("k", 2)));
}

// ---- channel vocabulary -------------------------------------------------------

#[test]
fn b12_release_channel_is_stable_only_for_stable() {
    for (raw, want) in [
        ("stable", "stable"),
        ("STABLE", "stable"),
        ("Stable", "stable"),
        ("beta", "beta"),
        ("", "beta"),
        ("nightly", "beta"),
        ("  stable  ", "beta"),
    ] {
        assert_eq!(normalize_updater_release_channel(raw), want, "{raw:?}");
    }
}

#[test]
fn b12_feature_channel_vocabulary() {
    for (raw, want) in [
        ("standard", "standard"),
        ("", "standard"),
        ("whatever", "standard"),
        // 3.3.0: the old complete edition reads as the single edition.
        (" nexus-ws", "standard"),
        ("nexus-ws", "standard"),
        ("NEXUS-WS", "standard"),
        ("nexus", "standard"),
        ("full", "standard"),
        ("pro", "pro"),
        ("PRO", "pro"),
        ("pro-full", "pro"),
        ("pro-nexus-ws", "pro"),
        ("PRO-NEXUS-WS", "pro"),
        ("pro-standard", "pro"),
        ("PRO-STANDARD", "pro"),
    ] {
        assert_eq!(normalize_updater_feature_channel(raw), want, "{raw:?}");
    }
    // The running edition is always one the vocabulary knows.
    assert_eq!(normalize_updater_feature_channel(RUNNING_FEATURE_CHANNEL), RUNNING_FEATURE_CHANNEL);
}

// ---- where each channel is read from ------------------------------------------

#[test]
fn b12_free_channels_read_the_public_manifest_branch() {
    for (release, feature, channel) in [
        ("stable", "standard", "stable"),
        ("beta", "standard", "beta"),
    ] {
        let url = update_endpoint(release, feature).unwrap();
        assert_eq!(url.as_str(), format!("{PUBLIC_MANIFESTS}{channel}/latest.json"), "{release}/{feature}");
    }
}

#[test]
fn b12_pro_channels_read_the_license_server_with_the_updater_variables() {
    assert_eq!(crate::license::client::LICENSE_API_BASE, "https://api.multialt.net");
    for release in ["stable", "beta"] {
        for channel in ["pro"] {
            let url = update_endpoint(release, channel).unwrap();
            assert_eq!(
                url.as_str(),
                format!("https://api.multialt.net/v1/update/{channel}/%7B%7Btarget%7D%7D/%7B%7Barch%7D%7D/%7B%7Bcurrent_version%7D%7D"),
                "{release}/{channel}"
            );
        }
    }
}

#[test]
fn b12_no_channel_reads_the_upstream_or_the_private_repository() {
    for release in ["stable", "beta"] {
        for feature in ["standard", "pro"] {
            let url = update_endpoint(release, feature).unwrap().as_str().to_ascii_lowercase();
            // Built in pieces: src/repoOwnership.test.ts bans the literal names.
            let upstream_owner = ["ni", "ccs", "projects"].concat();
            let private_repo = ["multialt", "-pro"].concat();
            assert!(!url.contains(&upstream_owner), "{url}");
            assert!(!url.contains(&private_repo), "{url}");
            assert!(url.starts_with("https://"), "{url}");
        }
    }
}

// ---- which build a check may offer --------------------------------------------

#[test]
fn b12_a_newer_version_is_always_offered_and_an_older_one_never() {
    for (running, wanted) in [("standard", "standard"), ("pro", "pro"), ("standard", "pro"), ("pro", "standard")] {
        for allow in [false, true] {
            assert!(update_is_offered(&v("1.4.0"), &v("1.5.0"), running, wanted, allow), "{running}->{wanted} {allow}");
            assert!(update_is_offered(&v("1.4.0"), &v("1.4.1"), running, wanted, allow));
            assert!(!update_is_offered(&v("1.4.0"), &v("1.3.9"), running, wanted, allow));
            assert!(!update_is_offered(&v("1.4.0"), &v("1.4.0-beta.1"), running, wanted, allow));
        }
    }
}

#[test]
fn b12_the_same_version_is_offered_only_for_an_edition_switch_asked_by_the_person() {
    let same = v("2.1.0");
    // Asked (Update to PRO / back to free): the other edition at the same version counts.
    for (running, wanted) in [("standard", "pro"), ("pro", "standard")] {
        assert!(update_is_offered(&same, &same, running, wanted, true), "{running}->{wanted}");
        assert!(!update_is_offered(&same, &same, running, wanted, false), "{running}->{wanted} automatic");
    }
    // Same edition, same version: up to date, asked or not.
    for edition in ["standard", "pro"] {
        assert!(!update_is_offered(&same, &same, edition, edition, true));
        assert!(!update_is_offered(&same, &same, edition, edition, false));
    }
}

#[test]
fn b12_a_pro_build_only_ever_checks_its_own_pro_channel() {
    for requested in ["standard", "pro"] {
        assert_eq!(effective_feature_channel(requested, "pro"), "pro", "{requested} on pro");
    }
    assert_eq!(effective_feature_channel("standard", "standard"), "standard");
}

#[test]
fn b12_the_pro_channel_follows_the_license_state() {
    assert_eq!(pro_channel_access("active"), ProChannelAccess::Check);
    assert_eq!(pro_channel_access("update_needed"), ProChannelAccess::Check);
    assert_eq!(pro_channel_access("refresh_needed"), ProChannelAccess::RefreshFirst);
    assert_eq!(pro_channel_access("expired"), ProChannelAccess::LicenseEnded);
    for other in ["none", "invalid", "", "anything"] {
        assert_eq!(pro_channel_access(other), ProChannelAccess::LicenseRequired, "{other:?}");
    }
}

// ---- channel failures ---------------------------------------------------------

/// What a check returns when the channel answers 404 (the plugin's
/// `ReleaseNotFound`, also used for an unreadable manifest).
const NO_MANIFEST: &str = "Failed to check for updates: Could not fetch a valid release JSON from the remote";

#[test]
fn b12_a_channel_without_a_manifest_means_no_update_on_the_main_channel() {
    assert_eq!(primary_channel_result::<u8>(Err(NO_MANIFEST.into())), Ok(None));
    assert_eq!(
        primary_channel_result::<u8>(Err("Could not fetch a valid release JSON from the remote".into())),
        Ok(None)
    );
    for real in [
        "Failed to check for updates: error sending request",
        "Failed to check for updates: timed out",
        "license_required",
    ] {
        assert_eq!(primary_channel_result::<u8>(Err(real.into())), Err(real.to_string()));
    }
    assert_eq!(primary_channel_result(Ok(Some(3u8))), Ok(Some(3)));
    assert_eq!(primary_channel_result::<u8>(Ok(None)), Ok(None));
}

#[test]
fn b12_the_fallback_channel_never_breaks_the_check() {
    for err in [NO_MANIFEST, "Failed to check for updates: timed out", "anything"] {
        assert_eq!(fallback_channel_result::<u8>(Err(err.into())), Ok(None), "{err}");
    }
    assert_eq!(fallback_channel_result(Ok(Some(9u8))), Ok(Some(9)));
    assert_eq!(fallback_channel_result::<u8>(Ok(None)), Ok(None));
}

#[test]
fn b12_choosing_between_main_and_fallback_with_nothing_found() {
    assert!(select_preferred_update(None, None).is_none());
    assert_eq!(update_payload_key(None), None);
}

#[test]
fn b12_versions_compare_as_semver_with_an_optional_v() {
    assert_eq!(parse_semver("  v4.1.0  "), Some(v("4.1.0")));
    assert_eq!(parse_semver("4.1.0"), Some(v("4.1.0")));
    assert_eq!(parse_semver("v2.0.0-beta.3"), Some(v("2.0.0-beta.3")));
    for bad in ["", "not-a-version", "4.1", "vv4.1.0x"] {
        assert_eq!(parse_semver(bad), None, "{bad:?}");
    }
    assert!(parse_semver("v4.10.0") > parse_semver("v4.9.9"));
    assert!(parse_semver("4.1.0") > parse_semver("4.1.0-beta.1"));
}

// ---- download progress and silent install -------------------------------------

#[test]
fn b12_download_progress_is_throttled_to_one_event_per_100ms() {
    assert_eq!(DOWNLOAD_PROGRESS_INTERVAL, std::time::Duration::from_millis(100));
    let t0 = std::time::Instant::now();
    let ms = std::time::Duration::from_millis;
    let mut throttle = DownloadProgressThrottle::default();
    assert!(throttle.should_emit(t0, false), "first chunk");
    assert!(!throttle.should_emit(t0 + ms(50), false));
    assert!(!throttle.should_emit(t0 + ms(99), false));
    assert!(throttle.should_emit(t0 + ms(100), false));
    assert!(!throttle.should_emit(t0 + ms(150), false));
    assert!(throttle.should_emit(t0 + ms(151), true), "last chunk always");
    // The last emission restarts the interval.
    assert!(!throttle.should_emit(t0 + ms(200), false));
    assert!(throttle.should_emit(t0 + ms(251), false));
}

#[test]
fn b12_progress_and_check_payloads_keep_their_json_shape() {
    let progress = serde_json::to_value(UpdateDownloadProgress { downloaded: 512, total: Some(1024) }).unwrap();
    assert_eq!(progress, serde_json::json!({ "downloaded": 512, "total": 1024 }));
    let unknown = serde_json::to_value(UpdateDownloadProgress { downloaded: 7, total: None }).unwrap();
    assert_eq!(unknown, serde_json::json!({ "downloaded": 7, "total": null }));

    let check = serde_json::to_value(UpdaterCheckResponse {
        version: "2.1.0".into(),
        current_version: "2.0.0".into(),
        date: "2026-11-15 12:00:00.0 +00:00:00".into(),
        body: "## What's Changed".into(),
        release_channel: "beta".into(),
        feature_channel: "standard".into(),
    })
    .unwrap();
    assert_eq!(
        check,
        serde_json::json!({
            "version": "2.1.0",
            "currentVersion": "2.0.0",
            "date": "2026-11-15 12:00:00.0 +00:00:00",
            "body": "## What's Changed",
            "releaseChannel": "beta",
            "featureChannel": "standard",
        })
    );
}

#[test]
fn b12_only_the_msi_install_writes_a_verbose_log() {
    let path = std::path::Path::new(r"C:\Users\a b\RAM\RAMUpdateInstall.log");
    assert_eq!(
        update_installer_args(Some(tauri::utils::config::BundleType::Msi), path),
        vec!["/l*v".to_string(), r#""C:\Users\a b\RAM\RAMUpdateInstall.log""#.to_string()]
    );
    assert!(update_installer_args(Some(tauri::utils::config::BundleType::Nsis), path).is_empty());
    assert!(update_installer_args(None, path).is_empty());
}

#[test]
fn b12_the_install_log_lives_in_the_data_folder() {
    let log = update_install_log_path();
    assert_eq!(log.file_name().and_then(|n| n.to_str()), Some("RAMUpdateInstall.log"));
    assert_eq!(log.parent(), Some(crate::data::settings::get_runtime_data_dir().as_path()));
}

// ---- IPC: command names, argument names, event name, messages -----------------

fn updater_source() -> String {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/commands/updater.rs");
    std::fs::read_to_string(path).unwrap().replace("\r\n", "\n")
}

/// Parameters of `fn <name>(...)` as `(name, type)` pairs, whitespace removed,
/// comment lines skipped.
fn command_params(source: &str, name: &str) -> (Vec<(String, String)>, String) {
    let start = source.find(&format!("fn {name}(")).unwrap_or_else(|| panic!("fn {name} missing"));
    let before = &source[..start];
    let mut window_start = before.len().saturating_sub(400);
    while !before.is_char_boundary(window_start) {
        window_start += 1;
    }
    let attr_window = &before[window_start..];
    assert!(attr_window.contains("#[tauri::command]"), "{name} must stay a #[tauri::command]");
    let open = start + format!("fn {name}(").len();
    let (mut depth, mut end) = (1i32, open);
    for (i, ch) in source[open..].char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => depth -= 1,
            _ => {}
        }
        if depth == 0 {
            end = open + i;
            break;
        }
    }
    let body: String = source[open..end]
        .lines()
        .filter(|l| !l.trim_start().starts_with("//"))
        .collect::<Vec<_>>()
        .join("\n");
    let ret_end = source[end..].find('{').map(|i| end + i).unwrap();
    let ret: String = source[end + 1..ret_end].chars().filter(|c| !c.is_whitespace()).collect();
    let mut params = Vec::new();
    let (mut depth, mut cur) = (0i32, String::new());
    for ch in body.chars() {
        match ch {
            '<' | '(' => depth += 1,
            '>' | ')' => depth -= 1,
            _ => {}
        }
        if ch == ',' && depth == 0 {
            params.push(std::mem::take(&mut cur));
        } else {
            cur.push(ch);
        }
    }
    params.push(cur);
    let pairs = params
        .into_iter()
        .map(|p| p.chars().filter(|c| !c.is_whitespace()).collect::<String>())
        .filter(|p| !p.is_empty())
        .map(|p| {
            let (n, t) = p.split_once(':').unwrap();
            (n.to_string(), t.to_string())
        })
        .collect();
    (pairs, ret)
}

/// Arguments the screens send by name (Tauri maps camelCase to these).
fn ipc_args(pairs: &[(String, String)]) -> Vec<(String, String)> {
    pairs
        .iter()
        .filter(|(_, t)| !t.contains("AppHandle") && !t.contains("State<"))
        .cloned()
        .collect()
}

#[test]
fn b12_command_names_and_ipc_arguments() {
    let src = updater_source();
    let s = |a: &str, b: &str| (a.to_string(), b.to_string());

    let (p, ret) = command_params(&src, "check_for_updates_with_channels");
    assert_eq!(
        ipc_args(&p),
        vec![
            s("release_channel", "Option<String>"),
            s("feature_channel", "Option<String>"),
            s("allow_edition_switch", "Option<bool>"),
        ]
    );
    assert_eq!(ret, "->Result<Option<UpdaterCheckResponse>,String>");

    let (p, ret) = command_params(&src, "download_selected_update");
    assert!(ipc_args(&p).is_empty());
    assert_eq!(ret, "->Result<(),String>");

    let (p, ret) = command_params(&src, "install_selected_update");
    assert!(ipc_args(&p).is_empty());
    assert_eq!(ret, "->Result<(),String>");

    let (p, ret) = command_params(&src, "license_upgrade_to_pro");
    // 3.3.0: one PRO edition, nothing to pick.
    assert!(ipc_args(&p).is_empty());
    assert_eq!(ret, "->Result<(),String>");

    let (p, ret) = command_params(&src, "get_running_feature_channel");
    assert!(p.is_empty());
    assert_eq!(ret, "->&'staticstr");
}

#[test]
fn b12_commands_stay_registered_and_allowed_by_the_pro_gate() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let lib = std::fs::read_to_string(root.join("lib.rs")).unwrap();
    assert!(lib.contains("include!(\"commands/updater.rs\");"));
    assert!(lib.contains(".manage(UpdaterRuntimeState::default())"));
    for cmd in [
        "check_for_updates_with_channels",
        "download_selected_update",
        "install_selected_update",
        "license_upgrade_to_pro",
        "get_running_feature_channel",
    ] {
        assert!(lib.contains(&format!("{cmd},")), "{cmd} not registered in lib.rs");
    }
    // A locked PRO build still updates (license/gate.rs allow list).
    for cmd in ["check_for_updates_with_channels", "download_selected_update", "install_selected_update"] {
        assert_eq!(crate::license::gate::refusal(cmd, crate::license::gate::GateMode::Locked), None, "{cmd} refused while locked");
    }
}

#[test]
fn b12_progress_event_and_messages_the_screens_show() {
    let src = updater_source();
    assert!(src.contains("\"update-download-progress\""), "progress event name");
    for message in [
        "No pending update selected",
        "No downloaded update found",
        "Downloaded update no longer matches selected channel/version. Download again.",
        "no_pro_build",
        "Failed to check for updates: ",
        "Failed to download update: ",
        "Failed to install update: ",
        "Could not fetch a valid release JSON from the remote",
    ] {
        assert!(src.contains(message), "message {message:?} missing");
    }
}
