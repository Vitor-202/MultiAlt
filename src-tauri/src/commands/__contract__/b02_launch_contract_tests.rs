//! B02 contract: the launch commands (`commands/launch.rs`) — IPC surface,
//! payloads, the order of the launch steps, the queue order, and the rule that
//! nothing outside the closed list closes a Roblox client. See
//! docs/gpl-rewrite/specs/B02-launch-multiroblox-tracking.md (§1, §5, §6, §8.4).
//! Pure functions, the pure `LaunchQueue` and reading the code: no launch,
//! no network, no registry.

use super::*;

include!("b02_source_scan.rs");

fn p(name: &str, ty: &str) -> (String, String) {
    (name.to_string(), ty.to_string())
}

fn sig(file: &str, command: &str) -> (Vec<(String, String)>, String, bool) {
    b02_command(&b02_production(&b02_read(file)), command)
}

#[test]
fn b02_launch_commands_keep_their_ipc_signatures() {
    let cases: Vec<(&str, &str, Vec<(String, String)>, &str, bool)> = vec![
        (
            "commands/launch.rs",
            "launch_roblox",
            vec![
                p("user_id", "i64"),
                p("place_id", "i64"),
                p("job_id", "String"),
                p("launch_data", "String"),
                p("follow_user", "bool"),
                p("join_vip", "bool"),
                p("link_code", "String"),
                p("shuffle_job", "Option<bool>"),
                // Item 17 (06/12): só o clique da pessoa manda `true` (pergunta da atualização).
                p("ask_roblox_update", "Option<bool>"),
            ],
            "->Result<LaunchOutcome,String>",
            true,
        ),
        (
            "commands/launch.rs",
            "launch_multiple",
            vec![
                p("user_ids", "Vec<i64>"),
                p("place_id", "i64"),
                p("job_id", "String"),
                p("launch_data", "String"),
                p("shuffle_job", "Option<bool>"),
                p("follow_user_id", "Option<i64>"),
                // Só o preset agendado manda `true` (versão velha: vale a última resposta); a tela não manda.
                p("unattended", "Option<bool>"),
                // Servidor escolhido pela tela: a fila confere a vaga a cada conta (launch_batch_server.rs).
                p("auto_server", "Option<AutoServerPick>"),
                // Item 17 (06/12): só o Play da Choose Game manda `true`.
                p("ask_roblox_update", "Option<bool>"),
            ],
            "->Result<LaunchOutcome,String>",
            true,
        ),
        ("commands/launch.rs", "cancel_launch", vec![], "->Result<(),String>", false),
        ("commands/launch.rs", "next_account", vec![], "->Result<(),String>", false),
        ("commands/launch.rs", "cmd_kill_roblox", vec![p("user_id", "i64")], "->Result<bool,String>", false),
        ("commands/launch.rs", "focus_roblox_window", vec![p("user_id", "i64")], "->Result<bool,String>", false),
        ("commands/launch.rs", "cmd_kill_all_roblox", vec![], "->Result<u32,String>", false),
        ("commands/launch.rs", "get_running_instances", vec![], "->Result<Vec<RunningInstance>,String>", false),
        ("commands/launch.rs", "cmd_enable_multi_roblox", vec![], "->Result<bool,String>", false),
        ("commands/launch.rs", "cmd_disable_multi_roblox", vec![], "->Result<(),String>", false),
        ("commands/launch.rs", "cmd_get_roblox_path", vec![], "->Result<String,String>", false),
        ("commands/launch.rs", "cmd_apply_fps_unlock", vec![p("max_fps", "u32")], "->Result<(),String>", false),
        ("commands/launch.rs", "get_launch_queue", vec![], "->LaunchQueuePayload", false),
        ("commands/launch.rs", "cancel_account_launch", vec![p("user_id", "i64")], "->bool", false),
        ("commands/launch.rs", "stop_launch_queue", vec![], "->usize", false),
        ("commands/launch.rs", "set_launch_queue_paused", vec![p("paused", "bool")], "->bool", false),
        ("commands/launch.rs", "answer_wrong_account_queue", vec![p("keep_launching", "bool"), p("remember", "bool")], "", false),
        ("commands/launch.rs", "list_display_monitors", vec![], "->Result<serde_json::Value,String>", false),
        (
            "commands/launch.rs",
            "arrange_windows_grid",
            vec![p("monitor_indices", "Vec<usize>"), p("gap", "i32")],
            "->Result<GridArrangeResult,String>",
            false,
        ),
        ("commands/launch_shared.rs", "answer_multi_roblox_confirm", vec![p("allow", "bool")], "->bool", false),
        ("commands/launch_shared.rs", "answer_multi_roblox_off", vec![], "->bool", false),
        ("commands/launch_shared.rs", "answer_outdated_version_confirm", vec![p("choice", "String")], "->bool", false),
        ("commands/launch_shared.rs", "answer_roblox_update_confirm", vec![p("yes", "bool"), p("dont_ask", "bool")], "->bool", false),
        ("commands/launch_shared.rs", "answer_roblox_build_unsupported", vec![p("yes", "bool")], "->bool", false),
        ("commands/diagnostics.rs", "kill_legacy_ram_processes", vec![], "->Result<u32,String>", false),
        ("commands/diagnostics.rs", "diagnose_mutex_holder", vec![], "->Result<MutexDiagnosis,String>", false),
        ("commands/diagnostics.rs", "run_launch_diagnostics", vec![], "->Result<Vec<DiagnosticCheck>,String>", true),
        ("commands/external_clients.rs", "identify_external_client", vec![p("pid", "u32"), p("user_id", "i64")], "->Result<bool,String>", false),
    ];
    let lib = b02_squash(&b02_read("lib.rs"));
    for (file, command, params, ret, is_async) in cases {
        let (got_params, got_ret, got_async) = sig(file, command);
        assert_eq!(got_params, params, "{command}: IPC arguments");
        assert_eq!(got_ret, ret, "{command}: return type");
        assert_eq!(got_async, is_async, "{command}: async");
        assert!(lib.contains(&format!("{command},")), "{command} must stay registered in generate_handler!");
    }
}

