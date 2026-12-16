//! `NexusServer`: the listening socket, the registry of connected clients and
//! everything the page can ask (status, list, commands, log, client controls).

use super::connection;
use super::control_list::{AccountView, ControlList};
use super::script_library::{NexusScript, ScriptLibrary};
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::{HashMap, VecDeque};
use std::net::Ipv4Addr;
use std::path::PathBuf;
use std::sync::atomic::{Ordering, AtomicBool, AtomicU64};
use std::sync::{Arc, Mutex, MutexGuard};
use tokio::sync::{mpsc, watch};

/// Where the server's events go: the Tauri event bus in the app, a closure in
/// the contract tests.
pub(super) type EventSink = Arc<dyn Fn(&str, Value) + Send + Sync>;

/// Where the handshake password comes from (auditoria A-02): in the app,
/// `AccountControl.NexusPassword` read at each connection (a change applies
/// without restarting the server); empty = no password.
pub(super) type PasswordSource = Arc<dyn Fn() -> String + Send + Sync>;

#[derive(Debug, Clone, Serialize)]
pub struct NexusStatus {
    pub running: bool,
    pub port: Option<u16>,
    pub connected_count: usize,
}

/// A control a client created on the page (button, text box, number, label)
/// or a line break between them. Only in memory.
#[derive(Debug, Clone, Serialize)]
pub struct CustomElement {
    pub name: String,
    pub element_type: String,
    pub content: String,
    pub size: Option<(i32, i32)>,
    pub margin: Option<(i32, i32, i32, i32)>,
    pub decimal_places: Option<i32>,
    pub increment: Option<String>,
    pub value: String,
    pub is_newline: bool,
}

/// What a connection's writer is asked to do.
pub(super) enum Outgoing {
    Text(String),
    Close,
}

/// A registered connection (one per username).
pub(super) struct Client {
    pub id: u64,
    pub outbox: mpsc::Sender<Outgoing>,
    /// What the client's executor calls itself (`identifyexecutor()`, sent by Nexus.lua since 02/12/2026).
    executor: Option<String>,
    /// When a full queue was last reported for this client (once a minute).
    dropped_logged: Option<std::time::Instant>,
}

/// Lines the Nexus Output keeps; older ones are dropped (ideia 71, 02/12/2026: a script calling `Nexus:Log` in a
/// loop made the app's memory grow without end).
pub(super) const LOG_LINES: usize = 2000;
/// Characters a single Output line keeps.
pub(super) const LOG_LINE_CHARS: usize = 4000;
/// Messages waiting for one client; past this the client is not reading and new ones are dropped.
pub(super) const OUTBOX_CAPACITY: usize = 256;

/// `message` cut to `LOG_LINE_CHARS` characters, saying how much was left out.
fn capped_line(message: &str) -> String {
    match message.char_indices().nth(LOG_LINE_CHARS) {
        None => message.to_string(),
        Some((at, _)) => format!("{}… ({} more characters)", &message[..at], message[at..].chars().count()),
    }
}

struct Running {
    port: u16,
    stop: watch::Sender<bool>,
}

pub struct NexusServer {
    list: Mutex<ControlList>,
    /// The script library (`NexusScripts.json`). Lock order: never hold `list` while taking `scripts`.
    scripts: Mutex<ScriptLibrary>,
    clients: Mutex<HashMap<String, Client>>,
    log: Mutex<VecDeque<String>>,
    elements: Mutex<Vec<CustomElement>>,
    running: Mutex<Option<Running>>,
    events: Mutex<Option<EventSink>>,
    password: Mutex<Option<PasswordSource>>,
    next_id: AtomicU64,
    /// The last refusal of each name (lowercase key), for the Output and the Setup diagnosis (ideia 70).
    refusals: Mutex<HashMap<String, Refusal>>,
}

/// Why a client was turned away.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RefusalReason {
    /// The name is not on the Nexus list.
    NotListed,
    /// The password did not match (or none was sent).
    WrongPassword,
    /// No name or no numeric user id in the address (an old or edited Nexus.lua).
    NoIdentity,
}

/// One refused name, as the page shows it.
#[derive(Debug, Clone, Serialize)]
pub struct Refusal {
    /// The name the client sent, cleaned up (letters, digits and `_`, at most 32).
    pub name: String,
    pub reason: RefusalReason,
    /// Seconds since 1970 of the last attempt.
    pub at: u64,
    /// How many times it was refused since the app opened.
    pub attempts: u32,
    #[serde(skip)]
    logged: Option<std::time::Instant>,
}

/// Names the refusal map keeps; past it the oldest go (a client sending new names forever cannot grow it).
const REFUSALS_KEPT: usize = 200;

