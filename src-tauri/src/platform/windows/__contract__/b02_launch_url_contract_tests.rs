//! B02 contract: the launch URL (`build_launch_url`), the old join command
//! line, the channel/build rules the launch depends on, and the two things
//! that must never spread: writing the Roblox channel and the raw
//! `roblox-player:` handler. See
//! docs/gpl-rewrite/specs/B02-launch-multiroblox-tracking.md (§2, §3). Nothing
//! here opens Roblox, touches the registry or the network.

use super::*;

include!("../../../commands/__contract__/b02_source_scan.rs");

const PLACE_LAUNCHER: &str = "https://www.roblox.com/Game/PlaceLauncher.ashx?";

/// Percent-encoding of everything but `A-Z a-z 0-9 - _ . ~` (uppercase hex).
fn pct(text: &str) -> String {
    let mut out = String::new();
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn now_ms() -> u128 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis()
}

/// Splits the protocol URL into (launch time, place launcher URL) after
/// checking every fixed segment around them.
fn parts(url: &str, ticket: &str, tracker: &str) -> (u128, String) {
    let head = format!("roblox-player:1+launchmode:play+gameinfo:{ticket}+launchtime:");
    assert!(url.starts_with(&head), "{url}");
    let rest = &url[head.len()..];
    let (time, rest) = rest.split_once("+placelauncherurl:").expect("placelauncherurl");
    let tail = format!("+browsertrackerid:{tracker}+robloxLocale:en_us+gameLocale:en_us+channel:+LaunchExp:InApp");
    assert!(rest.ends_with(&tail), "the URL must end with the tracker, the locales and an EMPTY channel: {url}");
    let encoded = &rest[..rest.len() - tail.len()];
    // The join attempt (a fresh v4 UUID per launch, like the site's Play button)
    // always closes the URL; check it and hand back the rest, which is fixed.
    let marker = pct("&joinAttemptId=");
    let origin = pct("&joinAttemptOrigin=PlayButton");
    assert!(encoded.ends_with(&origin), "the join attempt origin closes the URL: {encoded}");
    let at = encoded.rfind(&marker).expect("joinAttemptId");
    let id = &encoded[at + marker.len()..encoded.len() - origin.len()];
    assert_eq!(id.len(), 36, "a UUID: {id}");
    (time.parse().expect("launch time in ms"), encoded[..at].to_string())
}

#[test]
fn b02_protocol_url_has_the_exact_shape_for_every_target() {
    // (job, launch data, follow, vip, access, link, teleport) -> place launcher URL
    let cases: Vec<((&str, &str, bool, bool, &str, &str, bool), String)> = vec![
        (
            ("", "", false, false, "", "", false),
            format!("{PLACE_LAUNCHER}request=RequestGame&browserTrackerId=111222333444&placeId=606849621&isPlayTogetherGame=false"),
        ),
        (
            ("job/1", "", false, false, "", "", true),
            format!("{PLACE_LAUNCHER}request=RequestGameJob&browserTrackerId=111222333444&placeId=606849621&gameId=job/1&isPlayTogetherGame=false&isTeleport=true"),
        ),
        (
            ("", "", false, true, "", "", true),
            format!("{PLACE_LAUNCHER}request=RequestPrivateGame&placeId=606849621"),
        ),
        (
            ("", "", true, false, "", "", true),
            format!("{PLACE_LAUNCHER}request=RequestFollowUser&userId=606849621"),
        ),
    ];
    for ((job, ld, follow, vip, access, link, teleport), expected) in cases {
        let before = now_ms();
        let url = build_launch_url("TICKET-1", 606849621, job, "111222333444", ld, follow, vip, access, link, teleport);
        let after = now_ms();
        let (time, encoded) = parts(&url, "TICKET-1", "111222333444");
        assert!((before..=after).contains(&time), "launchtime is now in ms: {time}");
        assert_eq!(encoded, pct(&expected), "job={job:?} follow={follow} vip={vip}");
    }
}

#[test]
fn b02_protocol_url_encodes_codes_and_launch_data() {
    let ld = "a b&c=d/é";
    let url = build_launch_url("T", 42, "", "9", ld, false, true, "x/y z", "L&1", false);
    let (_, encoded) = parts(&url, "T", "9");
    let expected = format!(
        "{PLACE_LAUNCHER}request=RequestPrivateGame&placeId=42&accessCode={}&linkCode={}&launchData={}",
        pct("x/y z"),
        pct("L&1"),
        pct(ld)
    );
    assert_eq!(encoded, pct(&expected));
    // Launch data goes last on every shape, and only when not empty.
    for (follow, vip, job) in [(false, false, ""), (false, false, "J"), (true, false, "")] {
        let url = build_launch_url("T", 42, job, "9", "LD", follow, vip, "", "", false);
        let (_, encoded) = parts(&url, "T", "9");
        assert!(encoded.ends_with(&pct("&launchData=LD")), "{encoded}");
        let url = build_launch_url("T", 42, job, "9", "", follow, vip, "", "", false);
        assert!(!url.contains("launchData"), "{url}");
    }
}

