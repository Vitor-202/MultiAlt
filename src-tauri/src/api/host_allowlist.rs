// Lista revisada dos hosts que o app pode contatar (decisão do dono,
// 09/12/2026). Só compila em teste: é uma trava, não código do app.
//
// Varre o código de produção (`src-tauri/src` em Rust, JSON e JS, `src` em TS/TSX e o
// SDK Python), sem comentários, sem módulos de teste, sem arquivos de teste
// nem docs, atrás de:
// - todo literal com URL `http(s)://` / `ws(s)://` (o host dela);
// - todo literal que é só um domínio (`"storage.googleapis.com"`, `".roblox.com"`),
//   que é como as listas de host sem esquema (`ARCHIVE_HOSTS`, `SITE_DOMAINS`...)
//   são escritas;
// - todo `endpoints::host("<sub>")` (vira `<sub>.roblox.com`).
// Cada host achado tem de estar em `src-tauri/network-hosts.json`, com o
// motivo. Host novo em qualquer arquivo reprova até entrar lá. Um host com
// `onlyIn` só pode aparecer nesses arquivos, nem em comentário
// (`token`). Hoje nenhum host usa isso: a lista de terceiros de builds saiu em
// 14/12/2026 e nada dela fica no app.
#[cfg(test)]
mod host_allowlist_tests {
    use std::collections::{BTreeMap, BTreeSet};
    use std::path::{Path, PathBuf};

    #[derive(Clone, Copy, PartialEq)]
    enum Lang {
        Rust,
        Ts,
        Py,
    }

    /// Terminações que contam como domínio num literal solto. De fora de
    /// propósito: `app` (pacotes do macOS, `Roblox.app`) e `info`
    /// (`console.info`, `ram.info` nos exemplos de script).
    const TLDS: &[&str] = &[
        "com", "net", "org", "io", "xyz", "gg", "is", "tv", "be", "br", "dev", "me", "co", "ai", "so", "cc", "ly",
        "to", "us", "uk", "ru", "de", "jp", "kr", "cn", "fm", "sh", "site", "link", "cloud", "page", "google",
        "online", "live", "store", "shop", "gd", "example", "invalid", "test", "localhost",
    ];

