//! B04 contract: downloading and installing Roblox builds, the official
//! version list (clientsettings + DeployHistory) and which Roblox folder a launch uses
//! (`platform/windows/versions.rs`). See
//! docs/gpl-rewrite/specs/B04-versions-windows-optimization.md (§4, §5).
//! Windows only (the module is). No request leaves the machine: the HTTP
//! checks run against a local `wiremock` server.
//!
//! Declared at the end of `platform/windows/versions.rs`, which
//! `platform/windows.rs` pulls in with `include!`, so `super` is
//! `crate::platform::windows`.

use super::*;
use std::io::Write as _;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

include!("../../../commands/__contract__/b04_source_scan.rs");

fn temp_dir(tag: &str) -> PathBuf {
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let stamp = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_micros()).unwrap_or(0);
    let dir = std::env::temp_dir().join(format!("b04-winver-{tag}-{stamp}-{n}"));
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir
}

fn zip_of(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let options = zip::write::FileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (name, contents) in entries {
        writer.start_file(*name, options).unwrap();
        writer.write_all(contents).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{:02x}", b)).collect()
}

fn md5_of(bytes: &[u8]) -> String {
    use md5::Digest;
    let mut h = md5::Md5::new();
    h.update(bytes);
    hex(&h.finalize())
}

fn sha256_of(bytes: &[u8]) -> String {
    use sha2::Digest;
    let mut h = sha2::Sha256::new();
    h.update(bytes);
    hex(&h.finalize())
}

fn src() -> String {
    b04_production(&b04_read("platform/windows/versions.rs"))
}

// ---- where builds come from --------------------------------------------------------

#[test]
fn b04_builds_come_only_from_the_roblox_setup_cdn() {
    assert_eq!(CDN_HOST, "https://setup-aws.rbxcdn.com");
    for production in ["", "  ", "LIVE", "live", " Live "] {
        assert_eq!(channel_base_url(production), "https://setup-aws.rbxcdn.com/", "{production:?}");
    }
    assert_eq!(channel_base_url(" ZCanary "), "https://setup-aws.rbxcdn.com/channel/zcanary/");
    assert_eq!(fallback_common_base_url(), "https://setup-aws.rbxcdn.com/channel/common/");
    // The names the CDN serves: the manifest and each package are
    // `<hash>-<file>` under the channel base.
    let lit = b04_literals(&src());
    assert!(lit.iter().any(|l| l == "{}-rbxPkgManifest.txt"), "manifest name");
    assert!(lit.iter().any(|l| l == "{}{}-{}"), "package url = base + hash + '-' + file");
    // Every URL literal of the file is the setup CDN (the http one is the
    // BaseUrl inside AppSettings.xml). Since 09/12/2026 nothing else: the
    // version list is Roblox's own DeployHistory on the same CDN.
    for url in lit.iter().filter(|l| l.contains("://")) {
        let ok = url.starts_with("https://setup-aws.rbxcdn.com")
            || url.contains("<BaseUrl>http://www.roblox.com</BaseUrl>");
        assert!(ok, "unexpected URL literal {url:?}");
    }
    assert_eq!(deploy_history_url(), "https://setup-aws.rbxcdn.com/DeployHistory.txt");
}

#[test]
fn b04_the_remote_catalog_is_roblox_clientsettings_and_deploy_history() {
    let body = b04_fn_body(&src(), "fetch_remote_catalog").to_string();
    assert!(body.contains("deploy_history_url()"), "{body}");
    assert!(body.contains("production_version_urls()"), "{body}");

    // What `versions_list_remote` hands the screen: a hidden build has a
    // null hash, never the literal `version-hidden`.
    let entries = vec![RemoteVersionEntry {
        binary_type: "WindowsPlayer".into(),
        version_hash: None,
        display_version: Some("0.713.0.7130910".into()),
        deploy_date: Some("2026-03-17 09:12".into()),
        channel: "LIVE".into(),
    }];
    assert_eq!(
        serde_json::to_value(&entries).unwrap(),
        serde_json::json!([
            { "binaryType": "WindowsPlayer", "versionHash": null, "displayVersion": "0.713.0.7130910", "deployDate": "2026-03-17 09:12", "channel": "LIVE" }
        ])
    );
    let catalog = RemoteCatalog { current: entries.clone(), past: vec![], past_error: None, catalog_warning: None };
    let v = serde_json::to_value(&catalog).unwrap();
    assert!(v.get("pastError").is_none(), "pastError is omitted when there was none");
    let catalog = RemoteCatalog { current: vec![], past: vec![], past_error: Some("HTTP 500".into()), catalog_warning: None };
    assert_eq!(serde_json::to_value(&catalog).unwrap()["pastError"], "HTTP 500");
    assert!(serde_json::to_value(&catalog).unwrap().get("catalogWarning").is_none());
    let catalog = RemoteCatalog { current: vec![], past: vec![], past_error: None, catalog_warning: Some("HTTP 503".into()) };
    assert_eq!(serde_json::to_value(&catalog).unwrap()["catalogWarning"], "HTTP 503");
}

// ---- the package manifest ------------------------------------------------------------

#[test]
fn b04_the_manifest_is_v0_then_groups_of_four_lines() {
    let md5 = "0123456789abcdef0123456789ABCDEF";
    let sha = "a".repeat(64);
    let text = format!(
        "\r\n V0 \r\nRobloxApp.zip\n{md5}\n10\n20\n\nnot-a-zip.txt\nshaders.zip\nnot-hex\n1\n2\nssl.zip\n{sha}\n3\n4\nPlugins.zip\n{md5}\n5\n"
    );
    let got = parse_pkg_manifest(&text).unwrap();
    let pairs: Vec<(String, Option<String>)> = got.into_iter().map(|p| (p.filename, p.hash)).collect();
    assert_eq!(
        pairs,
        vec![
            ("RobloxApp.zip".to_string(), Some(md5.to_string())),
            ("shaders.zip".to_string(), None),
            ("ssl.zip".to_string(), Some(sha.clone())),
        ],
        "a non-.zip line is skipped one line at a time; a truncated last group is dropped"
    );
    assert_eq!(parse_pkg_manifest("").unwrap_err(), "Empty manifest");
    assert_eq!(parse_pkg_manifest("v1\nA.zip\nx\n1\n2").unwrap_err(), "Unexpected manifest header: v1");
    assert!(parse_pkg_manifest("v0\n").unwrap().is_empty());
}

#[test]
fn b04_hashes_are_md5_or_sha256_and_anything_else_fails() {
    let bytes = b"roblox";
    assert!(verify_hash(bytes, &md5_of(bytes)));
    assert!(verify_hash(bytes, &md5_of(bytes).to_uppercase()));
    assert!(verify_hash(bytes, &sha256_of(bytes)));
    assert!(!verify_hash(bytes, &md5_of(b"other")));
    assert!(!verify_hash(bytes, "abc"));
    assert!(!verify_hash(bytes, ""));
}

#[test]
fn b04_each_package_extracts_to_its_folder() {
    let table: &[(&str, &str)] = &[
        ("RobloxApp.zip", ""),
        ("redist.zip", ""),
        ("WebView2.zip", ""),
        ("Libraries.zip", ""),
        ("LibrariesQt5.zip", ""),
        ("shaders.zip", "shaders/"),
        ("ssl.zip", "ssl/"),
        ("WebView2RuntimeInstaller.zip", "WebView2RuntimeInstaller/"),
        ("content-avatar.zip", "content/avatar/"),
        ("content-configs.zip", "content/configs/"),
        ("content-fonts.zip", "content/fonts/"),
        ("content-models.zip", "content/models/"),
        ("content-music.zip", "content/music/"),
        ("content-particles.zip", "content/particles/"),
        ("content-sky.zip", "content/sky/"),
        ("content-sounds.zip", "content/sounds/"),
        ("content-textures.zip", "content/textures/"),
        ("content-textures2.zip", "content/textures/"),
        ("content-textures3.zip", "PlatformContent/pc/textures/"),
        ("content-terrain.zip", "PlatformContent/pc/terrain/"),
        ("content-platform-fonts.zip", "PlatformContent/pc/fonts/"),
        ("content-platform-dictionaries.zip", "PlatformContent/pc/shared_compression_dictionaries/"),
        ("content-platform-shaders.zip", "PlatformContent/pc/shaders/"),
        ("extracontent-luapackages.zip", "ExtraContent/LuaPackages/"),
        ("extracontent-models.zip", "ExtraContent/models/"),
        ("extracontent-places.zip", "ExtraContent/places/"),
        ("extracontent-scripts.zip", "ExtraContent/scripts/"),
        ("extracontent-textures.zip", "ExtraContent/textures/"),
        ("extracontent-translations.zip", "ExtraContent/translations/"),
        ("Plugins.zip", "Plugins/"),
    ];
    assert_eq!(EXTRACT_ROOTS.len(), table.len());
    for (file, root) in table {
        assert_eq!(extract_root_for(file), Some(*root), "{file}");
        assert_eq!(extract_root_for(&file.to_uppercase()), Some(*root), "{file} (any case)");
    }
    assert_eq!(extract_root_for("new-package.zip"), None);
}

#[test]
fn b04_extraction_stays_inside_the_build_folder() {
    let dir = temp_dir("extract");
    let bytes = zip_of(&[
        ("a/b.txt", b"ok"),
        ("../escape.txt", b"no"),
        ("/abs.txt", b"no"),
    ]);
    extract_package_into(&bytes, &dir, "content/sky/").unwrap();
    assert_eq!(std::fs::read_to_string(dir.join("content").join("sky").join("a").join("b.txt")).unwrap(), "ok");
    assert!(!dir.parent().unwrap().join("escape.txt").exists());
    assert!(extract_package_into(b"not a zip", &dir, "").unwrap_err().starts_with("Bad zip: "));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn b04_the_build_gets_this_app_settings_xml() {
    assert_eq!(
        APP_SETTINGS_XML,
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<Settings>\n\t<ContentFolder>content</ContentFolder>\n\t<BaseUrl>http://www.roblox.com</BaseUrl>\n</Settings>\n"
    );
    let lit = b04_literals(&src());
    for want in [
        "AppSettings.xml",
        "RobloxPlayerBeta.exe",
        "Install completed but RobloxPlayerBeta.exe is missing",
        "Manifest contained no packages",
        "WindowsPlayer",
    ] {
        assert!(lit.iter().any(|l| l == want), "missing literal {want:?}");
    }
}

// ---- install folder ----------------------------------------------------------------------

#[test]
fn b04_install_folder_is_root_channel_hash_and_names_are_checked() {
    let root = versions_root_dir().expect("LOCALAPPDATA");
    assert_eq!(install_target_dir("LIVE", "version-0a1b").unwrap(), root.join("LIVE").join("version-0a1b"));
    let long_channel = "x".repeat(65);
    for bad in ["", ".", "..", "a/b", "a\\b", "we:ird", "a b", long_channel.as_str()] {
        let err = install_target_dir(bad, "version-0a1b").unwrap_err();
        assert!(err.starts_with("Invalid channel name: must be alphanumeric, underscore, hyphen, or dot (got "), "{err}");
    }
    let long_hash = format!("version-{}", "a".repeat(89));
    for bad in ["version-", "version-xyz", "0a1b", "VERSION-0a1b", long_hash.as_str()] {
        let err = install_target_dir("LIVE", bad).unwrap_err();
        assert!(err.starts_with("Invalid version hash: must look like 'version-<hex>' (got "), "{err}");
    }
    assert!(is_valid_version_hash(&format!("version-{}", "a".repeat(88))));
    assert!(is_valid_channel_name(&"z".repeat(64)));
    assert!(is_valid_channel_name("z-integration_2.1"));
}

// ---- download retries (local mock server only) ---------------------------------------

#[test]
fn b04_package_downloads_retry_four_times_on_transient_errors() {
    assert_eq!(PACKAGE_RETRY_POLICY.attempts, 4);
    assert_eq!(PACKAGE_RETRY_POLICY.delay_after(1), Some(Duration::from_secs(1)));
    assert_eq!(PACKAGE_RETRY_POLICY.delay_after(2), Some(Duration::from_secs(2)));
    assert_eq!(PACKAGE_RETRY_POLICY.delay_after(3), Some(Duration::from_secs(4)));
    assert_eq!(PACKAGE_RETRY_POLICY.delay_after(4), None);
    assert_eq!(PACKAGE_RETRY_POLICY.delay_after(0), None);
    for s in [408, 425, 429, 500, 503, 599] {
        assert!(status_is_retryable(s), "{s}");
    }
    for s in [200, 301, 400, 401, 403, 404, 410, 600] {
        assert!(!status_is_retryable(s), "{s}");
    }
}

#[tokio::test]
async fn b04_a_package_is_accepted_only_with_the_manifest_hash() {
    let fast = RetryPolicy { attempts: 4, base_delay: Duration::from_millis(1) };
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/flaky.zip"))
        .respond_with(ResponseTemplate::new(503))
        .up_to_n_times(2)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/flaky.zip"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(b"good".to_vec()))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/gone.zip"))
        .respond_with(ResponseTemplate::new(404))
        .mount(&server)
        .await;
    let (client, base) = (http_client_versioned().await, server.uri());

    let ok = fetch_package_verified(&client, &format!("{base}/flaky.zip"), Some(&md5_of(b"good")), &fast).await;
    assert_eq!(ok.unwrap(), b"good".to_vec());

    let err = fetch_package_verified(&client, &format!("{base}/flaky.zip"), Some(&md5_of(b"else")), &fast)
        .await
        .unwrap_err();
    assert!(err.starts_with("Package flaky.zip failed integrity check (expected hash "), "{err}");

    let err = fetch_package_verified(&client, &format!("{base}/gone.zip"), None, &fast).await.unwrap_err();
    assert_eq!(err, format!("HTTP 404 for {base}/gone.zip"));
    let gone = server
        .received_requests()
        .await
        .unwrap()
        .iter()
        .filter(|r| r.url.path() == "/gone.zip")
        .count();
    assert_eq!(gone, 1, "404 is not retried");
}

