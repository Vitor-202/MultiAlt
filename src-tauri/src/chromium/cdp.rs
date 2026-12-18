//! Starting the browser and driving it over the Chrome DevTools Protocol.
//!
//! Two halves:
//!
//! * the command line and the profile folder (`spawn_chrome`, `chrome_args`,
//!   `prepare_profile`): what the browser process is started with;
//! * `CdpClient`, a small JSON-over-WebSocket client for one page target, with
//!   the handful of commands the login and the account window need.
//!
//! The debug port only exists when a caller asks for it, it is random, and it
//! only listens on the loopback address: the protocol has no password, so any
//! program that reaches the port controls the browser (and its cookies).

use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use serde_json::{json, Value};
use futures_util::{SinkExt, StreamExt};
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

/// Shown when the browser started but never opened its debug port.
/// `src/utils/chromiumErrors.ts` (and its test) read this line from the source
/// text: keep the declaration on one line, in this exact shape.
pub const BROWSER_DID_NOT_OPEN: &str = "The browser did not open in time. Check your antivirus and firewall, then try Reinstall in Settings > Accounts.";

/// How long to wait for `DevToolsActivePort`, and how often to look.
const PORT_FILE_POLL: Duration = Duration::from_millis(50);
const PORT_FILE_LOOKS: u32 = 600;

/// The `/json` listing: attempts, pause between them, ceiling of each request.
const TARGET_LIST_ATTEMPTS: u32 = 40;
const TARGET_LIST_PAUSE: Duration = Duration::from_millis(100);
const TARGET_LIST_REQUEST_CEILING: Duration = Duration::from_secs(3);
/// Ceiling of the WebSocket handshake with the page.
const SOCKET_HANDSHAKE_CEILING: Duration = Duration::from_secs(10);
/// Ceiling of one command's answer.
const ANSWER_CEILING: Duration = Duration::from_secs(20);
/// Pause between two looks in `wait_for_selector`.
const SELECTOR_POLL: Duration = Duration::from_millis(300);

/// A cookie planted by the app outlives the window by this much.
const ONE_YEAR_SECS: f64 = 365.0 * 24.0 * 60.0 * 60.0;

/// The localStorage slot where the login hook leaves who signed in. Persistent
/// profiles already hold it under this name: it cannot change.
const LOGIN_USER_SLOT: &str = "__ramLoginUser";

/// Installed on every page of the login window. When the response of Roblox's
/// `/v2/login` call arrives (by `fetch` or `XMLHttpRequest`) and carries a user,
/// it stores `{id, name, at}` in localStorage. That is the proof of which
/// account the typed password belongs to.
pub const LOGIN_USER_HOOK: &str = r#"(function () {
  if (window.__multialtLoginHook) { return; }
  window.__multialtLoginHook = true;
  var watched = /\/v2\/login/;
  var remember = function (text) {
    try {
      var body = JSON.parse(text);
      var user = body && body.user;
      if (user && user.id) {
        localStorage.setItem('__ramLoginUser', JSON.stringify({ id: user.id, name: user.name || '', at: Date.now() }));
      }
    } catch (ignored) {}
  };
  var addressOf = function (input) {
    if (!input) { return ''; }
    if (typeof input === 'string') { return input; }
    return String(input.url || input.href || input);
  };
  if (typeof window.fetch === 'function') {
    var plainFetch = window.fetch;
    window.fetch = function (input) {
      var address = addressOf(input);
      return plainFetch.apply(this, arguments).then(function (response) {
        if (watched.test(address)) {
          response.clone().text().then(remember, function () {});
        }
        return response;
      });
    };
  }
  var plainOpen = XMLHttpRequest.prototype.open;
  var plainSend = XMLHttpRequest.prototype.send;
  XMLHttpRequest.prototype.open = function (verb, address) {
    this.__multialtAddress = addressOf(address);
    return plainOpen.apply(this, arguments);
  };
  XMLHttpRequest.prototype.send = function () {
    var request = this;
    if (watched.test(request.__multialtAddress || '')) {
      request.addEventListener('load', function () {
        try { remember(request.responseText); } catch (ignored) {}
      });
    }
    return plainSend.apply(this, arguments);
  };
})();"#;

/// Reads what `LOGIN_USER_HOOK` stored (a JSON string, or null).
pub const READ_LOGIN_USER_SCRIPT: &str = "localStorage.getItem('__ramLoginUser')";