#[test]
fn b02_vip_wins_over_follow() {
    let url = build_launch_url("T", 7, "J", "9", "", true, true, "A", "", false);
    let (_, encoded) = parts(&url, "T", "9");
    assert_eq!(encoded, pct(&format!("{PLACE_LAUNCHER}request=RequestPrivateGame&placeId=7&accessCode=A")));
}

#[test]
fn b02_old_join_refuses_a_folder_without_the_client() {
    let dir = std::env::temp_dir().join(format!("b02-oldjoin-{}-{}", std::process::id(), now_ms()));
    std::fs::create_dir_all(&dir).unwrap();
    let result = launch_old_join_from(&dir.to_string_lossy(), "T", 1, "", "", false, false, "", "", false);
    assert_eq!(result, Err("RobloxPlayerBeta.exe not found in Roblox version folder".to_string()));
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0, "nothing is created in the folder");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn b02_old_join_command_line() {
    let production = b02_no_comments(&b02_production(&b02_read("platform/windows/launch.rs")));
    let body = b02_body(&production, "pub fn launch_old_join_from(");
    let app = b02_pos(body, "\"--app\"", "launch_old_join_from");
    let t = b02_pos(body, "\"-t\"", "launch_old_join_from");
    let j = b02_pos(body, "\"-j\"", "launch_old_join_from");
    assert!(app < t && t < j, "the client gets `--app -t <ticket> -j <url>`, in this order");
    for needle in ["RobloxPlayerBeta.exe", "CREATE_NO_WINDOW", "Failed to launch old join: "] {
        b02_pos(body, needle, "launch_old_join_from");
    }
    // The old join has no protocol URL: no channel field, and its public join
    // never carries the browser tracker id.
    assert!(!body.contains("roblox-player"), "the old join never goes through the protocol");
    if body.contains("PlaceLauncher.ashx") {
        assert!(!body.contains("browserTrackerId"), "the old join public URL has no browserTrackerId");
    }
}

#[test]
fn b02_channel_names_and_endpoints() {
    assert_eq!(PRODUCTION_CHANNEL, "production");
    assert_eq!(PRODUCTION_CHANNEL_CDN, "LIVE");
    assert_eq!(ROBLOX_PLAYER_CHANNEL_KEY, "Software\\ROBLOX Corporation\\Environments\\RobloxPlayer\\Channel");
    assert_eq!(CLIENT_VERSION_ROUTE, "/v2/client-version/WindowsPlayer");
    assert_eq!(PRODUCTION_VERSION_CACHE_TTL, Duration::from_secs(60));
    assert_eq!(VERSION_LOOKUP_PLAN, &[(0, Duration::ZERO), (1, Duration::ZERO), (0, Duration::from_millis(750))]);
    assert_eq!(LOOKUP_FAILURE_BACKOFF, Duration::from_secs(20));
    assert_eq!(CHANNEL_LOOKUP_TIMEOUT, Duration::from_secs(6));
    assert_eq!(PRODUCTION_BUILD_FILE, "RobloxProductionBuild.txt");

    for production in ["", "  ", "production", "PRODUCTION", "live", "Live"] {
        assert!(channel_is_production(production), "{production:?}");
        assert_eq!(channel_for_cdn(production), "LIVE");
        assert_eq!(channel_version_url("P", production), "P");
    }
    for test_channel in ["ZTestLinkerSet", "zcanary"] {
        assert!(!channel_is_production(test_channel));
        assert_eq!(channel_for_cdn(test_channel), test_channel, "the CDN gets the name as it is");
        assert_eq!(channel_version_url("P", test_channel), format!("P/channel/{}", test_channel.to_ascii_lowercase()));
    }

    let urls = production_version_urls();
    assert_eq!(urls.len(), 2);
    assert!(urls[0].contains("clientsettingscdn") && urls[0].ends_with(CLIENT_VERSION_ROUTE), "{urls:?}");
    assert!(urls[1].contains("clientsettings") && !urls[1].contains("clientsettingscdn"), "{urls:?}");
    assert!(urls[1].ends_with(CLIENT_VERSION_ROUTE), "{urls:?}");
}