// ---- which Roblox folder a launch uses (rule nº 1) ------------------------------------

#[test]
fn b04_the_launch_folder_falls_through_with_a_notice_and_never_refuses() {
    let dir = temp_dir("resolve");
    let settings = crate::data::settings::SettingsStore::new(dir.join("s.ini"));
    let catalog = crate::data::versions::VersionsCatalogStore::new(dir.join("v.json"));

    let good_dir = dir.join("good");
    std::fs::create_dir_all(&good_dir).unwrap();
    std::fs::write(good_dir.join("RobloxPlayerBeta.exe"), b"").unwrap();
    let empty_dir = dir.join("empty");
    std::fs::create_dir_all(&empty_dir).unwrap();
    let mk = |hash: &str, p: &PathBuf| crate::data::versions::VersionEntry {
        channel: "LIVE".into(),
        version_hash: hash.into(),
        binary_type: String::from("WindowsPlayer"),
        display_version: Option::None,
        install_path: p.to_string_lossy().into_owned(),
        install_size_bytes: 0,
        installed_at: None,
        last_launched_at: None,
        user_label: None,
        keep_outdated: false,
    };
    catalog.upsert(mk("version-good", &good_dir)).unwrap();
    catalog.upsert(mk("version-nofiles", &empty_dir)).unwrap();

    // Account version wins when usable.
    let (p, id, notes) = resolve_roblox_install_path_with_notice(Some("LIVE:version-good"), &settings, &catalog);
    assert_eq!((p, id.as_deref(), notes.len()), (good_dir.to_string_lossy().into_owned(), Some("LIVE:version-good"), 0));

    // Account version gone / without files -> default -> official install, one notice per skipped step.
    settings.set("Versions", "DefaultVersion", "LIVE:version-nofiles").unwrap();
    let (_, id, notes) = resolve_roblox_install_path_with_notice(Some("LIVE:version-ghost"), &settings, &catalog);
    assert_eq!(id, None, "official install");
    let text: Vec<String> = notes.iter().map(|n| n.render()).collect();
    assert_eq!(
        text,
        vec![
            "The Roblox version LIVE:version-ghost set for this account is not installed anymore, so the next available Roblox was opened.".to_string(),
            "The default Roblox version LIVE:version-nofiles is missing its files, so the next available Roblox was opened.".to_string(),
        ]
    );
    settings.set("Versions", "DefaultVersion", "LIVE:version-good").unwrap();
    let (_, id, notes) = resolve_roblox_install_path_with_notice(Some("LIVE:version-nofiles"), &settings, &catalog);
    assert_eq!(id.as_deref(), Some("LIVE:version-good"));
    assert_eq!(
        notes.iter().map(|n| n.render()).collect::<Vec<_>>(),
        vec!["The Roblox version LIVE:version-nofiles set for this account is missing its files, so the next available Roblox was opened.".to_string()]
    );
    settings.set("Versions", "DefaultVersion", "LIVE:version-ghost").unwrap();
    let (_, _, notes) = resolve_roblox_install_path_with_notice(Some("  "), &settings, &catalog);
    assert_eq!(
        notes.iter().map(|n| n.render()).collect::<Vec<_>>(),
        vec!["The default Roblox version LIVE:version-ghost is not installed anymore, so the next available Roblox was opened.".to_string()]
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn b04_outdated_check_compares_the_hash_with_the_channel_build() {
    assert_eq!(outdated_catalog_build("version-a", Some("version-b"), false).as_deref(), Some("version-b"));
    assert_eq!(outdated_catalog_build(" version-a ", Some("VERSION-A"), false), None);
    assert_eq!(outdated_catalog_build("version-a", Some("version-b"), true), None);
    assert_eq!(outdated_catalog_build("version-a", None, false), None);
    assert_eq!(outdated_catalog_build("version-a", Some(" "), false), None);

    let o = OutdatedVersion { version_id: "LIVE:version-a".into(), label: None, current: "version-b".into() };
    assert_eq!(
        serde_json::to_value(&o).unwrap(),
        serde_json::json!({ "versionId": "LIVE:version-a", "label": null, "current": "version-b" })
    );
    let c = CatalogVersionCheck { version_id: "LIVE:version-a".into(), current: None, outdated: None };
    assert_eq!(
        serde_json::to_value(&c).unwrap(),
        serde_json::json!({ "versionId": "LIVE:version-a", "current": null, "outdated": null })
    );
    // The check maps the catalog's "LIVE" to the production channel before
    // asking Roblox which build is current.
    let body = b04_fn_body(&src(), "check_catalog_versions").to_string();
    assert!(body.contains("channel_is_production") && body.contains("PRODUCTION_CHANNEL"), "{body}");
    let body = b04_fn_body(&src(), "outdated_catalog_version").to_string();
    assert!(body.contains("\"AllowOutdated\""), "{body}");
}

#[test]
fn b04_progress_event_name_stages_and_payload() {
    let p = VersionInstallProgress {
        install_id: "install-1".into(),
        channel: "LIVE".into(),
        version_hash: "version-a".into(),
        stage: "installing".into(),
        package: Some("RobloxApp.zip".into()),
        current: 1,
        total: 30,
        message: None,
    };
    assert_eq!(
        serde_json::to_value(&p).unwrap(),
        serde_json::json!({
            "installId": "install-1", "channel": "LIVE", "versionHash": "version-a",
            "stage": "installing", "package": "RobloxApp.zip", "current": 1, "total": 30, "message": null
        })
    );
    let lit = b04_literals(&src());
    for want in ["version-install-progress", "resolving", "installing", "ready", "MaxParallelDownloads"] {
        assert!(lit.iter().any(|l| l == want), "missing literal {want:?}");
    }
}

#[test]
fn b04_version_code_never_closes_a_client_or_touches_the_channel() {
    b04_assert_no_forbidden("platform/windows/versions.rs", &b04_code_only(&src()));
}