/// How often the same refusal goes to the Output: a refused Nexus.lua tries again and again.
const REFUSAL_LOG_EVERY: std::time::Duration = std::time::Duration::from_secs(60);

/// The executor name a client reports, as the page may show it: letters, digits, spaces and `-_.()`, at most 40.
/// Empty after that: none.
pub fn shown_executor(raw: &str) -> Option<String> {
    let name: String = raw
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.' | '(' | ')'))
        .take(40)
        .collect();
    let name = name.trim().to_string();
    (!name.is_empty()).then_some(name)
}

/// The name as it may appear in the log: Roblox usernames are letters, digits and `_`; anything else (a forged
/// query) is dropped, so nothing the client sends can write a line of its own.
pub(super) fn shown_name(raw: &str) -> String {
    let name: String = raw.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '_').take(32).collect();
    if name.is_empty() { "(no name)".to_string() } else { name }
}

/// The Output line for a refusal (English, like the rest of the Nexus log).
pub(super) fn refusal_line(name: &str, reason: RefusalReason) -> String {
    match reason {
        RefusalReason::NotListed => {
            format!("{name} tried to connect but is not on the Nexus list. Add it in Setup (Choose the accounts).")
        }
        RefusalReason::WrongPassword => format!(
            "Refused {name}: wrong or missing Nexus password. Save Nexus.lua again and put the new file in your tool."
        ),
        RefusalReason::NoIdentity => format!(
            "Refused {name}: the script did not send the account name and user id. Save Nexus.lua again from MultiAlt."
        ),
    }
}

/// A poisoned lock still holds usable data; the server never gives up on it.
fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn parse_pair(text: &str) -> Option<(i32, i32)> {
    let parts: Vec<i32> = text.split(',').map(|p| p.trim().parse().ok()).collect::<Option<_>>()?;
    match parts.as_slice() {
        [a, b] => Some((*a, *b)),
        _ => None,
    }
}

fn parse_quad(text: &str) -> Option<(i32, i32, i32, i32)> {
    let parts: Vec<i32> = text.split(',').map(|p| p.trim().parse().ok()).collect::<Option<_>>()?;
    match parts.as_slice() {
        [a, b, c, d] => Some((*a, *b, *c, *d)),
        _ => None,
    }
}

impl NexusServer {
    pub(super) fn new(data_path: PathBuf, scripts_path: PathBuf) -> Self {
        let server = NexusServer {
            list: Mutex::new(ControlList::load(data_path)),
            scripts: Mutex::new(ScriptLibrary::load(scripts_path)),
            clients: Mutex::new(HashMap::new()),
            log: Mutex::new(VecDeque::new()),
            elements: Mutex::new(Vec::new()),
            running: Mutex::new(None),
            events: Mutex::new(None),
            password: Mutex::new(None),
            next_id: AtomicU64::new(1),
            refusals: Mutex::new(HashMap::new()),
        };
        server.migrate_free_text_auto_execute();
        server
    }

    /// Auto execute was free text per account until 01/12/2026; now it is a choice of library scripts. Each old
    /// text becomes the script `legacy-<username>` (created only if missing) and the account uses it. Without loss
    /// and idempotent: the script is saved before the account changes, the account only drops the text it still has
    /// word for word, and a second run finds nothing to do or reuses the same script. With the library unreadable
    /// nothing moves and the old text keeps running (`auto_executes_of`).
    fn migrate_free_text_auto_execute(&self) {
        let pending = lock(&self.list).legacy_auto_executes();
        if pending.is_empty() {
            return;
        }
        for (username, text) in pending {
            let created = {
                let mut library = lock(&self.scripts);
                if !library.is_readable() {
                    return;
                }
                legacy_script_for(&mut library, &username, &text)
            };
            let id = match created {
                Ok(id) => id,
                Err(e) => {
                    eprintln!("[nexus] auto execute of {username} stays as text: {e}");
                    continue;
                }
            };
            if let Err(e) = lock(&self.list).adopt_migrated(&username, &id, &text) {
                eprintln!("[nexus] auto execute of {username} stays as text: {e}");
            }
        }
    }