/// Makes `navigator.webdriver` read as `undefined` on every new document.
const HIDE_WEBDRIVER_SCRIPT: &str =
    "Object.defineProperty(Object.getPrototypeOf(navigator), 'webdriver', { get: function () { return undefined; }, configurable: true });";

/// Desliga as chaves de acesso (passkeys/WebAuthn) na página: o site deixa de
/// ver suporte (`PublicKeyCredential` some) e qualquer pedido de passkey que
/// ainda chegue é recusado como "cancelado pelo usuário", que é o caminho em que
/// o Roblox segue pela senha. Pedidos que não são de passkey passam direto.
const NO_PASSKEY_SCRIPT: &str = r#"(function () {
  try {
    Object.defineProperty(window, 'PublicKeyCredential', { value: undefined, configurable: true, writable: true });
  } catch (e) {}
  try {
    var creds = navigator.credentials;
    if (!creds) return;
    var refuse = function () {
      return Promise.reject(new DOMException('Passkeys are turned off in this window.', 'NotAllowedError'));
    };
    var create = creds.create ? creds.create.bind(creds) : null;
    var get = creds.get ? creds.get.bind(creds) : null;
    creds.create = function (options) { return options && options.publicKey ? refuse() : create(options); };
    creds.get = function (options) { return options && options.publicKey ? refuse() : get(options); };
  } catch (e) {}
})();"#;

/// O que `inject_stealth` instala em cada documento novo.
fn stealth_script() -> String {
    format!("{HIDE_WEBDRIVER_SCRIPT}\n{NO_PASSKEY_SCRIPT}")
}

/// Browser files that would bring back the tabs of the last run.
const LAST_RUN_FILES: [&str; 4] = ["Current Session", "Current Tabs", "Last Session", "Last Tabs"];

/// The command line of a browser window.
fn chrome_args(profile: &Path, start_url: &str, debug: bool, stealth: bool) -> Vec<String> {
    let mut args = vec![format!("--user-data-dir={}", profile.to_string_lossy())];
    for quiet in [
        "--no-first-run",
        "--no-default-browser-check",
        "--disable-infobars",
        "--disable-sync",
        "--hide-crash-restore-bubble",
        "--disable-search-engine-choice-screen",
        "--disable-extensions",
        "--disable-features=Translate,PasswordLeakDetection",
    ] {
        args.push(quiet.to_string());
    }
    if stealth {
        args.push("--lang=en-US".to_string());
    }
    if debug {
        // Port 0 = the browser picks a free one and writes it to
        // `DevToolsActivePort`. Never any address but the loopback.
        args.push("--remote-debugging-port=0".to_string());
        args.push("--remote-debugging-address=127.0.0.1".to_string());
    }
    args.push(start_url.to_string());
    args
}

/// The port on the first line of `DevToolsActivePort`.
fn parse_active_port(text: &str) -> Option<u16> {
    let first = text.lines().next()?.trim();
    first.parse::<u16>().ok().filter(|port| *port != 0)
}

/// Starts the browser. With `debug`, waits up to 30 s for its debug port;
/// `None` means it never answered (the caller closes the window and reports
/// `BROWSER_DID_NOT_OPEN`).
pub async fn spawn_chrome(
    binary: &Path,
    profile: &Path,
    start_url: &str,
    debug: bool,
    stealth: bool,
) -> Result<(Child, Option<u16>), String> {
    let _ = std::fs::create_dir_all(profile);
    prepare_profile(profile);
    apply_secure_dns(profile, crate::api::secure_dns::enabled());
    let port_file = profile.join("DevToolsActivePort");
    if debug {
        // A port left by an earlier run would point at a dead browser.
        let _ = std::fs::remove_file(&port_file);
    }

    let mut child = Command::new(binary)
        .args(chrome_args(profile, start_url, debug, stealth))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("Could not start browser: {e}"))?;

    if !debug {
        return Ok((child, None));
    }
    for _ in 0..PORT_FILE_LOOKS {
        if let Some(port) = std::fs::read_to_string(&port_file).ok().as_deref().and_then(parse_active_port) {
            return Ok((child, Some(port)));
        }
        if matches!(child.try_wait(), Ok(Some(_))) {
            break;
        }
        tokio::time::sleep(PORT_FILE_POLL).await;
    }
    Ok((child, None))
}