#[test]
fn b02_client_source_and_build_folder() {
    assert_eq!(client_source(true, true), ClientSource::Catalog);
    assert_eq!(client_source(true, false), ClientSource::RegistryChannel);
    assert_eq!(client_source(false, true), ClientSource::Production);
    assert_eq!(client_source(false, false), ClientSource::Production);

    assert!(folder_is_build("C:\\R\\Versions\\version-abc\\", "VERSION-ABC"));
    assert!(folder_is_build("C:/R/Versions/version-abc", "version-abc"));
    assert!(!folder_is_build("C:\\R\\Versions\\version-old", "version-abc"));

    // The launch paths open the folder `client_dir` gives back; the protocol
    // asks only for the production build, the old join reads the registry.
    let production = b02_no_comments(&b02_production(&b02_read("platform/windows/launch.rs")));
    let launch_url = b02_body(&production, "pub async fn launch_url(");
    assert!(launch_url.contains("ensure_player_exe_for_channel(PRODUCTION_CHANNEL)"));
    for never in ["current_player_channel", "set_player_channel", "RegSetValue"] {
        assert!(!launch_url.contains(never), "launch_url never reads or writes the channel: {never}");
    }
    assert!(b02_body(&production, "pub async fn default_player_dir(").contains("current_player_channel()"));
}

#[test]
fn b02_production_build_plan() {
    let installed = |names: &[&str]| names.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    use ProductionBuildPlan::*;
    assert_eq!(plan_production_build(Some("version-a"), None, &installed(&["version-a"])), Use("version-a".into()));
    assert_eq!(
        plan_production_build(Some("version-n"), Some("version-p"), &installed(&["version-x", "version-p"])),
        Install { version: "version-n".into(), fallback: Some("version-p".into()) }
    );
    assert_eq!(
        plan_production_build(Some("version-n"), None, &installed(&["version-x"])),
        Install { version: "version-n".into(), fallback: Some("version-x".into()) }
    );
    assert_eq!(plan_production_build(None, Some("version-p"), &installed(&["version-x", "version-p"])), Use("version-p".into()));
    assert_eq!(plan_production_build(None, Some("version-p"), &installed(&["version-x"])), Use("version-x".into()));
    assert_eq!(
        plan_production_build(None, Some("version-p"), &[]),
        Install { version: "version-p".into(), fallback: None }
    );
    assert_eq!(plan_production_build(None, None, &[]), Nothing, "only now is the raw handler the last resort");
}

#[test]
fn b02_the_raw_protocol_handler_is_the_single_last_resort() {
    let mut starts = Vec::new();
    let mut builders = Vec::new();
    for (rel, text) in b02_all_sources() {
        let production = b02_no_comments(&b02_production(&text));
        let squashed = b02_squash(&production);
        if squashed.contains("[\"/C\",\"start\",") {
            for (at, _) in production.match_indices("\"start\"") {
                starts.push((rel.clone(), b02_enclosing_fn(&production, at)));
            }
        }
        for (at, _) in production.match_indices("roblox-player:1+launchmode:play+gameinfo:") {
            builders.push((rel.clone(), b02_enclosing_fn(&production, at)));
        }
    }
    starts.sort();
    assert_eq!(
        starts,
        vec![
            ("commands/services.rs".to_string(), "open_url_in_browser".to_string()),
            ("platform/windows/launch.rs".to_string(), "launch_url".to_string()),
        ],
        "`cmd /C start` exists only for http(s) pages and as the launch's last resort"
    );
    assert_eq!(builders, vec![("platform/windows/launch.rs".to_string(), "build_launch_url".to_string())]);

    let production = b02_squash(&b02_no_comments(&b02_production(&b02_read("platform/windows/launch.rs"))));
    let body = &production[production.find("pubasyncfnlaunch_url(").unwrap()..];
    let installed = b02_pos(body, "ensure_player_exe_for_channel(PRODUCTION_CHANNEL)", "launch_url");
    let returned = b02_pos(body, "returnOk(());", "launch_url");
    let raw = b02_pos(body, "[\"/C\",\"start\",", "launch_url");
    assert!(installed < returned && returned < raw, "the handler runs only when no production build could be found or installed");
    assert!(body[..raw].contains("CREATE_NO_WINDOW"), "the client is started without a console");
}

#[test]
fn b02_build_install_progress_payload() {
    let value = serde_json::to_value(BuildInstallProgress {
        version: "version-a".into(),
        stage: "installing".into(),
        current: 3,
        total: 30,
        message: None,
    })
    .unwrap();
    assert_eq!(
        value,
        serde_json::json!({ "version": "version-a", "stage": "installing", "current": 3, "total": 30, "message": null })
    );
    let production = b02_production(&b02_read("platform/windows/launch.rs"));
    assert!(production.contains("\"roblox-build-install\""), "event name");
}