#[test]
fn b02_payloads_keep_the_names_the_screen_reads() {
    assert_eq!(serde_json::to_value(LaunchOutcome::appended(2)).unwrap(), serde_json::json!({ "appended": true, "added": 2 }));
    assert_eq!(serde_json::to_value(LaunchOutcome::ran(1)).unwrap(), serde_json::json!({ "appended": false, "added": 1 }));
    let row = RunningInstance {
        pid: 10,
        user_id: 20,
        browser_tracker_id: "30".into(),
        adopted: false,
        health: None,
        memory: None,
        cpu: None,
        usage: None,
    };
    assert_eq!(
        serde_json::to_value(row).unwrap(),
        serde_json::json!({ "pid": 10, "user_id": 20, "browser_tracker_id": "30", "adopted": false, "health": null, "memory": null, "cpu": null, "usage": null })
    );
    let mut queue = LaunchQueue::default();
    let request = LaunchRequest { place_id: 5, job_id: "vip:SECRET".into(), launch_data: "LD".into(), ..LaunchRequest::default() };
    assert!(matches!(queue.admit(&[1], &request, 100), Admission::Started(_)));
    let json = serde_json::to_value(queue.snapshot()).unwrap();
    assert_eq!(
        json,
        serde_json::json!({
            "entries": [{ "userId": 1, "state": "queued", "error": null, "updatedAtMs": 100, "placeId": 5, "jobId": "vip:SECRET" }],
            "active": true, "paused": false, "placeId": 5, "jobId": "vip:SECRET"
        }),
        "the launch data and the rest of the request never go to the screen"
    );
}

#[test]
fn b02_old_join_choice_and_the_pid_wait() {
    assert!(isolation_wipes_install("Full", None));
    assert!(isolation_wipes_install("full", None));
    assert!(!isolation_wipes_install("Full", Some("LIVE:version-a")));
    assert!(!isolation_wipes_install("Medium", None));
    assert!(!resolve_use_old_join(true, true, None), "Full wipes the install: the protocol downloads again");
    assert!(resolve_use_old_join(false, false, Some("LIVE:version-a")), "a catalog version always opens by old join");
    assert!(resolve_use_old_join(false, true, None));
    assert!(!resolve_use_old_join(false, false, None));
    assert_eq!(pid_wait_seconds(false), 12);
    assert_eq!(pid_wait_seconds(true), 180);
}