/// Sets `value` at `keys` inside `root`, turning anything on the way that is
/// not an object into one.
fn put_preference(root: &mut Value, keys: &[&str], value: Value) {
    let Some((last, parents)) = keys.split_last() else {
        return;
    };
    let mut node = root;
    for key in parents {
        if !node.is_object() {
            *node = json!({});
        }
        let map = node.as_object_mut().expect("just made an object");
        node = map.entry(key.to_string()).or_insert_with(|| json!({}));
    }
    if !node.is_object() {
        *node = json!({});
    }
    node.as_object_mut().expect("just made an object").insert(last.to_string(), value);
}

/// Gets a profile ready to open: forgets the tabs of the last run and turns off
/// the password manager, autofill, notifications and translation prompts.
/// Cookies, cache and history stay. A `Preferences` file that is not a JSON
/// object is left untouched (better a prompt than a broken profile), and
/// `Secure Preferences` is never touched.
pub(crate) fn prepare_profile(profile: &Path) {
    let default_dir = profile.join("Default");
    let _ = std::fs::remove_dir_all(default_dir.join("Sessions"));
    for name in LAST_RUN_FILES {
        let _ = std::fs::remove_file(default_dir.join(name));
    }

    let prefs_file = default_dir.join("Preferences");
    let mut prefs = match std::fs::read_to_string(&prefs_file) {
        Ok(text) => match serde_json::from_str::<Value>(&text) {
            Ok(parsed) if parsed.is_object() => parsed,
            _ => return,
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => json!({}),
        Err(_) => return,
    };
    let overrides: [(&[&str], Value); 9] = [
        (&["credentials_enable_service"], json!(false)),
        (&["profile", "password_manager_enabled"], json!(false)),
        (&["profile", "password_manager_leak_detection"], json!(false)),
        (&["autofill", "profile_enabled"], json!(false)),
        (&["autofill", "credit_card_enabled"], json!(false)),
        (&["profile", "default_content_setting_values", "notifications"], json!(2)),
        (&["translate", "enabled"], json!(false)),
        (&["profile", "exit_type"], json!("Normal")),
        (&["profile", "exited_cleanly"], json!(true)),
    ];
    for (keys, value) in overrides {
        put_preference(&mut prefs, keys, value);
    }
    if std::fs::create_dir_all(&default_dir).is_ok() {
        if let Ok(text) = serde_json::to_string(&prefs) {
            let _ = std::fs::write(&prefs_file, text);
        }
    }
}

/// Servidores DoH do navegador do app com o DNS seguro ligado (Settings › App ›
/// Network). O primeiro pelo IP: achá-lo não depende do DNS do provedor.
pub(crate) const SECURE_DNS_TEMPLATES: &str = "https://1.1.1.1/dns-query https://dns.google/dns-query";

/// Liga/desliga o DNS seguro **só no perfil do navegador do app**, pelo
/// `Local State` (as preferências `dns_over_https.*` do Chrome moram lá). Nunca
/// por política: política vale para o Chrome da pessoa inteiro. Desligado, só
/// tira o que nós mesmos pusemos (um DoH escolhido de outro jeito fica).
pub(crate) fn apply_secure_dns(profile: &Path, on: bool) {
    let file = profile.join("Local State");
    let mut state = match std::fs::read_to_string(&file) {
        Ok(text) => match serde_json::from_str::<Value>(&text) {
            Ok(parsed) if parsed.is_object() => parsed,
            _ => return,
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => json!({}),
        Err(_) => return,
    };
    let ours = state
        .get("dns_over_https")
        .and_then(|doh| doh.get("templates"))
        .and_then(|templates| templates.as_str())
        == Some(SECURE_DNS_TEMPLATES);
    if on {
        put_preference(&mut state, &["dns_over_https", "mode"], json!("secure"));
        put_preference(&mut state, &["dns_over_https", "templates"], json!(SECURE_DNS_TEMPLATES));
    } else if ours {
        if let Some(map) = state.as_object_mut() {
            map.remove("dns_over_https");
        }
    } else {
        return;
    }
    if std::fs::create_dir_all(profile).is_ok() {
        if let Ok(text) = serde_json::to_string(&state) {
            // Grava ao lado e troca: um corte no meio nunca deixa o Local
            // State do perfil pela metade (o Chromium descartaria o arquivo).
            let staging = file.with_extension("multialt-tmp");
            if std::fs::write(&staging, text).is_ok() && std::fs::rename(&staging, &file).is_err() {
                let _ = std::fs::remove_file(&staging);
            }
        }
    }
}

/// Expiry (Unix seconds) of a cookie that has to survive the window closing.
pub fn persistent_cookie_expiry(now_secs: f64) -> f64 {
    now_secs + ONE_YEAR_SECS
}

/// Who signed in, from what `READ_LOGIN_USER_SCRIPT` returned. Only a record
/// written at or after `since_ms` counts: an older one in a persistent profile
/// belongs to an earlier login (maybe another account).
pub fn parse_login_user(stored: &Value, since_ms: i64) -> Option<(i64, String)> {
    let record: Value = serde_json::from_str(stored.as_str()?).ok()?;
    let id = record.get("id")?.as_i64().filter(|id| *id > 0)?;
    let at = record.get("at")?.as_i64()?;
    if at < since_ms {
        return None;
    }
    let name = record.get("name").and_then(Value::as_str).unwrap_or_default().to_string();
    Some((id, name))
}

/// A selector or a text as a JavaScript string literal.
fn js_string(text: &str) -> String {
    serde_json::to_string(text).unwrap_or_else(|_| "\"\"".to_string())
}

/// How many times `fill_login` looks at the form (300 ms apart, ~18 s).
const LOGIN_FILL_LOOKS: u32 = 60;
/// Looks in a row with both fields holding our values before pressing the
/// button. The new Roblox login page (variant `refreshSso*`) re-renders the
/// form after it appears and wiped values written too early (relato do dono,
/// 03/12/2026: campos vazios no "Sign in again").
const LOGIN_FILL_STABLE_LOOKS: u32 = 2;

/// What one look found in a login field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LoginField {
    /// Not on the page (yet).
    Missing,
    /// Was empty (or overwritable) and got our value now.
    Filled,
    /// Already holds our value.
    Ours,
    /// Holds something else after we filled it: the person is typing.
    Other,
}

impl LoginField {
    fn parse(text: &str) -> Option<Self> {
        match text {
            "missing" => Some(Self::Missing),
            "filled" => Some(Self::Filled),
            "ours" => Some(Self::Ours),
            "other" => Some(Self::Other),
            _ => None,
        }
    }
}

/// What `fill_login` does after a look.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LoginFillStep {
    /// Look again, carrying this streak.
    Wait(u32),
    /// Both fields kept our values long enough: press the button.
    Submit,
    /// The person took over: never touch the form again.
    Leave,
}

