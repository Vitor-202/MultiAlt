//! B03 contract: the isolation IPC commands and the launch step
//! (`commands/isolation.rs`) — command names and arguments, the `[Isolation]`
//! INI keys, the old identifier keys that are never touched (3.3.0), the "a
//! failure never stops the launch" rule and the sign-in clean-up that lives in the same file. See
//! docs/gpl-rewrite/specs/B03-isolation.md. Must keep passing after the
//! rewrite, on every platform.
//!
//! Declared at the end of `commands/isolation.rs`, which `lib.rs` pulls in
//! with `include!`, so `super` is the crate root. Nothing here touches the
//! registry, the network or a real Roblox folder: INI files live in the temp
//! folder, everything else is read from the source.

use super::*;

include!("b03_source_scan.rs");

const CMD_FILE: &str = "commands/isolation.rs";

fn production() -> String {
    b03_production(&b03_read(CMD_FILE))
}

#[allow(dead_code)]
struct Ini {
    store: SettingsStore,
    path: std::path::PathBuf,
}

impl Drop for Ini {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

#[allow(dead_code)]
fn ini(tag: &str) -> Ini {
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_micros())
        .unwrap_or(0);
    let path = std::env::temp_dir().join(format!("b03-cmd-{tag}-{stamp}-{n}.ini"));
    Ini { store: SettingsStore::new(path.clone()), path }
}

/// The four options the screen and the dry run send, in this order.
const OPTION_ARGS: [(&str, &str); 4] = [
    ("mode", "String"),
    ("include_studio", "bool"),
    ("preserve_fast_flags", "bool"),
    ("preserve_basic_settings", "bool"),
];

// ---- IPC surface ------------------------------------------------------------------

#[test]
fn b03_commands_keep_their_names_arguments_and_return_types() {
    let src = production();
    let lib = b03_read("lib.rs");
    let ipc = |params: &[(String, String)]| -> Vec<(String, String)> {
        params
            .iter()
            .filter(|(_, t)| !t.contains("AppHandle") && !t.contains("State<"))
            .cloned()
            .collect()
    };
    let owned = |list: &[(&str, &str)]| -> Vec<(String, String)> {
        list.iter().map(|(n, t)| (n.to_string(), t.to_string())).collect()
    };
    for (name, args, ret, is_async) in [
        ("isolation_get_status", &[][..], "->Result<serde_json::Value,String>", false),
        ("isolation_save", &OPTION_ARGS[..], "->Result<(),String>", false),
        ("isolation_dry_run", &OPTION_ARGS[..], "->Result<serde_json::Value,String>", false),
    ] {
        let (params, got_ret, got_async) = b03_command(&src, name);
        assert_eq!(ipc(&params), owned(args), "{name}: IPC arguments");
        assert_eq!(got_ret, ret, "{name}: return type");
        assert_eq!(got_async, is_async, "{name}: async");
        assert!(lib.contains(&format!("{name},")), "{name} must stay registered in lib.rs");
    }
    // Commands that read settings take the SettingsStore by State.
    for name in ["isolation_get_status", "isolation_save"] {
        let (params, _, _) = b03_command(&src, name);
        assert!(params.iter().any(|(_, t)| t.contains("State<") && t.contains("SettingsStore")), "{name}");
    }
}

#[test]
fn b03_command_json_keys_are_fixed() {
    let src = production();
    let status = b03_fn_body(&src, "isolation_get_status");
    for key in [
        "platformSupported",
        "mode",
        "includeStudio",
        "preserveFastFlags",
        "preserveBasicSettings",
    ] {
        assert!(status.contains(&format!("\"{key}\"")), "isolation_get_status lost {key}");
    }
    let dry = b03_fn_body(&src, "isolation_dry_run");
    for key in ["paths", "registryKeys"] {
        assert!(dry.contains(&format!("\"{key}\"")), "isolation_dry_run lost {key}");
    }
    // Off Windows: status says unsupported, the dry run refuses.
    assert!(status.contains("\"platformSupported\": false") || b03_squash(status).contains("\"platformSupported\":false"));
    assert!(b03_fn_body(&src, "isolation_dry_run").contains("\"Available on Windows only\""));
    for gone in ["isolation_list_adapters", "isolation_restore_network_identifiers"] {
        assert!(!src.contains(gone) && !b03_read("lib.rs").contains(gone), "{gone} was removed in 3.3.0");
    }
}

// ---- [Isolation] INI keys -----------------------------------------------------------

#[test]
fn b03_saved_mode_is_canonical_and_fails_closed() {
    for (raw, saved) in [
        ("light", "Light"),
        ("MEDIUM", "Medium"),
        ("  full\n", "Full"),
        ("off", "Off"),
        ("Off", "Off"),
        ("", "Off"),
        ("nuclear", "Off"),
        ("fullish", "Off"),
        ("ＦＵＬＬ", "Off"),
    ] {
        assert_eq!(normalize_isolation_mode(raw), saved, "{raw:?}");
    }
}

#[test]
fn b03_save_writes_exactly_the_four_options() {
    let src = production();
    let body = b03_squash(b03_fn_body(&src, "isolation_save"));
    assert!(body.contains("normalize_isolation_mode(&mode)"), "the mode is normalized before saving");
    for key in ["Mode", "IncludeStudio", "PreserveFastFlags", "PreserveBasicSettings"] {
        assert!(body.contains(&format!("\"Isolation\",\"{key}\"")), "isolation_save lost {key}");
    }
    assert_eq!(body.matches("settings.set(").count(), 4, "exactly four writes");
    assert!(body.contains("\"true\"") && body.contains("\"false\""), "booleans are written as true/false");
    assert!(!body.contains("Backup"), "saving never touches the identifier backups");
}