    /// A server of its own for the contract tests, reading and writing the
    /// control list at `data_path` (never the user's file).
    #[cfg(test)]
    pub fn contract_server(data_path: PathBuf) -> &'static NexusServer {
        let scripts = data_path.with_extension("scripts.json");
        Box::leak(Box::new(NexusServer::new(data_path, scripts)))
    }

    // -- lifecycle -----------------------------------------------------------

    pub async fn start(&'static self, port: u16, allow_external: bool, app: tauri::AppHandle) -> Result<u16, String> {
        use tauri::{Emitter, Manager};
        let settings_app = app.clone();
        let password: PasswordSource = Arc::new(move || {
            settings_app
                .try_state::<crate::data::settings::SettingsStore>()
                .map(|settings| settings.get_string("AccountControl", "NexusPassword"))
                .unwrap_or_default()
        });
        *lock(&self.password) = Some(password);
        let sink: EventSink = Arc::new(move |name: &str, payload: Value| {
            let _ = app.emit(name, payload);
        });
        self.start_with(port, allow_external, sink).await
    }

    /// The password every handshake has to bring (`""` = none).
    pub(super) fn expected_password(&self) -> String {
        let source = lock(&self.password).clone();
        source.map(|read| read()).unwrap_or_default()
    }

    /// The contract tests pick the password instead of the app's settings.
    #[cfg(test)]
    pub fn set_password_source_for_tests(&self, source: PasswordSource) {
        *lock(&self.password) = Some(source);
    }

    /// `start` with the events going to `events(name, payload)`.
    #[cfg(test)]
    pub async fn start_for_contract(
        &'static self,
        port: u16,
        allow_external: bool,
        events: Arc<dyn Fn(&str, Value) + Send + Sync>,
    ) -> Result<u16, String> {
        self.start_with(port, allow_external, events).await
    }

    async fn start_with(&'static self, port: u16, allow_external: bool, sink: EventSink) -> Result<u16, String> {
        if self.is_running() {
            return Err("Nexus server is already running".to_string());
        }
        let ip = if allow_external { Ipv4Addr::UNSPECIFIED } else { Ipv4Addr::LOCALHOST };
        let listener = tokio::net::TcpListener::bind((ip, port))
            .await
            .map_err(|e| format!("Failed to bind port {port}: {e}"))?;
        let bound = listener.local_addr().map(|a| a.port()).unwrap_or(port);
        let (stop_tx, stop_rx) = watch::channel(false);
        {
            let mut running = lock(&self.running);
            if running.is_some() {
                return Err("Nexus server is already running".to_string());
            }
            *running = Some(Running { port: bound, stop: stop_tx });
        }
        *lock(&self.events) = Some(sink);
        let problem = lock(&self.list).problem();
        if let Some(problem) = problem {
            self.report(problem);
        }
        tokio::spawn(self.accept_loop(listener, stop_rx));
        Ok(bound)
    }

    async fn accept_loop(&'static self, listener: tokio::net::TcpListener, mut stop: watch::Receiver<bool>) {
        loop {
            tokio::select! {
                _ = stop.changed() => break,
                accepted = listener.accept() => match accepted {
                    Ok((stream, _)) => {
                        tokio::spawn(connection::serve(self, stream, stop.clone()));
                    }
                    Err(_) => tokio::time::sleep(std::time::Duration::from_millis(50)).await,
                },
            }
        }
    }

    pub fn stop(&self) {
        let Some(running) = lock(&self.running).take() else {
            return;
        };
        let _ = running.stop.send(true);
        drop(running);
        let clients: Vec<Client> = lock(&self.clients).drain().map(|(_, c)| c).collect();
        for client in clients {
            // A full queue does not matter here: the stop signal closes the socket anyway.
            let _ = client.outbox.try_send(Outgoing::Close);
        }
        lock(&self.list).set_all_offline();
    }

    pub fn is_running(&self) -> bool {
        lock(&self.running).is_some()
    }

    pub fn get_status(&self) -> NexusStatus {
        let port = lock(&self.running).as_ref().map(|r| r.port);
        NexusStatus { running: port.is_some(), port, connected_count: lock(&self.clients).len() }
    }

    /// A locked PRO build ignores every message, even from clients that were
    /// already connected.
    pub(super) fn accepts_client_messages(&self) -> bool {
        crate::license::gate::app_unlocked()
    }

    // -- control list ----------------------------------------------------------

    pub fn get_accounts(&self) -> Vec<AccountView> {
        lock(&self.list).views()
    }

    pub fn add_account(&self, username: &str) -> Result<(), String> {
        let result = lock(&self.list).add(username);
        if let Err(e) = &result {
            if lock(&self.list).problem().is_some() {
                self.report(e.clone());
            }
        }
        result
    }

    pub fn remove_accounts(&self, usernames: &[String]) {
        let result = lock(&self.list).remove(usernames);
        self.report_failure(result);
    }

    pub fn set_ticked(&self, usernames: &[String]) {
        let result = lock(&self.list).set_ticked(usernames);
        self.report_failure(result);
    }

    pub fn update_account(&self, update: AccountView) {
        let result = lock(&self.list).update(&update);
        self.report_failure(result);
    }

    pub(super) fn edit_account(&self, username: &str, edit: impl FnOnce(&mut super::control_list::SavedAccount)) {
        let result = lock(&self.list).edit(username, edit);
        self.report_failure(result);
    }

    /// The listed account `username` stands for, ignoring case (see `ControlList::listed_name`).
    pub(super) fn listed_name(&self, username: &str) -> Option<String> {
        lock(&self.list).listed_name(username)
    }

    /// Notes a refused client and says so in the Output, at most once a minute for the same name and reason.
    pub(super) fn note_refused(&self, raw_name: &str, reason: RefusalReason) {
        let name = shown_name(raw_name);
        let now = std::time::Instant::now();
        let should_log = {
            let mut refusals = lock(&self.refusals);
            let entry = refusals.entry(name.to_ascii_lowercase()).or_insert_with(|| Refusal {
                name: name.clone(),
                reason,
                at: 0,
                attempts: 0,
                logged: None,
            });
            let same_as_logged = entry.reason == reason
                && entry.logged.is_some_and(|at| now.duration_since(at) < REFUSAL_LOG_EVERY);
            entry.name = name.clone();
            entry.reason = reason;
            entry.at = std::time::UNIX_EPOCH.elapsed().map_or(0, |d| d.as_secs());
            entry.attempts = entry.attempts.saturating_add(1);
            if !same_as_logged {
                entry.logged = Some(now);
            }
            let log = !same_as_logged;
            if refusals.len() > REFUSALS_KEPT {
                if let Some(oldest) = refusals.iter().min_by_key(|(_, r)| r.at).map(|(k, _)| k.clone()) {
                    refusals.remove(&oldest);
                }
            }
            log
        };
        if should_log {
            self.append_log(&refusal_line(&name, reason));
        }
    }

    /// The connected accounts and the executor each one reported (if any), for the Setup diagnosis.
    pub fn connected_executors(&self) -> HashMap<String, Option<String>> {
        lock(&self.clients).iter().map(|(name, client)| (name.clone(), client.executor.clone())).collect()
    }

    /// The refusals since the app opened, newest first.
    pub fn recent_refusals(&self) -> Vec<Refusal> {
        let mut all: Vec<Refusal> = lock(&self.refusals).values().cloned().collect();
        all.sort_by(|a, b| b.at.cmp(&a.at).then_with(|| a.name.cmp(&b.name)));
        all
    }

    /// An account that connected is no longer "refused".
    fn forget_refusal(&self, username: &str) {
        lock(&self.refusals).remove(&username.to_ascii_lowercase());
    }

    /// What runs when `username` connects, one `execute` each: its library scripts in order, then the old free
    /// text if it still has one. Separate on purpose (audit R1, 02/12/2026): joined in one Lua chunk, a syntax error
    /// or a top-level `return` in one script stopped all the others.
    pub(super) fn auto_executes_of(&self, username: &str) -> Vec<String> {
        let Some((text, ids)) = lock(&self.list).auto_parts(username) else {
            return Vec::new();
        };
        let library = lock(&self.scripts);
        let mut parts: Vec<String> =
            ids.iter().filter_map(|id| library.content_of(id)).filter(|c| !c.trim().is_empty()).collect();
        if !text.trim().is_empty() {
            parts.push(text);
        }
        parts
    }

    #[cfg(test)]
    pub(super) fn views_for_test(&self) -> Vec<AccountView> {
        lock(&self.list).views()
    }

    // -- script library ---------------------------------------------------------

    pub fn scripts(&self) -> Vec<NexusScript> {
        lock(&self.scripts).list()
    }

    pub fn save_script(&self, id: Option<&str>, name: &str, content: &str) -> Result<NexusScript, String> {
        lock(&self.scripts).save_script(id, name, content)
    }

    /// Deletes the script and takes it off every account.
    pub fn delete_script(&self, id: &str) -> Result<(), String> {
        lock(&self.scripts).delete(id)?;
        lock(&self.list).drop_script(id)
    }

    /// Refuses an id that is not in the library (audit R3): it would hang on the accounts and never run.
    pub fn set_script_accounts(&self, id: &str, usernames: &[String]) -> Result<(), String> {
        if lock(&self.scripts).content_of(id).is_none() {
            return Err(format!("Script not found: {id}"));
        }
        lock(&self.list).set_script_accounts(id, usernames)
    }

    /// The scripts `username` runs on connect; ids not in the library are dropped.
    pub fn set_account_scripts(&self, username: &str, ids: &[String]) -> Result<(), String> {
        let known: Vec<String> = {
            let library = lock(&self.scripts);
            ids.iter().filter(|id| library.content_of(id).is_some()).cloned().collect()
        };
        lock(&self.list).set_account_scripts(username, &known)
    }

    // -- connections -----------------------------------------------------------

    /// Registers a client that passed the handshake (replacing an older socket
    /// of the same name) and marks the account online. Returns its id.
    pub(super) fn register(
        &self,
        username: &str,
        job_id: &str,
        outbox: mpsc::Sender<Outgoing>,
        executor: Option<String>,
    ) -> u64 {
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        self.forget_refusal(username);
        lock(&self.clients).insert(username.to_string(), Client { id, outbox, dropped_logged: None, executor });
        lock(&self.list).set_online(username, job_id);
        self.emit("nexus-account-connected", json!({ "username": username }));
        id
    }

    /// A session ended. Only the session still registered under the name
    /// cleans up; one that a rejoin replaced leaves everything alone.
    pub(super) fn session_ended(&self, username: &str, id: u64) {
        {
            let mut clients = lock(&self.clients);
            match clients.get(username) {
                Some(client) if client.id == id => {
                    clients.remove(username);
                }
                _ => return,
            }
        }
        lock(&self.list).set_offline(username);
        self.emit("nexus-account-disconnected", json!({ "username": username }));
    }

    fn send_to(&self, usernames: &[String], message: &str) {
        let mut stuck = Vec::new();
        {
            let mut clients = lock(&self.clients);
            for name in usernames {
                if let Some(client) = clients.get_mut(name) {
                    if Self::queue(client, message) {
                        stuck.push(name.clone());
                    }
                }
            }
        }
        self.report_stuck(stuck);
    }

    /// Queues `message` for one client. True when the queue was full and the drop should be reported now (once a
    /// minute per client).
    fn queue(client: &mut Client, message: &str) -> bool {
        match client.outbox.try_send(Outgoing::Text(message.to_string())) {
            Err(mpsc::error::TrySendError::Full(_)) => {
                let now = std::time::Instant::now();
                let report = client.dropped_logged.is_none_or(|at| now.duration_since(at) >= std::time::Duration::from_secs(60));
                if report {
                    client.dropped_logged = Some(now);
                }
                report
            }
            _ => false,
        }
    }

    fn report_stuck(&self, names: Vec<String>) {
        for name in names {
            self.report(format!(
                "Dropped messages for {name}: its Nexus.lua is not reading ({OUTBOX_CAPACITY} already waiting)."
            ));
        }
    }

    /// To every ticked account that is online.
    pub fn send_command(&self, message: &str) {
        let targets = lock(&self.list).ticked_online();
        self.send_to(&targets, message);
    }

    /// To every connected client.
    pub fn send_to_all(&self, message: &str) {
        let mut stuck = Vec::new();
        {
            let mut clients = lock(&self.clients);
            for (name, client) in clients.iter_mut() {
                if Self::queue(client, message) {
                    stuck.push(name.clone());
                }
            }
        }
        self.report_stuck(stuck);
    }

    // -- log and events --------------------------------------------------------

    pub(super) fn emit(&self, name: &str, payload: Value) {
        let sink = lock(&self.events).clone();
        if let Some(sink) = sink {
            sink(name, payload);
        }
    }

    pub(super) fn append_log(&self, message: &str) {
        let line = capped_line(message);
        {
            let mut log = lock(&self.log);
            log.push_back(line.clone());
            while log.len() > LOG_LINES {
                log.pop_front();
            }
        }
        self.emit("nexus-log", json!({ "message": line }));
    }

    /// A problem the user has to see: in the Output and in the app log.
    fn report(&self, message: String) {
        eprintln!("[nexus] {message}");
        self.append_log(&message);
    }

    fn report_failure(&self, result: Result<(), String>) {
        if let Err(e) = result {
            self.report(e);
        }
    }

    pub fn get_log(&self) -> Vec<String> {
        lock(&self.log).iter().cloned().collect()
    }

    pub fn clear_log(&self) {
        lock(&self.log).clear();
    }

    // -- client controls -------------------------------------------------------

    pub fn get_elements(&self) -> Vec<CustomElement> {
        lock(&self.elements).clone()
    }

    pub fn set_element_value(&self, name: &str, value: &str) {
        if let Some(element) = lock(&self.elements).iter_mut().find(|e| e.name == name) {
            element.value = value.to_string();
        }
    }

    pub(super) fn element_value(&self, name: &str) -> String {
        lock(&self.elements)
            .iter()
            .find(|e| e.name == name)
            .map(|e| e.value.clone())
            .unwrap_or_default()
    }

    /// `kind` is the command name without `Create` (`Button`, `TextBox`...).
    pub(super) fn create_element(&self, kind: &str, payload: &HashMap<String, String>) {
        let Some(name) = payload.get("Name").filter(|n| !n.is_empty()) else {
            return;
        };
        let content = payload.get("Content").cloned().unwrap_or_default();
        {
            let mut elements = lock(&self.elements);
            if elements.iter().any(|e| &e.name == name) {
                return;
            }
            elements.push(CustomElement {
                name: name.clone(),
                element_type: kind.to_string(),
                content: content.clone(),
                size: payload.get("Size").and_then(|s| parse_pair(s)),
                margin: payload.get("Margin").and_then(|s| parse_quad(s)),
                decimal_places: payload.get("DecimalPlaces").and_then(|s| s.trim().parse().ok()),
                increment: payload.get("Increment").cloned(),
                value: content.clone(),
                is_newline: false,
            });
        }
        self.emit(
            "nexus-element-created",
            json!({ "name": name, "elementType": kind, "content": content }),
        );
    }

    pub(super) fn add_newline(&self) {
        {
            let mut elements = lock(&self.elements);
            let name = format!("__newline_{}", elements.len());
            elements.push(CustomElement {
                name,
                element_type: "NewLine".to_string(),
                content: String::new(),
                size: None,
                margin: None,
                decimal_places: None,
                increment: None,
                value: String::new(),
                is_newline: true,
            });
        }
        self.emit("nexus-element-newline", json!({}));
    }
}