/// Decides the next step from one look and the streak of looks in a row where
/// both fields already held our values.
fn login_fill_step(user: LoginField, pass: LoginField, streak: u32) -> LoginFillStep {
    if user == LoginField::Other || pass == LoginField::Other {
        return LoginFillStep::Leave;
    }
    if user == LoginField::Ours && pass == LoginField::Ours {
        let streak = streak + 1;
        return if streak >= LOGIN_FILL_STABLE_LOOKS { LoginFillStep::Submit } else { LoginFillStep::Wait(streak) };
    }
    LoginFillStep::Wait(0)
}

/// One look at the login form: writes our value in each empty field and says,
/// per field, `missing`, `filled`, `ours` or `other`. Before the first fill
/// (`overwrite`) a field holding something else (the browser's autofill of
/// another account) is overwritten, as before; after it, something else means
/// the person typed, and it stays. Values go through the native `value` setter
/// plus `input`/`change` events so React keeps them, and enter only as JSON
/// string literals. Nothing read from the fields leaves the page.
fn login_fill_look_script(username: &str, password: &str, overwrite: bool) -> String {
    format!(
        "(function () {{\
           var look = function (selector, text) {{\
             var field = document.querySelector(selector);\
             if (!field) {{ return 'missing'; }}\
             if (field.value === text) {{ return 'ours'; }}\
             if (field.value !== '' && !{overwrite}) {{ return 'other'; }}\
             field.focus();\
             var described = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value');\
             described.set.call(field, text);\
             field.dispatchEvent(new Event('input', {{ bubbles: true }}));\
             field.dispatchEvent(new Event('change', {{ bubbles: true }}));\
             return 'filled';\
           }};\
           return look('#login-username', {user}) + ',' + look('#login-password', {pass});\
         }})()",
        user = js_string(username),
        pass = js_string(password),
        overwrite = overwrite,
    )
}

