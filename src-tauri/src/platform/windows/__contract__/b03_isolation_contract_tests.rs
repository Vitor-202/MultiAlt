//! B03 contract: pre-launch isolation (`platform/windows/isolation.rs`) — the
//! modes, the "a client is open → skip everything" rule, what may be wiped,
//! the one registry key it deletes and the wipe helpers (the MachineGuid/MAC
//! change was removed in 3.3.0; one test below proves no code for it is left).
//! See docs/gpl-rewrite/specs/B03-isolation.md. Must keep passing after the
//! rewrite.
//!
//! **Nothing here touches the real system.** No real registry write, no real
//! network change, no deletion outside a temp folder this module creates. The
//! wipe itself is only checked by reading the source; the real thing is checked
//! by hand in a VM (spec §12.4). Do not add a test that calls
//! `apply_pre_launch`, `apply_pending_fast_flags_to` or a dry run of a wiping
//! mode: a bug in a rewrite would turn it into a real wipe of the developer's
//! Roblox install.

use super::*;

include!("../../../commands/__contract__/b03_source_scan.rs");

const ISO_FILE: &str = "platform/windows/isolation.rs";

fn production() -> String {
    b03_production(&b03_read(ISO_FILE))
}

struct Temp(std::path::PathBuf);

impl Temp {
    fn new(tag: &str) -> Self {
        static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_micros())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!("b03-iso-{tag}-{stamp}-{n}"));
        std::fs::create_dir_all(&dir).expect("temp dir");
        Temp(dir)
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn opts(mode: IsolationMode) -> IsolationOptions {
    IsolationOptions {
        mode,
        include_studio: false,
        preserve_fast_flags: true,
        preserve_basic_settings: true,
    }
}

// ---- modes and options ----------------------------------------------------------

#[test]
fn b03_mode_parsing_fails_closed_to_off() {
    for (raw, mode) in [
        ("off", IsolationMode::Off),
        ("light", IsolationMode::Light),
        ("medium", IsolationMode::Medium),
        ("full", IsolationMode::Full),
        ("  FULL ", IsolationMode::Full),
        ("Medium", IsolationMode::Medium),
        ("\tLiGhT\n", IsolationMode::Light),
    ] {
        assert_eq!(IsolationMode::from_str(raw), mode, "{raw:?}");
    }
    for raw in ["", "  ", "nuclear", "ful", "fullish", "true", "1", "ＦＵＬＬ"] {
        assert_eq!(IsolationMode::from_str(raw), IsolationMode::Off, "{raw:?} must never enable a wipe");
    }
    for (mode, text) in [
        (IsolationMode::Off, "off"),
        (IsolationMode::Light, "light"),
        (IsolationMode::Medium, "medium"),
        (IsolationMode::Full, "full"),
    ] {
        assert_eq!(mode.as_str(), text);
        assert_eq!(IsolationMode::from_str(text), mode);
        assert_eq!(serde_json::to_value(mode).unwrap(), serde_json::json!(text));
    }
}

#[test]
fn b03_does_anything_is_the_cleanup_mode() {
    for mode in [IsolationMode::Off, IsolationMode::Light, IsolationMode::Medium, IsolationMode::Full] {
        assert_eq!(opts(mode).does_anything(), mode != IsolationMode::Off, "{mode:?}");
    }
}

#[test]
fn b03_options_json_defaults_keep_the_user_settings() {
    let parsed: IsolationOptions = serde_json::from_value(serde_json::json!({ "mode": "full" })).unwrap();
    assert_eq!(parsed.mode, IsolationMode::Full);
    assert!(!parsed.include_studio);
    assert!(parsed.preserve_fast_flags, "preserve defaults to on");
    assert!(parsed.preserve_basic_settings, "preserve defaults to on");

    let json = serde_json::to_value(opts(IsolationMode::Light)).unwrap();
    let mut keys: Vec<&str> = json.as_object().unwrap().keys().map(|k| k.as_str()).collect();
    keys.sort_unstable();
    assert_eq!(
        keys,
        [
            "includeStudio",
            "mode",
            "preserveBasicSettings",
            "preserveFastFlags"
        ]
    );
}