    fn manifest_dir() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
    }

    fn repo_root() -> PathBuf {
        manifest_dir().parent().expect("repo root").to_path_buf()
    }

    fn allowlist() -> serde_json::Value {
        let text = std::fs::read_to_string(manifest_dir().join("network-hosts.json")).expect("src-tauri/network-hosts.json");
        serde_json::from_str(&text).expect("network-hosts.json is JSON")
    }

    /// Tira o item que segue um `#[cfg(test)]` / `#[cfg(all(test, ...))]`
    /// (contando chaves), como o `roblox_send_guard_tests`.
    fn without_test_items(source: &str) -> String {
        let mut out = String::new();
        let mut lines = source.lines();
        while let Some(line) = lines.next() {
            let compact: String = line.trim_start().chars().filter(|c| !c.is_whitespace()).collect();
            if compact.starts_with("#[cfg(test)]") || compact.starts_with("#[cfg(all(test") {
                let mut depth = 0i32;
                let mut opened = false;
                for item in lines.by_ref() {
                    for c in item.chars() {
                        match c {
                            '{' => {
                                depth += 1;
                                opened = true;
                            }
                            '}' => depth -= 1,
                            _ => {}
                        }
                    }
                    if (opened && depth <= 0) || (!opened && item.trim_end().ends_with(';')) {
                        break;
                    }
                }
                continue;
            }
            out.push_str(line);
            out.push('\n');
        }
        out
    }

    /// Os literais de texto do código, sem comentários. Rust: `"..."`,
    /// `r#"..."#`, `b"..."`, e pula `'x'`/lifetimes. TS: `"`, `'` e crase.
    /// Python: `"`, `'` e as aspas triplas; `#` é comentário.
    fn literals(src: &str, lang: Lang) -> Vec<String> {
        let chars: Vec<char> = src.chars().collect();
        let n = chars.len();
        let starts = |i: usize, pat: &str| pat.chars().enumerate().all(|(k, c)| chars.get(i + k) == Some(&c));
        let mut out = Vec::new();
        let mut i = 0;
        while i < n {
            let c = chars[i];
            if (lang != Lang::Py && starts(i, "//")) || (lang == Lang::Py && c == '#') {
                while i < n && chars[i] != '\n' {
                    i += 1;
                }
                continue;
            }
            if lang != Lang::Py && starts(i, "/*") {
                i += 2;
                while i < n && !starts(i, "*/") {
                    i += 1;
                }
                i += 2;
                continue;
            }
            if lang == Lang::Rust && c == 'r' && matches!(chars.get(i + 1), Some('#') | Some('"')) {
                let prev_ident = i > 0 && (chars[i - 1].is_alphanumeric() || chars[i - 1] == '_');
                if !prev_ident {
                    let mut j = i + 1;
                    let mut hashes = 0;
                    while j < n && chars[j] == '#' {
                        hashes += 1;
                        j += 1;
                    }
                    if j < n && chars[j] == '"' {
                        let close: String = std::iter::once('"').chain(std::iter::repeat('#').take(hashes)).collect();
                        let mut k = j + 1;
                        while k < n && !starts(k, &close) {
                            k += 1;
                        }
                        out.push(chars[(j + 1).min(n)..k.min(n)].iter().collect());
                        i = k + close.chars().count();
                        continue;
                    }
                }
            }
            if lang == Lang::Rust && c == '\'' {
                // Char literal (`'"'`, `'\''`) ou lifetime (`'a`).
                if chars.get(i + 1) == Some(&'\\') {
                    let mut k = i + 2;
                    while k < n && chars[k] != '\'' {
                        k += 1;
                    }
                    i = k + 1;
                } else if chars.get(i + 2) == Some(&'\'') {
                    i += 3;
                } else {
                    i += 1;
                }
                continue;
            }
            let is_quote = match lang {
                Lang::Rust => c == '"',
                Lang::Ts => c == '"' || c == '\'' || c == '`',
                Lang::Py => c == '"' || c == '\'',
            };
            if is_quote {
                let triple: String = std::iter::repeat(c).take(3).collect();
                if lang == Lang::Py && starts(i, &triple) {
                    let mut k = i + 3;
                    while k < n && !starts(k, &triple) {
                        k += 1;
                    }
                    out.push(chars[(i + 3).min(n)..k.min(n)].iter().collect());
                    i = k + 3;
                    continue;
                }
                let mut j = i + 1;
                let mut buf = String::new();
                while j < n && chars[j] != c {
                    if chars[j] == '\\' {
                        buf.extend(chars[j..(j + 2).min(n)].iter());
                        j += 2;
                        continue;
                    }
                    if chars[j] == '\n' && lang != Lang::Rust && c != '`' {
                        break;
                    }
                    buf.push(chars[j]);
                    j += 1;
                }
                out.push(buf);
                i = j + 1;
                continue;
            }
            i += 1;
        }
        out
    }

    fn is_host_char(c: char) -> bool {
        c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == '_'
    }

    /// Os hosts de um literal: o de cada URL e, se o literal inteiro é um
    /// domínio, ele. `{...}` (placeholder do `format!`/template) vira `x`.
    fn hosts_in(literal: &str) -> Vec<String> {
        let mut hosts = Vec::new();
        let lower = literal.to_ascii_lowercase();
        let mut from = 0;
        while let Some(at) = lower[from..].find("://") {
            let at = from + at;
            let scheme: String = lower[..at].chars().rev().take_while(|c| c.is_ascii_alphabetic()).collect::<Vec<_>>().into_iter().rev().collect();
            from = at + 3;
            if !matches!(scheme.as_str(), "http" | "https" | "ws" | "wss") {
                continue;
            }
            let mut host = String::new();
            let mut rest = lower[from..].chars().peekable();
            while let Some(&c) = rest.peek() {
                if c == '{' || (c == '$' && host.is_empty()) {
                    // `{}`, `{sub}`, `${host}`: o pedaço variável.
                    for d in rest.by_ref() {
                        if d == '}' {
                            break;
                        }
                    }
                    host.push('x');
                } else if is_host_char(c) {
                    host.push(c);
                    rest.next();
                } else {
                    break;
                }
            }
            let host = host.trim_matches('.').to_string();
            // `https://{}` sozinho (host todo variável) não é host nenhum.
            if host.contains('.') || host == "localhost" {
                hosts.push(host);
            }
        }
        let bare = lower.trim().trim_start_matches("*.").trim_start_matches('.');
        if !bare.is_empty() && bare.contains('.') && bare.chars().all(is_host_char) && !bare.starts_with('-') {
            let labels: Vec<&str> = bare.split('.').collect();
            let tld = labels.last().copied().unwrap_or_default();
            if labels.iter().all(|l| !l.is_empty()) && TLDS.contains(&tld) {
                hosts.push(bare.to_string());
            }
        }
        hosts
    }

    struct Scanned {
        rel: String,
        lang: Lang,
        code: String,
    }

    fn walk(dir: &Path, exts: &[&str], out: &mut Vec<PathBuf>) {
        let Ok(entries) = std::fs::read_dir(dir) else { return };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(&path, exts, out);
            } else if path.extension().and_then(|e| e.to_str()).is_some_and(|e| exts.contains(&e)) {
                out.push(path);
            }
        }
    }

    /// Por que cada parte fica fora da varredura.
    fn excluded(rel: &str) -> bool {
        // Testes e contratos (hosts falsos de propósito: evil.example, wiremock).
        rel.contains("/__contract__/")
            || rel.ends_with("_tests.rs")
            || rel.contains(".test.")
            || rel.contains("/tests/")
            || rel.contains("/test-utils/")
            // Textos traduzidos (não pedem nada).
            || rel.starts_with("src/locales/")
            // Dublês do Tauri para o `bun run dev:ui` (só com UI_HARNESS=1, nunca no build).
            || rel.starts_with("src/dev/")
    }

    fn scanned_files() -> Vec<Scanned> {
        let root = repo_root();
        let mut paths = Vec::new();
        // `.json` (chaves e endpoints padrão) e `.js` (scripts que rodam no navegador) também.
        walk(&root.join("src-tauri/src"), &["rs", "json", "js"], &mut paths);
        walk(&root.join("src"), &["ts", "tsx"], &mut paths);
        walk(&root.join("src-tauri/python-sdk"), &["py"], &mut paths);
        let mut out = Vec::new();
        for path in paths {
            let rel = path.strip_prefix(&root).unwrap().to_string_lossy().replace('\\', "/");
            if excluded(&rel) {
                continue;
            }
            let raw = String::from_utf8_lossy(&std::fs::read(&path).unwrap()).into_owned();
            let (lang, code) = match path.extension().and_then(|e| e.to_str()) {
                Some("rs") => (Lang::Rust, without_test_items(&raw)),
                Some("py") => (Lang::Py, raw.clone()),
                // JSON e JS: as mesmas aspas e comentários do TS.
                _ => (Lang::Ts, raw.clone()),
            };
            out.push(Scanned { rel, lang, code });
        }
        out
    }

    /// host → arquivos onde aparece.
    fn found_hosts(files: &[Scanned]) -> BTreeMap<String, BTreeSet<String>> {
        let mut found: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for file in files {
            for literal in literals(&file.code, file.lang) {
                for host in hosts_in(&literal) {
                    found.entry(host).or_default().insert(file.rel.clone());
                }
            }
            if file.lang == Lang::Rust {
                let mut rest = file.code.as_str();
                while let Some(at) = rest.find("endpoints::host(\"") {
                    rest = &rest[at + "endpoints::host(\"".len()..];
                    let sub: String = rest.chars().take_while(|c| *c != '"').collect();
                    found.entry(format!("{sub}.roblox.com")).or_default().insert(file.rel.clone());
                }
            }
        }
        found
    }

    struct Entry {
        host: String,
        subdomains: bool,
        only_in: Option<Vec<String>>,
        token: Option<String>,
    }

    fn entries(list: &serde_json::Value) -> Vec<Entry> {
        list["hosts"]
            .as_array()
            .expect("hosts")
            .iter()
            .map(|e| {
                let reason = e["reason"].as_str().unwrap_or_default();
                let host = e["host"].as_str().expect("host").to_string();
                assert!(reason.trim().len() >= 10, "{host}: every host needs its reason");
                Entry {
                    host,
                    subdomains: e["subdomains"].as_bool().unwrap_or(false),
                    only_in: e["onlyIn"].as_array().map(|a| a.iter().map(|f| f.as_str().unwrap().to_string()).collect()),
                    token: e["token"].as_str().map(str::to_ascii_lowercase),
                }
            })
            .collect()
    }

    fn entry_for<'a>(entries: &'a [Entry], host: &str) -> Option<&'a Entry> {
        entries.iter().find(|e| host == e.host || (e.subdomains && host.ends_with(&format!(".{}", e.host))))
    }

    /// O que a lista não cobre: (host, arquivo) fora da lista ou fora dos
    /// arquivos permitidos.
    fn violations(found: &BTreeMap<String, BTreeSet<String>>, entries: &[Entry]) -> Vec<String> {
        let mut out = Vec::new();
        for (host, files) in found {
            match entry_for(entries, host) {
                None => out.push(format!("{host} (in {}) is not in src-tauri/network-hosts.json", files.iter().cloned().collect::<Vec<_>>().join(", "))),
                Some(Entry { only_in: Some(only), .. }) => {
                    for file in files.iter().filter(|f| !only.contains(f)) {
                        out.push(format!("{host} may only appear in {only:?}, found in {file}"));
                    }
                }
                Some(_) => {}
            }
        }
        out
    }

    #[test]
    fn every_host_the_app_names_is_on_the_reviewed_list() {
        let list = allowlist();
        let entries = entries(&list);
        let files = scanned_files();
        assert!(files.len() > 300, "the scan sees the code ({} files)", files.len());
        let found = found_hosts(&files);
        // A varredura enxerga os hosts de sempre (protege contra varredura vazia).
        for known in ["setup-aws.rbxcdn.com", "auth.roblox.com", "storage.googleapis.com", "fonts.googleapis.com"] {
            assert!(found.contains_key(known), "the scan lost {known}: {:?}", found.keys().collect::<Vec<_>>());
        }
        let bad = violations(&found, &entries);
        assert!(bad.is_empty(), "hosts outside the reviewed list:\n  {}", bad.join("\n  "));
    }

    /// Um host restrito só pode ser nomeado (nem em comentário) nos arquivos
    /// dele; e a lista de terceiros de builds não existe mais no app.
    #[test]
    fn a_restricted_name_appears_only_in_its_files() {
        let entries = entries(&allowlist());
        let files = scanned_files();
        let restricted: Vec<&Entry> = entries.iter().filter(|e| e.only_in.is_some()).collect();
        assert!(!entries.iter().any(|e| e.host == "weao.xyz"), "the third-party build list is gone from the app");
        assert!(!files.iter().any(|f| f.code.to_ascii_lowercase().contains("weao")), "a third-party build list name is left in the code");
        let mut bad = Vec::new();
        for entry in restricted {
            let only = entry.only_in.as_ref().unwrap();
            let token = entry.token.clone().unwrap_or_else(|| entry.host.clone());
            for file in &files {
                // Rust: sem os módulos de teste, mas com os comentários.
                if file.code.to_ascii_lowercase().contains(&token) && !only.contains(&file.rel) {
                    bad.push(format!("{token} in {}", file.rel));
                }
            }
        }
        assert!(bad.is_empty(), "a restricted name outside its files:\n  {}", bad.join("\n  "));
    }

    /// Toda constante com HOST ou DOMAIN no nome e com texto tem de gerar
    /// pelo menos um host na varredura (senão uma lista sem esquema nova
    /// passaria escondida); as que não são host ficam em `notHostConstants`.
    #[test]
    fn every_host_constant_is_seen_by_the_scan() {
        let list = allowlist();
        let not_hosts: BTreeSet<String> = list["notHostConstants"]
            .as_object()
            .expect("notHostConstants")
            .keys()
            .cloned()
            .collect();
        let mut checked = 0;
        let mut bad = Vec::new();
        for file in scanned_files() {
            let mut rest = file.code.as_str();
            loop {
                let next = ["const ", "static "].iter().filter_map(|kw| rest.find(kw).map(|at| (at, kw.len()))).min();
                let Some((at, len)) = next else { break };
                rest = &rest[at + len..];
                let name: String = rest.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                let upper = name.to_ascii_uppercase();
                if name.is_empty() || name != upper || !(upper.contains("HOST") || upper.contains("DOMAIN")) {
                    continue;
                }
                let end = rest.find(';').unwrap_or(rest.len());
                let body = &rest[..end];
                let lits = literals(body, file.lang);
                if lits.is_empty() || not_hosts.contains(&name) {
                    continue;
                }
                checked += 1;
                if !lits.iter().any(|l| !hosts_in(l).is_empty()) {
                    bad.push(format!("{name} in {}", file.rel));
                }
            }
        }
        assert!(checked >= 5, "the host constants are found ({checked})");
        assert!(bad.is_empty(), "host constants the scan cannot read (add a host or list them in notHostConstants):\n  {}", bad.join("\n  "));
    }

    /// A própria trava: host novo reprova, comentário e teste não contam,
    /// e a lista sem esquema é lida.
    #[test]
    fn the_scanner_catches_a_new_host_and_skips_comments_and_tests() {
        let mut entries = entries(&allowlist());
        entries.push(Entry { host: "restricted.fake-host.net".into(), subdomains: false, only_in: Some(vec!["src/only.ts".into()]), token: Some("restricted".into()) });
        let rust = "// https://comment.example.org/ is ignored\nconst A: &str = \"https://new-host.example.org/x\";\nconst Q: char = '\"';\nconst L: &[&str] = &[\"cdn.fake-host.net\", \".roblox.com\"];\nfn f() { let _ = r#\"wss://raw.fake-host.net\"#; let _ = format!(\"https://{}.roblox.com\", s); }\n#[cfg(test)]\nmod t { const X: &str = \"https://in-a-test.fake-host.net\"; }\n";
        let file = Scanned { rel: "src-tauri/src/x.rs".into(), lang: Lang::Rust, code: without_test_items(rust) };
        let found = found_hosts(std::slice::from_ref(&file));
        let names: Vec<String> = found.keys().cloned().collect();
        assert_eq!(names, ["cdn.fake-host.net", "new-host.example.org", "raw.fake-host.net", "roblox.com", "x.roblox.com"]);
        let bad = violations(&found, &entries);
        // Os três hosts novos reprovam; `.roblox.com` e o `format!` não.
        assert_eq!(bad.len(), 3, "{bad:?}");
        for host in ["cdn.fake-host.net", "new-host.example.org", "raw.fake-host.net"] {
            assert!(bad.iter().any(|b| b.starts_with(host)), "{host}: {bad:?}");
        }

        let ts = "// see https://docs.fake-host.net\nconst u = `https://${base}/v1`;\nconst h = 'https://ts-host.fake-host.net/a';\nconst s = \"restricted.fake-host.net\";\n";
        let file = Scanned { rel: "src/x.ts".into(), lang: Lang::Ts, code: ts.into() };
        let found = found_hosts(std::slice::from_ref(&file));
        assert_eq!(found.keys().cloned().collect::<Vec<_>>(), vec!["restricted.fake-host.net".to_string(), "ts-host.fake-host.net".to_string()]);
        let bad = violations(&found, &entries);
        assert!(bad.iter().any(|b| b.contains("restricted.fake-host.net may only appear in")), "{bad:?}");
        assert!(bad.iter().any(|b| b.starts_with("ts-host.fake-host.net")), "{bad:?}");
    }
}