/// Presses the login button: `#login-button` on the old page, the submit button
/// of the password's form on the new one (it has no id and starts disabled).
const LOGIN_SUBMIT_SCRIPT: &str = "(function () {\
   var pass = document.querySelector('#login-password');\
   var button = document.querySelector('#login-button')\
     || (pass && pass.form && pass.form.querySelector('button[type=submit]'))\
     || document.querySelector('form button[type=submit]');\
   if (!button) { return false; }\
   button.disabled = false;\
   button.removeAttribute('disabled');\
   button.click();\
   return true;\
 })()";

/// Reads the per-field answer of `login_fill_look_script`.
fn parse_login_look(value: &Value) -> Option<(LoginField, LoginField)> {
    let (user, pass) = value.as_str()?.split_once(',')?;
    Some((LoginField::parse(user)?, LoginField::parse(pass)?))
}

/// Errors that mean the browser went away, which is what closing wanted.
fn means_disconnected(error: &str) -> bool {
    error.contains("connection closed") || error.contains("connection lost")
}

type PageSocket = WebSocketStream<MaybeTlsStream<TcpStream>>;

/// A DevTools session with one page of the browser.
pub struct CdpClient {
    socket: PageSocket,
    last_id: u64,
}

impl CdpClient {
    /// Attaches to the first page target of the browser listening on `port`.
    pub async fn connect(port: u16) -> Result<Self, String> {
        let local = reqwest::Client::builder()
            .no_proxy()
            .timeout(TARGET_LIST_REQUEST_CEILING)
            .build()
            .map_err(|_| "Could not attach to the browser".to_string())?;
        let listing = format!("http://127.0.0.1:{port}/json");

        let mut page_socket_url: Option<String> = None;
        for attempt in 0..TARGET_LIST_ATTEMPTS {
            if attempt > 0 {
                tokio::time::sleep(TARGET_LIST_PAUSE).await;
            }
            let Ok(response) = local.get(&listing).send().await else {
                continue;
            };
            let Ok(targets) = response.json::<Value>().await else {
                continue;
            };
            page_socket_url = targets.as_array().and_then(|list| {
                list.iter()
                    .find(|target| target.get("type").and_then(Value::as_str) == Some("page"))
                    .and_then(|target| target.get("webSocketDebuggerUrl").and_then(Value::as_str))
                    .map(str::to_string)
            });
            if page_socket_url.is_some() {
                break;
            }
        }
        let url = page_socket_url.ok_or_else(|| "Could not attach to the browser".to_string())?;

        let (socket, _) = match tokio::time::timeout(SOCKET_HANDSHAKE_CEILING, tokio_tungstenite::connect_async(url)).await {
            Err(_) => return Err("Could not attach to the browser: timed out".to_string()),
            Ok(Err(e)) => return Err(format!("Could not attach to the browser: {e}")),
            Ok(Ok(pair)) => pair,
        };
        let mut client = Self { socket, last_id: 0 };
        let _ = client.send("Network.enable", json!({})).await;
        Ok(client)
    }

    /// Sends one command and waits for its answer, skipping events, answers to
    /// other ids and frames that are not JSON text.
    pub async fn send(&mut self, method: &str, params: Value) -> Result<Value, String> {
        self.last_id += 1;
        let id = self.last_id;
        let frame = json!({ "id": id, "method": method, "params": params });
        self.socket
            .send(Message::Text(frame.to_string().into()))
            .await
            .map_err(|e| format!("Browser command failed: {e}"))?;
        match tokio::time::timeout(ANSWER_CEILING, self.answer_to(id)).await {
            Ok(answer) => answer,
            Err(_) => Err("Browser stopped responding".to_string()),
        }
    }

    async fn answer_to(&mut self, id: u64) -> Result<Value, String> {
        loop {
            let frame = match self.socket.next().await {
                None | Some(Ok(Message::Close(_))) => return Err("Browser connection closed".to_string()),
                Some(Err(e)) => return Err(format!("Browser connection lost: {e}")),
                Some(Ok(frame)) => frame,
            };
            let Message::Text(text) = frame else {
                continue;
            };
            let Ok(message) = serde_json::from_str::<Value>(text.as_str()) else {
                continue;
            };
            if message.get("id").and_then(Value::as_u64) != Some(id) {
                continue;
            }
            if let Some(error) = message.get("error") {
                let reason = error.get("message").and_then(Value::as_str).unwrap_or("Browser command failed");
                return Err(reason.to_string());
            }
            return Ok(message.get("result").cloned().unwrap_or(Value::Null));
        }
    }