#[test]
fn b02_version_guard_today() {
    // Current behaviour; D1 asks to turn the refusal into a question.
    let keys = |list: &[Option<&str>]| list.iter().map(|k| k.map(str::to_string)).collect::<HashSet<Option<String>>>();
    let target = Some("LIVE:version-a".to_string());
    assert!(!version_guard_blocks(&keys(&[]), &target, false));
    assert!(!version_guard_blocks(&keys(&[Some("LIVE:version-a")]), &target, false));
    assert!(version_guard_blocks(&keys(&[None]), &target, false));
    assert!(version_guard_blocks(&keys(&[None, Some("LIVE:version-a")]), &target, false));
    assert!(!version_guard_blocks(&keys(&[None, Some("LIVE:version-a")]), &target, true), "the toggle lets an open version in");
    assert!(version_guard_blocks(&keys(&[None]), &target, true), "a version that is not open stays refused");
    assert_eq!(
        version_conflict_message(&keys(&[None, Some("LIVE:version-a")]), &target, false),
        "A Roblox client is already running on a different Roblox version. This account launches on LIVE:version-a; close the clients on system install before launching it. Clients already on LIVE:version-a can stay open. Or turn on \"Allow launching on an already open version\" in Settings > Versions. Concurrent multi-version support is planned for a future update."
    );
    assert_eq!(
        version_conflict_message(&keys(&[Some("b:2"), Some("a:1")]), &None, true),
        "A Roblox client is already running on a different Roblox version. This account launches on system install; close the clients on a:1, b:2 before launching it. Concurrent multi-version support is planned for a future update."
    );
}

#[test]
fn b02_spacing_between_accounts() {
    // Item 14 (dono, 06/12): o atraso segue o valor salvo; o piso fixo de 8 s
    // virou um piso técnico de 1 s.
    assert_eq!(MIN_JOIN_GAP_SECS, 1);
    assert_eq!(effective_join_delay_seconds(None), 8);
    assert_eq!(effective_join_delay_seconds(Some("-5")), 8, "a negative delay never wraps around");
    assert_eq!(effective_join_delay_seconds(Some("3")), 3, "the saved value, no fixed 8 s floor");
    assert_eq!(effective_join_delay_seconds(Some("20")), 20);
    let secs = std::time::Duration::from_secs;
    assert_eq!(next_account_wait(10, secs(3), 500), std::time::Duration::from_millis(7_500));
    assert_eq!(next_account_wait(10, secs(30), 500), std::time::Duration::from_millis(5_500), "a 5 s residual gap always stays");
    assert_eq!(launch_jitter_ms(0), 300);
    assert_eq!(launch_jitter_ms(1_199), 1_499);
}

fn server(id: &str, playing: i32, max: i32) -> api::roblox::ServerData {
    serde_json::from_value(serde_json::json!({ "id": id, "maxPlayers": max, "playing": playing })).unwrap()
}

#[test]
fn b02_server_shuffle() {
    assert!(should_shuffle_server(true, false, ""));
    assert!(should_shuffle_server(true, false, "   "));
    assert!(!should_shuffle_server(true, false, "job"), "a typed Job ID wins");
    assert!(!should_shuffle_server(true, true, ""), "following a user never shuffles");
    assert!(!should_shuffle_server(false, false, ""));
    assert!(!shuffle_job_requested(None));
    assert!(shuffle_job_requested(Some(true)));

    let servers = vec![server("full", 10, 10), server("broken", 0, 0), server("a", 1, 10), server("b", 2, 10)];
    let mut book = ShuffleAssignments::default();
    let now = std::time::Instant::now();
    let first = book.pick(1, &servers, 0, now).unwrap();
    let second = book.pick(1, &servers, 0, now).unwrap();
    assert!(["a", "b"].contains(&first.as_str()) && ["a", "b"].contains(&second.as_str()));
    assert_ne!(first, second, "two accounts of the same game never get the same server while another has room");
    assert!(book.pick(1, &servers, 0, now).is_some(), "with every server taken, one is repeated instead of giving up");
    assert_eq!(book.pick(2, &[server("full", 10, 10)], 0, now), None, "no server with room: nothing");
}

fn request(place_id: i64, job_id: &str) -> LaunchRequest {
    LaunchRequest { place_id, job_id: job_id.into(), ..LaunchRequest::default() }
}