#[test]
fn b03_report_payloads_keep_their_json_shape() {
    // `isolation-report` (launch) and `isolation_dry_run` (screen) payloads.
    let report = IsolationReport {
        paths_cleaned: 3,
        bytes_freed: 4096,
        skipped_reason: Some("why".into()),
        // Spec D5 (decidido em 17/11/2026): o que não deu para apagar é contado.
        failed_items: 1,
    };
    assert_eq!(
        serde_json::to_value(&report).unwrap(),
        serde_json::json!({
            "pathsCleaned": 3,
            "bytesFreed": 4096,
            "skippedReason": "why",
            "failedItems": 1,
        })
    );
    let empty = IsolationReport::default();
    assert_eq!(empty.paths_cleaned, 0);
    assert!(empty.skipped_reason.is_none());

    let dry = IsolationDryRunReport { paths: vec!["a".into()], registry_keys: vec!["k".into()] };
    assert_eq!(serde_json::to_value(&dry).unwrap(), serde_json::json!({ "paths": ["a"], "registryKeys": ["k"] }));
}

// ---- a client open → skip everything ----------------------------------------------

#[test]
fn b03_skip_reason_counts_clients_then_the_launcher() {
    assert_eq!(isolation_skip_reason(0, 0), None, "nothing open: isolation runs");
    assert_eq!(
        isolation_skip_reason(1, 0).as_deref(),
        Some("1 Roblox client is open. Isolation only runs with no client open, so it was skipped to keep them playing.")
    );
    assert_eq!(
        isolation_skip_reason(3, 5).as_deref(),
        Some("3 Roblox clients are open. Isolation only runs with no client open, so it was skipped to keep them playing."),
        "clients win over the launcher in the message"
    );
    assert_eq!(
        isolation_skip_reason(0, 1).as_deref(),
        Some("The Roblox launcher is running. Isolation was skipped so it is not interrupted.")
    );
}

#[test]
fn b03_the_open_client_check_runs_before_anything_is_touched() {
    let src = production();
    let body: String = b03_fn_body(&src, "apply_pre_launch")
        .lines()
        .filter(|l| !l.trim_start().starts_with("//"))
        .collect::<Vec<_>>()
        .join("\n");
    let body = body.as_str();
    let squashed = b03_squash(body);
    // Counts clients (RobloxPlayerBeta.exe) and the launcher — not crash handlers.
    assert!(squashed.contains("get_roblox_pids()"), "clients come from get_roblox_pids");
    assert!(body.contains("\"RobloxPlayerLauncher.exe\""), "the launcher blocks too");
    assert!(!body.contains("RobloxCrashHandler"), "a crash handler alone never blocks");
    let check = body.find("isolation_skip_reason(").expect("skip check");
    for step in [
        "\"starting\"",
        "backup_",
        "wipe_",
        "delete_hkcu_roblox",
        "remove_dir_all",
        "RegDeleteTreeW",
    ] {
        if let Some(at) = body.find(step) {
            assert!(check < at, "the open-client check must come before {step}");
        }
    }
    // The skipped branch reports and returns the report (never an error, never a kill).
    let branch = &body[check..body[check..].find("\"starting\"").map(|i| check + i).unwrap()];
    assert!(branch.contains("\"skipped\""), "emits the `skipped` stage");
    assert!(branch.contains("true"), "`skipped` is a finished stage");
    assert!(branch.contains("return report"), "a skip is not a failure");
    assert!(branch.contains("skipped_reason"), "the reason goes in the report");
}

#[test]
fn b03_isolation_never_closes_a_process_or_writes_the_channel() {
    let src = production();
    for needle in B03_FORBIDDEN {
        assert!(!src.contains(needle), "isolation.rs must not use {needle}");
    }
    for literal in b03_literals(&src) {
        assert!(!literal.contains("Channel"), "isolation never names the Roblox channel: {literal:?}");
    }
}

// ---- 3.3.0: no identifier rotation left -------------------------------------------

#[test]
fn b03_isolation_has_no_machine_guid_or_mac_rotation_code() {
    // The app no longer writes the MachineGuid or a network adapter, and no
    // longer asks for administrator rights. Reading the Windows identifiers
    // for the license/vault lives in other files and stays.
    let src = production();
    for needle in [
        "ShellExecuteExW",
        "\"runas\"",
        "Set-ItemProperty",
        "Remove-ItemProperty",
        "NetworkAddress",
        "Disable-NetAdapter",
        "Enable-NetAdapter",
        "ipconfig",
        "BCryptGenRandom",
        "MachineGuid",
        "NETWORK_ADAPTER_CLASS_GUID",
        "EncodedCommand",
        "run_elevated_powershell",
        "build_spoof_script",
        "restore_network_identifiers",
        "list_network_adapters",
    ] {
        assert!(!src.contains(needle), "isolation.rs must not contain {needle}");
    }
}

// ---- what may be touched ----------------------------------------------------------