    /// Runs `expression` in the page (promises awaited) and returns its value.
    pub async fn eval(&mut self, expression: &str) -> Result<Value, String> {
        let result = self
            .send(
                "Runtime.evaluate",
                json!({ "expression": expression, "returnByValue": true, "awaitPromise": true }),
            )
            .await?;
        Ok(result.pointer("/result/value").cloned().unwrap_or(Value::Null))
    }

    pub async fn navigate(&mut self, url: &str) -> Result<(), String> {
        let result = self.send("Page.navigate", json!({ "url": url })).await?;
        match result.get("errorText").and_then(Value::as_str) {
            Some(problem) if !problem.is_empty() => Err(format!("The page did not load: {problem}")),
            _ => Ok(()),
        }
    }

    /// Installs `LOGIN_USER_HOOK` on the current page and on every page after it.
    pub async fn watch_login_response(&mut self) -> Result<(), String> {
        let _ = self.send("Page.enable", json!({})).await;
        self.send("Page.addScriptToEvaluateOnNewDocument", json!({ "source": LOGIN_USER_HOOK }))
            .await?;
        let _ = self.eval(LOGIN_USER_HOOK).await;
        Ok(())
    }

    /// Hides the automation marker and turns passkeys off on every new document.
    pub async fn inject_stealth(&mut self) -> Result<(), String> {
        let _ = self.send("Page.enable", json!({})).await;
        self.send("Page.addScriptToEvaluateOnNewDocument", json!({ "source": stealth_script() }))
            .await?;
        Ok(())
    }

    pub async fn delete_roblosecurity(&mut self, domain: &str) -> Result<(), String> {
        self.send(
            "Network.deleteCookies",
            json!({ "name": ".ROBLOSECURITY", "domain": domain, "path": "/" }),
        )
        .await?;
        Ok(())
    }

    /// Plants the session cookie. With `expires` (Unix seconds) the cookie is
    /// written to the profile and survives the window; without it, it dies
    /// with the window.
    pub async fn set_roblosecurity(&mut self, value: &str, domain: &str, expires: Option<f64>) -> Result<(), String> {
        let mut cookie = json!({
            "name": ".ROBLOSECURITY",
            "value": value,
            "domain": domain,
            "path": "/",
            "secure": true,
            "httpOnly": true,
            "sameSite": "None",
        });
        if let Some(at) = expires {
            cookie["expires"] = json!(at);
        }
        self.send("Network.setCookie", cookie).await?;
        Ok(())
    }

    /// Asks the browser to quit; if it refuses, closes the page. The socket
    /// dropping on the way counts as closed.
    pub async fn close_browser(&mut self) -> Result<(), String> {
        match self.send("Browser.close", json!({})).await {
            Ok(_) => return Ok(()),
            Err(e) if means_disconnected(&e) => return Ok(()),
            Err(_) => {}
        }
        match self.send("Page.close", json!({})).await {
            Ok(_) => Ok(()),
            Err(e) if means_disconnected(&e) => Ok(()),
            Err(e) => Err(e),
        }
    }

    /// The first non-empty `.ROBLOSECURITY` of the browser, if any.
    pub async fn get_roblosecurity(&mut self) -> Result<Option<String>, String> {
        let result = self.send("Network.getAllCookies", json!({})).await?;
        let found = result
            .get("cookies")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter(|cookie| cookie.get("name").and_then(Value::as_str) == Some(".ROBLOSECURITY"))
            .filter_map(|cookie| cookie.get("value").and_then(Value::as_str))
            .find(|value| !value.is_empty())
            .map(str::to_string);
        Ok(found)
    }

    /// Looks for `selector` up to `attempts` times, 300 ms apart.
    pub async fn wait_for_selector(&mut self, selector: &str, attempts: u32) -> bool {
        let probe = format!("document.querySelector({}) ? true : false", js_string(selector));
        for attempt in 0..attempts {
            if attempt > 0 {
                tokio::time::sleep(SELECTOR_POLL).await;
            }
            match self.eval(&probe).await {
                Ok(Value::Bool(true)) => return true,
                // The browser is gone (window closed, Cancel): no point waiting.
                Err(e) if means_disconnected(&e) => return false,
                _ => {}
            }
        }
        false
    }