#[test]
fn b02_queue_order() {
    let mut queue = LaunchQueue::default();
    let game_a = request(1, "");
    let game_b = request(2, "job-b");
    let Admission::Started(generation) = queue.admit(&[10, 11, 10, 12], &game_a, 0) else { panic!("starts") };
    // Repeated accounts enter once, in the order they came.
    let first = queue.next_or_finish(generation).unwrap();
    assert_eq!((first.user_id, first.index, first.total), (10, 0, 3));
    assert!(queue.set_state_owned(generation, 10, LaunchQueueState::Launching, None, 1));

    // A batch that arrives while the queue runs goes to the end, with its own target.
    assert_eq!(queue.admit(&[11, 13], &game_b, 2), Admission::Appended { added: 1 }, "11 already waits");
    assert!(queue.set_state_owned(generation, 10, LaunchQueueState::Done, None, 3));
    let order: Vec<(i64, i64)> = std::iter::from_fn(|| {
        let next = queue.next_or_finish(generation)?;
        queue.set_state_owned(generation, next.user_id, LaunchQueueState::Done, None, 4);
        Some((next.user_id, next.request.place_id))
    })
    .collect();
    assert_eq!(order, vec![(11, 1), (12, 1), (13, 2)]);
    assert!(!queue.snapshot().active, "nothing left: the queue closes under the same lock");

    // Cancelling one account or stopping the queue only touches `queued` ones.
    let mut queue = LaunchQueue::default();
    let Admission::Started(generation) = queue.admit(&[1, 2, 3], &game_a, 0) else { panic!() };
    assert!(queue.set_state_owned(generation, 1, LaunchQueueState::Launching, None, 1));
    assert!(!queue.request_cancel(1, 2), "an account being launched is not aborted");
    assert!(queue.request_cancel(2, 2));
    assert_eq!(queue.next_or_finish(generation).unwrap().user_id, 3, "the cancelled one is skipped");
    assert_eq!(queue.cancel_queued(3), 1);
    assert_eq!(queue.state_of(1), Some(LaunchQueueState::Launching));

    // Releasing the reservation: a launch that never answered fails, the rest is cancelled.
    assert!(queue.release(generation, 4));
    assert_eq!(queue.state_of(1), Some(LaunchQueueState::Failed));
    assert_eq!(queue.state_of(3), Some(LaunchQueueState::Cancelled));
    assert!(queue.next_or_finish(generation).is_none(), "an old owner gets nothing");

    // The automatic reconnect's sequence takes no batch at its end.
    let mut queue = LaunchQueue::default();
    assert!(queue.try_start(&[5], 1, "", 0).is_some());
    assert_eq!(queue.admit(&[6], &game_a, 1), Admission::Busy);
    assert_eq!(RELAUNCH_GUARD_MS, 20_000);
    assert_eq!(LAUNCH_ALREADY_ACTIVE, "launch-already-active");
}

#[test]
fn b02_saved_window_rectangle() {
    let fields = |pairs: &[(&str, &str)]| pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect::<std::collections::HashMap<_, _>>();
    let full = fields(&[("Window_Position_X", "-1900"), ("Window_Position_Y", "10"), ("Window_Width", "800"), ("Window_Height", "600")]);
    assert_eq!(window_rect_from_fields(&full), Some((-1900, 10, 800, 600)));
    let minimized = fields(&[("Window_Position_X", "-32000"), ("Window_Position_Y", "-32000"), ("Window_Width", "160"), ("Window_Height", "28")]);
    assert_eq!(window_rect_from_fields(&minimized), None, "the minimized placeholder is never applied");
    let partial = fields(&[("Window_Position_X", "1"), ("Window_Position_Y", "1"), ("Window_Width", "800")]);
    assert_eq!(window_rect_from_fields(&partial), None);
}

fn assert_in_order(body: &str, steps: &[&str], context: &str) {
    let mut last = 0usize;
    let mut previous = "(start)";
    for step in steps {
        let at = b02_pos(body, step, context);
        assert!(at >= last, "{context}: `{step}` must come after `{previous}`");
        last = at;
        previous = step;
    }
}