/// Shared by a session and its Auto Execute task: set by the first `ping`.
pub(super) type ReadyFlag = Arc<AtomicBool>;

/// The library script that holds the old free text of `username`: `legacy-<username>`, or `-2`, `-3`... when a
/// script of that id already exists with other content (audit, 02/12/2026: someone who went back to an older version,
/// edited the free text there and updated again must not lose the new text to the old script). A script with the
/// same content is reused, so running it twice creates nothing.
fn legacy_script_for(library: &mut ScriptLibrary, username: &str, text: &str) -> Result<String, String> {
    for n in 1u32.. {
        let id = if n == 1 { format!("legacy-{username}") } else { format!("legacy-{username}-{n}") };
        match library.content_of(&id) {
            Some(content) if content == text => return Ok(id),
            Some(_) => continue,
            None => {
                let name = if n == 1 { format!("{username} auto execute") } else { format!("{username} auto execute {n}") };
                library.save_script(Some(&id), &name, text)?;
                return Ok(id);
            }
        }
    }
    unreachable!()
}

/// Auto execute em texto livre (formato até 01/12/2026) vira script da biblioteca sem perder nada, uma vez só, e
/// continua rodando enquanto a biblioteca não abre.
#[cfg(test)]
mod nexus_script_migration_tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    static N: AtomicU32 = AtomicU32::new(0);

    fn temp(tag: &str) -> (PathBuf, PathBuf) {
        let n = N.fetch_add(1, Ordering::SeqCst);
        let nanos = std::time::UNIX_EPOCH.elapsed().map_or(0, |since| since.as_nanos());
        let list = std::env::temp_dir().join(format!("nexus-migrate-{tag}-{nanos}-{n}.json"));
        let scripts = list.with_extension("scripts.json");
        (list, scripts)
    }

    fn cleanup(paths: &[&PathBuf]) {
        for path in paths {
            let _ = std::fs::remove_file(path);
            let mut bak = path.file_name().unwrap().to_os_string();
            bak.push(".bak");
            let _ = std::fs::remove_file(path.with_file_name(bak));
        }
    }

    const OLD_FORMAT: &str = r#"[
  {"Username": "ana", "AutoExecute": "print('farm')\nloadstring(x)()", "PlaceId": 5, "IsChecked": true},
  {"Username": "bia", "AutoExecute": "", "RelaunchDelay": 12},
  {"Username": "caio"}
]"#;

    #[test]
    fn old_free_text_becomes_a_library_script_without_losing_anything() {
        let (list, scripts) = temp("old");
        std::fs::write(&list, OLD_FORMAT).unwrap();
        let server = NexusServer::new(list.clone(), scripts.clone());

        let library = server.scripts();
        assert_eq!(library.len(), 1);
        assert_eq!(library[0].id, "legacy-ana");
        assert_eq!(library[0].name, "ana auto execute");
        assert_eq!(library[0].content, "print('farm')\nloadstring(x)()");

        let views = server.views_for_test();
        let ana = views.iter().find(|v| v.username == "ana").unwrap();
        assert_eq!(ana.auto_execute, "");
        assert_eq!(ana.auto_scripts, vec!["legacy-ana".to_string()]);
        // O resto da conta fica como estava.
        assert_eq!(ana.place_id, 5);
        assert!(ana.is_checked);
        let bia = views.iter().find(|v| v.username == "bia").unwrap();
        assert!(bia.auto_scripts.is_empty());
        assert_eq!(bia.relaunch_delay, 12.0);

        // Ao conectar roda o mesmo texto de antes.
        assert_eq!(server.auto_executes_of("ana"), vec!["print('farm')\nloadstring(x)()".to_string()]);
        assert!(server.auto_executes_of("bia").is_empty());
        cleanup(&[&list, &scripts]);
    }

    #[test]
    fn running_the_migration_again_changes_nothing() {
        let (list, scripts) = temp("twice");
        std::fs::write(&list, OLD_FORMAT).unwrap();
        drop(NexusServer::new(list.clone(), scripts.clone()));
        let list_after_first = std::fs::read_to_string(&list).unwrap();
        let scripts_after_first = std::fs::read_to_string(&scripts).unwrap();

        let again = NexusServer::new(list.clone(), scripts.clone());
        assert_eq!(again.scripts().len(), 1);
        assert_eq!(std::fs::read_to_string(&list).unwrap(), list_after_first);
        assert_eq!(std::fs::read_to_string(&scripts).unwrap(), scripts_after_first);
        cleanup(&[&list, &scripts]);
    }

    /// A migração morreu entre gravar o script e gravar a conta: na próxima vez, o mesmo script (mesmo conteúdo) é
    /// reaproveitado, sem duplicar.
    #[test]
    fn a_migration_cut_in_half_reuses_the_same_script() {
        let (list, scripts) = temp("half");
        std::fs::write(&list, OLD_FORMAT).unwrap();
        std::fs::write(
            &scripts,
            r#"[{"id": "legacy-ana", "name": "ana auto execute", "content": "print('farm')\nloadstring(x)()"}]"#,
        )
        .unwrap();
        let server = NexusServer::new(list.clone(), scripts.clone());
        assert_eq!(server.scripts().len(), 1);
        let ana = server.views_for_test().into_iter().find(|v| v.username == "ana").unwrap();
        assert_eq!(ana.auto_scripts, vec!["legacy-ana".to_string()]);
        assert_eq!(ana.auto_execute, "");
        cleanup(&[&list, &scripts]);
    }

    /// Quem voltou para uma versão anterior, editou o texto livre lá e atualizou de novo: o `legacy-ana` antigo tem
    /// outro conteúdo. O texto novo vira `legacy-ana-2` e é ele que roda; o script antigo fica como estava.
    #[test]
    fn a_legacy_script_with_other_content_is_kept_and_the_new_text_gets_its_own() {
        let (list, scripts) = temp("other");
        std::fs::write(&list, OLD_FORMAT).unwrap();
        std::fs::write(&scripts, r#"[{"id": "legacy-ana", "name": "ana auto execute", "content": "edited later"}]"#).unwrap();
        let server = NexusServer::new(list.clone(), scripts.clone());
        let library = server.scripts();
        assert_eq!(library.len(), 2);
        assert_eq!(library[0].content, "edited later", "an existing script is never overwritten");
        assert_eq!(library[1].id, "legacy-ana-2");
        assert_eq!(library[1].content, "print('farm')\nloadstring(x)()");
        let ana = server.views_for_test().into_iter().find(|v| v.username == "ana").unwrap();
        assert_eq!(ana.auto_scripts, vec!["legacy-ana-2".to_string()]);
        assert_eq!(server.auto_executes_of("ana"), vec!["print('farm')\nloadstring(x)()".to_string()]);

        // De novo: nada muda.
        drop(server);
        let again = NexusServer::new(list.clone(), scripts.clone());
        assert_eq!(again.scripts().len(), 2);
        cleanup(&[&list, &scripts]);
    }

    #[test]
    fn a_script_id_that_is_not_in_the_library_is_refused() {
        let (list, scripts) = temp("ghost");
        let server = NexusServer::new(list.clone(), scripts.clone());
        lock(&server.list).add("ana").unwrap();
        assert!(server.set_script_accounts("ghost", &["ana".to_string()]).is_err());
        let real = server.save_script(None, "Real", "r()").unwrap();
        server.set_account_scripts("ana", &["ghost".to_string(), real.id.clone(), real.id.clone()]).unwrap();
        let ana = server.views_for_test().into_iter().find(|v| v.username == "ana").unwrap();
        assert_eq!(ana.auto_scripts, vec![real.id]);
        cleanup(&[&list, &scripts]);
    }

    #[test]
    fn with_an_unreadable_library_the_old_text_keeps_running() {
        let (list, scripts) = temp("broken");
        std::fs::write(&list, OLD_FORMAT).unwrap();
        std::fs::write(&scripts, "[{\"id\": ").unwrap();
        let server = NexusServer::new(list.clone(), scripts.clone());
        assert!(server.scripts().is_empty());
        assert_eq!(std::fs::read_to_string(&list).unwrap(), OLD_FORMAT, "the list file is not touched");
        assert_eq!(server.auto_executes_of("ana"), vec!["print('farm')\nloadstring(x)()".to_string()]);
        cleanup(&[&list, &scripts]);
    }

    #[test]
    fn scripts_run_in_order_and_a_deleted_one_leaves_every_account() {
        let (list, scripts) = temp("order");
        let server = NexusServer::new(list.clone(), scripts.clone());
        lock(&server.list).add("ana").unwrap();
        lock(&server.list).add("bia").unwrap();
        let first = server.save_script(None, "First", "a()").unwrap();
        let second = server.save_script(None, "Second", "b()").unwrap();
        server.set_script_accounts(&second.id, &["ana".to_string(), "bia".to_string()]).unwrap();
        server.set_script_accounts(&first.id, &["ana".to_string()]).unwrap();
        assert_eq!(server.auto_executes_of("ana"), vec!["b()".to_string(), "a()".to_string()]);
        assert_eq!(server.auto_executes_of("bia"), vec!["b()".to_string()]);

        server.delete_script(&second.id).unwrap();
        assert_eq!(server.auto_executes_of("ana"), vec!["a()".to_string()]);
        assert!(server.auto_executes_of("bia").is_empty());
        assert!(server.views_for_test().iter().all(|v| !v.auto_scripts.contains(&second.id)));
        cleanup(&[&list, &scripts]);
    }
}