    /// Fills the Roblox login form until the values stick, then presses the
    /// button once. Says whether it pressed it. Stops without pressing when
    /// the person types something else, or after ~18 s.
    pub async fn fill_login(&mut self, username: &str, password: &str) -> Result<bool, String> {
        self.fill_login_with(username, password, true).await
    }

    /// Fills the login form like [`Self::fill_login`] and leaves the Sign in
    /// button to the person (the "Sign in again" flow, 06/12/2026). `true`
    /// when the values stuck.
    pub async fn fill_login_only(&mut self, username: &str, password: &str) -> Result<bool, String> {
        self.fill_login_with(username, password, false).await
    }

    async fn fill_login_with(&mut self, username: &str, password: &str, press: bool) -> Result<bool, String> {
        let mut streak = 0;
        let mut filled_once = false;
        for attempt in 0..LOGIN_FILL_LOOKS {
            if attempt > 0 {
                tokio::time::sleep(SELECTOR_POLL).await;
            }
            // A look can fail while the page navigates: just look again. The
            // browser gone (window closed, Cancel) ends the fill at once.
            let answer = match self.eval(&login_fill_look_script(username, password, !filled_once)).await {
                Ok(answer) => answer,
                Err(e) if means_disconnected(&e) => return Err(e),
                Err(_) => continue,
            };
            let Some((user, pass)) = parse_login_look(&answer) else {
                continue;
            };
            let touched = |field: LoginField| matches!(field, LoginField::Filled | LoginField::Ours);
            if touched(user) || touched(pass) {
                filled_once = true;
            }
            match login_fill_step(user, pass, streak) {
                LoginFillStep::Wait(next) => streak = next,
                LoginFillStep::Leave => return Ok(false),
                LoginFillStep::Submit if !press => return Ok(true),
                LoginFillStep::Submit => return Ok(self.eval(LOGIN_SUBMIT_SCRIPT).await? == Value::Bool(true)),
            }
        }
        Ok(false)
    }
}

#[cfg(test)]
mod cdp_login_fill_tests {
    use super::*;
    use LoginField::*;

    /// Relato do dono (03/12/2026): no login novo do Roblox o "Sign in again"
    /// deixava os campos vazios. O formulário se redesenha depois de aparecer;
    /// o app preenche de novo até os valores ficarem, e só então aperta.
    #[test]
    fn a_wiped_field_is_filled_again_and_the_button_waits_for_the_values_to_stick() {
        assert_eq!(login_fill_step(Filled, Filled, 0), LoginFillStep::Wait(0));
        assert_eq!(login_fill_step(Ours, Ours, 0), LoginFillStep::Wait(1));
        // Wiped by the re-render: filled again, the streak starts over.
        assert_eq!(login_fill_step(Filled, Filled, 1), LoginFillStep::Wait(0));
        assert_eq!(login_fill_step(Ours, Filled, 1), LoginFillStep::Wait(0));
        assert_eq!(login_fill_step(Ours, Ours, 1), LoginFillStep::Submit);
        assert_eq!(login_fill_step(Missing, Missing, 0), LoginFillStep::Wait(0));
    }

    #[test]
    fn what_the_person_types_is_never_overwritten_nor_submitted() {
        assert_eq!(login_fill_step(Other, Ours, 1), LoginFillStep::Leave);
        assert_eq!(login_fill_step(Ours, Other, 1), LoginFillStep::Leave);
        assert!(login_fill_look_script("user", "pw", false).contains("&& !false"), "after the first fill a different value stays");
        assert!(login_fill_look_script("user", "pw", true).contains("&& !true"));
    }

    #[test]
    fn the_button_of_the_new_login_page_is_found_too() {
        assert!(LOGIN_SUBMIT_SCRIPT.contains("#login-button"), "old page");
        assert!(LOGIN_SUBMIT_SCRIPT.contains("button[type=submit]"), "new page: no id, starts disabled");
        assert!(LOGIN_SUBMIT_SCRIPT.contains("removeAttribute('disabled')"));
    }