#[test]
fn b03_the_only_direct_registry_change_is_deleting_the_roblox_hkcu_key() {
    let src = production();
    assert_eq!(ROBLOX_HKCU_KEY, "Software\\ROBLOX Corporation");
    let squashed = b03_squash(&src);
    let deletes = squashed.matches("RegDeleteTreeW(").count();
    assert!(deletes >= 1, "Medium/Full delete the key with RegDeleteTreeW");
    assert_eq!(
        squashed.matches("RegDeleteTreeW(HKEY_CURRENT_USER,").count(),
        deletes,
        "RegDeleteTreeW only ever runs on HKCU"
    );
    let hkcu: Vec<String> = b03_literals(&src)
        .into_iter()
        .filter(|l| l.to_ascii_lowercase().starts_with("software\\"))
        .collect();
    assert_eq!(hkcu, ["Software\\ROBLOX Corporation"], "the only HKCU key named");
}

#[test]
fn b03_wipe_targets_are_the_documented_ones() {
    let src = production();
    let literals = b03_literals(&src);
    let has = |s: &str| literals.iter().any(|l| l == s);
    // Light: roaming http/logs, %TEMP%\Roblox*, prefetch of the player and crash handler.
    for s in ["APPDATA", "http", "logs", "TEMP", "Roblox", "SystemRoot", "Prefetch", "ROBLOXPLAYERBETA.EXE-", "ROBLOXCRASHHANDLER.EXE-"] {
        assert!(has(s), "Light needs {s:?}");
    }
    // Full: local Versions/Downloads/Logs, Program Files Versions, ProgramData, the three launchers.
    for s in [
        "LOCALAPPDATA",
        "Versions",
        "Downloads",
        "Logs",
        "ProgramFiles",
        "ProgramFiles(x86)",
        "PROGRAMDATA",
        "Bloxstrap",
        "Fishstrap",
        "Voidstrap",
        "RobloxStudioBeta.exe",
    ] {
        assert!(has(s), "Full needs {s:?}");
    }
    // Backups kept by the app.
    for s in ["Roblox Account Manager", "IsolationBackup", "PendingFastFlags.json", "ClientSettings", "ClientAppSettings.json", "GlobalBasicSettings_13.xml"] {
        assert!(has(s), "backup/restore needs {s:?}");
    }
    // Never: the sign-in/cookie files, the protocol handler keys, the whole user profile.
    for literal in &literals {
        for banned in ["LocalStorage", "appStorage", "RobloxCookies", "Classes", "USERPROFILE", "Desktop", "Documents"] {
            assert!(!literal.contains(banned), "isolation must not name {banned}: {literal:?}");
        }
    }
    // App-managed versions are protected in the Full wipe and the fast-flag backup.
    assert!(b03_fn_body(&src, "wipe_full_versions").contains("is_under_ram_managed("));
    assert!(b03_fn_body(&src, "backup_fast_flags").contains("is_under_ram_managed("));
    // Studio installs are skipped unless asked for.
    assert!(b03_fn_body(&src, "wipe_full_versions").matches("include_studio").count() >= 2);
}

#[test]
fn b03_wipe_order_is_preserve_cache_registry_versions_restore() {
    let src = production();
    let body = b03_fn_body(&src, "apply_pre_launch");
    let at = |s: &str| body.find(s).unwrap_or_else(|| panic!("apply_pre_launch lost {s}"));
    let order = [
        "\"starting\"",
        "\"preserving\"",
        "\"wiping-cache\"",
        "\"wiping-registry\"",
        "\"wiping-versions\"",
        "\"restoring\"",
        "Cleaned {} path(s), freed {} MB",
    ];
    for pair in order.windows(2) {
        assert!(at(pair[0]) < at(pair[1]), "{} must come before {}", pair[0], pair[1]);
    }
    at("\"finished\"");
    for gone in ["\"requesting-elevation\"", "\"spoof-failed\"", "\"spoof-applied\"", "\"spoof-skipped\""] {
        assert!(!body.contains(gone), "apply_pre_launch no longer emits {gone}");
    }
    assert!(!body.contains("Result<"), "the step cannot fail any more: the launch has nothing to stop on");
    // The preserve steps belong to Full only.
    let preserve = &body[..at("\"wiping-cache\"")];
    assert!(preserve.matches("IsolationMode::Full").count() >= 2, "fast flags and basic settings are preserved only in Full");
}