// Ideia 71 (02/12/2026): o log do Nexus e a fila de saída de cada cliente não tinham teto.
#[cfg(test)]
mod nexus_limits_tests {
    use super::*;

    fn server(tag: &str) -> &'static NexusServer {
        let nanos = std::time::UNIX_EPOCH.elapsed().map_or(0, |d| d.as_nanos());
        NexusServer::contract_server(std::env::temp_dir().join(format!("nexus-limits-{tag}-{nanos}.json")))
    }

    #[test]
    fn the_log_keeps_only_the_newest_lines() {
        let server = server("log");
        for i in 0..LOG_LINES + 5 {
            server.append_log(&format!("line {i}"));
        }
        let log = server.get_log();
        assert_eq!(log.len(), LOG_LINES);
        assert_eq!(log.first().map(String::as_str), Some("line 5"), "the oldest ones go");
        assert_eq!(log.last().cloned(), Some(format!("line {}", LOG_LINES + 4)));
    }

    #[test]
    fn a_huge_line_is_cut_and_says_how_much_was_left_out() {
        let server = server("line");
        server.append_log(&"é".repeat(LOG_LINE_CHARS + 10));
        let line = server.get_log().remove(0);
        assert!(line.starts_with(&"é".repeat(LOG_LINE_CHARS)), "cut on a character, not a byte");
        assert!(line.ends_with("(10 more characters)"), "{}", &line[line.len() - 40..]);
        server.append_log("short");
        assert_eq!(server.get_log()[1], "short");
    }

    #[test]
    fn a_client_that_stops_reading_loses_new_messages_and_it_is_reported_once_a_minute() {
        let (outbox, _inbox) = mpsc::channel::<Outgoing>(OUTBOX_CAPACITY);
        let mut client = Client { id: 1, outbox, dropped_logged: None, executor: None };
        for _ in 0..OUTBOX_CAPACITY {
            assert!(!NexusServer::queue(&mut client, "x"), "room left");
        }
        assert!(NexusServer::queue(&mut client, "x"), "full: report it");
        assert!(!NexusServer::queue(&mut client, "x"), "already reported this minute");
        assert_eq!(client.outbox.capacity(), 0);
    }

    #[test]
    fn a_full_queue_shows_up_in_the_output() {
        let server = server("stuck");
        let (outbox, _inbox) = mpsc::channel::<Outgoing>(OUTBOX_CAPACITY);
        lock(&server.clients).insert("alice".into(), Client { id: 1, outbox, dropped_logged: None, executor: None });
        for _ in 0..OUTBOX_CAPACITY + 3 {
            server.send_to_all("hello");
        }
        let log = server.get_log();
        assert_eq!(log.len(), 1, "{log:?}");
        assert!(log[0].starts_with("Dropped messages for alice"), "{log:?}");
    }
}

// Portão de 9319902f/8b49bed1: o mapa de recusas tem teto (um cliente que manda nomes novos sem parar não o faz crescer).
#[cfg(test)]
mod nexus_refusal_cap_tests {
    use super::*;

    #[test]
    fn the_refusal_map_keeps_at_most_its_cap() {
        let nanos = std::time::UNIX_EPOCH.elapsed().map_or(0, |d| d.as_nanos());
        let server = NexusServer::contract_server(std::env::temp_dir().join(format!("nexus-refusal-cap-{nanos}.json")));
        for i in 0..REFUSALS_KEPT + 30 {
            server.note_refused(&format!("name{i}"), RefusalReason::NotListed);
        }
        assert!(server.recent_refusals().len() <= REFUSALS_KEPT + 1);
    }
}