    #[test]
    fn credentials_enter_the_page_only_as_string_literals() {
        let (user, pass) = ("a'b\"c", "p'w\\d");
        let script = login_fill_look_script(user, pass, true);
        assert!(script.contains(&js_string(user)));
        assert!(script.contains(&js_string(pass)));
        assert!(!script.contains("console"), "nothing is logged from the page");
    }

    #[test]
    fn the_look_answer_is_read_field_by_field() {
        assert_eq!(parse_login_look(&json!("ours,filled")), Some((Ours, Filled)));
        assert_eq!(parse_login_look(&json!("missing,other")), Some((Missing, Other)));
        assert_eq!(parse_login_look(&json!("weird")), None);
        assert_eq!(parse_login_look(&json!(true)), None);
    }
}

#[cfg(test)]
mod cdp_passkey_off_tests {
    use super::*;

    /// O Roblox passou a pedir "salvar chave de acesso" (passkey) no cadastro e
    /// no login; no navegador do app isso abre o diálogo do Windows Hello ou o
    /// QR code do celular e trava quem está criando contas (relato de 18/11/2026).
    #[test]
    fn the_stealth_script_turns_passkeys_off_on_every_page() {
        let script = stealth_script();
        assert!(script.contains("webdriver"), "o que já fazia continua");
        assert!(script.contains("PublicKeyCredential"), "o site deixa de ver suporte a passkey");
        assert!(script.contains("publicKey"), "só os pedidos de passkey são recusados");
        assert!(script.contains("NotAllowedError"), "recusa como 'cancelado', e o site segue pela senha");
    }
}

#[cfg(test)]
mod cdp_hook_slot_tests {
    use super::*;

    #[test]
    fn the_hook_writes_the_slot_the_reader_reads() {
        assert!(LOGIN_USER_HOOK.contains(&format!("'{LOGIN_USER_SLOT}'")));
        assert!(READ_LOGIN_USER_SCRIPT.contains(LOGIN_USER_SLOT));
    }

    #[test]
    fn a_preference_path_replaces_scalars_on_the_way() {
        let mut root = json!({ "a": 1 });
        put_preference(&mut root, &["a", "b", "c"], json!(true));
        assert_eq!(root, json!({ "a": { "b": { "c": true } } }));
    }
}

#[cfg(test)]
mod cdp_secure_dns_tests {
    use super::*;

    fn temp_profile(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("multialt-secure-dns-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn local_state(dir: &Path) -> Value {
        serde_json::from_str(&std::fs::read_to_string(dir.join("Local State")).unwrap()).unwrap()
    }

    /// Ticket 0051: com a opção ligada, o navegador do login usa DoH em modo
    /// seguro, e o resto do `Local State` (que o Chrome grava) fica.
    #[test]
    fn on_writes_secure_mode_and_keeps_the_rest_of_local_state() {
        let dir = temp_profile("on");
        std::fs::write(dir.join("Local State"), r#"{"browser":{"enabled_labs_experiments":[]}}"#).unwrap();
        apply_secure_dns(&dir, true);
        let state = local_state(&dir);
        assert_eq!(state["dns_over_https"]["mode"], "secure");
        assert_eq!(state["dns_over_https"]["templates"], SECURE_DNS_TEMPLATES);
        assert!(state["browser"].is_object(), "Chrome's own keys stay");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn off_removes_only_what_we_wrote() {
        let dir = temp_profile("off");
        apply_secure_dns(&dir, true);
        apply_secure_dns(&dir, false);
        assert!(local_state(&dir).get("dns_over_https").is_none(), "our setting is gone");

        std::fs::write(dir.join("Local State"), r#"{"dns_over_https":{"mode":"secure","templates":"https://other/dns"}}"#)
            .unwrap();
        apply_secure_dns(&dir, false);
        assert_eq!(local_state(&dir)["dns_over_https"]["templates"], "https://other/dns", "someone else's DoH stays");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn off_on_a_new_profile_writes_nothing_and_a_broken_file_is_left_alone() {
        let dir = temp_profile("new");
        apply_secure_dns(&dir, false);
        assert!(!dir.join("Local State").exists());
        std::fs::write(dir.join("Local State"), "{not json").unwrap();
        apply_secure_dns(&dir, true);
        assert_eq!(std::fs::read_to_string(dir.join("Local State")).unwrap(), "{not json");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
#[path = "__contract__/b09_cdp_contract_tests.rs"]
mod b09_cdp_contract_tests;