#[test]
fn b02_launch_steps_keep_their_order() {
    let production = b02_no_comments(&b02_production(&b02_read("commands/launch.rs")));
    let single = b02_body(&production, "async fn launch_roblox_windows(");
    assert_in_order(
        single,
        &[
            "LaunchQueueState::Launching",
            "moderation_launch_block(",
            "resolve_launch_install(",
            "run_pre_launch_isolation(",
            "version_guard_blocks(",
            "ensure_multi_roblox_enabled(",
            "refresh_production_version()",
            "resolve_client_dir(",
            "kill_for_user_graceful_async(",
            "resolve_launch_job(",
            "should_shuffle_server(",
            "account_browser_tracker_id(",
            "get_auth_ticket",
            "resolve_private_join(",
            "patch_client_settings_for_launch(",
            "clear_roblox_sign_in_before_launch(",
            "let pids_before",
            "add_pending_launch(",
            "launch_old_join_from(",
            "launch_url(&url)",
            "wait_for_new_roblox_pid(",
            "LaunchQueueState::Done",
            "remember_browser_tracker_id(",
            "track_with_version(",
            "spawn_client_window_enforcement(",
        ],
        "launch_roblox_windows",
    );
    let queue = b02_body(&production, "async fn run_launch_queue_windows(");
    assert_in_order(
        queue,
        &[
            "wait_while_launch_queue_held(",
            "wait_while_launch_queue_paused(",
            "next_or_finish()",
            "wait_for_launch_memory(",
            "LaunchQueueState::Launching",
            "moderation_launch_block(",
            "resolve_launch_install(",
            "version_guard_blocks(",
            "resolve_launch_job(",
            "should_shuffle_server(",
            "ensure_multi_roblox_enabled(",
            "refresh_production_version()",
            "resolve_client_dir(",
            "kill_for_user_graceful_async(",
            "account_browser_tracker_id(",
            "get_auth_ticket",
            "resolve_private_join(",
            "patch_client_settings_for_launch(",
            "clear_roblox_sign_in_before_launch(",
            "let pids_before",
            "add_pending_launch(",
            "launch_old_join_from(",
            "launch_url(&url)",
            "wait_for_new_roblox_pid(",
            "LaunchQueueState::Done",
            "remember_browser_tracker_id(",
            "track_with_version(",
        ],
        "run_launch_queue_windows",
    );
    let batch = b02_body(&production, "async fn launch_multiple(");
    assert_in_order(batch, &["launch_queue_admit(", "run_pre_launch_isolation(", "run_launch_queue_windows("], "launch_multiple");
    let command = b02_body(&production, "async fn launch_roblox(");
    assert_in_order(command, &["launch_queue_admit(", "ask_enable_multi_roblox(", "launch_roblox_windows("], "launch_roblox");
}

#[test]
fn b02_the_client_is_spawned_only_from_the_resolved_folder() {
    let production = b02_no_comments(&b02_production(&b02_read("commands/launch.rs")));
    for (function, folder) in [("async fn launch_roblox_windows(", "&client_dir,"), ("async fn run_launch_queue_windows(", "&acct_client_dir,")] {
        let body = b02_squash(b02_body(&production, function));
        assert!(body.contains(&format!("launch_old_join_from({folder}")), "{function}: the old join opens the folder of resolve_client_dir");
        assert!(body.contains("windows::launch_url(&url)"), "{function}: the protocol goes through windows::launch_url");
        assert!(
            body.contains(&format!("Some({})", folder.trim_end_matches(','))),
            "{function}: the client settings patch goes to the same folder"
        );
    }
    for raw in ["\"cmd\"", "roblox-player:", "ShellExecute", "set_player_channel"] {
        assert!(!production.contains(raw), "commands/launch.rs never uses {raw}");
    }
}

#[test]
fn b02_optional_steps_only_warn() {
    let production = b02_no_comments(&b02_production(&b02_read("commands/launch.rs")));
    for function in ["async fn launch_roblox_windows(", "async fn launch_multiple("] {
        let body = b02_body(&production, function);
        let start = b02_pos(body, "run_pre_launch_isolation(", function);
        let branch = &body[start..start + body[start..].find("};").unwrap()];
        assert!(branch.contains("\"warn\"") && branch.contains("isolation_failure_log("), "{function}: a failed isolation is a warning");
        assert!(!branch.contains("return Err"), "{function}: a failed isolation never stops the launch");
    }
    let single = b02_body(&production, "async fn launch_roblox_windows(");
    let multi = &single[b02_pos(single, "ensure_multi_roblox_enabled(", "launch_roblox_windows")..];
    let near: String = multi.chars().take(400).collect();
    assert!(near.contains("\"multi-roblox\""), "the Multi Roblox notice goes to the launch log");
    assert!(single.contains("\"PID not detected in the expected time\""));
    assert!(single.contains("Ok(())"), "no PID still returns Ok: the account is marked failed, the command does not fail");
}