#[test]
fn b03_ram_managed_versions_are_never_wiped() {
    let Some(root) = crate::data::versions::ram_managed_versions_root() else {
        return;
    };
    assert!(is_under_ram_managed(&root.join("LIVE").join("version-abc")));
    assert!(is_under_ram_managed(&root));
    let elsewhere = std::env::temp_dir().join("b03-not-managed").join("Versions").join("version-abc");
    assert!(!is_under_ram_managed(&elsewhere));
}

// ---- wipe helpers (temp folders only) ---------------------------------------------

#[test]
fn b03_wipe_path_deletes_and_counts_files_and_trees() {
    let tmp = Temp::new("wipe");
    let file = tmp.0.join("one.bin");
    std::fs::write(&file, [0u8; 10]).unwrap();
    let tree = tmp.0.join("tree");
    std::fs::create_dir_all(tree.join("deep")).unwrap();
    std::fs::write(tree.join("a"), [0u8; 5]).unwrap();
    std::fs::write(tree.join("deep").join("b"), [0u8; 7]).unwrap();

    let mut report = IsolationReport::default();
    wipe_path(&file, &mut report, None);
    wipe_path(&tree, &mut report, None);
    wipe_path(&tmp.0.join("missing"), &mut report, None);
    assert!(!file.exists() && !tree.exists());
    assert_eq!(report.paths_cleaned, 2, "a missing path is not counted");
    assert_eq!(report.bytes_freed, 22);
}

#[test]
fn b03_dry_mode_lists_existing_paths_and_deletes_nothing() {
    let tmp = Temp::new("dry");
    let file = tmp.0.join("keep.txt");
    std::fs::write(&file, b"x").unwrap();
    let mut report = IsolationReport::default();
    let mut listed = Vec::new();
    wipe_path(&file, &mut report, Some(&mut listed));
    wipe_path(&tmp.0.join("missing"), &mut report, Some(&mut listed));
    assert!(file.exists(), "dry run never deletes");
    assert_eq!(listed, vec![file.display().to_string()]);
    assert_eq!(report.paths_cleaned, 0);
    assert_eq!(report.bytes_freed, 0);
}

#[test]
fn b03_prefix_wipe_is_case_insensitive_and_spares_the_rest() {
    let tmp = Temp::new("glob");
    for name in ["Roblox-a.tmp", "ROBLOXPLAYERBETA.EXE-1.pf", "robloxdir", "MyRoblox.txt", "other"] {
        if name == "robloxdir" {
            std::fs::create_dir_all(tmp.0.join(name).join("x")).unwrap();
        } else {
            std::fs::write(tmp.0.join(name), b"1").unwrap();
        }
    }
    let mut report = IsolationReport::default();
    let mut listed = Vec::new();
    wipe_glob_in_dir(&tmp.0, "Roblox", &mut report, Some(&mut listed));
    assert_eq!(listed.len(), 3, "{listed:?}");
    assert!(tmp.0.join("Roblox-a.tmp").exists(), "dry: still there");

    wipe_glob_in_dir(&tmp.0, "Roblox", &mut report, None);
    assert!(!tmp.0.join("Roblox-a.tmp").exists());
    assert!(!tmp.0.join("ROBLOXPLAYERBETA.EXE-1.pf").exists());
    assert!(!tmp.0.join("robloxdir").exists());
    assert!(tmp.0.join("MyRoblox.txt").exists(), "prefix, not substring");
    assert!(tmp.0.join("other").exists());
    assert_eq!(report.paths_cleaned, 3);

    // A folder that cannot be read is a no-op, not an error.
    wipe_glob_in_dir(&tmp.0.join("nope"), "Roblox", &mut report, None);
}

#[test]
fn b03_dry_run_and_the_real_run_share_the_same_wipers() {
    let src = production();
    let dry = b03_fn_body(&src, "dry_run");
    for (mode, calls) in [
        ("IsolationMode::Light", &["wipe_light("][..]),
        ("IsolationMode::Medium", &["wipe_light(", "delete_hkcu_roblox("][..]),
        ("IsolationMode::Full", &["wipe_light(", "delete_hkcu_roblox(", "wipe_full_versions("][..]),
    ] {
        let arm = &dry[dry.find(mode).unwrap_or_else(|| panic!("dry_run lost {mode}"))..];
        let arm = &arm[..arm.find('}').unwrap()];
        for call in calls {
            assert!(arm.contains(call), "dry run {mode} must use {call}");
        }
        assert!(arm.contains("Some(&mut"), "dry run passes the list, so nothing is deleted");
    }
    let off = dry_run(&opts(IsolationMode::Off)).unwrap();
    assert!(off.paths.is_empty() && off.registry_keys.is_empty(), "Off lists nothing");
}