#[cfg(target_os = "windows")]
#[test]
fn b03_options_come_from_the_isolation_section() {
    let empty = ini("defaults");
    let o = isolation_options_from_settings(&empty.store);
    assert_eq!(o.mode.as_str(), "off");
    assert!(!o.include_studio);
    assert!(o.preserve_fast_flags && o.preserve_basic_settings, "absent preserve keys mean on");
    assert!(!o.does_anything());

    let set = ini("mapped");
    for (k, v) in [
        ("Mode", "full"),
        ("IncludeStudio", "true"),
        ("PreserveFastFlags", "false"),
        ("PreserveBasicSettings", "nope"),
    ] {
        set.store.set("Isolation", k, v).unwrap();
    }
    let o = isolation_options_from_settings(&set.store);
    assert_eq!(o.mode.as_str(), "full", "the mode is read case-insensitively");
    assert!(o.include_studio);
    assert!(!o.preserve_fast_flags);
    assert!(!o.preserve_basic_settings, "any stored value but \"true\" is off");

    let loose = ini("loose");
    loose.store.set("Isolation", "IncludeStudio", "TRUE").unwrap();
    let o = isolation_options_from_settings(&loose.store);
    assert!(!o.include_studio, "only the exact \"true\" turns a switch on");
}

/// 3.3.0: the MachineGuid/MAC change is gone. The old INI keys stay in the
/// user's file, but this file never reads, writes or clears them, and nothing
/// here can start an elevated step.
#[test]
fn b03_old_identifier_keys_are_never_read_or_written_by_the_commands() {
    let src = production();
    for needle in ["Spoof", "TargetAdapter", "Backup", "persist_isolation_backups", "restore_network_identifiers"] {
        assert!(!src.contains(needle), "commands/isolation.rs must not touch {needle}");
    }
}

// ---- the launch step ----------------------------------------------------------------

#[test]
fn b03_pre_launch_step_does_nothing_when_the_cleanup_is_off() {
    let src = production();
    let body = b03_fn_body(&src, "run_pre_launch_isolation");
    let off = body.find("does_anything()").expect("checks does_anything");
    let work = body.find("spawn_blocking").expect("runs off the async thread");
    assert!(off < work, "Off returns before any work");
    assert!(b03_squash(body).contains("returnOk(None)"));
    assert!(body.contains("apply_pre_launch("));
}

#[test]
fn b03_a_failed_isolation_never_stops_a_launch() {
    // Rule nº 1: the caller (B02) logs a warning and goes on.
    let launch = b03_read("commands/launch.rs");
    let sites: Vec<usize> = launch.match_indices("run_pre_launch_isolation(").map(|(i, _)| i).collect();
    assert!(sites.len() >= 2, "single launch and the queue both isolate");
    for at in sites {
        let window = &launch[at..(at + 700).min(launch.len())];
        let arm = &window[window.find("Err(").expect("the error is matched")..];
        let arm = &arm[..arm.find("};").unwrap_or(arm.len())];
        assert!(arm.contains("\"warn\""), "a failure is a warning in the launch log: {arm}");
        assert!(arm.contains("None"), "and the launch goes on without a report");
        assert!(!arm.contains("return Err"), "never aborts the launch");
        let call_line = &launch[at..at + launch[at..].find('\n').unwrap()];
        assert!(!call_line.contains(")?"), "the result is never `?`-propagated");
    }
    assert!(launch.contains("app.emit(\"isolation-report\""), "a report goes to the screen");
    assert!(launch.contains("apply_pending_fast_flags_when_ready("));
    assert!(b03_squash(&launch).contains("Duration::from_secs(240)"), "pending fast flags wait up to 240 s");
}

#[test]
fn b03_pending_fast_flags_go_to_the_newest_installed_player() {
    let src = production();
    let body = b03_fn_body(&src, "apply_pending_fast_flags_when_ready");
    for s in ["\"LOCALAPPDATA\"", "\"Roblox\"", "\"Versions\"", "\"RobloxPlayerBeta.exe\"", "has_pending_fast_flags()", "apply_pending_fast_flags_to("] {
        assert!(body.contains(s), "lost {s}");
    }
    assert!(body.contains("from_secs(2)"), "polls every 2 s");
    assert!(body.contains("modified()"), "the newest folder wins");
}

#[test]
fn b03_command_file_never_closes_a_process_or_writes_the_channel() {
    let src = production();
    for needle in B03_FORBIDDEN {
        assert!(!src.contains(needle), "commands/isolation.rs must not use {needle}");
    }
    for literal in b03_literals(&src) {
        assert!(!literal.contains("Channel"), "never names the Roblox channel: {literal:?}");
    }
}

// ---- sign-in clean-up (same file, same "nothing open" rule) -------------------------

#[test]
fn b03_sign_in_is_cleared_only_when_on_and_nothing_is_open() {
    assert!(should_clear_roblox_sign_in("", false), "absent = on");
    assert!(should_clear_roblox_sign_in("true", false));
    assert!(!should_clear_roblox_sign_in("true", true), "something open: never touch the file");
    assert!(!should_clear_roblox_sign_in("", true));
    assert!(!should_clear_roblox_sign_in("false", false));
    assert!(!should_clear_roblox_sign_in("  false ", false), "trimmed");

    let src = production();
    let body = b03_fn_body(&src, "clear_roblox_sign_in_before_launch");
    assert!(body.contains("\"ClearRobloxSignInBeforeLaunch\""));
    assert!(body.contains("roblox_sign_in_state_in_use()"));
    assert!(body.contains("\"warn\""), "a failure is a warning, never an error");
    assert!(body.contains("\"Cleared the last Roblox sign-in so this account starts clean\""));
    assert!(!body.contains("return Err") && !body.contains("-> Result"), "it cannot stop the launch");
}