#[test]
fn b02_nothing_outside_the_closed_list_closes_a_client() {
    // `kill_all_roblox` is called by Close All and by the opt-in of
    // ensure_multi_roblox_enabled — nowhere else.
    let mut callers = Vec::new();
    for (rel, text) in b02_all_sources() {
        let production = b02_no_comments(&b02_production(&text));
        for at in b02_calls(&production, "kill_all_roblox") {
            callers.push((rel.clone(), b02_enclosing_fn(&production, at)));
        }
    }
    callers.sort();
    callers.dedup();
    assert_eq!(
        callers,
        vec![
            ("commands/launch.rs".to_string(), "cmd_kill_all_roblox".to_string()),
            ("commands/launch_shared.rs".to_string(), "ensure_multi_roblox_enabled".to_string()),
        ]
    );
    let shared = b02_no_comments(&b02_production(&b02_read("commands/launch_shared.rs")));
    let ensure = b02_body(&shared, "async fn ensure_multi_roblox_enabled(");
    assert!(
        b02_pos(ensure, "if auto_close_conflicts {", "ensure_multi_roblox_enabled") < b02_pos(ensure, "kill_all_roblox(", "ensure_multi_roblox_enabled"),
        "killing every client only happens with AutoCloseRobloxForMultiRbx on"
    );

    // The launch paths only close the account's own previous client, and only
    // with AutoCloseLastProcess.
    let launch = b02_no_comments(&b02_production(&b02_read("commands/launch.rs")));
    for function in ["async fn launch_roblox_windows(", "async fn run_launch_queue_windows("] {
        let body = b02_body(&launch, function);
        for forbidden in ["kill_all_roblox", "kill_process(", "close_unhealthy(", "kill_for_user(", "kill_for_user_async(", "TerminateProcess"] {
            assert!(!body.contains(forbidden), "{function} must not use {forbidden}");
        }
        assert_eq!(body.matches("kill_for_user_graceful_async(").count(), 1, "{function}");
        let at = body.find("kill_for_user_graceful_async(").unwrap();
        let condition = &body[body[..at].rfind("if ").unwrap()..at];
        assert!(condition.contains("auto_close_last_process"), "{function}: only with AutoCloseLastProcess");
    }
    // Close All is the explicit button: it also stops the queue.
    let close_all = b02_body(&launch, "fn cmd_kill_all_roblox(");
    assert!(close_all.contains("close_to_appends()") && close_all.contains("cancel_launch()"));
    // Cancelling, stopping or pausing the queue never closes anything.
    for function in ["fn cancel_launch(", "fn cancel_account_launch(", "fn stop_launch_queue(", "fn set_launch_queue_paused(", "fn answer_wrong_account_queue("] {
        let body = b02_body(&launch, function);
        for forbidden in ["kill", "TerminateProcess", "close_unhealthy"] {
            assert!(!body.contains(forbidden), "{function} must not close a client ({forbidden})");
        }
    }
}

#[test]
fn b02_closing_the_app_never_closes_a_client() {
    let lib = b02_no_comments(&b02_production(&b02_read("lib.rs")));
    let mut found = 0;
    for (at, _) in lib.match_indices("fn cleanup_multi_roblox_on_exit(") {
        found += 1;
        let body = b02_body(&lib[at..], "fn cleanup_multi_roblox_on_exit(");
        for forbidden in ["kill_all_roblox", "kill_process", "kill_for_user", "close_unhealthy", "TerminateProcess"] {
            assert!(!body.contains(forbidden), "closing the app must not close a client ({forbidden})");
        }
        assert!(body.contains("disable_multi_roblox()"), "it only releases the Multi Roblox lock");
    }
    assert!(found >= 1);
}
