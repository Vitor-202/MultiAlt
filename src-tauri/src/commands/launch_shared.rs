/// O `UserID` da conta principal, se houver (uma só; ver `Account::is_main`).
/// Para as ondas seguintes (launch, Auto Rejoin) lerem num lugar só.
#[allow(dead_code)]
pub(crate) fn main_account_id(store: &AccountStore) -> Option<i64> {
    store.main_account_id().ok().flatten()
}

/// Emit one structured line to the launch console (frontend listens on the
/// "launch-log" event). `level` is one of "info" | "success" | "warn" | "error"
/// | "debug" ("debug" = detail for support, never counted as a problem);
/// `step` is a short machine code (start, isolation, auth, target, pid, spawn,
/// wait, done) the UI can use for coloring/icons.
///
/// `message` é uma frase em inglês com `{{parametros}}` (`log_msg!`), nunca
/// português nem texto já montado: a tela a traduz com `t(key, params)`. Ver
/// `log_msg.rs` e `docs/features/console.md`.
pub(crate) fn emit_launch_log(
    app: &tauri::AppHandle,
    user_id: i64,
    level: &str,
    step: &str,
    message: impl Into<LogMsg>,
) {
    let message = message.into();
    log_msg::record_launch_log(Some(user_id), level, step, &message);
    let _ = app.emit(
        "launch-log",
        log_msg::launch_log_payload(Some(user_id), level, step, &message),
    );
}

/// As linhas do Console guardadas no backend (anel de 2000, as últimas 24 h,
/// também em `RAMConsole.jsonl` na pasta de dados), com `seq` crescente. `since` = o último `seq` que a tela já viu; sem ele,
/// vêm todas. Nunca leva cookie nem senha (`log_msg::redact_secrets`).
#[tauri::command]
fn get_launch_log(since: Option<u64>) -> Vec<log_msg::LaunchLogLine> {
    log_msg::launch_log_since(since)
}

/// Botão Clear do Console: apaga as linhas da tela e do arquivo.
/// Erro: a tela limpou, mas o arquivo não pôde ser apagado (a tela avisa).
#[tauri::command]
fn clear_launch_log() -> Result<(), String> {
    log_msg::clear_launch_log()
}

/// Linha de console que nao pertence a uma conta: inicio/fim de uma sessao de
/// Botting, por exemplo. O frontend ja aceita `userId: null` e desenha "—";
/// passar `0` faria o console imprimir "0" no lugar do nome.
pub(crate) fn emit_session_log(
    app: &tauri::AppHandle,
    level: &str,
    step: &str,
    message: impl Into<LogMsg>,
) {
    let message = message.into();
    log_msg::record_launch_log(None, level, step, &message);
    let _ = app.emit(
        "launch-log",
        log_msg::launch_log_payload(None, level, step, &message),
    );
}

/// Group name used to bucket accounts that failed to launch because Roblox
/// reports them as moderated/banned.
pub(crate) const MODERATED_GROUP: &str = "moderadas";

/// Returns true if an auth-ticket error string indicates the account is
/// moderated/banned (Roblox returns 403 with `"User is moderated"`).
pub(crate) fn is_moderated_error(err: &str) -> bool {
    let e = err.to_lowercase();
    e.contains("moderated") || e.contains("is banned") || e.contains("account has been")
}

/// What the Console says when the authentication ticket fails, as
/// `(level, step, line)`. A banned or restricted account (Roblox's 403 "User is
/// moderated") gets a plain sentence plus one muted line with Roblox's own
/// answer; any other failure keeps the single raw line. Pure on purpose: the
/// tests read it without an `AppHandle`.
pub(crate) fn auth_ticket_failure_lines(
    error: &str,
    known: Option<&ModerationStatus>,
) -> Vec<(&'static str, &'static str, LogMsg)> {
    if crate::api::auth::is_account_moderated_error(error) {
        // O 403 "User is moderated" vem tanto do ban quanto da trava "confirme
        // que é humano" (captcha). Só se diz "banida" quando o estado lido do
        // Roblox (cache da checagem antes do launch) é um ban valendo.
        let sentence = match known {
            Some(status) if ban_is_active(status, chrono::Utc::now()) => log_msg!("Roblox says this account is banned or restricted, so it can't join games. Open it in the browser to see the reason and whether it can be fixed or appealed."),
            Some(status) if status.state == ModerationState::Locked => log_msg!("Not a ban: Roblox wants you to confirm you're human. Open the account in the browser, finish the check there, then try again."),
            _ => log_msg!("Roblox won't let this account join right now: it is banned, locked until you confirm you're human, or under review. Open it in the browser to see which."),
        };
        return vec![
            ("error", "moderated", sentence),
            (
                "info",
                "auth",
                log_msg!("Roblox answered: {{error}}", error = crate::api::auth::moderated_error_detail(error)),
            ),
        ];
    }
    vec![("error", "auth", log_msg!("Authentication ticket failed: {{error}}", error = error.to_string()))]
}

/// Why the Discord alert says the launch failed: "banned" only when Roblox's
/// state says the ban is active — a captcha lock answers the same 403.
pub(crate) fn auth_ticket_webhook_reason(error: &str, known: Option<&ModerationStatus>) -> WebhookReason {
    let banned = known.is_some_and(|status| ban_is_active(status, chrono::Utc::now()));
    if crate::api::auth::is_account_moderated_error(error) && banned {
        WebhookReason::Banned
    } else {
        WebhookReason::AuthTicketFailed
    }
}

/// After a ticket failure that means "banned or restricted": ask Roblox for the
/// real state (banned, warned, locked...) so the account row shows it, like the
/// account check does. Read-only (`read_without_refresh`): never signs anything
/// out, and a failure here changes nothing.
///
/// The Discord "launch failed" alert of a moderated ticket waits for this read,
/// so a real ban is reported as banned even with a cold cache (pre-launch check
/// off) and a captcha lock is not; a failed read falls back to the cache.
pub(crate) fn refresh_moderation_after_ticket_failure(app: &tauri::AppHandle, user_id: i64, error: String) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let state = app.state::<AccountStore>();
        let fetched = fetch_moderation(state.inner(), Some(&app), user_id, api::http_client::client()).await.ok();
        let known = fetched.or_else(|| cached_moderation(user_id, std::time::Instant::now()));
        notify_webhook(
            &app,
            WebhookEventKind::LaunchFailed,
            user_id,
            Some(auth_ticket_webhook_reason(&error, known.as_ref())),
            None,
        );
    });
}

/// Move an account into the "moderadas" group and persist it, then notify the
/// frontend so it can refresh and surface a toast. No-op if already grouped.
/// `status` is Roblox's state as read: the event carries it (a locked account
/// gets the "not a ban" toast) and only an active ban goes to Discord as banned.
pub(crate) fn mark_account_moderated(store: &AccountStore, app: &tauri::AppHandle, user_id: i64, status: &ModerationStatus) {
    let already = store
        .get_all()
        .ok()
        .and_then(|all| all.into_iter().find(|candidate| candidate.user_id == user_id))
        .map(|account| account.group == MODERATED_GROUP);
    if already == Some(false) {
        // Só o grupo muda, dentro da trava (F-09): uma troca de senha que caia
        // entre a leitura e a gravação não é desfeita.
        let mut moved = false;
        let _ = store.update_with(user_id, |account| {
            if account.group != MODERATED_GROUP {
                account.group = MODERATED_GROUP.to_string();
                moved = true;
            }
        });
        if moved {
            let _ = app.emit(
                "account-moderated",
                serde_json::json!({ "userId": user_id, "group": MODERATED_GROUP, "state": status.state }),
            );
            record_moderated_history(app, user_id);
            // Só na primeira vez (a conta acabou de ir para o grupo): o
            // aviso não se repete a cada launch recusado. O alerta diz "Account
            // banned": trava, advertência e ban vencido não vão para ele.
            if ban_is_active(status, chrono::Utc::now()) {
                notify_webhook(
                    app,
                    WebhookEventKind::Moderated,
                    user_id,
                    Some(WebhookReason::Banned),
                    webhook_place_of(user_id),
                );
            }
        }
    }
}

/// O ticket do launch falhou porque a sessão morreu ("Re-login required", sem
/// renovação automática), não por rede, limite de pedidos ou verificação.
pub(crate) fn launch_error_means_dead_session(error: &str) -> bool {
    error == session_relogin_error() || is_auth_session_error(error)
}

/// Sessão morta descoberta ao abrir: marca a conta inválida (a bolinha vermelha
/// da lista, como o "Conferir contas") e avisa a tela (`account-session-dead`).
/// Antes só o "Conferir contas" marcava, e a conta que falhava ao abrir
/// continuava parecendo boa (26/10/2026). Nada além do `Valid` muda.
pub(crate) fn mark_account_session_dead(store: &AccountStore, app: &tauri::AppHandle, user_id: i64, error: &str) {
    // O ticket falhou: a moderação guardada (6 h) não vale mais, o próximo launch lê de novo.
    forget_moderation(user_id);
    if note_dead_session(store, user_id, error) {
        let _ = app.emit("account-session-dead", serde_json::json!({ "userId": user_id }));
    }
}

/// Grava `Valid = false` e diz se a tela deve ser avisada: **sempre** que o erro é de
/// sessão morta, o valor mudando ou não. `run_with_session_retry` já grava a marca um
/// passo antes do launch; avisar só na mudança deixava a lista sem o ponto vermelho
/// (auditoria de 21/12/2026).
fn note_dead_session(store: &AccountStore, user_id: i64, error: &str) -> bool {
    if !launch_error_means_dead_session(error) {
        return false;
    }
    let _ = store.set_valid(user_id, false);
    true
}

/// Quais grupos de campos de uma abertura vieram da exceção da conta (e não do
/// perfil global). É o que o registro de exceções do lado Windows guarda para
/// desfazer na próxima conta sem exceção (`OverrideLedger`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AccountSourced {
    pub fps: bool,
    pub volume: bool,
    pub graphics: bool,
    /// Tela cheia e/ou tamanho de janela.
    pub window: bool,
}

/// O que o patch de client settings aplica numa abertura: o perfil global
/// (Settings › Launch/Optimization) com a exceção da conta por cima.
#[derive(Clone, Default)]
struct WindowsClientOverrides {
    max_fps: Option<u32>,
    master_volume: Option<f32>,
    graphics: Option<GraphicsQuality>,
    /// `Some(true)` abre em tela cheia, `Some(false)` em janela, `None` deixa
    /// como o Roblox tiver gravado.
    fullscreen: Option<bool>,
    window_size: Option<(u32, u32)>,
    /// A exceção da conta pede "janela maximizada" (`StartMaximized=true`).
    maximized: bool,
    fast_flags: Option<serde_json::Map<String, serde_json::Value>>,
    /// O que veio da exceção da conta.
    from_account: AccountSourced,
    /// De onde vieram as FastFlags (exceção da conta, `off`, arquivo próprio).
    #[cfg(target_os = "windows")]
    fast_flags_source: platform::windows::FastFlagsSource,
    /// As FastFlags que caíram (e por quê), para o log do launch.
    fast_flag_notes: Vec<ClientSettingsNote>,
}

/// Nível de qualidade gráfica pedido ao cliente. Existe como enum porque
/// "automático" **não é** um nível: é o Roblox decidindo sozinho, gravado num
/// campo diferente do XML. Passar `0` como se fosse um nível fazia o valor
/// cair no `clamp(1, 10)` e virar 1 — a pior qualidade, não a automática.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)] // Automatic so e construido por chamadores PRO
pub(crate) enum GraphicsQuality {
    Automatic,
    /// Nível fixo de 1 a 10 (o `clamp` é feito na escrita do XML).
    Level(u32),
}

/// Exceções de cliente de **uma conta só**, por cima do perfil global.
///
/// Ficam em `Account.fields` (portanto no `AccountData.json`, junto de
/// `RobloxVersion`), e são aplicadas no instante em que aquela conta vai abrir.
///
/// Ressalva que precisa ficar escrita: `ClientAppSettings.json` é por pasta de
/// versão do Roblox e `GlobalBasicSettings_13.xml` é por usuário do Windows —
/// os dois são **globais**. "Por conta" funciona porque a fila de launch é
/// sequencial e o patch roda imediatamente antes de cada spawn; não é
/// isolamento de verdade. Um cliente aberto ainda pode reescrever o XML antes
/// de o novo o ler — por isso o tamanho da janela é conferido pelo PID depois
/// do spawn (`spawn_client_window_enforcement`).
///
/// Grátis nas duas builds desde 05/12/2026 (decisão do dono; foi PRO de 13/11
/// a 05/12/2026, `ProFeature::AccountOverrides`): só `account_client_overrides`
/// cria este struct a partir da conta, sem pedir licença. Exceção nova (como as
/// FastFlags por conta) entra como campo aqui e é lida em
/// `parse_account_client_overrides`.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct AccountClientOverrides {
    pub max_fps: Option<u32>,
    pub master_volume: Option<f32>,
    pub graphics: Option<GraphicsQuality>,
    pub fullscreen: Option<bool>,
    pub window_size: Option<(u32, u32)>,
    /// "Tela: janela maximizada" (`ClientOverrideFullscreen = maximized`,
    /// pedido do dono de 14/11/2026): ocupa o monitor **com** a moldura. Vem
    /// sempre com `fullscreen = Some(false)` e sem `window_size`.
    pub maximized: bool,
    pub start_minimized: Option<bool>,
    /// FastFlags desta conta (`None` = segue o perfil global).
    pub fast_flags: Option<AccountFastFlags>,
    /// As entradas das FastFlags da conta que caíram (para o log do launch).
    pub fast_flag_notes: Vec<ClientSettingsNote>,
}

/// O que a conta faz com as FastFlags (`ClientOverrideFastFlagsMode`, pedido
/// do dono de 13/11/2026). `global` (ou campo vazio) não vira exceção nenhuma.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum AccountFastFlags {
    /// Nenhuma FastFlag do app nesta abertura: as que o app escreveu antes
    /// voltam ao valor de antes do app; as chaves da pessoa ficam.
    Off,
    /// As da conta (`ClientOverrideFastFlags`, objeto JSON) por cima das do
    /// perfil global — mesma chave, a conta vence. Passam pela lista do Roblox
    /// no launch, como as globais. Vale mesmo com as globais desligadas.
    Custom(serde_json::Map<String, serde_json::Value>),
}

/// Chave de `Account.fields` que liga as exceções. Sem ela em `"true"`, os
/// outros campos são ignorados — dá para guardar uma configuração desligada.
pub(crate) const ACCOUNT_OVERRIDES_ENABLED_FIELD: &str = "ClientOverridesEnabled";

fn field_str<'a>(fields: &'a HashMap<String, String>, key: &str) -> Option<&'a str> {
    fields
        .get(key)
        .map(|v| v.trim())
        .filter(|value| !value.is_empty())
}

fn field_bool(fields: &HashMap<String, String>, key: &str) -> Option<bool> {
    match field_str(fields, key)?.to_ascii_lowercase().as_str() {
        "true" | "1" => Some(true),
        "false" | "0" => Some(false),
        _ => None,
    }
}

fn field_u32(fields: &HashMap<String, String>, key: &str) -> Option<u32> {
    field_str(fields, key)?.parse::<u32>().ok().filter(|v| *v > 0)
}

/// As exceções de uma conta, para o launch. `None` quando ela não tem exceção
/// valendo — e todo consumidor (launch de uma conta, fila, Auto Rejoin, grade)
/// segue só as configurações globais.
///
/// Grátis desde 05/12/2026: os campos `ClientOverride*` gravados na época do
/// PRO valem como estão, sem licença.
pub(crate) fn account_client_overrides(
    fields: &HashMap<String, String>,
) -> Option<AccountClientOverrides> {
    parse_account_client_overrides(fields)
}

/// Lê as exceções de uma conta. `None` quando o interruptor está desligado ou
/// quando nenhum campo tem valor útil — assim o resto do launch continua
/// falando "esta conta não tem exceção" em vez de aplicar um struct vazio.
fn parse_account_client_overrides(
    fields: &HashMap<String, String>,
) -> Option<AccountClientOverrides> {
    if field_bool(fields, ACCOUNT_OVERRIDES_ENABLED_FIELD) != Some(true) {
        return None;
    }

    let graphics = field_str(fields, "ClientOverrideGraphics").and_then(|raw| {
        if raw.eq_ignore_ascii_case("auto") || raw.eq_ignore_ascii_case("automatic") {
            Some(GraphicsQuality::Automatic)
        } else {
            raw.parse::<u32>()
                .ok()
                .filter(|lvl| (1..=10).contains(lvl))
                .map(GraphicsQuality::Level)
        }
    });

    let master_volume = field_str(fields, "ClientOverrideVolume")
        .and_then(|raw| raw.parse::<f32>().ok())
        .filter(|v| v.is_finite())
        .map(|v| v.clamp(0.0, 1.0));

    // `ClientOverrideFullscreen`: `true`, `false` ou `maximized` (janela
    // maximizada, com moldura). Um build antigo lê `maximized` como vazio e
    // herda o global — nunca trava o launch.
    let screen = field_str(fields, "ClientOverrideFullscreen").map(|v| v.to_ascii_lowercase());
    let maximized = screen.as_deref() == Some("maximized");
    let fullscreen = if maximized {
        Some(false)
    } else {
        field_bool(fields, "ClientOverrideFullscreen")
    };

    let width = field_u32(fields, "ClientOverrideWindowWidth");
    let height = field_u32(fields, "ClientOverrideWindowHeight");
    // Meia janela não é janela: largura sem altura é configuração incompleta,
    // e aplicar só uma das duas deixaria o cliente num tamanho que ninguém
    // pediu.
    // Maximizada não tem tamanho: o W×H guardado de quando ela era "em
    // janela" fica no arquivo (volta se a pessoa trocar de novo), mas não vale.
    let window_size = match (width, height) {
        (Some(w), Some(h)) if !maximized => Some((w, h)),
        _ => None,
    };

    let (fast_flags, fast_flag_notes) = account_fast_flags_with_notes(fields);
    let overrides = AccountClientOverrides {
        max_fps: field_u32(fields, "ClientOverrideMaxFPS"),
        master_volume,
        graphics,
        fullscreen,
        window_size,
        maximized,
        start_minimized: field_bool(fields, "ClientOverrideStartMinimized"),
        fast_flags,
        fast_flag_notes,
    };

    if overrides == AccountClientOverrides::default() {
        return None;
    }
    Some(overrides)
}

/// `ClientOverrideFastFlagsMode` + `ClientOverrideFastFlags`. JSON quebrado,
/// que não é objeto ou vazio no modo `custom` vale como `global` (regra nº 1:
/// nunca trava o launch); o painel da conta mostra o erro enquanto se digita.
fn account_fast_flags(fields: &HashMap<String, String>) -> Option<AccountFastFlags> {
    account_fast_flags_with_notes(fields).0
}

/// Como `account_fast_flags`, com as entradas que caíram. Leitura tolerante
/// (decisão do dono, 09/12/2026): uma entrada quebrada ou de tipo errado cai
/// sozinha e as boas valem; só o texto vazio ou que não é objeto não vale.
#[cfg(target_os = "windows")]
fn account_fast_flags_with_notes(fields: &HashMap<String, String>) -> (Option<AccountFastFlags>, Vec<ClientSettingsNote>) {
    let Some(mode) = field_str(fields, "ClientOverrideFastFlagsMode").map(|m| m.to_ascii_lowercase()) else {
        return (None, Vec::new());
    };
    match mode.as_str() {
        "off" => (Some(AccountFastFlags::Off), Vec::new()),
        "custom" => {
            let Some(raw) = field_str(fields, "ClientOverrideFastFlags") else {
                return (None, Vec::new());
            };
            let read = platform::windows::read_fast_flags_tolerant(raw);
            let notes = fast_flags_read_notes(&read);
            let flags = (!read.accepted.is_empty()).then(|| AccountFastFlags::Custom(read.accepted));
            (flags, notes)
        }
        _ => (None, Vec::new()),
    }
}

/// Sem Windows não há leitor tolerante: só objeto JSON inteiro vale.
#[cfg(not(target_os = "windows"))]
fn account_fast_flags_with_notes(fields: &HashMap<String, String>) -> (Option<AccountFastFlags>, Vec<ClientSettingsNote>) {
    let Some(mode) = field_str(fields, "ClientOverrideFastFlagsMode").map(|m| m.to_ascii_lowercase()) else {
        return (None, Vec::new());
    };
    match mode.as_str() {
        "off" => (Some(AccountFastFlags::Off), Vec::new()),
        "custom" => {
            let parsed = field_str(fields, "ClientOverrideFastFlags")
                .and_then(|raw| serde_json::from_str::<serde_json::Value>(raw).ok());
            match parsed {
                Some(serde_json::Value::Object(map)) if !map.is_empty() => (Some(AccountFastFlags::Custom(map)), Vec::new()),
                _ => (None, Vec::new()),
            }
        }
        _ => (None, Vec::new()),
    }
}

/// As notas do que a leitura tolerante largou (a lista do Roblox entra depois).
#[cfg(target_os = "windows")]
fn fast_flags_read_notes(read: &platform::windows::FastFlagsRead) -> Vec<ClientSettingsNote> {
    let mut notes = Vec::new();
    if let Some(fatal) = &read.fatal {
        notes.push(ClientSettingsNote::FlagsUnusable(fatal.clone()));
    }
    for dropped in &read.dropped {
        notes.push(ClientSettingsNote::FlagDropped { name: dropped.name.clone(), reason: dropped.reason.code() });
    }
    for name in &read.duplicates {
        notes.push(ClientSettingsNote::FlagDuplicate(name.clone()));
    }
    notes
}

// ── a janela do cliente, conferida pelo PID ──────────────────────────────
//
// O `StartScreenSize` do `GlobalBasicSettings_13.xml` é **um arquivo para todos
// os clientes**. O patch roda logo antes do spawn, mas um cliente já aberto
// (a conta principal com a exceção dela, por exemplo) pode reescrever o XML
// entre o patch e o instante em que o cliente novo o lê — e a alt abria com o
// tamanho da principal (03/10/2026). O XML continua sendo gravado (é o que faz
// o cliente já nascer no tamanho certo na maioria das vezes), mas quem garante
// é a conferência depois do spawn: achada a janela do PID novo, ela recebe o
// tamanho resolvido para ESTA conta.

/// O que o launch resolveu para a janela desta conta — a mesma coisa que foi
/// gravada no XML.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct ClientWindowInputs {
    /// `Some(true)` = tela cheia (exceção da conta); `Some(false)` = em janela
    /// (exceção, ou o valor do jogador que o registro das exceções pôs de volta
    /// depois da tela cheia de outra conta).
    pub fullscreen: Option<bool>,
    /// O tamanho gravado no `StartScreenSize` (exceção da conta, senão o
    /// perfil global com `OverrideClientWindowSize`).
    pub window_size: Option<(u32, u32)>,
    /// A conta tem janela própria (exceção com tamanho ou tela cheia) — fica
    /// fora da grade (`account_keeps_own_window`).
    pub keeps_own_window: bool,
    /// A exceção da conta pede "janela maximizada".
    pub maximized: bool,
    pub start_minimized: bool,
    /// `General.AutoArrangeGrid`.
    pub auto_arrange_grid: bool,
    /// O retângulo que o Watcher salvou (`SaveWindowPositions`); só o launch
    /// avulso o restaura.
    pub saved_rect: Option<(i32, i32, i32, i32)>,
}

/// O que fazer com a janela quando ela aparecer.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct ClientWindowPlan {
    /// Tamanho a impor, no mesmo sentido do `StartScreenSize`.
    pub size: Option<(u32, u32)>,
    /// Pôr a janela na primeira célula livre da grade.
    pub grid: bool,
    /// Posição (e tamanho, se `size` não vier) a restaurar.
    pub saved_rect: Option<(i32, i32, i32, i32)>,
    /// A conta abre em janela (tamanho no plano, ou `Fullscreen=false`
    /// resolvido): se a janela aparecer em tela cheia, essa tela cheia veio do
    /// XML regravado por outro cliente, e é tirada — uma vez.
    pub leave_fullscreen: bool,
    /// A janela vai para a grade: se nascer maximizada, volta ao normal — uma
    /// vez (`should_leave_maximized`).
    pub leave_maximized: bool,
    /// "Janela maximizada" da exceção: se a janela aparecer normal, é
    /// maximizada — uma vez (`should_maximize`). Nada de grade, tamanho nem
    /// posição salva.
    pub maximize: bool,
}

impl ClientWindowPlan {
    pub fn is_noop(&self) -> bool {
        self.size.is_none()
            && !self.grid
            && self.saved_rect.is_none()
            && !self.leave_fullscreen
            && !self.maximize
    }
}

/// O piso que `rewrite_global_basic_settings` aplica ao `StartScreenSize`: o
/// tamanho imposto na janela é o mesmo que o XML recebeu.
const MIN_CLIENT_WINDOW: (u32, u32) = (320, 240);

pub(crate) fn client_window_plan(inputs: ClientWindowInputs) -> ClientWindowPlan {
    // Tela cheia e começar minimizado são pedidos do usuário que mexer na
    // janela desfaria.
    if inputs.start_minimized || inputs.fullscreen == Some(true) {
        return ClientWindowPlan::default();
    }
    // Maximizada fica no monitor em que a janela abriu, fora da grade. Tela
    // cheia herdada de outro cliente sai antes, e aí ela é maximizada.
    if inputs.maximized {
        return ClientWindowPlan {
            leave_fullscreen: true,
            maximize: true,
            ..ClientWindowPlan::default()
        };
    }
    // Conta com janela própria fica fora da grade, com o tamanho e a posição
    // dela; para as outras, a grade vence a posição salva pelo Watcher.
    let grid = inputs.auto_arrange_grid && !inputs.keeps_own_window;
    ClientWindowPlan {
        size: inputs
            .window_size
            .map(|(w, h)| (w.max(MIN_CLIENT_WINDOW.0), h.max(MIN_CLIENT_WINDOW.1))),
        grid,
        saved_rect: if grid { None } else { inputs.saved_rect },
        // Com tamanho no plano a conta é "em janela" por definição (o XML
        // grava `Fullscreen=false` junto do `StartScreenSize`). Sem tamanho e
        // sem `Some(false)`, a tela cheia é preferência do próprio jogador —
        // mesmo com a grade (`an_alt_with_nothing_resolved_keeps_the_players_own_fullscreen`).
        leave_fullscreen: inputs.window_size.is_some() || inputs.fullscreen == Some(false),
        // Maximizada não é modo de jogo: é como a janela foi fechada da última
        // vez (quem joga maximizado pelo site). Com a grade, volta ao normal.
        leave_maximized: grid,
        maximize: false,
    }
}

/// A conta tem uma janela que é dela: exceção de launch com tamanho próprio,
/// tela cheia ou janela maximizada. Essas ficam fora da grade (automática e manual) — a
/// grade encolheria a conta principal ao tamanho das alts.
pub(crate) fn account_keeps_own_window(fields: &HashMap<String, String>) -> bool {
    account_client_overrides(fields)
        .map(|o| o.keeps_own_window())
        .unwrap_or(false)
}

impl AccountClientOverrides {
    /// Ver `account_keeps_own_window`.
    pub(crate) fn keeps_own_window(&self) -> bool {
        self.window_size.is_some() || self.fullscreen == Some(true) || self.maximized
    }
}

/// Os PIDs rastreados cujas contas têm janela própria. `tracked` são pares
/// `(user_id, pid)`; conta que não está mais na lista entra na grade.
pub(crate) fn pids_keeping_own_window(
    tracked: &[(i64, u32)],
    fields_by_user: &HashMap<i64, HashMap<String, String>>,
) -> HashSet<u32> {
    tracked
        .iter()
        .filter(|(user_id, _)| {
            fields_by_user
                .get(user_id)
                .map(account_keeps_own_window)
                .unwrap_or(false)
        })
        .map(|(_, pid)| *pid)
        .collect()
}

/// `General.AutoArrangeGrid`, ligado por padrão (também quando a chave sumiu
/// do INI).
pub(crate) fn auto_arrange_grid_enabled(settings: &SettingsStore) -> bool {
    settings
        .get("General", "AutoArrangeGrid")
        .ok()
        .flatten()
        .map(|v| v != "false")
        .unwrap_or(true)
}

/// Monitores (índices de 1 em diante; vazio = todos) e gap da grade — os
/// mesmos da aba Windows da Choose Game (`GridMonitors`, `GridGap`).
pub(crate) fn grid_layout_settings(settings: &SettingsStore) -> (Vec<usize>, i32) {
    let monitors = settings
        .get_string("General", "GridMonitors")
        .split(',')
        .filter_map(|s| s.trim().parse::<usize>().ok())
        .filter(|i| *i > 0)
        .collect();
    let gap = settings
        .get_int("General", "GridGap")
        .unwrap_or(20)
        .clamp(0, 200) as i32;
    (monitors, gap)
}

/// Célula menor que o mínimo do Roblox (`General.GridAllowSmallWindows`) e
/// janelas sem moldura (`General.GridBorderless`) — as duas desligadas por
/// padrão, só para clientes que o app abriu. Ver docs/features/performance.md.
///
/// "Best size for each monitor" (`General.GridAutoFit`) é **grátis** nas duas
/// edições (decisão do dono, 03/12/2026; até aí era PRO,
/// `best_window_size`): a grade lê a chave sem perguntar pela
/// licença, na automática do launch e no botão Arrange in grid (os dois
/// passam por aqui).
#[cfg(target_os = "windows")]
pub(crate) fn grid_window_style(settings: &SettingsStore) -> platform::windows::GridWindowStyle {
    platform::windows::GridWindowStyle {
        allow_small: settings.get_bool("General", "GridAllowSmallWindows"),
        borderless: settings.get_bool("General", "GridBorderless"),
        auto_fit: settings.get_bool("General", "GridAutoFit"),
        // `General.GridAlign`: `start` (padrão, canto de cima à esquerda) ou
        // `center`. Vale no launch, no botão, na prévia e no checkup.
        align: platform::windows::GridAlign::from_setting(&settings.get_string("General", "GridAlign")),
        // `General.GridCoverTaskbar` (lote RAM+, onda 2): a grade vai até
        // embaixo da barra de tarefas. Desligado por padrão.
        cover_taskbar: settings.get_bool("General", "GridCoverTaskbar"),
        // `General.GridKeepLandscape` (item 7 da referência): o melhor tamanho fica
        // só deitado. Desligado por padrão: ele enche a área.
        keep_landscape: settings.get_bool("General", "GridKeepLandscape"),
    }
}

/// O tamanho de janela do perfil global (`OverrideClientWindowSize`), ou
/// `None` com ele desligado.
pub(crate) fn global_window_size(
    settings: &SettingsStore,
    profile: LaunchClientProfile,
) -> Option<(u32, u32)> {
    let override_window_key = profile_key(
        profile,
        "OverrideClientWindowSize",
        "BottingPlayerOverrideClientWindowSize",
        "BottingBotOverrideClientWindowSize",
    );
    let window_width_key = profile_key(profile, "ClientWindowWidth", "BottingPlayerClientWindowWidth", "BottingBotClientWindowWidth");
    let window_height_key =
        profile_key(profile, "ClientWindowHeight", "BottingPlayerClientWindowHeight", "BottingBotClientWindowHeight");
    if !settings.get_bool("General", override_window_key) {
        return None;
    }
    let w = settings.get_int("General", window_width_key).unwrap_or(1280);
    let h = settings.get_int("General", window_height_key).unwrap_or(720);
    (w > 0 && h > 0).then_some((w as u32, h as u32))
}

/// Os PIDs dos clientes rastreados cujas contas têm janela própria — os que a
/// grade não pode mexer nem contar como ocupando célula.
#[cfg(target_os = "windows")]
pub(crate) fn grid_excluded_pids(accounts: &AccountStore) -> HashSet<u32> {
    let tracked: Vec<(i64, u32)> = platform::windows::tracker()
        .get_all()
        .into_iter()
        .map(|p| (p.user_id, p.pid))
        .collect();
    let fields_by_user: HashMap<i64, HashMap<String, String>> = accounts
        .get_all()
        .unwrap_or_default()
        .into_iter()
        .map(|a| (a.user_id, a.fields))
        .collect();
    let mut pids = pids_keeping_own_window(&tracked, &fields_by_user);
    // E as que escolheram ficar fora da grade ou preencher o monitor
    // (commands/window_layout.rs, grátis).
    pids.extend(grid_pids_kept_out_by_choice(accounts));
    pids
}

/// O que o patch resolveu para a janela, devolvido para a conferência depois
/// do spawn.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct ResolvedClientWindow {
    pub fullscreen: Option<bool>,
    pub window_size: Option<(u32, u32)>,
    pub maximized: bool,
    /// A gravação nos arquivos do Roblox falhou (arquivo preso, pasta sem
    /// permissão...). O launch segue (regra nº 1); quem chama põe o aviso no
    /// Console da conta (`warn_client_settings_not_applied`).
    pub settings_error: Option<String>,
    /// O que o patch fez e o que deixou de fazer (arquivo gravado, flags
    /// largadas, gráficos pulados...): vai para o log do launch.
    pub notes: Vec<ClientSettingsNote>,
}

/// Uma linha do log do launch sobre os arquivos de configuração do Roblox.
/// Só avisos e informação: nada aqui trava o launch (regra nº 1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ClientSettingsNote {
    /// `ClientAppSettings.json` gravado, com quantas FastFlags valem.
    FlagsWritten { path: String, count: usize },
    /// Uma FastFlag que caiu sozinha (`reason`: `notAllowlisted`, `invalidValue`, `unreadable`).
    FlagDropped { name: String, reason: &'static str },
    /// Chave repetida: a última vale.
    FlagDuplicate(String),
    /// O texto todo das FastFlags não serve (vazio ou não é um objeto).
    FlagsUnusable(String),
    /// O nível de gráficos gravado no `GlobalBasicSettings_13.xml`.
    GraphicsWritten(u32),
    /// O `GlobalBasicSettings_13.xml` não existe ou não tem `UserGameSettings`.
    GraphicsFileMissing,
    /// O launch caiu no `roblox-player:` (último recurso): as configurações
    /// foram para a pasta esperada e o handler pode abrir outro executável.
    RobloxPlayerFallback,
}

/// A frase do Console e o nível de uma nota.
pub(crate) fn client_settings_note_line(note: &ClientSettingsNote) -> (&'static str, LogMsg) {
    match note {
        ClientSettingsNote::FlagsWritten { path, count } => (
            "info",
            log_msg!(
                "Roblox client settings written to {{path}} ({{count}} FastFlags applied)",
                path = path.clone(),
                count = *count as u64
            ),
        ),
        ClientSettingsNote::FlagDropped { name, reason } => (
            "warn",
            match *reason {
                "notAllowlisted" => log_msg!(
                    "Dropped FastFlag {{name}}: Roblox does not accept it (not on its allowed list). The others still apply",
                    name = name.clone()
                ),
                "invalidValue" => log_msg!(
                    "Dropped FastFlag {{name}}: its value is not a string, number or true/false. The others still apply",
                    name = name.clone()
                ),
                _ => log_msg!(
                    "Dropped an unreadable piece of the FastFlags JSON: {{fragment}}. The others still apply",
                    fragment = name.clone()
                ),
            },
        ),
        ClientSettingsNote::FlagDuplicate(name) => (
            "warn",
            log_msg!("FastFlag {{name}} appears more than once; the last value is used", name = name.clone()),
        ),
        ClientSettingsNote::FlagsUnusable(error) => (
            "warn",
            log_msg!("The FastFlags JSON cannot be used, so no FastFlag was applied: {{error}}", error = error.clone()),
        ),
        ClientSettingsNote::GraphicsWritten(level) => (
            "info",
            log_msg!("Graphics level {{level}} written to GlobalBasicSettings_13.xml", level = *level as u64),
        ),
        ClientSettingsNote::GraphicsFileMissing => ("warn", log_msg!("GlobalBasicSettings_13.xml not found; Roblox creates it after the first close, so graphics, volume and window settings were not applied")),
        ClientSettingsNote::RobloxPlayerFallback => ("warn", log_msg!("Roblox opened through its own handler this time, so this launch's FastFlags and graphics may not apply")),
    }
}

/// Grava as notas no Console (sem janela: serve o servidor web e os testes).
pub(crate) fn record_client_settings_notes(user_id: Option<i64>, notes: &[ClientSettingsNote]) {
    for note in notes {
        let (level, msg) = client_settings_note_line(note);
        log_msg::record_launch_log(user_id, level, "settings", &msg);
    }
}

/// Junta os dois avisos de gravação (o patch base e o das configurações
/// avançadas): nenhum some quando os dois falham.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn join_settings_errors(base: Option<String>, advanced: Option<String>) -> Option<String> {
    match (base, advanced) {
        (Some(a), Some(b)) => Some(format!("{a}; {b}")),
        (a, b) => a.or(b),
    }
}

/// Linha do Console quando o patch dos arquivos do Roblox falhou: o cliente
/// abre mesmo assim, com as configurações que já estavam lá.
pub(crate) fn client_settings_not_applied_log(error: &str) -> LogMsg {
    log_msg!(
        "Could not write this launch's Roblox settings (FPS, volume, quality or window), so Roblox opens with the ones it already had: {{error}}",
        error = error.to_string()
    )
}

/// Põe o aviso do patch que falhou no Console da conta (nada quando deu certo).
#[cfg(target_os = "windows")]
pub(crate) fn warn_client_settings_not_applied(app: &tauri::AppHandle, user_id: i64, window: &ResolvedClientWindow) {
    for note in &window.notes {
        let (level, msg) = client_settings_note_line(note);
        emit_launch_log(app, user_id, level, "settings", msg);
    }
    if let Some(error) = &window.settings_error {
        emit_launch_log(app, user_id, "warn", "settings", client_settings_not_applied_log(error));
    }
}

/// O launch pelo servidor web não tem janela do app: o que o patch das
/// configurações fez (ou falhou em fazer) vai para o Console da conta, em vez
/// de ser jogado fora.
#[cfg(target_os = "windows")]
pub(crate) fn report_web_launch_settings(user_id: i64, window: &ResolvedClientWindow) {
    record_client_settings_notes(Some(user_id), &window.notes);
    if let Some(error) = &window.settings_error {
        log_msg::record_launch_log(Some(user_id), "warn", "settings", &client_settings_not_applied_log(error));
    }
}

/// O launch caiu no `roblox-player:` (último recurso): avisa a conta.
#[cfg(target_os = "windows")]
pub(crate) fn warn_player_protocol_fallback(app: &tauri::AppHandle, user_id: i64) {
    let (level, msg) = client_settings_note_line(&ClientSettingsNote::RobloxPlayerFallback);
    emit_launch_log(app, user_id, level, "settings", msg);
}

/// O que o patch fez, em notas para o Console: o arquivo gravado e quantas
/// FastFlags valem, cada FastFlag que caiu (com o motivo) e o que os gráficos
/// tiveram (nível gravado, ou por que foram pulados).
#[cfg(target_os = "windows")]
pub(crate) fn client_settings_notes(
    overrides: &WindowsClientOverrides,
    applied: &platform::windows::AppliedClientSettings,
) -> Vec<ClientSettingsNote> {
    use platform::windows::XmlStatus;
    let mut notes = Vec::new();
    if let Some(path) = &applied.json_written {
        notes.push(ClientSettingsNote::FlagsWritten {
            path: path.to_string_lossy().into_owned(),
            count: overrides.fast_flags.as_ref().map_or(0, |flags| flags.len()),
        });
    }
    notes.extend(overrides.fast_flag_notes.iter().cloned());
    let xml_requested = overrides.graphics.is_some()
        || overrides.max_fps.is_some()
        || overrides.master_volume.is_some()
        || overrides.fullscreen.is_some()
        || overrides.window_size.is_some()
        || overrides.maximized;
    match applied.xml {
        XmlStatus::Missing | XmlStatus::NoSection if xml_requested => notes.push(ClientSettingsNote::GraphicsFileMissing),
        XmlStatus::Written => {
            if let Some(GraphicsQuality::Level(level)) = overrides.graphics {
                notes.push(ClientSettingsNote::GraphicsWritten(level.clamp(1, 10)));
            }
        }
        _ => {}
    }
    notes
}

/// Espera a janela principal do PID aparecer e aplica o plano, sem prender o
/// launch (roda numa task à parte). A janela é procurada por até 45 s — o
/// mesmo teto da restauração de posição do Watcher.
///
/// Com `plan.grid`, a janela vai para a primeira célula livre da grade
/// (monitores, gap e as janelas fora da grade são lidos na hora de pôr, não no
/// launch: a fila pode levar minutos).
#[cfg(target_os = "windows")]
pub(crate) fn spawn_client_window_enforcement(
    app: &tauri::AppHandle,
    pid: u32,
    mut plan: ClientWindowPlan,
) {
    if plan.is_noop() {
        return;
    }
    let app = app.clone();
    tokio::spawn(async move {
        use platform::windows;
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(45);
        let found = loop {
            if windows::find_main_window(pid).is_some() {
                break true;
            }
            if std::time::Instant::now() >= deadline || !windows::is_roblox_pid_running(pid) {
                break false;
            }
            tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        };
        if !found {
            return;
        }
        // Conta que escolheu ficar fora da grade (commands/window_layout.rs):
        // nem grade, nem sair de maximizada. Lido agora, com o PID já no tracker.
        if plan.grid && pid_is_outside_grid(app.state::<AccountStore>().inner(), pid) {
            plan.grid = false;
            plan.leave_maximized = false;
        }
        // O cliente ainda se dimensiona logo depois de mostrar a janela; medir
        // antes disso confunde a borda com o tamanho.
        tokio::time::sleep(std::time::Duration::from_millis(1500)).await;
        // Uma aplicação e duas conferências: se o cliente redimensionar a
        // janela por conta própria logo depois, ela volta ao lugar escolhido
        // (a célula não é escolhida de novo).
        let mut chosen: Option<(i32, i32, i32, i32)> = None;
        // A tela cheia herdada é tirada uma vez só (`leave_fullscreen`): se o
        // Roblox voltar para ela, a conferência seguinte a vê e para.
        let mut fullscreen_exit_tried = false;
        // Maximizada com a grade: idem (`should_leave_maximized`).
        let mut maximized_exit_tried = false;
        // "Janela maximizada" da exceção: idem (`should_maximize`).
        let mut maximize_tried = false;
        // Lido uma vez: a conferência segura a célula escolhida com os mesmos
        // flags com que ela foi posta.
        let grid_style = plan
            .grid
            .then(|| grid_window_style(&app.state::<SettingsStore>()))
            .unwrap_or_default();
        for attempt in 0..3 {
            if attempt > 0 {
                tokio::time::sleep(std::time::Duration::from_millis(2000)).await;
            }
            let Some(hwnd) = windows::find_main_window(pid) else {
                return;
            };
            let mut first_look = chosen.is_none();
            let mode = windows::window_mode_of(hwnd).unwrap_or(windows::WindowMode::Normal);
            if windows::should_leave_fullscreen(plan.leave_fullscreen, mode, fullscreen_exit_tried) {
                match windows::leave_fullscreen(hwnd, plan.size) {
                    windows::FullscreenExit::NotFullscreen => {}
                    windows::FullscreenExit::Left(_) => {
                        fullscreen_exit_tried = true;
                        first_look = false;
                        eprintln!("[window] PID {pid}: tela cheia herdada desfeita");
                    }
                    windows::FullscreenExit::Refused => {
                        fullscreen_exit_tried = true;
                        eprintln!("[window] PID {pid}: não foi possível sair da tela cheia");
                    }
                }
            }
            if windows::should_leave_maximized(plan.leave_maximized, mode, maximized_exit_tried) {
                maximized_exit_tried = true;
                if windows::leave_maximized(hwnd) {
                    // O tamanho de agora é o normal guardado, não o que o XML deu.
                    first_look = false;
                    eprintln!("[window] PID {pid}: saiu de maximizada para entrar na grade");
                }
            }
            if plan.maximize {
                // Relido: a tela cheia herdada pode ter acabado de sair.
                let now = windows::window_mode_of(hwnd).unwrap_or(windows::WindowMode::Normal);
                if windows::should_maximize(true, now, maximize_tried) {
                    maximize_tried = true;
                    if windows::maximize_window(hwnd) {
                        eprintln!("[window] PID {pid}: maximizada (exceção da conta)");
                    }
                }
                // Nem grade, nem tamanho, nem posição: a próxima olhada só
                // confere se a tela cheia de outro cliente voltou.
                continue;
            }
            let outcome = match chosen {
                Some(rect) => windows::hold_window_rect(hwnd, rect, grid_style.small_cells()),
                None if plan.grid => {
                    let request = {
                        let settings = app.state::<SettingsStore>();
                        let (monitor_indices, gap) = grid_layout_settings(&settings);
                        windows::GridRequest {
                            monitor_indices,
                            gap,
                            excluded_pids: grid_excluded_pids(app.state::<AccountStore>().inner()),
                            style: grid_style,
                            rules: grid_account_rules(app.state::<AccountStore>().inner()),
                        }
                    };
                    windows::place_in_grid(hwnd, pid, plan.size, &request, first_look)
                }
                None => windows::enforce_client_window(hwnd, plan.size, plan.saved_rect, first_look),
            };
            match outcome {
                windows::WindowEnforcement::Skipped => return,
                windows::WindowEnforcement::Placed(rect) => chosen = Some(rect),
            }
        }
    });
}

// ── perfis de cliente (Normal e os dois do Auto Rejoin) ─────────────────────

// Perfis de otimização (FPS, volume, gráficos, ClientAppSettings próprio,
// FastFlags, política de processo, Job do Windows e os perfis separados de
// main/alt do Auto Rejoin) vieram do projeto original: **grátis** nas duas
// builds (regra do dono de 14/11/2026, "o que veio do fork fica grátis"). De
// 13 a 14/11/2026 foram PRO (`ProFeature::Optimization`, que saiu). Seguem PRO
// as exceções de cada conta (`account_client_overrides`) e a devolução das
// configurações do Roblox (lib.rs, `settings_restore_enabled`).

/// Qual conjunto de chaves de cliente vale para uma abertura: o normal, o da
/// conta principal do Auto Rejoin (`BottingPlayer…`) ou o das alts
/// (`BottingBot…`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LaunchClientProfile {
    Normal,
    BottingPlayer,
    BottingBot,
}

/// A chave do INI do perfil: as três vêm prontas de quem chama.
pub(crate) fn profile_key(
    profile: LaunchClientProfile,
    normal: &'static str,
    player: &'static str,
    bot: &'static str,
) -> &'static str {
    match profile {
        LaunchClientProfile::Normal => normal,
        LaunchClientProfile::BottingPlayer => player,
        LaunchClientProfile::BottingBot => bot,
    }
}

/// O perfil que vale de fato: com main e alts no mesmo perfil, os dois do
/// Auto Rejoin leem as chaves do Normal.
pub(crate) fn effective_launch_profile(settings: &SettingsStore, profile: LaunchClientProfile) -> LaunchClientProfile {
    let shared = botting_uses_shared_client_profile(settings);
    match profile {
        LaunchClientProfile::BottingPlayer | LaunchClientProfile::BottingBot if shared => LaunchClientProfile::Normal,
        other => other,
    }
}

/// O ClientAppSettings.json próprio do perfil (vazio = nenhum).
pub(crate) fn custom_client_settings_path(settings: &SettingsStore, profile: LaunchClientProfile) -> String {
    let key = profile_key(
        profile,
        "CustomClientSettings",
        "BottingPlayerCustomClientSettings",
        "BottingBotCustomClientSettings",
    );
    settings.get_string("General", key)
}

/// "Start Roblox minimized" do perfil.
pub(crate) fn start_minimized_for_profile(settings: &SettingsStore, profile: LaunchClientProfile) -> bool {
    let key = profile_key(
        profile,
        "StartRobloxMinimized",
        "BottingPlayerStartRobloxMinimized",
        "BottingBotStartRobloxMinimized",
    );
    settings.get_bool("General", key)
}

/// "Use same client settings for main and alts" (grátis, veio do projeto
/// original). Só o texto exato "false" separa os perfis.
pub(crate) fn botting_uses_shared_client_profile(settings: &SettingsStore) -> bool {
    shared_client_profile(settings.get("General", "BottingUseSharedClientProfile").ok().flatten().as_deref())
}

fn shared_client_profile(setting: Option<&str>) -> bool {
    setting.map(|v| v == "true").unwrap_or(true)
}

/// As chaves de cliente de um perfil, lidas juntas.
#[cfg(target_os = "windows")]
struct ClientProfileKeys {
    unlock_fps: &'static str,
    max_fps: &'static str,
    override_volume: &'static str,
    volume: &'static str,
    override_graphics: &'static str,
    graphics_level: &'static str,
}

#[cfg(target_os = "windows")]
fn client_profile_keys(profile: LaunchClientProfile) -> ClientProfileKeys {
    let pick = |normal, player, bot| profile_key(profile, normal, player, bot);
    ClientProfileKeys {
        unlock_fps: pick("UnlockFPS", "BottingPlayerUnlockFPS", "BottingBotUnlockFPS"),
        max_fps: pick("MaxFPSValue", "BottingPlayerMaxFPSValue", "BottingBotMaxFPSValue"),
        override_volume: pick(
            "OverrideClientVolume",
            "BottingPlayerOverrideClientVolume",
            "BottingBotOverrideClientVolume",
        ),
        volume: pick("ClientVolume", "BottingPlayerClientVolume", "BottingBotClientVolume"),
        override_graphics: pick(
            "OverrideClientGraphics",
            "BottingPlayerOverrideClientGraphics",
            "BottingBotOverrideClientGraphics",
        ),
        graphics_level: pick(
            "ClientGraphicsLevel",
            "BottingPlayerClientGraphicsLevel",
            "BottingBotClientGraphicsLevel",
        ),
    }
}

/// O FPS pedido pelo perfil (`UnlockFPS` + `MaxFPSValue`, 120 quando falta).
/// Zero ou negativo = nenhum.
fn profile_fps_target(settings: &SettingsStore, unlock_key: &str, value_key: &str) -> Option<u32> {
    if !settings.get_bool("General", unlock_key) {
        return None;
    }
    let fps = settings.get_int("General", value_key).unwrap_or(120);
    u32::try_from(fps).ok().filter(|fps| *fps > 0)
}

/// O perfil de otimização e, por cima, as exceções da conta (que só chegam
/// aqui com a licença PRO valendo — `account_client_overrides`).
#[cfg(target_os = "windows")]
fn windows_client_overrides(
    settings: &SettingsStore,
    allow_fps_override: bool,
    profile: LaunchClientProfile,
    account: Option<&AccountClientOverrides>,
) -> WindowsClientOverrides {
    let keys = client_profile_keys(profile);
    let max_fps = if allow_fps_override {
        profile_fps_target(settings, keys.unlock_fps, keys.max_fps)
    } else {
        None
    };
    let master_volume = settings
        .get_bool("General", keys.override_volume)
        .then(|| settings.get_float("General", keys.volume).unwrap_or(0.5).clamp(0.0, 1.0) as f32);
    let graphics = if settings.get_bool("General", keys.override_graphics) {
        let level = settings.get_int("General", keys.graphics_level).unwrap_or(10);
        (level > 0).then(|| GraphicsQuality::Level(level.clamp(1, 10) as u32))
    } else {
        None
    };
    let window_size = global_window_size(settings, profile);

    let optimization_profile = Some(platform::windows::load_optimization_profile(settings, profile))
        .filter(|p| p.experimental.enable_fast_flags);
    let mut fast_flag_notes = Vec::new();
    let fast_flags = match optimization_profile {
        // Leitura entrada por entrada: o que está quebrado, com valor de tipo
        // errado ou fora da lista do Roblox cai sozinho (com o motivo no log do
        // launch) e as outras valem (decisão do dono, 09/12/2026).
        Some(optimization_profile) => {
            let read = platform::windows::read_allowlisted_fast_flags(&optimization_profile.experimental.fast_flags_json);
            fast_flag_notes = fast_flags_read_notes(&read);
            // Só o texto que não serve inteiro (vazio, não é objeto) deixa sem flags.
            read.fatal.is_none().then_some(read.accepted)
        }
        None => None,
    };

    // A conta entra **por cima**: cada campo que ela define substitui o global,
    // e o que ela deixa vazio continua vindo do perfil. O FPS respeita o
    // `allow_fps_override` igual ao global — quando o usuário aponta um
    // ClientAppSettings.json próprio, ninguém mexe no FPS dele, nem a exceção.
    let mut resolved = WindowsClientOverrides {
        max_fps,
        master_volume,
        graphics,
        fullscreen: None,
        window_size,
        maximized: false,
        fast_flags,
        from_account: AccountSourced::default(),
        fast_flags_source: Default::default(),
        fast_flag_notes,
    };

    if let Some(acc) = account {
        resolved.fast_flag_notes.extend(acc.fast_flag_notes.iter().cloned());
        if allow_fps_override {
            if let Some(fps) = acc.max_fps {
                resolved.max_fps = Some(fps);
                resolved.from_account.fps = true;
            }
        }
        if let Some(volume) = acc.master_volume {
            resolved.master_volume = Some(volume);
            resolved.from_account.volume = true;
        }
        if let Some(graphics) = acc.graphics {
            resolved.graphics = Some(graphics);
            resolved.from_account.graphics = true;
        }
        resolved.from_account.window =
            acc.fullscreen.is_some() || acc.window_size.is_some() || acc.maximized;
        if let Some(fullscreen) = acc.fullscreen {
            resolved.fullscreen = Some(fullscreen);
            // Tela cheia com um tamanho de janela ao lado é contraditório: o XML
            // grava `Fullscreen=false` junto de `StartScreenSize`. Quem pediu
            // tela cheia e não pediu tamanho fica só com a tela cheia.
            if fullscreen && acc.window_size.is_none() {
                resolved.window_size = None;
            }
        }
        if let Some(size) = acc.window_size {
            resolved.window_size = Some(size);
        }
        if acc.maximized {
            // Maximizada não tem tamanho: nem o da conta nem o do perfil
            // global (que gravaria `StartScreenSize` por baixo dela).
            resolved.fullscreen = Some(false);
            resolved.window_size = None;
            resolved.maximized = true;
        }
        match &acc.fast_flags {
            None => {}
            Some(AccountFastFlags::Off) => {
                resolved.fast_flags = None;
                resolved.fast_flags_source.off = true;
            }
            Some(AccountFastFlags::Custom(own)) => {
                // A mesma lista do Roblox das globais: o resto sai e vai para o log.
                let (own, ignored) = platform::windows::split_allowlisted_fast_flags(own);
                resolved.fast_flag_notes.extend(ignored.into_iter().map(|name| ClientSettingsNote::FlagDropped {
                    name,
                    reason: platform::windows::FlagDropReason::NotAllowlisted.code(),
                }));
                let mut merged = resolved.fast_flags.take().unwrap_or_default();
                for (key, value) in own {
                    if merged.get(&key) != Some(&value) {
                        resolved.fast_flags_source.from_account.insert(key.clone());
                    }
                    merged.insert(key, value);
                }
                resolved.fast_flags = (!merged.is_empty()).then_some(merged);
            }
        }
    }

    // `allow_fps_override == false`: o perfil copiou o ClientAppSettings próprio
    // por cima do arquivo. Ele desliga as FastFlags geradas — as do perfil e as
    // da conta, e o `off` não tem o que tirar (regra em performance.md).
    if !allow_fps_override {
        resolved.fast_flags = None;
        resolved.fast_flag_notes.clear();
        resolved.fast_flags_source = platform::windows::FastFlagsSource {
            file_replaced: true,
            ..Default::default()
        };
    }
    resolved
}

/// Copia o ClientAppSettings.json próprio do perfil, se houver um que exista.
/// Devolve se copiou (aí ele manda no arquivo).
#[cfg(target_os = "windows")]
fn copy_profile_client_settings(base_path: Option<&str>, custom_settings: &str) -> bool {
    let custom_settings = custom_settings.trim();
    if custom_settings.is_empty() || !std::path::Path::new(custom_settings).exists() {
        return false;
    }
    match platform::windows::copy_custom_client_settings(base_path, custom_settings) {
        Ok(()) => true,
        Err(error) => {
            eprintln!("Custom ClientAppSettings.json not copied: {}", error);
            false
        }
    }
}

/// `base_path`: pasta da versão do Roblox que vai realmente abrir (`None` =
/// build padrão/produção, usada pelo servidor HTTP local, que não tem conta no
/// contexto). Sem isso, `ClientAppSettings.json` era sempre escrito na pasta de
/// produção mesmo quando a conta abre numa versão do catálogo — o cliente que
/// de fato abre nunca lia o FPS/volume/qualidade/fullscreen/fast flags
/// aplicados.
#[cfg(target_os = "windows")]
fn patch_client_settings_for_launch(
    settings: &SettingsStore,
    profile: LaunchClientProfile,
    account: Option<&AccountClientOverrides>,
    base_path: Option<&str>,
) -> ResolvedClientWindow {
    use platform::windows;
    let effective_profile = effective_launch_profile(settings, profile);
    let custom_settings = custom_client_settings_path(settings, effective_profile);
    // Ideia 21: o que estava nos arquivos do Roblox antes desta escrita fica
    // anotado (settings_restore.rs) — sempre, mesmo com a devolução desligada:
    // ligá-la depois tem de devolver o valor do usuário, não o do app.
    let restore_snapshot = windows::snapshot_roblox_settings(windows::roblox_settings_files(base_path));
    let custom_applied = copy_profile_client_settings(base_path, &custom_settings);
    let mut overrides =
        windows_client_overrides(settings, !custom_applied, effective_profile, account);
    if custom_applied {
        // O arquivo próprio decide as FastFlags.
        overrides.fast_flags = None;
    }
    // Falhou? O launch segue com o que já estava nos arquivos (regra nº 1), e
    // o erro volta para o aviso no Console (achado 4.9, 05/12/2026: antes
    // sumia aqui em silêncio).
    let applied = windows::apply_runtime_client_settings(
        base_path,
        overrides.max_fps,
        overrides.master_volume,
        overrides.graphics,
        overrides.fullscreen,
        overrides.window_size,
        overrides.maximized,
        overrides.fast_flags.as_ref(),
        overrides.from_account,
        &overrides.fast_flags_source,
    );
    let notes = client_settings_notes(&overrides, &applied);
    let (fullscreen_from_ledger, settings_error) = (applied.fullscreen_from_ledger, applied.error);
    // Configurações avançadas (PRO, commands/advanced_client_settings.rs): antes
    // da anotação, para a devolução ao fechar as conhecer.
    let settings_error = join_settings_errors(settings_error, apply_advanced_client_settings_for_launch(settings));
    windows::record_roblox_settings_change(restore_snapshot);
    ResolvedClientWindow {
        // Sem pedido desta conta nem do perfil global, vale o que o registro
        // pôs de volta depois da exceção de outra conta (a tela cheia da
        // principal, 03/10/2026) — é ele que diz "esta alt é em janela".
        fullscreen: overrides.fullscreen.or(fullscreen_from_ledger),
        window_size: overrides.window_size,
        maximized: overrides.maximized,
        settings_error,
        notes,
    }
}

/// macOS: o arquivo próprio do perfil, se houver; senão só o FPS (o da exceção
/// da conta, senão o do perfil).
#[cfg(target_os = "macos")]
fn patch_client_settings_for_launch(
    settings: &SettingsStore,
    profile: LaunchClientProfile,
    account: Option<&AccountClientOverrides>,
    base_path: Option<&str>,
) {
    let profile = effective_launch_profile(settings, profile);
    // macOS não tem catálogo de versões instaladas (ver docs/features/launch.md);
    // o parâmetro existe só para manter a mesma assinatura do lado Windows.
    let _ = base_path;

    let custom_settings = custom_client_settings_path(settings, profile);
    let custom_settings = custom_settings.trim();
    if !custom_settings.is_empty()
        && std::path::Path::new(custom_settings).exists()
        && platform::macos::copy_custom_client_settings(custom_settings).is_ok()
    {
        return;
    }
    // No macOS só o FPS é aplicável hoje; as outras exceções por conta dependem
    // do `GlobalBasicSettings_13.xml`, que é do lado Windows.
    let fps = account
        .and_then(|a| a.max_fps)
        .or_else(|| fps_unlock_target(settings, profile));
    if let Some(fps) = fps {
        if let Err(error) = platform::macos::apply_fps_unlock(fps) {
            eprintln!("FPS unlock not applied: {}", error);
        }
    }
}

/// O FPS do perfil efetivo no macOS (`UnlockFPS` + `MaxFPSValue`).
#[cfg(target_os = "macos")]
fn fps_unlock_target(settings: &SettingsStore, profile: LaunchClientProfile) -> Option<u32> {
    let profile = effective_launch_profile(settings, profile);
    profile_fps_target(
        settings,
        profile_key(profile, "UnlockFPS", "BottingPlayerUnlockFPS", "BottingBotUnlockFPS"),
        profile_key(profile, "MaxFPSValue", "BottingPlayerMaxFPSValue", "BottingBotMaxFPSValue"),
    )
}

// ── browser tracker id e PID do cliente novo ────────────────────────────────

/// Grava o `browser_tracker_id` na conta (só esse campo). Conta que não existe
/// não é erro: nada é gravado.
pub(crate) fn save_browser_tracker_id(store: &AccountStore, user_id: i64, tracker_id: &str) -> Result<(), String> {
    let Some(account) = store.get_all()?.into_iter().find(|candidate| candidate.user_id == user_id) else {
        return Ok(());
    };
    if account.browser_tracker_id == tracker_id {
        return Ok(());
    }
    // Só esse campo, dentro da trava (F-09).
    store
        .update_with(user_id, |account| account.browser_tracker_id = tracker_id.to_string())
        .map(|_| ())
}

/// O `browsertrackerid` da conta: **fixo**, o mesmo a cada launch (decisão do dono, 22/12/2026,
/// que volta ao comportamento de antes de 20/12: cada conta tem o seu "navegador"). A conta que
/// ainda não tem um ganha um novo, gravado nela. O `joinAttemptId` é que continua novo a cada
/// launch. Regra nº 1: nada aqui recusa o launch; sem conseguir gravar, o launch segue com o id
/// de memória e o aviso vai para o log do launch.
#[cfg(target_os = "windows")]
pub(crate) fn account_browser_tracker_id(store: &AccountStore, user_id: i64) -> String {
    reuse_or_create_browser_tracker_id(store, user_id, platform::windows::generate_browser_tracker_id)
}

#[cfg(target_os = "macos")]
pub(crate) fn account_browser_tracker_id(store: &AccountStore, user_id: i64) -> String {
    reuse_or_create_browser_tracker_id(store, user_id, platform::macos::generate_browser_tracker_id)
}

#[cfg(any(target_os = "windows", target_os = "macos"))]
fn reuse_or_create_browser_tracker_id(store: &AccountStore, user_id: i64, generate: fn() -> String) -> String {
    let saved = store
        .account_by_id(user_id)
        .ok()
        .flatten()
        .map(|account| account.browser_tracker_id.trim().to_string())
        .filter(|id| !id.is_empty());
    if let Some(id) = saved {
        return id;
    }
    let fresh = generate();
    if let Err(error) = save_browser_tracker_id(store, user_id, &fresh) {
        crate::log_msg::record_launch_log(
            Some(user_id),
            "warn",
            "auth",
            &log_msg!("Could not save this account's browser id ({{error}}); the launch goes on with it anyway.", error = error),
        );
    }
    fresh
}

/// Depois de o cliente abrir (junto do `tracker.track`), ou ao assumir um cliente reaberto pelo
/// instalador: a conta sem id passa a ter o do cliente. **Nunca troca** o id fixo que a conta já
/// tem (decisão de 22/12/2026): o do cliente só interessa quando a conta não tinha nenhum.
/// Regra nº 1: nada aqui recusa o launch; falha de gravação vira aviso no log do launch.
pub(crate) fn remember_browser_tracker_id(store: &AccountStore, user_id: i64, tracker_id: &str) {
    let has_one = store
        .account_by_id(user_id)
        .ok()
        .flatten()
        .is_some_and(|account| !account.browser_tracker_id.trim().is_empty());
    if has_one {
        return;
    }
    if let Err(error) = save_browser_tracker_id(store, user_id, tracker_id) {
        crate::log_msg::record_launch_log(
            Some(user_id),
            "warn",
            "auth",
            &log_msg!("Could not save this account's browser id ({{error}}); the launch goes on with it anyway.", error = error),
        );
    }
}

/// Espera aparecer um cliente que não estava em `pids_before` (olha a cada
/// 400 ms). Olha pelo menos uma vez, mesmo com prazo zero.
#[cfg(target_os = "windows")]
pub(crate) async fn wait_for_new_roblox_pid(pids_before: &[u32], timeout: std::time::Duration) -> Option<u32> {
    first_new_pid(pids_before, timeout, platform::windows::get_roblox_pids).await
}

#[cfg(target_os = "macos")]
pub(crate) async fn wait_for_new_roblox_pid(pids_before: &[u32], timeout: std::time::Duration) -> Option<u32> {
    first_new_pid(pids_before, timeout, platform::macos::get_roblox_pids).await
}

#[cfg(any(target_os = "windows", target_os = "macos"))]
async fn first_new_pid(pids_before: &[u32], timeout: std::time::Duration, list: fn() -> Vec<u32>) -> Option<u32> {
    let deadline = std::time::Instant::now() + timeout;
    loop {
        if let Some(pid) = list().into_iter().find(|pid| !pids_before.contains(pid)) {
            return Some(pid);
        }
        if std::time::Instant::now() >= deadline {
            return None;
        }
        tokio::time::sleep(std::time::Duration::from_millis(400)).await;
    }
}

// ── status do Auto Rejoin (formato do B06) ──────────────────────────────────

/// Uma conta da sessão do Auto Rejoin, como a tela a vê.
#[derive(Debug, Clone, Default, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BottingAccountStatusPayload {
    pub user_id: i64,
    pub is_player: bool,
    pub disconnected: bool,
    pub phase: String,
    pub retry_count: u32,
    pub next_restart_at_ms: Option<i64>,
    pub player_grace_until_ms: Option<i64>,
    pub last_error: Option<String>,
}

/// O estado do Auto Rejoin (evento `botting-status` e resposta dos comandos).
#[derive(Debug, Clone, Default, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BottingStatusPayload {
    pub active: bool,
    pub started_at_ms: Option<i64>,
    pub place_id: i64,
    pub job_id: String,
    pub launch_data: String,
    pub interval_minutes: i64,
    /// Topo da faixa da opção Aleatório (`0` = fixo).
    pub interval_max_minutes: i64,
    pub launch_delay_seconds: i64,
    pub launch_delay_max_seconds: i64,
    pub player_grace_minutes: i64,
    pub player_user_ids: Vec<i64>,
    pub user_ids: Vec<i64>,
    pub accounts: Vec<BottingAccountStatusPayload>,
    /// Ordem de montagem deste status (cresce a cada `current_botting_status`).
    /// A resposta de um comando e o evento `botting-status` chegam à tela em
    /// qualquer ordem; a tela descarta o de número menor (E2E de 15/11/2026).
    pub revision: u64,
}

// ── depois do spawn ─────────────────────────────────────────────────────────

/// "Start Roblox minimized": minimiza, uma vez cada, as janelas dos clientes
/// que abrirem até `timeout` (olha a cada 300 ms).
#[cfg(target_os = "windows")]
pub(crate) async fn minimize_new_roblox_windows(pids_before: Vec<u32>, timeout: std::time::Duration) {
    let deadline = std::time::Instant::now() + timeout;
    let mut handled: HashSet<u32> = pids_before.into_iter().collect();
    while std::time::Instant::now() < deadline {
        for pid in platform::windows::get_roblox_pids() {
            if handled.contains(&pid) {
                continue;
            }
            if let Some(hwnd) = platform::windows::find_main_window(pid) {
                platform::windows::minimize_window(hwnd);
                handled.insert(pid);
            }
        }
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    }
}

/// O perfil de otimização no processo do cliente recém-aberto (prioridade,
/// EcoQoS, Job do Windows). Recusado pelo Windows: vira aviso na tela
/// (`roblox-optimization-warning`), o cliente segue aberto.
#[cfg(target_os = "windows")]
pub(crate) async fn apply_windows_post_launch_profile(
    app: Option<&tauri::AppHandle>,
    settings: &SettingsStore,
    profile: LaunchClientProfile,
    pid: u32,
) {
    // A conta lembra o perfil pedido, para o cliente que o instalador do Roblox
    // reabrir depois (PID novo) recebê-lo de volta.
    if let Some(owner) = platform::windows::tracker().get_all().iter().find(|p| p.pid == pid) {
        platform::windows::remember_account_launch_profile(owner.user_id, profile);
    }
    let effective_profile = effective_launch_profile(settings, profile);
    // A otimização que segue o foco tira daqui a política de fundo deste
    // cliente e o estado a devolver quando ela desliga.
    platform::windows::remember_launch_profile(pid, effective_profile);
    let follow_focus = platform::windows::focus_follow_enabled(settings);
    let optimization_profile = platform::windows::launch_profile_under_focus_follow(
        platform::windows::load_optimization_profile(settings, effective_profile),
        follow_focus,
    );
    let wants_job = optimization_profile.experimental.enable_job_cpu_limit
        || optimization_profile.experimental.enable_job_memory_limit;
    if !optimization_profile.process.enabled && !wants_job {
        return;
    }
    if optimization_profile.process.enabled && optimization_profile.process.delay_ms > 0 {
        // O cliente ainda carregando: mexer cedo demais atrapalha a entrada.
        tokio::time::sleep(std::time::Duration::from_millis(optimization_profile.process.delay_ms)).await;
    }
    let applied = platform::windows::apply_optimization_to_pid(pid, &optimization_profile);
    if follow_focus {
        // O Job acabou de nascer com o teto ligado: o laço reaplica a
        // velocidade (o cliente novo está na carência, sem teto).
        platform::windows::focus_follow_forget_applied(pid);
    }
    if let Err(err) = applied {
        report_optimization_failure(app, pid, &err);
    }
}

/// O cliente que o instalador do Roblox reabriu para uma conta do app: recebe
/// o perfil (teto de CPU, prioridade) que a conta tinha no launch, pelo mesmo
/// caminho do launch. Sem perfil guardado (app reiniciado), vale o Normal.
#[cfg(target_os = "windows")]
pub(crate) async fn apply_profile_to_reclaimed_client(
    app: Option<&tauri::AppHandle>,
    settings: &SettingsStore,
    user_id: i64,
    pid: u32,
) {
    let profile = platform::windows::account_launch_profile(user_id).unwrap_or(LaunchClientProfile::Normal);
    apply_windows_post_launch_profile(app, settings, profile, pid).await;
}

/// Perfil que não pôde ser aplicado: evento para a tela e uma linha de aviso no
/// log do launch (o Console), para a pessoa saber que o cliente ficou sem teto.
#[cfg(target_os = "windows")]
fn report_optimization_failure(app: Option<&tauri::AppHandle>, pid: u32, err: &str) {
    eprintln!("Optimization not applied to PID {}: {}", pid, err);
    // Também no log do launch: o evento sozinho passa batido (o cliente ficou
    // sem teto de CPU e ninguém via).
    let user_id = platform::windows::tracker().get_all().iter().find(|p| p.pid == pid).map(|p| p.user_id);
    log_msg::record_launch_log(
        user_id,
        "warn",
        "optimization",
        &log_msg!(
            "Could not apply the CPU cap or priority to Roblox (PID {{pid}}), so this client runs without it: {{error}}",
            pid = pid,
            error = err.to_string()
        ),
    );
    if let Some(app) = app {
        let _ = app.emit(
            "roblox-optimization-warning",
            serde_json::json!({ "pid": pid, "message": err }),
        );
    }
}

/// Roda uma função **bloqueante** fora do worker async, na pool de blocking do
/// tokio. É o que mantém uma chamada síncrona que pode dormir até 5 s (a
/// carência de cliente recém-aberto em `close_roblox_singleton_handles`) e varrer
/// a tabela de handles do sistema longe de um worker do tokio — numa máquina de
/// 2 núcleos, dois launches a chamarem direto travariam todo comando async.
pub(crate) async fn run_off_worker<T, F>(label: &str, f: F) -> Result<T, String>
where
    F: FnOnce() -> T + Send + 'static,
    T: Send + 'static,
{
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| format!("{label} task failed: {e}"))
}

/// De quem é uma pergunta "Abrir mesmo assim?". Cada pergunta tem dono: a do
/// PC (um clique na tela) e a de cada pedido do celular (o lote dele, o mesmo
/// de `REMOTE_LAUNCH_BATCH`). Uma pergunta nova só substitui a **do mesmo dono**
/// e uma resposta só chega à do dono dela (auditoria 09/12/2026, A1): o celular
/// nunca responde, nem cancela, a pergunta que o dono está vendo no PC.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum QuestionOwner {
    Pc,
    Remote(u64),
}

impl QuestionOwner {
    /// O dono de um pedido: o lote remoto, ou o PC.
    pub(crate) fn of_request(remote: bool, batch: u64) -> Self {
        if remote {
            Self::Remote(batch)
        } else {
            Self::Pc
        }
    }

    /// Quanto a pergunta espera: 2 min na tela do PC, 1 min no celular (sem
    /// resposta, conta como "não": nada é fechado).
    pub(crate) fn wait(self) -> std::time::Duration {
        match self {
            Self::Pc => LAUNCH_ANYWAY_WAIT,
            Self::Remote(_) => LAUNCH_ANYWAY_REMOTE_WAIT,
        }
    }
}

/// Uma pergunta que espera resposta: o canal e o que o celular precisa ver.
struct PendingAnyway {
    tx: tokio::sync::oneshot::Sender<bool>,
    /// Número da pergunta (o celular responde por ele, nunca por "a pergunta atual").
    id: u64,
    /// `admin`, `program` ou `kept-build-installer` (`LaunchAnywayQuestion::kind`).
    kind: String,
    /// Programas que seguram a trava (`LaunchAnywayQuestion::programs`), para o diálogo do PC.
    programs: String,
    /// Passou do celular para a tela do PC: o lote de origem.
    handed_from: Option<u64>,
}

/// Resposta pendente do "abrir mesmo assim?" (`multi-roblox-confirm`), uma por
/// dono. Uma pergunta nova do mesmo dono responde "não" à anterior dele.
static LAUNCH_ANYWAY_ANSWER: std::sync::LazyLock<std::sync::Mutex<std::collections::HashMap<QuestionOwner, PendingAnyway>>> =
    std::sync::LazyLock::new(|| std::sync::Mutex::new(std::collections::HashMap::new()));

static LAUNCH_ANYWAY_NEXT_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// Quanto o launch espera a pessoa responder. Sem resposta (ninguém na frente
/// do PC, reconexão automática), conta como "não": nada é fechado.
const LAUNCH_ANYWAY_WAIT: std::time::Duration = std::time::Duration::from_secs(120);

/// O mesmo, para a pergunta que foi ao celular.
const LAUNCH_ANYWAY_REMOTE_WAIT: std::time::Duration = std::time::Duration::from_secs(60);

fn register_launch_anyway_question_for(owner: QuestionOwner, kind: &str) -> tokio::sync::oneshot::Receiver<bool> {
    register_launch_anyway_question_with(owner, kind, "")
}

fn register_launch_anyway_question_with(owner: QuestionOwner, kind: &str, programs: &str) -> tokio::sync::oneshot::Receiver<bool> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let id = LAUNCH_ANYWAY_NEXT_ID.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let previous = LAUNCH_ANYWAY_ANSWER
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(owner, PendingAnyway { tx, id, kind: kind.to_string(), programs: programs.to_string(), handed_from: None });
    if let Some(previous) = previous {
        let _ = previous.tx.send(false);
    }
    rx
}

/// A pergunta do PC (a tela do app).
fn register_launch_anyway_question() -> tokio::sync::oneshot::Receiver<bool> {
    register_launch_anyway_question_for(QuestionOwner::Pc, "")
}

/// Entrega a resposta ao dono da pergunta. `false` se ele não tinha pergunta pendente.
fn answer_launch_anyway_for(owner: QuestionOwner, allow: bool) -> bool {
    let pending = LAUNCH_ANYWAY_ANSWER.lock().unwrap_or_else(|e| e.into_inner()).remove(&owner);
    pending.map(|p| p.tx.send(allow).is_ok()).unwrap_or(false)
}

/// A resposta da tela do PC: só alcança a pergunta do PC.
fn answer_launch_anyway(allow: bool) -> bool {
    answer_launch_anyway_for(QuestionOwner::Pc, allow)
}

/// A pergunta pendente do lote do celular: número e tipo, para o celular dono dela.
pub(crate) fn pending_remote_anyway(batch: u64) -> Option<(u64, String)> {
    LAUNCH_ANYWAY_ANSWER
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&QuestionOwner::Remote(batch))
        // Já respondida, vencida ou abandonada: não há pergunta.
        .filter(|p| !p.tx.is_closed())
        .map(|p| (p.id, p.kind.clone()))
}

/// A resposta do celular à pergunta **do lote dele**, só se ainda for a pergunta
/// de número `id` (uma resposta atrasada não vale para a seguinte).
pub(crate) fn answer_remote_anyway(batch: u64, id: u64, allow: bool) -> bool {
    let mut map = LAUNCH_ANYWAY_ANSWER.lock().unwrap_or_else(|e| e.into_inner());
    if map.get(&QuestionOwner::Remote(batch)).filter(|p| !p.tx.is_closed()).map(|p| p.id) != Some(id) {
        return false;
    }
    let pending = map.remove(&QuestionOwner::Remote(batch));
    drop(map);
    pending.map(|p| p.tx.send(allow).is_ok()).unwrap_or(false)
}

/// Recusa do "sim" do celular (fecharia um cliente fora do perfil): a pergunta
/// **não** é cancelada, passa a ser do PC (dono = o mesmo pedido, origem = celular)
/// e só a resposta da tela do PC, ou o tempo, a encerra. Devolve o tipo e os
/// programas para o chamador mostrar o diálogo normal. `None` se a pergunta já
/// não existe ou se o PC já tem uma própria na tela (essa nunca é trocada).
pub(crate) fn hand_question_to_pc(batch: u64, id: u64) -> Option<(String, String)> {
    let mut map = LAUNCH_ANYWAY_ANSWER.lock().unwrap_or_else(|e| e.into_inner());
    if map.get(&QuestionOwner::Remote(batch)).filter(|p| !p.tx.is_closed()).map(|p| p.id) != Some(id) {
        return None;
    }
    if map.get(&QuestionOwner::Pc).is_some_and(|p| !p.tx.is_closed()) {
        return None;
    }
    let mut pending = map.remove(&QuestionOwner::Remote(batch))?;
    pending.handed_from = Some(batch);
    let shown = (pending.kind.clone(), pending.programs.clone());
    map.insert(QuestionOwner::Pc, pending);
    Some(shown)
}

/// A pergunta deste lote está na tela do PC (passou do celular)?
fn question_is_on_pc_for(batch: u64) -> bool {
    LAUNCH_ANYWAY_ANSWER
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&QuestionOwner::Pc)
        .is_some_and(|p| !p.tx.is_closed() && p.handed_from == Some(batch))
}

/// Espera a resposta do dono. A do celular, vencido o seu minuto, ganha o tempo
/// da tela do PC se a pergunta passou para lá.
async fn wait_question_answer(owner: QuestionOwner, mut rx: tokio::sync::oneshot::Receiver<bool>) -> bool {
    match tokio::time::timeout(owner.wait(), &mut rx).await {
        Ok(answer) => matches!(answer, Ok(true)),
        Err(_) => match owner {
            QuestionOwner::Remote(batch) if question_is_on_pc_for(batch) => wait_launch_anyway_answer(rx, LAUNCH_ANYWAY_WAIT).await,
            _ => false,
        },
    }
}

async fn wait_launch_anyway_answer(
    rx: tokio::sync::oneshot::Receiver<bool>,
    wait: std::time::Duration,
) -> bool {
    matches!(tokio::time::timeout(wait, rx).await, Ok(Ok(true)))
}

#[tauri::command]
fn answer_multi_roblox_confirm(allow: bool) -> bool {
    answer_launch_anyway(allow)
}

// ── "Atualizar o Roblox?" (item 17, dono 06/12) ──────────────────────────────
//
// Duas perguntas, cada uma com uma resposta pendente por vez (uma nova
// responde "não"/sem efeito à anterior), no desenho do "abrir mesmo assim?":
// - `roblox-update-confirm`: saiu build nova; atualizar agora? Só num launch
//   clicado pela pessoa (`ask_roblox_update`), uma vez por pedido, antes da
//   primeira conta. Sem resposta em 30 s = atualiza como hoje.
// - `roblox-build-unsupported`: a build mantida pelo "No" pode não ser mais
//   aceita. Com outros clientes abertos vem ANTES de abrir; sem cliente aberto,
//   quando o cliente fecha antes de chegar ao jogo. Sem resposta = atualiza como
//   hoje, nunca a build velha.
// Nada daqui fecha cliente, grava o canal ou roda o instalador do Roblox
// (docs/features/launch.md, "Atualizar o Roblox?").

/// A escolha de build de um pedido de launch. Vai junto do pedido para a fila
/// (`LaunchRequest::build`). O "No" da pessoa, além disso, vale a sessão inteira
/// (`ROBLOX_NO_FOR_SESSION`, dono, 06/12/2026).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct LaunchBuildChoice {
    /// A pessoa respondeu "No" (agora, ou lembrado com "não perguntar de novo"):
    /// abrir a build instalada, com a checagem de suporte.
    keep_installed: bool,
    /// O pedido veio de um clique da pessoa: pode perguntar.
    may_ask: bool,
}

/// Resposta pendente da primeira pergunta: `(yes, dont_ask)`.
static ROBLOX_UPDATE_ANSWER: std::sync::Mutex<Option<tokio::sync::oneshot::Sender<(bool, bool)>>> =
    std::sync::Mutex::new(None);
/// Resposta pendente do "esta versão não é mais aceita": `yes`.
static BUILD_UNSUPPORTED_ANSWER: std::sync::Mutex<Option<tokio::sync::oneshot::Sender<bool>>> =
    std::sync::Mutex::new(None);

fn register_roblox_update_question() -> tokio::sync::oneshot::Receiver<(bool, bool)> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let previous = ROBLOX_UPDATE_ANSWER.lock().unwrap_or_else(|e| e.into_inner()).replace(tx);
    // Uma pergunta nova fecha a anterior sem resposta (= atualiza como hoje).
    drop(previous);
    rx
}

fn register_build_unsupported_question() -> tokio::sync::oneshot::Receiver<bool> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let previous = BUILD_UNSUPPORTED_ANSWER.lock().unwrap_or_else(|e| e.into_inner()).replace(tx);
    drop(previous);
    rx
}

/// A resposta, ou `None` quando ninguém respondeu no prazo (ou a pergunta foi
/// substituída por outra).
async fn wait_roblox_answer<T>(rx: tokio::sync::oneshot::Receiver<T>, wait: std::time::Duration) -> Option<T> {
    tokio::time::timeout(wait, rx).await.ok().and_then(Result::ok)
}

#[tauri::command]
fn answer_roblox_update_confirm(yes: bool, dont_ask: bool) -> bool {
    let pending = ROBLOX_UPDATE_ANSWER.lock().unwrap_or_else(|e| e.into_inner()).take();
    pending.map(|tx| tx.send((yes, dont_ask)).is_ok()).unwrap_or(false)
}

#[tauri::command]
fn answer_roblox_build_unsupported(yes: bool) -> bool {
    let pending = BUILD_UNSUPPORTED_ANSWER.lock().unwrap_or_else(|e| e.into_inner()).take();
    pending.map(|tx| tx.send(yes).is_ok()).unwrap_or(false)
}

/// Precisa olhar a build atual (rede) para decidir? Sem "No" lembrado e sem
/// poder perguntar, o launch segue como hoje sem consulta nenhuma.
fn update_question_needs_card(auto_update: bool, ask_setting_on: bool, keep_installed: bool, may_ask: bool) -> bool {
    !auto_update && (keep_installed || (may_ask && ask_setting_on))
}

/// O que fazer com a resposta do "esta versão não é mais aceita".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum UnsupportedAnswer {
    /// Sim: baixa a build atual (pasta nova, nenhum cliente fechado) e entra.
    UpdateThenJoin,
    /// Não: esta conta não abre (escolha da pessoa); as outras seguem.
    Skip,
}

fn unsupported_answer_plan(answer: Option<bool>) -> UnsupportedAnswer {
    match answer {
        Some(true) => UnsupportedAnswer::UpdateThenJoin,
        // Sem resposta: a pessoa já escolheu a versão nesta sessão (dono, 06/12/2026: "responsabilidade dele").
        // Nada atualiza sozinho; esta conta fica fora até ela responder.
        Some(false) | None => UnsupportedAnswer::Skip,
    }
}

/// O erro de uma conta pulada pelo "No" no aviso.
const SKIPPED_FOR_ROBLOX_UPDATE: &str = "Skipped: this Roblox version needs an update";

/// O fim da vigia da build velha (`watch_old_build_start`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OldBuildWatch {
    /// O cliente chegou ao jogo: a build vale por mais 6 h.
    ReachedGame,
    /// O cliente fechou antes do jogo.
    ExitedEarly,
    /// Nem um nem outro no prazo: nada muda.
    Inconclusive,
}

/// Quanto a vigia espera o cliente chegar ao jogo.
const OLD_BUILD_WATCH_LIMIT: std::time::Duration = std::time::Duration::from_secs(90);

/// O laço da vigia: `probe()` diz `(entrou no jogo, processo vivo)`.
async fn run_old_build_watch(
    probe: impl Fn() -> (bool, bool),
    poll: std::time::Duration,
    limit: std::time::Duration,
) -> OldBuildWatch {
    let started = std::time::Instant::now();
    loop {
        let (joined, alive) = probe();
        if joined {
            return OldBuildWatch::ReachedGame;
        }
        if !alive {
            return OldBuildWatch::ExitedEarly;
        }
        if started.elapsed() >= limit {
            return OldBuildWatch::Inconclusive;
        }
        tokio::time::sleep(poll).await;
    }
}

/// O que o launch de uma conta faz com a build depois da escolha do pedido.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum KeptBuildPlan {
    /// O caminho de sempre (`resolve_client_dir` + `launch_url`).
    Today,
    /// Abrir a build instalada `exe` (versão `version`); `watch` = vigiar.
    Open { exe: std::path::PathBuf, version: String, watch: bool },
    /// A pessoa disse "No" ao aviso: esta conta não abre.
    Skip,
}

impl KeptBuildPlan {
    /// A pasta da build mantida, para o patch do ClientSettings e o log.
    pub(crate) fn dir(&self) -> Option<String> {
        match self {
            KeptBuildPlan::Open { exe, .. } => exe.parent().map(|p| p.to_string_lossy().into_owned()),
            _ => None,
        }
    }
}

/// Algum cliente do Roblox aberto no PC — inclusive os abertos pelo site, que
/// o tracker não conhece.
#[cfg(target_os = "windows")]
fn any_roblox_client_open() -> bool {
    !platform::windows::get_roblox_pids().is_empty()
}

/// "No" no "Update Roblox?" (dono, 06/12/2026): a versão que a pessoa escolheu
/// é a que abre a sessão inteira. Vale para fila, Auto Rejoin e reconexão, sem
/// perguntar de novo, até o app fechar. "Don't ask again" é o que guarda entre
/// sessões (`KeepInstalledRobloxBuild`). Um "Yes" depois solta.
#[cfg(target_os = "windows")]
static ROBLOX_NO_FOR_SESSION: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[cfg(target_os = "windows")]
fn remember_update_answer_for_session(use_old: bool) {
    ROBLOX_NO_FOR_SESSION.store(use_old, std::sync::atomic::Ordering::SeqCst);
}

#[cfg(target_os = "windows")]
fn update_no_holds_for_session() -> bool {
    ROBLOX_NO_FOR_SESSION.load(std::sync::atomic::Ordering::SeqCst)
}

/// A escolha que vale para esta abertura: a do pedido, ou o "No" desta sessão.
#[cfg(target_os = "windows")]
fn effective_keep_installed(choice: LaunchBuildChoice, no_for_session: bool) -> bool {
    choice.keep_installed || no_for_session
}

/// A primeira pergunta, uma vez por pedido clicado, antes da primeira conta.
/// `queue_busy`: já há uma fila rodando (o pedido entra no fim dela e nada
/// pergunta). Nunca recusa: qualquer falha ou demora = atualizar como hoje.
#[cfg(target_os = "windows")]
async fn decide_launch_build_choice(
    app: &tauri::AppHandle,
    settings: &SettingsStore,
    asked_by_click: bool,
    queue_busy: bool,
    log_user: Option<i64>,
) -> LaunchBuildChoice {
    let may_ask = asked_by_click && !queue_busy;
    let today = LaunchBuildChoice { keep_installed: false, may_ask };
    if update_no_holds_for_session() {
        return LaunchBuildChoice { keep_installed: true, may_ask };
    }
    let auto_update = settings.get_bool("General", "AutoDownloadRobloxUpdates");
    let ask_setting_on = settings.get_string("General", "AskRobloxUpdate").trim() != "false";
    let keep_installed = settings.get_bool("General", "KeepInstalledRobloxBuild");
    if !update_question_needs_card(auto_update, ask_setting_on, keep_installed, may_ask) {
        return today;
    }
    let log = |level: &str, message: LogMsg| {
        if let Some(user_id) = log_user {
            emit_launch_log(app, user_id, level, "version", message);
        }
    };
    let card = match tokio::time::timeout(
        platform::windows::BUILD_SUPPORT_CHECK_TIMEOUT,
        platform::windows::roblox_client_card(),
    )
    .await
    {
        Ok(card) => card,
        Err(_) => return today,
    };
    let step = platform::windows::roblox_update_step(
        card.state == "updateAvailable",
        card.installed.is_some(),
        auto_update,
        ask_setting_on,
        keep_installed,
        may_ask,
    );
    match step {
        platform::windows::UpdateStep::Update => today,
        platform::windows::UpdateStep::KeepOld => {
            log("info", log_msg!("A new Roblox version is out. MultiAlt keeps your installed version, as you chose."));
            LaunchBuildChoice { keep_installed: true, may_ask }
        }
        platform::windows::UpdateStep::Ask => {
            let rx = register_roblox_update_question();
            let question = serde_json::json!({
                "current": card.current,
                "installed": card.installed,
                "clientsOpen": any_roblox_client_open(),
            });
            if app.emit("roblox-update-confirm", question).is_err() {
                return today;
            }
            match wait_roblox_answer(rx, platform::windows::ROBLOX_UPDATE_WAIT).await {
                None => {
                    log("info", log_msg!("No answer about the Roblox update in 30 seconds: updating as usual."));
                    today
                }
                Some((yes, dont_ask)) => {
                    let effect = platform::windows::roblox_update_answer_effect(yes, dont_ask);
                    if effect.set_auto {
                        let _ = settings.set("General", "AutoDownloadRobloxUpdates", "true");
                    }
                    if effect.set_keep_installed {
                        let _ = settings.set("General", "KeepInstalledRobloxBuild", "true");
                    }
                    remember_update_answer_for_session(effect.use_old);
                    if effect.use_old {
                        log("info", log_msg!("You chose not to update Roblox: opening the version you already have."));
                    }
                    LaunchBuildChoice { keep_installed: effect.use_old, may_ask }
                }
            }
        }
    }
}

/// Pergunta "esta versão não é mais aceita: atualizar?" para uma conta.
#[cfg(target_os = "windows")]
async fn ask_build_unsupported(
    app: &tauri::AppHandle,
    user_id: i64,
    version: &str,
    current: Option<&str>,
    certain: bool,
    clients_open: bool,
) -> Option<bool> {
    let rx = register_build_unsupported_question();
    let question = serde_json::json!({
        "userId": user_id,
        "version": version,
        "current": current,
        "certain": certain,
        "clientsOpen": clients_open,
    });
    if app.emit("roblox-build-unsupported", question).is_err() {
        return None;
    }
    wait_roblox_answer(rx, platform::windows::ROBLOX_UPDATE_WAIT).await
}

/// Baixa a build atual pelo fluxo do cartão (pasta nova, nenhum cliente
/// fechado). Falhou: o launch de hoje tenta de novo sozinho.
#[cfg(target_os = "windows")]
async fn download_current_build_for_launch(app: &tauri::AppHandle, user_id: i64) {
    emit_launch_log(app, user_id, "info", "version", log_msg!("Updating Roblox. Open accounts are not closed."));
    if let Err(error) = platform::windows::download_current_roblox_build().await {
        emit_launch_log(app, user_id, "warn", "version", log_msg!("Roblox update: {{error}}", error = error));
    }
}

/// A build desta conta, dada a escolha do pedido. Só o caminho do protocolo
/// (build de produção) entra aqui; versão do catálogo e old join seguem como
/// hoje. Nunca recusa o launch: o único "não abre" é o "No" da pessoa no aviso.
#[cfg(target_os = "windows")]
pub(crate) async fn plan_kept_build_for_account(
    app: &tauri::AppHandle,
    user_id: i64,
    choice: LaunchBuildChoice,
    use_old_join: bool,
    has_catalog_version: bool,
) -> KeptBuildPlan {
    use platform::windows;
    let source = windows::client_source(use_old_join, has_catalog_version);
    // Versão do catálogo (inclusive a velha de "Open the old version anyway"): o item 17 nunca pergunta nem troca a
    // build dela, nem quando o isolamento tira o old join (dono, 06/12/2026).
    let settings = app.state::<SettingsStore>();
    // "Don't ask again" com "No" guardado também é escolha da pessoa, e vale no relançamento de fundo.
    let saved_keep = settings.get_bool("General", "KeepInstalledRobloxBuild") && !settings.get_bool("General", "AutoDownloadRobloxUpdates");
    if !effective_keep_installed(choice, update_no_holds_for_session() || saved_keep) || has_catalog_version || !windows::build_question_applies(source) {
        return KeptBuildPlan::Today;
    }
    let Some(kept) = windows::keep_installed_player_exe() else {
        emit_launch_log(app, user_id, "info", "version", log_msg!("No installed Roblox version to keep: updating as usual."));
        return KeptBuildPlan::Today;
    };
    let current = windows::current_production_build().await;
    if windows::build_failed_to_start(&kept.version) {
        // Fechou antes do jogo da última vez: a pessoa escolheu esta versão, então pergunta (o aviso do item 17)
        // em vez de atualizar sozinho (dono, 06/12/2026).
        emit_launch_log(
            app,
            user_id,
            "warn",
            "version",
            log_msg!("The client on Roblox {{version}} closed before reaching the game.", version = kept.version.as_str()),
        );
        let answer = ask_build_unsupported(app, user_id, &kept.version, current.as_deref(), true, any_roblox_client_open()).await;
        return chosen_build_answer(app, user_id, answer).await;
    }
    if current.as_deref() == Some(kept.version.as_str()) {
        return KeptBuildPlan::Today;
    }
    let support = windows::production_build_support(&kept.version, current.as_deref()).await;
    let clients_open = any_roblox_client_open();
    let open = |watch: bool| KeptBuildPlan::Open { exe: kept.exe.clone(), version: kept.version.clone(), watch };
    match windows::old_build_step(support, clients_open) {
        windows::OldBuildStep::OpenOld => {
            if !guard_kept_build_installer(app, user_id, &kept, choice.may_ask).await {
                return KeptBuildPlan::Skip;
            }
            emit_launch_log(
                app,
                user_id,
                "info",
                "version",
                log_msg!("Opening the installed Roblox {{version}} without updating.", version = kept.version.as_str()),
            );
            open(false)
        }
        // Talvez não seja mais aceita e há clientes abertos: a pessoa já escolheu esta versão, então abre e vigia,
        // mesmo num relançamento de fundo (dono, 06/12/2026); se fechar antes do jogo, vem o aviso. O instalador
        // que uma pasta do próprio Roblox traz fica preso antes (`guard_kept_build_installer`).
        windows::OldBuildStep::OpenOldAndWatch | windows::OldBuildStep::AskBeforeLaunch => {
            if !guard_kept_build_installer(app, user_id, &kept, choice.may_ask).await {
                return KeptBuildPlan::Skip;
            }
            emit_launch_log(
                app,
                user_id,
                "info",
                "version",
                log_msg!(
                    "Opening the installed Roblox {{version}} without updating. MultiAlt checks that it reaches the game.",
                    version = kept.version.as_str()
                ),
            );
            open(true)
        }
    }
}

/// O que fazer com a build escolhida quanto ao instalador da pasta dela (D1, auditoria 06/12/2026).
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum KeptInstallerStep {
    /// Abrir: instalador preso (ou nenhum na pasta), nenhum cliente aberto, ou a pessoa já disse "abrir mesmo assim".
    Open,
    /// Perguntar uma vez: abrir pode fechar os outros clientes.
    Ask,
    /// Fundo, sem ninguém para responder (ou a pessoa já disse não): só esta conta fica de fora, com aviso.
    Skip,
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn kept_installer_step(locked: bool, clients_open: bool, may_ask: bool, earlier_answer: Option<bool>) -> KeptInstallerStep {
    if locked || !clients_open || earlier_answer == Some(true) {
        KeptInstallerStep::Open
    } else if may_ask && earlier_answer.is_none() {
        KeptInstallerStep::Ask
    } else {
        KeptInstallerStep::Skip
    }
}

/// A resposta do "abrir mesmo assim?" por versão, até o app fechar: pergunta uma vez só.
#[cfg(target_os = "windows")]
static KEPT_BUILD_RISK_ANSWERS: std::sync::LazyLock<std::sync::Mutex<HashMap<String, bool>>> =
    std::sync::LazyLock::new(|| std::sync::Mutex::new(HashMap::new()));

/// Antes de abrir a build escolhida: prende o instalador do Roblox que a pasta dela traz (pasta criada pelo instalador
/// do próprio Roblox), para um cliente velho dali não o rodar e fechar todos os clientes abertos. A trava dura enquanto
/// houver cliente aberto (o guarda do instalador solta). Não deu para prender e há outros clientes: pergunta uma vez;
/// em segundo plano, só esta conta fica de fora com o aviso. `true` = abrir.
#[cfg(target_os = "windows")]
async fn guard_kept_build_installer(
    app: &tauri::AppHandle,
    user_id: i64,
    kept: &platform::windows::KeptBuild,
    may_ask: bool,
) -> bool {
    let Some(dir) = kept.exe.parent() else {
        return true;
    };
    let locked = match platform::windows::lock_installers_in_dir(dir) {
        Ok(count) => {
            if count > 0 {
                emit_launch_log(
                    app,
                    user_id,
                    "info",
                    "installer",
                    log_msg!("The Roblox installer in this version's folder is blocked while Roblox windows are open."),
                );
            }
            true
        }
        Err(error) => {
            emit_launch_log(
                app,
                user_id,
                "warn",
                "installer",
                log_msg!("Could not block the Roblox installer in this version's folder: {{error}}", error = error),
            );
            false
        }
    };
    let earlier = lock_or_recover(&KEPT_BUILD_RISK_ANSWERS).get(&kept.version).copied();
    let opened_anyway = || log_msg!("Opening it anyway, as you confirmed: the other Roblox windows may close.");
    let skipped = || log_msg!("Skipped: opening this Roblox version could close the other open Roblox windows");
    match kept_installer_step(locked, any_roblox_client_open(), may_ask, earlier) {
        KeptInstallerStep::Open => {
            if !locked && earlier == Some(true) {
                emit_launch_log(app, user_id, "warn", "installer", opened_anyway());
            }
            true
        }
        KeptInstallerStep::Ask => {
            let rx = register_launch_anyway_question();
            let question = platform::windows::LaunchAnywayQuestion {
                kind: "kept-build-installer".into(),
                programs: kept.version.clone(),
            };
            let allow =
                app.emit("multi-roblox-confirm", &question).is_ok() && wait_launch_anyway_answer(rx, LAUNCH_ANYWAY_WAIT).await;
            lock_or_recover(&KEPT_BUILD_RISK_ANSWERS).insert(kept.version.clone(), allow);
            emit_launch_log(app, user_id, "warn", "installer", if allow { opened_anyway() } else { skipped() });
            allow
        }
        KeptInstallerStep::Skip => {
            emit_launch_log(app, user_id, "warn", "installer", skipped());
            false
        }
    }
}

/// A resposta do aviso para uma build que a pessoa escolheu: Sim baixa a atual e entra; Não ou sem resposta deixam
/// só esta conta fora, sem atualizar nada sozinho.
#[cfg(target_os = "windows")]
async fn chosen_build_answer(app: &tauri::AppHandle, user_id: i64, answer: Option<bool>) -> KeptBuildPlan {
    match unsupported_answer_plan(answer) {
        UnsupportedAnswer::UpdateThenJoin => {
            download_current_build_for_launch(app, user_id).await;
            KeptBuildPlan::Today
        }
        UnsupportedAnswer::Skip => {
            emit_launch_log(app, user_id, "warn", "version", log_msg!("Skipped: this Roblox version needs an update"));
            KeptBuildPlan::Skip
        }
    }
}

/// A linha do Console com a pasta da build mantida (a mesma de `client_folder_line`).
#[cfg(target_os = "windows")]
pub(crate) fn kept_build_folder_line(app: &tauri::AppHandle, user_id: i64, dir: &str) {
    emit_launch_log(app, user_id, "info", "version", client_folder_line(None, dir, None));
}

/// Vigia o cliente aberto na build mantida (até 90 s). Chegou ao jogo: a build
/// vale por 6 h para as próximas contas. Fechou antes: a build fica marcada
/// e a pessoa responde o aviso — Sim baixa a atual e a conta volta para a fila;
/// Não ou sem resposta: fica fora, sem atualizar sozinho. Nunca fecha cliente nenhum.
#[cfg(target_os = "windows")]
async fn watch_old_build_start(
    sequence: &LaunchSequenceGuard,
    user_id: i64,
    pid: u32,
    version: &str,
    _may_ask: bool,
) {
    let app = &sequence.app;
    let probe = || {
        let joined = client_join_signals()
            .get(&user_id)
            .is_some_and(|signals| signals.pid == pid && signals.joined);
        let alive = platform::windows::get_roblox_pids().contains(&pid);
        (joined, alive)
    };
    match run_old_build_watch(probe, std::time::Duration::from_millis(500), OLD_BUILD_WATCH_LIMIT).await {
        OldBuildWatch::ReachedGame => platform::windows::mark_build_seen_in_game(version),
        OldBuildWatch::Inconclusive => {}
        OldBuildWatch::ExitedEarly => {
            platform::windows::mark_build_failed_to_start(version);
            emit_launch_log(
                app,
                user_id,
                "warn",
                "version",
                log_msg!("The client on Roblox {{version}} closed before reaching the game.", version = version),
            );
            // A pessoa escolheu esta versão: o aviso aparece sempre, também no relançamento de fundo (dono, 06/12/2026).
            let current = platform::windows::current_production_build().await;
            let answer = ask_build_unsupported(app, user_id, version, current.as_deref(), true, any_roblox_client_open()).await;
            match unsupported_answer_plan(answer) {
                UnsupportedAnswer::Skip => {
                    emit_launch_log(app, user_id, "warn", "version", log_msg!("Skipped: this Roblox version needs an update"));
                }
                plan => {
                    if plan == UnsupportedAnswer::UpdateThenJoin {
                        download_current_build_for_launch(app, user_id).await;
                    }
                    if !sequence.requeue_for_roblox_update(user_id) {
                        emit_launch_log(
                            app,
                            user_id,
                            "info",
                            "version",
                            log_msg!("The next launch of this account opens the updated Roblox."),
                        );
                    }
                }
            }
        }
    }
}

// ── "Outra versão do Roblox está aberta: abrir mesmo assim?" (D1) ──────────
//
// A guarda de versão (`version_guard_blocks`, launch.rs) não recusa mais o
// launch: pergunta na tela (`version-conflict-confirm`), no mesmo desenho do
// `multi-roblox-confirm`. "Sim" abre com um aviso no log; "não", ou nenhuma
// resposta em 2 min, pula só esta conta (na fila, a próxima segue). O Auto
// Rejoin não passa por aqui (não tem guarda de versão).

/// O que a tela mostra: a versão desta conta e as que já estão abertas,
/// com os mesmos nomes da frase de recusa ("system install" = a instalação
/// normal do Roblox).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
struct VersionConflictQuestion {
    target: String,
    blocking: Vec<String>,
}

fn version_conflict_question(
    running_keys: &HashSet<Option<String>>,
    target_version_id: &Option<String>,
) -> VersionConflictQuestion {
    let mut blocking: Vec<String> = running_keys
        .iter()
        .filter(|key| *key != target_version_id)
        .map(version_display_name)
        .collect();
    blocking.sort();
    VersionConflictQuestion {
        target: version_display_name(target_version_id),
        blocking,
    }
}

/// A linha do log quando a pessoa confirmou abrir com outra versão aberta.
#[cfg(target_os = "windows")]
fn version_conflict_accepted_log(
    running_keys: &HashSet<Option<String>>,
    target_version_id: &Option<String>,
) -> LogMsg {
    let question = version_conflict_question(running_keys, target_version_id);
    log_msg!(
        "Opening on {{target}} with another Roblox version open ({{versions}}), as you confirmed.",
        target = question.target,
        versions = question.blocking.join(", ")
    )
}

/// Resposta pendente da pergunta de versão. Uma por vez: a nova responde
/// "não" à anterior.
static VERSION_CONFLICT_ANSWER: std::sync::Mutex<Option<tokio::sync::oneshot::Sender<bool>>> =
    std::sync::Mutex::new(None);

/// Quanto o launch espera a resposta; sem ela, a conta é pulada.
const VERSION_CONFLICT_WAIT: std::time::Duration = std::time::Duration::from_secs(120);

fn register_version_conflict_question() -> tokio::sync::oneshot::Receiver<bool> {
    let (answer_tx, answer_rx) = tokio::sync::oneshot::channel();
    let older = lock_or_recover(&VERSION_CONFLICT_ANSWER).replace(answer_tx);
    if let Some(older) = older {
        let _ = older.send(false);
    }
    answer_rx
}

/// Pergunta na tela se abre esta conta com outra versão aberta. `true` = abrir.
#[cfg(target_os = "windows")]
async fn ask_version_conflict(
    app: &tauri::AppHandle,
    running_keys: &HashSet<Option<String>>,
    target_version_id: &Option<String>,
) -> bool {
    let answer = register_version_conflict_question();
    let question = version_conflict_question(running_keys, target_version_id);
    if app.emit("version-conflict-confirm", &question).is_err() {
        return false;
    }
    wait_launch_anyway_answer(answer, VERSION_CONFLICT_WAIT).await
}

/// A resposta da tela. `false` se não havia pergunta esperando.
#[tauri::command]
fn answer_version_conflict_confirm(allow: bool) -> bool {
    match lock_or_recover(&VERSION_CONFLICT_ANSWER).take() {
        Some(pending) => pending.send(allow).is_ok(),
        None => false,
    }
}

/// Resposta pendente do "Multi Roblox está desligado" (`multi-roblox-off-confirm`).
/// Uma por vez: uma pergunta nova libera a anterior.
#[cfg(target_os = "windows")]
static MULTI_ROBLOX_OFF_ANSWER: std::sync::Mutex<Option<tokio::sync::oneshot::Sender<()>>> =
    std::sync::Mutex::new(None);

/// A tela já gravou a escolha (liga o Multi Roblox, ou "não perguntar de novo")
/// nas settings; isto só solta o launch que esperava a resposta.
#[tauri::command]
fn answer_multi_roblox_off() -> bool {
    #[cfg(target_os = "windows")]
    {
        let pending = MULTI_ROBLOX_OFF_ANSWER.lock().unwrap_or_else(|e| e.into_inner()).take();
        pending.map(|tx| tx.send(()).is_ok()).unwrap_or(false)
    }
    #[cfg(not(target_os = "windows"))]
    {
        false
    }
}

/// Quando faz sentido perguntar: Multi Roblox desligado, a pessoa não mandou
/// parar de perguntar e há mais de um cliente em jogo (contas deste launch
/// mais as que já estão abertas).
#[cfg(target_os = "windows")]
fn should_ask_enable_multi_roblox(multi_roblox: bool, ask_setting: Option<&str>, clients_after: usize) -> bool {
    !multi_roblox && ask_setting.map(str::trim) != Some("false") && clients_after > 1
}

/// Pedido do dono (04/11/2026): vários usuários perguntam no Discord por que só
/// uma conta fica no jogo — o Multi Roblox estava desligado. Antes de abrir
/// mais de uma conta com ele desligado, a tela pergunta se liga. Sem resposta
/// em 2 min, segue como está: o launch nunca trava por isso (regra nº 1) e
/// nenhum cliente é fechado. Grátis nas duas builds desde 14/11/2026 (foi
/// PRO, `multi_roblox_prompt`, de 12 a 14/11).
#[cfg(target_os = "windows")]
pub(crate) async fn ask_enable_multi_roblox(app: &tauri::AppHandle, settings: &SettingsStore, accounts: usize) {
    let tracker = platform::windows::tracker();
    tracker.cleanup_dead_processes();
    let open = tracker.get_all().len();
    let ask_setting = settings.get("General", "AskEnableMultiRbx").ok().flatten();
    if !should_ask_enable_multi_roblox(
        settings.get_bool("General", "EnableMultiRbx"),
        ask_setting.as_deref(),
        accounts + open,
    ) {
        return;
    }
    let (tx, rx) = tokio::sync::oneshot::channel();
    let previous = MULTI_ROBLOX_OFF_ANSWER.lock().unwrap_or_else(|e| e.into_inner()).replace(tx);
    if let Some(previous) = previous {
        let _ = previous.send(());
    }
    if app
        .emit("multi-roblox-off-confirm", serde_json::json!({ "accounts": accounts, "open": open }))
        .is_ok()
    {
        let _ = tokio::time::timeout(LAUNCH_ANYWAY_WAIT, rx).await;
    }
}

/// Resposta do "abrir versão antiga?" (`outdated-version-confirm`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OutdatedVersionChoice {
    /// Abrir a versão velha mesmo assim.
    OpenOld,
    /// Abrir a atual só desta vez.
    UseCurrent,
    /// Abrir a atual e deixar de usar a velha (padrão e contas).
    SwitchToCurrent,
    /// Abrir a velha e mantê-la: a pessoa precisa dela; não pergunta mais (01/12/2026).
    Keep,
}

impl OutdatedVersionChoice {
    /// Valor desconhecido conta como "atual só desta vez": o caminho seguro.
    fn parse(choice: &str) -> Self {
        match choice {
            "open-old" => Self::OpenOld,
            "switch" => Self::SwitchToCurrent,
            "keep" => Self::Keep,
            _ => Self::UseCurrent,
        }
    }
}

/// A pergunta "abrir versão antiga?" (`outdated-version-confirm`) na tela: de qual versão é e quem espera a resposta.
#[cfg(target_os = "windows")]
struct PendingOutdatedQuestion {
    version_id: String,
    waiters: Vec<tokio::sync::oneshot::Sender<OutdatedVersionChoice>>,
}

/// A pergunta pendente. Uma na tela por vez.
#[cfg(target_os = "windows")]
static OUTDATED_VERSION_ANSWER: std::sync::Mutex<Option<PendingOutdatedQuestion>> = std::sync::Mutex::new(None);

/// Entra na pergunta desta versão. Devolve por onde a resposta chega e se a pergunta tem de ir para a tela agora.
/// A mesma versão já perguntada, com alguém ainda esperando: entra na fila dela e espera a mesma resposta (dono,
/// 02/12/2026 — antes a segunda abertura respondia "atual" à primeira, que abria a build nova). Versão diferente: a
/// pergunta nova toma a tela e quem esperava a anterior fica sem resposta (abre a atual, sem lembrar nada).
#[cfg(target_os = "windows")]
fn join_outdated_question(version_id: &str) -> (tokio::sync::oneshot::Receiver<OutdatedVersionChoice>, bool) {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let mut pending = OUTDATED_VERSION_ANSWER.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(question) = pending.as_mut() {
        question.waiters.retain(|waiter| !waiter.is_closed());
        if question.version_id == version_id && !question.waiters.is_empty() {
            question.waiters.push(tx);
            return (rx, false);
        }
    }
    // A pergunta anterior sai da tela sem resposta: os que esperavam são largados (o canal fecha na hora, então
    // ninguém fica esperando o teto), e `ask_outdated_version` devolve `None` — abre a atual e nada é lembrado.
    // Mandar `UseCurrent` aqui virava "a pessoa escolheu a atual" e ficava lembrado (auditoria B1, 02/12/2026).
    let previous = pending.replace(PendingOutdatedQuestion { version_id: version_id.to_owned(), waiters: vec![tx] });
    drop(pending);
    drop(previous);
    (rx, true)
}

/// A resposta da pessoa vai para todos que esperam a pergunta da tela. `false`: ninguém mais esperava.
#[cfg(target_os = "windows")]
fn answer_outdated_question(choice: OutdatedVersionChoice) -> bool {
    let pending = OUTDATED_VERSION_ANSWER.lock().unwrap_or_else(|e| e.into_inner()).take();
    let mut delivered = false;
    for waiter in pending.map(|p| p.waiters).unwrap_or_default() {
        delivered |= waiter.send(choice).is_ok();
    }
    delivered
}

/// Quem está abrindo, para a pergunta da versão velha (dono, 02/12/2026).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum OutdatedPrompt {
    /// A pessoa clicou (launch avulso, lote da tela, preset pelo botão): o aviso aparece de novo toda vez, salvo
    /// "Keep". `batch`: o clique — várias contas do mesmo clique recebem uma pergunta por versão.
    Manual { batch: u64 },
    /// Sem a pessoa (reconexão, preset agendado, Auto Rejoin): vale a última resposta dela para a conta e a versão.
    /// Sem resposta ainda, `can_ask` pergunta (reconexão, preset agendado) ou abre a atual (Auto Rejoin). `attempt`:
    /// a tentativa da reconexão nesta queda (1 nos outros caminhos). Não muda a versão: desde 06/12/2026 a velha
    /// escolhida vale em toda tentativa (sem o teto de 3 de 02/12).
    Unattended {
        can_ask: bool,
        #[allow(dead_code)]
        attempt: u32,
    },
}

/// A resposta da pessoa, do jeito que fica lembrada: a versão antiga ou a atual.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RememberedAnswer {
    Old,
    Current,
}

impl RememberedAnswer {
    fn from_choice(choice: OutdatedVersionChoice) -> Self {
        match choice {
            OutdatedVersionChoice::OpenOld | OutdatedVersionChoice::Keep => RememberedAnswer::Old,
            OutdatedVersionChoice::UseCurrent | OutdatedVersionChoice::SwitchToCurrent => RememberedAnswer::Current,
        }
    }
}

/// "Open the old version anyway" (dono, 06/12/2026, decisão final): o Auto Rejoin e a reconexão entram EXATAMENTE
/// na versão que a pessoa escolheu, sempre, até o app fechar — sem perguntar e sem trocar de build. Saiu o teto de 3
/// tentativas por queda (02/12) que passava para a atual. Só uma abertura manual (que pergunta de novo) muda a escolha.

/// A última resposta de cada conta para cada versão velha, desde que o app abriu. Só na memória: com o app reaberto,
/// os caminhos automáticos voltam ao de antes (perguntar, ou a atual no Auto Rejoin).
#[cfg(target_os = "windows")]
static LAST_OUTDATED_ANSWER: std::sync::LazyLock<
    std::sync::Mutex<std::collections::HashMap<(i64, String), RememberedAnswer>>,
> = std::sync::LazyLock::new(Default::default);

/// A resposta do clique mais recente em cada versão (`OutdatedPrompt::Manual`): as outras contas do mesmo clique.
#[cfg(target_os = "windows")]
static BATCH_OUTDATED_ANSWER: std::sync::LazyLock<
    std::sync::Mutex<std::collections::HashMap<String, (u64, RememberedAnswer)>>,
> = std::sync::LazyLock::new(Default::default);

static NEXT_LAUNCH_BATCH: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// Um clique novo de abrir (uma conta ou várias).
pub(crate) fn next_launch_batch() -> u64 {
    NEXT_LAUNCH_BATCH.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

/// Guarda a resposta da pessoa para esta conta e versão; uma resposta nova substitui a anterior.
#[cfg(target_os = "windows")]
fn remember_answer(user_id: i64, version_id: &str, answer: RememberedAnswer) {
    LAST_OUTDATED_ANSWER
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert((user_id, version_id.to_owned()), answer);
}

#[cfg(target_os = "windows")]
fn last_answer(user_id: i64, version_id: &str) -> Option<RememberedAnswer> {
    LAST_OUTDATED_ANSWER
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&(user_id, version_id.to_owned()))
        .copied()
}

#[cfg(target_os = "windows")]
fn remember_batch_answer(batch: u64, version_id: &str, answer: RememberedAnswer) {
    BATCH_OUTDATED_ANSWER
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(version_id.to_owned(), (batch, answer));
}

#[cfg(target_os = "windows")]
fn batch_answer(batch: u64, version_id: &str) -> Option<RememberedAnswer> {
    BATCH_OUTDATED_ANSWER
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(version_id)
        .filter(|(stored, _)| *stored == batch)
        .map(|(_, answer)| *answer)
}

/// O que fazer com uma versão do catálogo que ficou velha, antes de perguntar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OutdatedDecision {
    /// Mantida de propósito (`keep_outdated`): abre sem perguntar, em todo caminho.
    OpenKept,
    /// A pessoa mandou abrir a velha (neste clique, ou como última resposta num caminho automático).
    OpenConfirmed,
    /// A pessoa escolheu a atual (neste clique, ou como última resposta num caminho automático).
    CurrentAnswered,
    Ask,
    /// Ninguém respondeu e o caminho não pode perguntar (Auto Rejoin): a atual.
    UseCurrent,
}

/// `kept`: marcada para manter. `last`: a última resposta da pessoa para esta conta e versão. `batch`: a resposta
/// dada neste mesmo clique (outra conta do lote). Regras do dono (02/12/2026): o manual pergunta sempre (salvo
/// "Keep"); o automático usa a última resposta, a velha ou a atual, até a próxima abertura manual; sem resposta,
/// como antes.
fn decide_outdated(
    kept: bool,
    prompt: OutdatedPrompt,
    last: Option<RememberedAnswer>,
    batch: Option<RememberedAnswer>,
) -> OutdatedDecision {
    if kept {
        return OutdatedDecision::OpenKept;
    }
    match prompt {
        OutdatedPrompt::Manual { .. } => match batch {
            Some(RememberedAnswer::Old) => OutdatedDecision::OpenConfirmed,
            Some(RememberedAnswer::Current) => OutdatedDecision::CurrentAnswered,
            None => OutdatedDecision::Ask,
        },
        OutdatedPrompt::Unattended { can_ask, .. } => match last {
            Some(RememberedAnswer::Old) => OutdatedDecision::OpenConfirmed,
            Some(RememberedAnswer::Current) => OutdatedDecision::CurrentAnswered,
            None if can_ask => OutdatedDecision::Ask,
            None => OutdatedDecision::UseCurrent,
        },
    }
}

/// `choice`: "open-old", "current", "switch" ou "keep".
#[tauri::command]
fn answer_outdated_version_confirm(choice: String) -> bool {
    #[cfg(target_os = "windows")]
    {
        answer_outdated_question(OutdatedVersionChoice::parse(&choice))
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = choice;
        false
    }
}

/// Pergunta na tela o que fazer com a versão velha. `None`: ninguém respondeu em 2 min (ou não deu para mostrar) —
/// quem chama abre a atual, e o launch nunca trava por isso (regra nº 1). Outra abertura da mesma versão enquanto a
/// pergunta está na tela espera a mesma resposta.
#[cfg(target_os = "windows")]
async fn ask_outdated_version(
    app: &tauri::AppHandle,
    outdated: &platform::windows::OutdatedVersion,
) -> Option<OutdatedVersionChoice> {
    let (rx, show) = join_outdated_question(&outdated.version_id);
    if show && app.emit("outdated-version-confirm", outdated).is_err() {
        return None;
    }
    tokio::time::timeout(LAUNCH_ANYWAY_WAIT, rx).await.ok().and_then(Result::ok)
}

/// Pasta de onde o cliente abre (`windows::client_dir`) e se o launch vai
/// mesmo pelo old join. Old join sem versão do catálogo (`Developer.UseOldJoin`)
/// abre o exe direto, sem a checagem de update do Roblox: se a pasta não é a
/// build atual (o download da atual falhou e sobrou uma velha), vai pelo
/// protocolo, que atualiza o cliente, em vez de entrar com versão velha
/// (31/10/2026). Versão do catálogo escolhida passa pelo aviso de versão velha.
#[cfg(target_os = "windows")]
pub(crate) async fn resolve_client_dir(
    app: &tauri::AppHandle,
    user_id: i64,
    use_old_join: bool,
    version_id: Option<&str>,
    base_path: &str,
) -> (bool, String) {
    apply_roblox_build_source(&app.state::<SettingsStore>());
    let source = platform::windows::client_source(use_old_join, version_id.is_some());
    let dir = platform::windows::client_dir(source, base_path).await;
    if source != platform::windows::ClientSource::RegistryChannel
        || platform::windows::old_join_folder_is_current(&dir).await
    {
        if source == platform::windows::ClientSource::Production && log_bootstrapper_launch(app, user_id) {
            return (use_old_join, dir);
        }
        let bootstrapper = if source == platform::windows::ClientSource::Production {
            log_bootstrapper_use(app, user_id, &dir)
        } else {
            None
        };
        emit_launch_log(app, user_id, "info", "version", client_folder_line(version_id, &dir, bootstrapper.as_deref()));
        return (use_old_join, dir);
    }
    emit_launch_log(
        app,
        user_id,
        "warn",
        "version",
        log_msg!(
            "The Roblox build in {{folder}} is not the current one, so this account opens through the normal Roblox launch, which updates it, instead of the old join.",
            folder = dir.as_str()
        ),
    );
    let dir = platform::windows::client_dir(platform::windows::ClientSource::Production, base_path).await;
    let bootstrapper = log_bootstrapper_use(app, user_id, &dir);
    emit_launch_log(app, user_id, "info", "version", client_folder_line(None, &dir, bootstrapper.as_deref()));
    (false, dir)
}

/// Console da conta: "abrir pelo bootstrapper padrão". `true` = quem abre é ele.
#[cfg(target_os = "windows")]
fn log_bootstrapper_launch(app: &tauri::AppHandle, user_id: i64) -> bool {
    match platform::windows::bootstrapper_launch() {
        platform::windows::BootstrapperLaunch::Off => false,
        platform::windows::BootstrapperLaunch::Through(exe) => {
            emit_launch_log(
                app,
                user_id,
                "info",
                "version",
                log_msg!("Opening Roblox through the default bootstrapper: {{path}}", path = exe.display().to_string()),
            );
            true
        }
        platform::windows::BootstrapperLaunch::NoneInstalled => {
            emit_launch_log(
                app,
                user_id,
                "warn",
                "version",
                log_msg!("No default bootstrapper was found on this PC, so this account opens with Roblox directly."),
            );
            false
        }
    }
}

/// A linha que todo launch escreve no Console: a versão e a pasta de onde o cliente abriu (catálogo, Roblox ou
/// bootstrapper). Pedido do suporte (01/12/2026): o launch normal não dizia nada sobre versão, e era isso que um
/// cliente que precisava dela mostrar. `version_id`: a versão do catálogo; sem ela, o nome da pasta
/// (`version-…`) diz a build.
fn client_folder_line(version_id: Option<&str>, dir: &str, bootstrapper: Option<&str>) -> LogMsg {
    let folder_name = std::path::Path::new(dir.trim_end_matches(['\\', '/']))
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    match (version_id, bootstrapper) {
        (Some(version), _) => log_msg!(
            "Opening Roblox {{version}} from the Versions list: {{folder}}",
            version = version,
            folder = dir
        ),
        (None, Some(name)) => log_msg!(
            "Opening Roblox {{version}} from {{name}}: {{folder}}",
            version = folder_name,
            name = name,
            folder = dir
        ),
        (None, None) => log_msg!(
            "Opening Roblox {{version}} from the Roblox install: {{folder}}",
            version = folder_name,
            folder = dir
        ),
    }
}

/// Lê `General.RobloxBuildSource`/`RobloxBuildSourcePath` e diz ao launch de
/// qual pasta abrir a build de produção (pedido do Discord, 05/11/2026:
/// Voidstrap, Froststrap...). Chamado antes de resolver a pasta do cliente,
/// em todo launch (avulso, fila, Auto Rejoin, web server).
#[cfg(target_os = "windows")]
pub(crate) fn apply_roblox_build_source(settings: &SettingsStore) {
    platform::windows::set_launch_through_bootstrapper(settings.get_bool("General", "LaunchThroughBootstrapper"));
    // Nas duas builds (voltou a ser grátis em 12/11/2026). Pasta do bootstrapper
    // que sumiu, ou sem a build atual, cai na build oficial em silêncio
    // (`resolve_client_dir`; regra nº 1: nunca recusa).
    let read = |key: &str| settings.get("General", key).ok().flatten().unwrap_or_default();
    let local = std::env::var_os("LOCALAPPDATA").map(std::path::PathBuf::from);
    let roaming = std::env::var_os("APPDATA").map(std::path::PathBuf::from);
    platform::windows::set_bootstrapper_source(platform::windows::bootstrapper_versions_dir(
        &read("RobloxBuildSource"),
        &read("RobloxBuildSourcePath"),
        local.as_deref(),
        roaming.as_deref(),
    ));
}

/// Console da conta: a pasta do bootstrapper escolhido não tem a build atual e abriu a normal (nunca recusa — regra
/// nº 1). Devolve o nome do bootstrapper quando o cliente abre da pasta dele, para a linha da versão
/// (`client_folder_line`).
#[cfg(target_os = "windows")]
fn log_bootstrapper_use(app: &tauri::AppHandle, user_id: i64, client_dir: &str) -> Option<String> {
    match platform::windows::bootstrapper_use(client_dir) {
        platform::windows::BootstrapperUse::NotChosen => None,
        platform::windows::BootstrapperUse::InUse(name) => Some(name),
        platform::windows::BootstrapperUse::Missing(name) => {
            emit_launch_log(
                app,
                user_id,
                "warn",
                "version",
                log_msg!(
                    "{{name}} has no build of the current Roblox version, so this account opens with the regular Roblox build. Open {{name}} once to update it.",
                    name = name.as_str()
                ),
            );
            None
        }
    }
}

/// A pasta do Roblox para o launch (`resolve_roblox_install_path_with_notice`),
/// conferindo antes se a versão do catálogo escolhida ficou velha (`decide_outdated`): "Keep" abre sem perguntar;
/// o clique pergunta; os caminhos automáticos usam a última resposta da pessoa para a conta e a versão. O motivo vai
/// para o Console desta conta.
#[cfg(target_os = "windows")]
pub(crate) async fn resolve_launch_install(
    app: &tauri::AppHandle,
    user_id: i64,
    account_version: Option<&str>,
    settings: &SettingsStore,
    catalog: &data::versions::VersionsCatalogStore,
    prompt: OutdatedPrompt,
) -> (String, Option<String>) {
    let (path, id, notices) = platform::windows::resolve_roblox_install_path_with_notice(account_version, settings, catalog);
    for notice in notices {
        emit_launch_log(app, user_id, "warn", "version", notice);
    }
    let Some(outdated) = platform::windows::outdated_catalog_version(id.as_deref(), settings, catalog).await else {
        return (path, id);
    };
    let kept = catalog.find(&outdated.version_id).is_some_and(|entry| entry.keep_outdated);
    let version = outdated.version_id.as_str();
    let batch = match prompt {
        OutdatedPrompt::Manual { batch } => batch_answer(batch, version),
        OutdatedPrompt::Unattended { .. } => None,
    };
    // A resposta da pessoa que esta abertura usa (dada agora, ou neste mesmo clique): vira a última desta conta.
    let mut answered: Option<RememberedAnswer> = batch;
    let choice = match decide_outdated(kept, prompt, last_answer(user_id, version), batch) {
        OutdatedDecision::OpenKept => {
            emit_launch_log(
                app,
                user_id,
                "info",
                "version",
                log_msg!(
                    "Opening Roblox {{version}}, which you keep on purpose (the current one is {{current}}).",
                    version = outdated.version_id.as_str(),
                    current = outdated.current.as_str()
                ),
            );
            return (path, id);
        }
        OutdatedDecision::OpenConfirmed => OutdatedVersionChoice::OpenOld,
        OutdatedDecision::CurrentAnswered | OutdatedDecision::UseCurrent => OutdatedVersionChoice::UseCurrent,
        OutdatedDecision::Ask => match ask_outdated_version(app, &outdated).await {
            Some(choice) => {
                let answer = RememberedAnswer::from_choice(choice);
                if let OutdatedPrompt::Manual { batch } = prompt {
                    remember_batch_answer(batch, version, answer);
                }
                answered = Some(answer);
                choice
            }
            None => OutdatedVersionChoice::UseCurrent,
        },
    };
    if let Some(answer) = answered {
        remember_answer(user_id, version, answer);
    }
    let line = match choice {
        OutdatedVersionChoice::Keep => {
            let kept = catalog.set_keep_outdated(&outdated.version_id, true);
            announce_versions_changed(app);
            emit_launch_log(
                app,
                user_id,
                "info",
                "version",
                match kept {
                    Ok(()) => log_msg!(
                        "Keeping Roblox {{version}} on purpose: it opens without asking from now on. Undo it in Settings > Versions.",
                        version = outdated.version_id.as_str()
                    ),
                    Err(e) => log_msg!(
                        "Opening Roblox {{version}}, but it could not be saved as kept: {{error}}",
                        version = outdated.version_id.as_str(),
                        error = e
                    ),
                },
            );
            return (path, id);
        }
        OutdatedVersionChoice::OpenOld => {
            emit_launch_log(
                app,
                user_id,
                "warn",
                "version",
                log_msg!(
                    "Opening the outdated Roblox version {{version}} (the current one is {{current}}) because you confirmed it.",
                    version = outdated.version_id.as_str(),
                    current = outdated.current.as_str()
                ),
            );
            return (path, id);
        }
        OutdatedVersionChoice::SwitchToCurrent => {
            let account_store = app.state::<AccountStore>();
            let stopped = stop_using_version(settings, &account_store, &outdated.version_id);
            announce_versions_changed(app);
            match stopped {
                Ok(()) => log_msg!(
                    "Switched from the outdated Roblox version {{version}} to the current Roblox ({{current}}); it is no longer used as the default or by any account.",
                    version = outdated.version_id.as_str(),
                    current = outdated.current.as_str()
                ),
                Err(e) => log_msg!(
                    "Opened the current Roblox ({{current}}), but could not stop using the outdated version {{version}}: {{error}}",
                    current = outdated.current.as_str(),
                    version = outdated.version_id.as_str(),
                    error = e
                ),
            }
        }
        OutdatedVersionChoice::UseCurrent => log_msg!(
            "The Roblox version {{version}} is outdated (the current one is {{current}}), so the current Roblox was opened instead. Old versions can get accounts banned.",
            version = outdated.version_id.as_str(),
            current = outdated.current.as_str()
        ),
    };
    emit_launch_log(app, user_id, "warn", "version", line);
    (platform::windows::get_roblox_path().unwrap_or_default(), None)
}

/// O aviso do Multi Roblox (`ensure_multi_roblox_enabled`) como linha
/// traduzível do Console. As frases moram em `platform/windows/core.rs` como
/// constantes em inglês; aqui cada uma ganha a mesma frase como chave
/// (`multi_roblox_notice_log_tests` confere que não se separaram).
#[cfg(target_os = "windows")]
fn multi_roblox_notice_log(notice: String) -> LogMsg {
    if notice == platform::windows::MULTI_ROBLOX_LAUNCHED_ANYWAY {
        return log_msg!("You chose to open it anyway: the Roblox window that could not be unlocked may close.");
    }
    let programs_prefix = format!("{} ", platform::windows::MULTI_ROBLOX_PROGRAM_NOTICE);
    if let Some(programs) = notice.strip_prefix(&programs_prefix) {
        return log_msg!(
            "Another program is also handling Roblox windows, so the launch went ahead anyway. If a window closes or does not open, close this program: {{programs}}",
            programs = programs
        );
    }
    LogMsg::raw(notice)
}

#[cfg(all(test, target_os = "windows"))]
mod multi_roblox_notice_log_tests {
    use super::*;

    #[test]
    fn the_translatable_sentences_are_the_ones_the_launch_produces() {
        let anyway = platform::windows::MULTI_ROBLOX_LAUNCHED_ANYWAY.to_string();
        let msg = multi_roblox_notice_log(anyway.clone());
        assert!(!msg.is_raw(), "a frase do 'abrir mesmo assim' tem de ter chave");
        assert_eq!(msg.render(), anyway);

        let outcome = platform::windows::MultiRobloxOutcome::EnabledDespiteProgram { programs: "Fishtrap, Real".into() };
        let notice = platform::windows::multi_roblox_notice(&outcome).expect("notice");
        let msg = multi_roblox_notice_log(notice.clone());
        assert!(!msg.is_raw(), "a frase do outro programa tem de ter chave");
        assert_eq!(msg.render(), notice);
        assert_eq!(msg.params()["programs"], "Fishtrap, Real");
    }

    #[test]
    fn an_unknown_notice_goes_raw_instead_of_being_lost() {
        let msg = multi_roblox_notice_log("something else".into());
        assert!(msg.is_raw());
        assert_eq!(msg.render(), "something else");
    }
}

#[cfg(target_os = "windows")]
async fn ensure_multi_roblox_enabled(
    auto_close_conflicts: bool,
    reserve_singleton_event: bool,
    ask: Option<&tauri::AppHandle>,
    owner: QuestionOwner,
) -> Result<Option<String>, String> {
    // Experimental e desligado por padrão (ideia 3): com a opção ligada, o
    // `enable_multi_roblox` também reserva o nome `ROBLOX_singletonEvent`.
    platform::windows::set_singleton_reservation_enabled(reserve_singleton_event);
    // Fora do worker async: a resolução pode dormir e varrer a tabela de handles
    // (ver `run_off_worker`). A lógica dos 5 s não muda; só sai do worker.
    let outcome =
        run_off_worker("Multi Roblox", platform::windows::enable_multi_roblox_checked).await??;
    // Outro cliente ainda segura o `ROBLOX_singletonEvent` (ideia 33): sem a
    // opção opt-in, o launch para aqui com a mensagem — abrir fecharia esse
    // cliente. Com `AutoCloseRobloxForMultiRbx` ligado segue o caminho de
    // sempre dessa opção, abaixo.
    // Seguiu apesar de outro programa segurar a trava: o aviso volta para o
    // chamador pôr no log do launch.
    let notice = platform::windows::multi_roblox_notice(&outcome);
    // Abrir fecharia uma janela: pergunta na tela em vez de dar erro. Sem
    // resposta em 2 min (ou recusa), segue o caminho de sempre — nada fecha.
    if let (Some(app), Some(question)) = (ask, platform::windows::launch_anyway_question(&outcome)) {
        let rx = register_launch_anyway_question_with(owner, &question.kind, &question.programs);
        // A pergunta do celular não aparece na tela do PC: quem a responde é o
        // celular dono do pedido (`phone_remote`); a do PC, o diálogo do app.
        let shown = match owner {
            QuestionOwner::Pc => app.emit("multi-roblox-confirm", &question).is_ok(),
            QuestionOwner::Remote(_) => true,
        };
        if shown && wait_question_answer(owner, rx).await {
            platform::windows::lock_roblox_cookies()?;
            return Ok(Some(platform::windows::MULTI_ROBLOX_LAUNCHED_ANYWAY.to_string()));
        }
    }
    if let Some(response) = platform::windows::held_event_response(outcome, auto_close_conflicts) {
        return response.map(|()| notice);
    }

    // Caminho antigo: só o opt-in `AutoCloseRobloxForMultiRbx` chega aqui
    // (ou um `Blocked`, que a regra nº 1 não produz mais — D4).
    let roblox_open = !platform::windows::get_roblox_pids().is_empty();
    if roblox_open {
        if auto_close_conflicts {
            // Opt-in, desligado por padrão: fecha todos os clientes para
            // conseguir a trava. Nenhum outro caminho do launch faz isso.
            let closed = platform::windows::kill_all_roblox();
            if closed > 0 {
                tokio::time::sleep(std::time::Duration::from_millis(700)).await;
            }
            platform::windows::tracker().cleanup_dead_processes();
            let enabled_after =
                run_off_worker("Multi Roblox", platform::windows::enable_multi_roblox).await??;
            if enabled_after {
                return Ok(None);
            }
        }
        return Err(
            "A Roblox client is already running. Close it or enable Auto-close Roblox for Multi-Roblox in settings."
                .to_string(),
        );
    }
    if !platform::windows::find_legacy_ram_pids().is_empty() {
        return Err("The legacy Roblox Account Manager is running and holds the Roblox singleton mutex. Close it before launching from this app.".to_string());
    }
    // Ninguém do Roblox aberto: solta o que o app segura e tenta de novo.
    platform::windows::release_multi_roblox_handle();
    tokio::time::sleep(std::time::Duration::from_millis(150)).await;
    let enabled_retry =
        run_off_worker("Multi Roblox", platform::windows::enable_multi_roblox).await??;
    if enabled_retry {
        return Ok(None);
    }
    Err("Could not acquire the Roblox singleton mutex. Another program may be holding it. Close any Roblox-related tools and try again.".to_string())
}

// ── Auto Rejoin: configuração e estado da sessão (o ciclo mora no B06) ──────

/// A configuração de uma sessão do Auto Rejoin, como `start_botting_mode` a
/// montou (mínimos e topos das faixas do Aleatório).
#[cfg(target_os = "windows")]
#[derive(Debug, Clone)]
pub struct BottingConfig {
    user_ids: Vec<i64>, place_id: i64,
    job_id: String, launch_data: String,
    player_user_ids: HashSet<i64>,
    interval_minutes: u64,
    /// Topo da faixa do intervalo (opção Aleatório); `0` = fixo.
    interval_max_minutes: u64,
    launch_delay_seconds: u64,
    /// Topo da faixa da espera entre aberturas (opção Aleatório); `0` = fixa.
    launch_delay_max_seconds: u64,
    retry_max: u32,
    retry_base_seconds: u64,
    player_grace_minutes: u64,
    /// A sessao foi aberta sobre contas que **ja estavam em jogo**: na primeira
    /// passagem elas nao sao fechadas nem relancadas, so entram no ciclo.
    adopt_running: bool,
}

/// O estado de uma conta dentro da sessão do Auto Rejoin.
#[cfg(target_os = "windows")]
#[derive(Debug, Clone)]
pub struct BottingAccountRuntime {
    user_id: i64,
    is_player: bool,
    disconnected: bool,
    manual_restart_pending: bool,
    manual_restart_keep_schedule: bool,
    manual_restart_saved_next_restart_at_ms: Option<i64>,
    phase: &'static str,
    retry_count: u32,
    next_restart_at_ms: Option<i64>,
    player_grace_until_ms: Option<i64>,
    last_error: Option<String>,
}

/// Uma sessão do Auto Rejoin: o que o laço e os comandos dividem.
#[cfg(target_os = "windows")]
#[derive(Clone)]
pub struct BottingSession {
    id: u64,
    stop_flag: Arc<AtomicBool>,
    stopped_notify: Arc<tokio::sync::Notify>,
    started_at_ms: i64,
    config: Arc<Mutex<BottingConfig>>,
    accounts: Arc<Mutex<HashMap<i64, BottingAccountRuntime>>>,
}

/// A sessão que roda agora (no máximo uma) e o número da próxima.
#[cfg(target_os = "windows")]
pub struct BottingManager {
    current: Mutex<Option<BottingSession>>,
    last_id: AtomicU64,
}

#[cfg(target_os = "windows")]
impl BottingManager {
    pub fn new() -> Self {
        Self {
            current: Mutex::new(None),
            last_id: AtomicU64::new(0),
        }
    }

    /// Números de sessão a partir de 1, nunca repetidos.
    pub fn next_session_id(&self) -> u64 {
        self.last_id.fetch_add(1, Ordering::SeqCst) + 1
    }

    pub fn get_session(&self) -> Option<BottingSession> {
        lock_or_recover(&self.current).clone()
    }

    pub fn replace_session(&self, session: Option<BottingSession>) {
        *lock_or_recover(&self.current) = session;
    }
}

#[cfg(target_os = "windows")]
pub static BOTTING_MANAGER: LazyLock<BottingManager> = LazyLock::new(BottingManager::new);

/// Agora, em milissegundos Unix.
pub fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

// ── de onde a conta entra: Job ID, VIP, link de share, código de acesso ─────

/// O alvo do launch depois de ler o Job ID cru (`vip:<código>`, link, código).
#[derive(Debug, Clone, Default)]
pub struct ResolvedLaunchJob {
    pub job_id: String,
    pub join_vip: bool,
    pub link_code: String,
}

/// Decodificação percentual; o que não decodifica volta como veio.
fn decode_url_component(value: &str) -> String {
    match urlencoding::decode(value) {
        Ok(decoded) => decoded.into_owned(),
        Err(_) => value.to_string(),
    }
}

/// O primeiro valor útil do parâmetro `key` (sem diferença de maiúsculas) numa
/// URL ou query: pedaços separados por `?` e `&`, cortados no `#`. Vazio,
/// `null` e `undefined` não contam.
fn extract_query_param_value(input: &str, key: &str) -> Option<String> {
    input
        .split(['?', '&'])
        .map(|piece| piece.split('#').next().unwrap_or_default())
        .filter_map(|piece| piece.split_once('='))
        .filter(|(name, _)| name.eq_ignore_ascii_case(key))
        .map(|(_, raw)| decode_url_component(raw).trim().to_string())
        .find(|value| {
            !value.is_empty() && !value.eq_ignore_ascii_case("null") && !value.eq_ignore_ascii_case("undefined")
        })
}

/// Igual a `extract_query_param_value`, e se não achar tenta uma vez no texto
/// inteiro decodificado (link que veio codificado dentro de outro).
fn extract_query_param_value_recursive(text: &str, name: &str) -> Option<String> {
    extract_query_param_value(text, name).or_else(|| {
        let decoded = decode_url_component(text);
        (decoded != text).then(|| extract_query_param_value(&decoded, name)).flatten()
    })
}

/// O resto de `value` depois do prefixo `prefix` (sem diferença de maiúsculas).
fn strip_ascii_prefix<'a>(value: &'a str, prefix: &str) -> Option<&'a str> {
    let head = value.get(..prefix.len())?;
    head.eq_ignore_ascii_case(prefix).then(|| &value[prefix.len()..])
}

/// Parece um link de share do Roblox (servidor privado por link)?
fn looks_like_share_link(value: &str) -> bool {
    let lower = value.to_ascii_lowercase();
    ["/share?", "/share-links", "navigation/share_links", "type=server", "pid=server"]
        .iter()
        .any(|marker| lower.contains(marker))
}

/// O código de servidor privado escrito em `value`, em qualquer das formas que
/// a pessoa cola: `vip:<código>`, `privateServerLinkCode`, `linkCode`, ou o
/// `code` de um link de share.
fn extract_private_server_link_code(value: &str) -> Option<String> {
    let value = value.trim();
    if value.is_empty() {
        return None;
    }
    if let Some(rest) = strip_ascii_prefix(value, "vip:") {
        let code = decode_url_component(rest.trim()).trim().to_string();
        return (!code.is_empty()).then_some(code);
    }
    if let Some(code) = extract_query_param_value_recursive(value, "privateServerLinkCode")
        .or_else(|| extract_query_param_value_recursive(value, "linkCode"))
    {
        return Some(code);
    }
    if looks_like_share_link(value) || strip_ascii_prefix(value, "code=").is_some() {
        return extract_query_param_value_recursive(value, "code");
    }
    None
}

/// Lê o Job ID cru do pedido: `vip:<código>` liga o VIP; um link de servidor
/// privado dá o código; VIP sem código usa o próprio Job como código.
pub fn resolve_launch_job(raw_job_id: &str, explicit_join_vip: bool, explicit_link_code: &str) -> ResolvedLaunchJob {
    let typed = raw_job_id.trim();
    let mut job_id = typed.to_string();
    let mut link_code = extract_private_server_link_code(explicit_link_code)
        .unwrap_or_else(|| decode_url_component(explicit_link_code.trim()).trim().to_string());
    let mut join_vip = explicit_join_vip;
    if let Some(rest) = strip_ascii_prefix(typed, "vip:") {
        join_vip = true;
        job_id = rest.trim().to_string();
    }
    if link_code.is_empty() {
        if let Some(code) = extract_private_server_link_code(typed) {
            link_code = code;
        }
    }
    if join_vip && link_code.is_empty() {
        if job_id.is_empty() {
            join_vip = false;
        } else {
            link_code = decode_url_component(job_id.trim()).trim().to_string();
        }
    }
    ResolvedLaunchJob {
        job_id,
        join_vip,
        link_code,
    }
}

/// Código de acesso de servidor privado: cinco partes separadas por `-`, cada
/// uma só com letras, dígitos e `_`.
fn looks_like_access_code(value: &str) -> bool {
    let parts: Vec<&str> = value.trim().split('-').collect();
    parts.len() == 5
        && parts
            .iter()
            .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'))
}

/// Código de link de share: 32 caracteres hexadecimais, com pelo menos uma letra.
fn looks_like_share_link_code(value: &str) -> bool {
    let value = value.trim();
    value.len() == 32
        && value.bytes().all(|b| b.is_ascii_hexdigit())
        && value.bytes().any(|b| b.is_ascii_alphabetic())
}

/// O place de uma URL `/games/<id>/...` (sem diferença de maiúsculas).
fn extract_place_id_from_url(value: &str) -> Option<i64> {
    let lower = value.to_ascii_lowercase();
    let start = lower.find("/games/")? + "/games/".len();
    let digits: String = value[start..].chars().take_while(char::is_ascii_digit).collect();
    digits.parse::<i64>().ok().filter(|place| *place > 0)
}

/// Picks a random public server for **this** account.
///
/// Cada conta chama este helper por conta própria, mas o sorteio passa pelo
/// `SHUFFLE_ASSIGNMENTS`: um servidor dado a uma conta sai do sorteio das
/// próximas do mesmo jogo, então num launch múltiplo com `shuffleJob` ligado
/// cada conta vai para um servidor diferente (servidor lotado nem entra).
/// Devolve `None` — e o chamador mantém o Job ID vazio, entrando num servidor
/// público qualquer — quando a listagem falha ou não tem servidor com vaga.
async fn pick_shuffled_public_job(place_id: i64) -> Option<String> {
    // A lista de servidores públicos é aberta: vai **sem cookie** (3.3.1), então
    // nem lê o cofre nem expõe a sessão da conta. Sortear servidor é leitura
    // opcional — se falhar, o launch segue com o Job vazio (servidor público
    // qualquer).
    let response = api::roblox::get_servers_page(place_id, "Public", None, None, "Asc", true)
        .await
        .ok()?;

    let nanos = api::roblox::server_draw_entropy();
    SHUFFLE_ASSIGNMENTS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .pick(place_id, &response.data, nanos, std::time::Instant::now())
}

/// Como a conta entra num servidor privado (ou não): place, código do link e
/// código de acesso.
#[derive(Debug, Clone, Default)]
pub struct ResolvedPrivateJoin {
    pub place_id: i64,
    pub link_code: String,
    pub access_code: String,
    pub use_private_join: bool,
}

/// Fecha o alvo privado: o place que o link traz, o código que um link de
/// share troca pelo do servidor (rede, com o cookie) e o código de acesso de
/// cinco partes. Erro do link de share sobe: link que não resolve é parada.
pub async fn resolve_private_join(
    cookie: &str,
    place_id: i64,
    job: &ResolvedLaunchJob,
) -> Result<ResolvedPrivateJoin, String> {
    let mut resolved = ResolvedPrivateJoin {
        place_id,
        link_code: job.link_code.trim().to_string(),
        ..ResolvedPrivateJoin::default()
    };
    if !resolved.link_code.is_empty() {
        if let Some(place_from_url) = extract_place_id_from_url(&job.job_id) {
            resolved.place_id = place_from_url;
        }
        if looks_like_share_link(&job.job_id) || looks_like_share_link_code(&resolved.link_code) {
            let (shared_place, shared_code) = api::roblox::resolve_share_server_link(cookie, &resolved.link_code).await?;
            if let Some(shared_place) = shared_place {
                resolved.place_id = shared_place;
            }
            if !shared_code.trim().is_empty() {
                resolved.link_code = shared_code.trim().to_string();
            }
        }
    }
    if looks_like_access_code(&resolved.link_code) {
        resolved.access_code = std::mem::take(&mut resolved.link_code);
    }
    resolved.use_private_join =
        job.join_vip || !resolved.link_code.is_empty() || !resolved.access_code.is_empty();
    Ok(resolved)
}

// ── Auto Rejoin: tempos, recusas do Roblox e o status para a tela ───────────

/// A espera antes de tentar de novo: dobra a cada tentativa (até `retry_max`
/// e no máximo 2^12), sempre entre 5 s e 5 min.
pub fn backoff_delay_seconds(base: u64, retry_count: u32, retry_max: u32) -> u64 {
    let doublings = retry_count.saturating_sub(1).min(retry_max.max(1)).min(12);
    base.saturating_mul(1u64 << doublings).clamp(5, 300)
}

/// Dorme o que falta para `launch_delay_seconds` desde a última abertura e
/// anota esta.
pub async fn wait_for_launch_slot(last_launch: &mut Option<std::time::Instant>, launch_delay_seconds: u64) {
    if let Some(previous) = *last_launch {
        let spacing = std::time::Duration::from_secs(launch_delay_seconds);
        if let Some(remaining) = spacing.checked_sub(previous.elapsed()) {
            tokio::time::sleep(remaining).await;
        }
    }
    *last_launch = Some(std::time::Instant::now());
}

/// O Roblox recusou por excesso (429 ou a tela "Authentication failed").
pub fn is_429_related_error(error: &str) -> bool {
    let lower = error.to_ascii_lowercase();
    ["429", "too many requests", "authentifizierung fehlgeschlagen", "authentication failed"]
        .iter()
        .any(|sign| lower.contains(sign))
}

/// O título da janela é o erro de autenticação do cliente (em inglês ou alemão).
pub fn title_looks_auth_failure(title: &str) -> bool {
    let lower = title.to_ascii_lowercase();
    ["authentifizierung fehlgeschlagen", "authentication failed", "fehlercode: 429", "error code: 429"]
        .iter()
        .any(|sign| lower.contains(sign))
}

/// O cliente recém-aberto mostrou o erro de autenticação no título? Olha a
/// janela principal até 20 vezes, a cada 400 ms. Não fecha nada.
#[cfg(target_os = "windows")]
pub async fn detect_auth_failure_window(pid: u32) -> bool {
    for _ in 0..20 {
        let title = platform::windows::find_main_window(pid).map(platform::windows::get_window_title);
        if title.as_deref().is_some_and(title_looks_auth_failure) {
            return true;
        }
        tokio::time::sleep(std::time::Duration::from_millis(400)).await;
    }
    false
}

/// O status da sessão para a tela: contas por user id, mains em ordem. O
/// número de ordem (`revision`) fica para `current_botting_status`.
#[cfg(target_os = "windows")]
pub fn botting_status_from_session(session: &BottingSession) -> BottingStatusPayload {
    let Ok(config) = session.config.lock().map(|guard| guard.clone()) else {
        return BottingStatusPayload {
            active: false,
            ..BottingStatusPayload::default()
        };
    };
    let mut accounts: Vec<BottingAccountStatusPayload> = lock_or_recover(&session.accounts)
        .values()
        .map(|runtime| BottingAccountStatusPayload {
            user_id: runtime.user_id,
            is_player: runtime.is_player,
            disconnected: runtime.disconnected,
            phase: runtime.phase.to_string(),
            retry_count: runtime.retry_count,
            next_restart_at_ms: runtime.next_restart_at_ms,
            player_grace_until_ms: runtime.player_grace_until_ms,
            last_error: runtime.last_error.clone(),
        })
        .collect();
    accounts.sort_by_key(|account| account.user_id);
    let mut player_user_ids: Vec<i64> = config.player_user_ids.iter().copied().collect();
    player_user_ids.sort_unstable();
    BottingStatusPayload {
        active: !session.stop_flag.load(Ordering::SeqCst),
        started_at_ms: Some(session.started_at_ms),
        place_id: config.place_id,
        job_id: config.job_id.clone(),
        launch_data: config.launch_data.clone(),
        interval_minutes: config.interval_minutes as i64,
        interval_max_minutes: config.interval_max_minutes as i64,
        launch_delay_seconds: config.launch_delay_seconds as i64,
        launch_delay_max_seconds: config.launch_delay_max_seconds as i64,
        player_grace_minutes: config.player_grace_minutes as i64,
        player_user_ids,
        user_ids: config.user_ids.clone(),
        accounts,
        revision: 0,
    }
}

/// O status de agora (sessão rodando ou não), com número de ordem novo.
#[cfg(target_os = "windows")]
pub fn current_botting_status() -> BottingStatusPayload {
    let mut status = if let Some(session) = BOTTING_MANAGER.get_session() {
        botting_status_from_session(&session)
    } else {
        BottingStatusPayload::default()
    };
    status.revision = next_botting_status_revision();
    status
}

/// Número de ordem do próximo status montado; nunca repete nem volta.
#[cfg(target_os = "windows")]
fn next_botting_status_revision() -> u64 {
    static REVISION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    REVISION.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1
}

#[cfg(all(test, target_os = "windows"))]
mod botting_status_revision_tests {
    use super::*;

    /// E2E de 15/11/2026: a resposta do Start (montada antes) chegava depois do
    /// evento "Running" e a tela ficava em "Queued". Cada status montado depois
    /// tem número maior, e é isso que a tela compara.
    #[test]
    fn a_status_built_later_has_a_higher_revision() {
        let first = current_botting_status();
        let second = current_botting_status();
        assert!(first.revision > 0);
        assert!(second.revision > first.revision);
        let json = serde_json::to_value(&second).unwrap();
        assert_eq!(json["revision"], second.revision);
    }
}

/// Manda o status do Auto Rejoin para a tela (`botting-status`).
#[cfg(target_os = "windows")]
pub fn emit_botting_status(app: &tauri::AppHandle) {
    let _ = app.emit("botting-status", current_botting_status());
}

#[cfg(test)]
mod dead_session_tests {
    use super::*;

    /// Relato do dono (26/10/2026): a Stone_Wolf888 falhava ao abrir com "precisa
    /// refazer o login", mas a linha não tinha a bolinha vermelha — só o
    /// "Conferir contas" marcava a sessão inválida. Agora o launch marca também.
    #[test]
    fn a_launch_that_needs_a_new_login_means_the_session_is_dead() {
        assert!(launch_error_means_dead_session("Roblox invalidated this session. Re-login required."));
        assert!(launch_error_means_dead_session("Failed to get authentication ticket (status 401): "));
        assert!(launch_error_means_dead_session("Invalid cookie (status 401)"));
    }

    #[test]
    fn other_launch_failures_leave_the_session_alone() {
        // Rede, limite de pedidos, verificação e moderação não dizem que o
        // cookie morreu.
        assert!(!launch_error_means_dead_session("Request timed out"));
        assert!(!launch_error_means_dead_session("Failed to get authentication ticket (status 429): "));
        assert!(!launch_error_means_dead_session("Roblox asked for a captcha"));
        assert!(!launch_error_means_dead_session("Roblox is restricting this account (moderated)"));
    }

    fn account_in(tag: &str, valid: bool) -> (AccountStore, i64) {
        crypto::init();
        let store = AccountStore::new(std::env::temp_dir().join(format!("ram-deadsess-{tag}-{}.json", crate::unix_nanos())));
        let mut account = crate::data::accounts::Account::new("dead-session-token".into(), "dead".into(), 7701);
        account.valid = valid;
        store.add(account).unwrap();
        (store, 7701)
    }

    /// Achado 2 da auditoria (21/12/2026): `run_with_session_retry` já grava `Valid=false`
    /// antes de o launch chamar `mark_account_session_dead`, e o aviso só saía quando o
    /// valor mudava: a lista ficava sem o ponto vermelho. O aviso sai sempre que o erro
    /// é de sessão morta, o valor mudando ou não.
    #[test]
    fn a_dead_session_is_announced_even_when_it_was_already_marked() {
        let (store, id) = account_in("already", false);
        assert!(note_dead_session(&store, id, "Roblox invalidated this session. Re-login required."));
        assert!(!store.get_all().unwrap()[0].valid);
        let (store, id) = account_in("fresh", true);
        assert!(note_dead_session(&store, id, "Failed to get authentication ticket (status 401): "));
        assert!(!store.get_all().unwrap()[0].valid);
    }

    #[test]
    fn a_failure_that_is_not_a_dead_session_announces_nothing_and_changes_nothing() {
        let (store, id) = account_in("other", true);
        assert!(!note_dead_session(&store, id, "Request timed out"));
        assert!(store.get_all().unwrap()[0].valid);
    }

    /// Reauditoria de 21/12/2026 (ponto C): a leitura do servidor privado também avisa a lista
    /// quando a sessão está morta, em todo caminho (conta sozinha, fila, e os dois no macOS).
    #[test]
    fn every_private_server_read_of_the_launch_marks_a_dead_session() {
        let source = include_str!("launch.rs");
        let production = source.split("\n#[cfg(test)]\nmod ").next().unwrap();
        let reads: Vec<usize> = production.match_indices("resolve_private_join(&cookie").map(|(at, _)| at).collect();
        assert!(reads.len() >= 5, "the launch lost private-server reads? found {}", reads.len());
        for at in reads {
            let after = &production[at..(at + 900).min(production.len())];
            assert!(after.contains("mark_account_session_dead("), "a private read does not mark a dead session:\n{after}");
        }
    }

    /// Todo caminho do launch que pede o ticket marca a sessão morta quando ele
    /// falha por isso (conta sozinha, fila e preset).
    #[test]
    fn every_auth_ticket_failure_of_the_launch_marks_the_session() {
        let source = include_str!("launch.rs");
        let failures = source.matches("api::auth::get_auth_ticket(&cookie)").count();
        let marks = source.matches("mark_account_session_dead(").count();
        assert!(failures >= 3, "the launch lost its ticket requests? found {failures}");
        assert!(marks >= failures, "{failures} ticket requests, {marks} of them mark a dead session");
    }
}

#[cfg(test)]
mod settings_record_tests {
    /// O launch anota o que muda nos arquivos do Roblox **sempre**, com a opção
    /// de devolver ligada ou não: anotar só com ela ligada fazia o "original"
    /// sair já com os valores do app (26/10/2026).
    #[test]
    fn every_write_to_the_roblox_files_is_recorded_whatever_the_option() {
        for (name, source) in [
            ("launch_shared.rs", include_str!("launch_shared.rs")),
            ("launch.rs", include_str!("launch.rs")),
        ] {
            let gated = format!("{}(", "restore_roblox_settings_enabled");
            assert!(!source.contains(&gated), "{name} still records only with the option on");
        }
    }

    /// Achado 4.9 (05/12/2026): a falha ao gravar os arquivos do Roblox sumia
    /// num `.ok()`. O launch segue (regra nº 1), mas o Console da conta diz.
    #[test]
    fn a_failed_settings_patch_becomes_a_warning_and_the_launch_goes_on() {
        let shared = include_str!("launch_shared.rs");
        let start = shared.find("fn patch_client_settings_for_launch(").expect("patch fn");
        let body = &shared[start..start + shared[start..].find("\n}\n").expect("end")];
        assert!(!body.contains(".ok()\n    .flatten()"), "the error is not thrown away");
        // O erro volta junto com a tela cheia do XML (`AppliedClientSettings`).
        assert!(body.contains("applied.error"), "the error travels back to the caller");
        for (name, source, calls) in [
            ("launch.rs", include_str!("launch.rs"), 2),
            ("botting.rs", include_str!("botting.rs"), 1),
        ] {
            let warned = source.matches(concat!("warn_client_settings_not", "_applied(")).count();
            assert_eq!(warned, calls, "{name}: every Windows launch path warns");
        }
        let line = super::client_settings_not_applied_log("denied");
        assert!(line.key().contains("Roblox opens with the ones it already had"));
    }

    /// Auditoria da onda 5 (05/12/2026): o `.or()` jogava fora o aviso das
    /// configurações avançadas quando o patch base também falhava.
    #[test]
    fn both_settings_warnings_reach_the_console() {
        use super::join_settings_errors;
        assert_eq!(join_settings_errors(None, None), None);
        assert_eq!(join_settings_errors(Some("a".into()), None).as_deref(), Some("a"));
        assert_eq!(join_settings_errors(None, Some("b".into())).as_deref(), Some("b"));
        assert_eq!(join_settings_errors(Some("a".into()), Some("b".into())).as_deref(), Some("a; b"));
        let shared = include_str!("launch_shared.rs");
        let start = shared.find("fn patch_client_settings_for_launch(").expect("patch fn");
        let body = &shared[start..start + shared[start..].find("\n}\n").expect("end")];
        assert!(body.contains("join_settings_errors(settings_error, apply_advanced_client_settings_for_launch(settings))"));
    }

    /// A lista de servidores públicos é aberta: o sorteio do launch não manda o
    /// cookie da conta (3.3.1). Nem lê o cofre para isso.
    #[test]
    fn the_public_server_draw_sends_no_cookie() {
        let shared = include_str!("launch_shared.rs");
        let start = shared.find("async fn pick_shuffled_public_job(").expect("draw fn");
        let body = &shared[start..start + shared[start..].find("\n}\n").expect("end")];
        assert!(!body.contains("get_cookie"), "the draw must not read the cookie: {body}");
        assert!(
            body.contains("get_servers_page(place_id, \"Public\", None, None,"),
            "the draw passes no security token: {body}"
        );
        let launch = include_str!("launch.rs");
        assert!(!launch.contains("pick_shuffled_public_job(state.inner(),"), "callers no longer hand over the store");
    }
}

#[cfg(test)]
mod launch_resolve_tests {
    use super::*;

    // ---- resolve_launch_job -------------------------------------------------

    #[test]
    fn vip_prefix_sets_join_vip_and_strips_prefix() {
        let resolved = resolve_launch_job("vip:ABC123", false, "");
        assert!(resolved.join_vip);
        assert_eq!(resolved.job_id, "ABC123");
        assert_eq!(resolved.link_code, "ABC123");
    }

    #[test]
    fn vip_prefix_is_case_insensitive_and_trims() {
        let resolved = resolve_launch_job("  VIP: ABC123  ", false, "");
        assert!(resolved.join_vip);
        assert_eq!(resolved.job_id, "ABC123");
    }

    #[test]
    fn share_url_private_server_link_code_is_extracted() {
        let resolved = resolve_launch_job(
            "https://www.roblox.com/games/606849621/Jailbreak?privateServerLinkCode=1122334455",
            false,
            "",
        );
        assert_eq!(resolved.link_code, "1122334455");
        assert!(!resolved.join_vip);
    }

    #[test]
    fn link_code_query_param_is_extracted_from_job_id() {
        let resolved = resolve_launch_job(
            "https://www.roblox.com/games/start?placeId=1&linkCode=abcdef",
            false,
            "",
        );
        assert_eq!(resolved.link_code, "abcdef");
    }

    #[test]
    fn join_vip_without_code_falls_back_to_job_id_as_link_code() {
        let resolved = resolve_launch_job("SOMECODE", true, "");
        assert!(resolved.join_vip);
        assert_eq!(resolved.job_id, "SOMECODE");
        assert_eq!(resolved.link_code, "SOMECODE");
    }

    #[test]
    fn vip_prefix_with_empty_job_clears_join_vip() {
        let resolved = resolve_launch_job("vip:", false, "");
        assert!(!resolved.join_vip);
        assert_eq!(resolved.job_id, "");
        assert_eq!(resolved.link_code, "");
    }

    #[test]
    fn explicit_link_code_wins_over_job_id_extraction() {
        let resolved = resolve_launch_job(
            "https://www.roblox.com/games/1/x?privateServerLinkCode=fromjob",
            true,
            "vip:explicit",
        );
        assert!(resolved.join_vip);
        assert_eq!(resolved.link_code, "explicit");
    }

    #[test]
    fn plain_job_id_without_vip_stays_untouched() {
        let resolved = resolve_launch_job(
            "  11111111-2222-3333-4444-555555555555  ",
            false,
            "",
        );
        assert!(!resolved.join_vip);
        assert_eq!(resolved.job_id, "11111111-2222-3333-4444-555555555555");
        assert_eq!(resolved.link_code, "");
    }

    // ---- extract_query_param_value -----------------------------------------

    #[test]
    fn extract_query_param_value_reads_simple_pair() {
        assert_eq!(
            extract_query_param_value("https://x/y?code=abc&other=1", "code").as_deref(),
            Some("abc")
        );
    }

    #[test]
    fn extract_query_param_value_is_case_insensitive_on_the_key() {
        assert_eq!(
            extract_query_param_value("?LINKCODE=abc", "linkCode").as_deref(),
            Some("abc")
        );
    }

    #[test]
    fn extract_query_param_value_ignores_null_and_undefined_and_empty() {
        assert_eq!(extract_query_param_value("?code=null", "code"), None);
        assert_eq!(extract_query_param_value("?code=UNDEFINED", "code"), None);
        assert_eq!(extract_query_param_value("?code=", "code"), None);
        // A later, valid occurrence still wins over the null one.
        assert_eq!(
            extract_query_param_value("?code=null&code=real", "code").as_deref(),
            Some("real")
        );
    }

    #[test]
    fn extract_query_param_value_strips_fragment() {
        assert_eq!(
            extract_query_param_value("?code=abc#frag", "code").as_deref(),
            Some("abc")
        );
    }

    #[test]
    fn extract_query_param_value_recursive_handles_double_encoded_urls() {
        let raw = "https://ro.blox.com/Ebh5?af_dp=roblox%3A%2F%2Fnavigation%2Fshare_links%3Fcode%3DDEADBEEF%26type%3DServer";
        // The non-recursive variant cannot see through the encoded inner query.
        assert_eq!(extract_query_param_value(raw, "code"), None);
        assert_eq!(
            extract_query_param_value_recursive(raw, "code").as_deref(),
            Some("DEADBEEF")
        );
    }

    // ---- looks_like_access_code --------------------------------------------

    #[test]
    fn looks_like_access_code_requires_five_non_empty_segments() {
        assert!(looks_like_access_code(
            "11111111-2222-3333-4444-555555555555"
        ));
        assert!(looks_like_access_code("a-b-c-d-e"));
        assert!(!looks_like_access_code("a-b-c-d"));
        assert!(!looks_like_access_code("a-b-c-d-e-f"));
        assert!(!looks_like_access_code("a--c-d-e"));
        assert!(!looks_like_access_code(""));
        assert!(!looks_like_access_code("   "));
        assert!(!looks_like_access_code("a-b-c-d-e!"));
    }

    // ---- looks_like_share_link_code ----------------------------------------

    #[test]
    fn looks_like_share_link_code_requires_32_hex_with_a_letter() {
        assert!(looks_like_share_link_code(
            "0123456789abcdef0123456789abcdef"
        ));
        // 32 hex digits but no letter -> not a share link code.
        assert!(!looks_like_share_link_code(
            "01234567890123456789012345678901"
        ));
        // Wrong length.
        assert!(!looks_like_share_link_code("0123456789abcdef0123456789abcde"));
        // Non hex character.
        assert!(!looks_like_share_link_code(
            "0123456789abcdeg0123456789abcdef"
        ));
        assert!(!looks_like_share_link_code(""));
    }

    // ---- extract_place_id_from_url -----------------------------------------

    #[test]
    fn extract_place_id_from_url_reads_the_games_segment() {
        assert_eq!(
            extract_place_id_from_url("https://www.roblox.com/games/606849621/Jailbreak"),
            Some(606849621)
        );
        assert_eq!(
            extract_place_id_from_url("https://www.roblox.com/GAMES/42?x=1"),
            Some(42)
        );
    }

    #[test]
    fn extract_place_id_from_url_rejects_zero_and_non_digits() {
        assert_eq!(
            extract_place_id_from_url("https://www.roblox.com/games/0/Zero"),
            None
        );
        assert_eq!(
            extract_place_id_from_url("https://www.roblox.com/games/abc"),
            None
        );
        assert_eq!(extract_place_id_from_url("https://www.roblox.com/home"), None);
    }

    // ---- is_moderated_error -------------------------------------------------

    #[test]
    fn is_moderated_error_matches_known_phrases_case_insensitively() {
        assert!(is_moderated_error("User is moderated"));
        assert!(is_moderated_error("USER IS MODERATED"));
        assert!(is_moderated_error("The account is banned"));
        assert!(is_moderated_error("This account has been terminated"));
    }

    #[test]
    fn is_moderated_error_returns_false_for_unrelated_failures() {
        // Regression guard: transient failures must not move accounts into the
        // "moderadas" group.
        assert!(!is_moderated_error("network timeout"));
        assert!(!is_moderated_error("429 Too Many Requests"));
        assert!(!is_moderated_error(""));
    }

    #[test]
    fn moderated_group_name_is_stable() {
        assert_eq!(MODERATED_GROUP, "moderadas");
    }
}

#[cfg(test)]
mod launch_shared_helper_tests {
    use super::*;

    /// Regressão (Fix 3): a resolução síncrona do Multi Roblox (que pode dormir
    /// até 5 s e varrer a tabela de handles) passa por `run_off_worker`, que a
    /// tira do worker async. Prova real: a função roda numa thread **diferente**
    /// da do worker do tokio, então não o prende.
    #[tokio::test]
    async fn run_off_worker_runs_the_blocking_call_on_another_thread() {
        let worker_thread = std::thread::current().id();
        let ran_on = run_off_worker("test", || std::thread::current().id())
            .await
            .expect("spawn_blocking não deveria falhar");
        assert_ne!(
            ran_on, worker_thread,
            "o trabalho bloqueante tem que sair do worker do tokio"
        );
    }

    #[tokio::test]
    async fn run_off_worker_reports_a_panic_as_an_error() {
        let result: Result<(), String> = run_off_worker("test", || panic!("boom")).await;
        assert!(result.is_err(), "um panic na tarefa vira erro, não aborta o launch");
    }

    fn temp_settings(tag: &str) -> SettingsStore {
        let nanos = std::time::UNIX_EPOCH.elapsed().unwrap_or_default().as_nanos();
        SettingsStore::new(std::env::temp_dir().join(format!("ram-lshared-{tag}-{nanos}.ini")))
    }

    #[allow(dead_code)]
    fn temp_accounts(tag: &str) -> AccountStore {
        crypto::init();
        let nanos = std::time::UNIX_EPOCH.elapsed().unwrap_or_default().as_nanos();
        AccountStore::new(std::env::temp_dir().join(format!("ram-lshared-{tag}-{nanos}.json")))
    }

    // ---- profile_key --------------------------------------------------------

    #[test]
    fn profile_key_picks_the_setting_key_of_each_profile() {
        assert_eq!(
            profile_key(LaunchClientProfile::Normal, "N", "P", "B"),
            "N"
        );
        assert_eq!(
            profile_key(LaunchClientProfile::BottingPlayer, "N", "P", "B"),
            "P"
        );
        assert_eq!(
            profile_key(LaunchClientProfile::BottingBot, "N", "P", "B"),
            "B"
        );
    }

    // ---- botting_uses_shared_client_profile / effective_launch_profile ------

    #[test]
    fn botting_uses_shared_client_profile_defaults_to_true() {
        let settings = temp_settings("shared-default");
        assert!(botting_uses_shared_client_profile(&settings));
    }

    #[test]
    fn botting_uses_shared_client_profile_is_false_only_for_the_exact_false_value() {
        let settings = temp_settings("shared-off");
        settings
            .set("General", "BottingUseSharedClientProfile", "false")
            .unwrap();
        assert!(!botting_uses_shared_client_profile(&settings));

        settings
            .set("General", "BottingUseSharedClientProfile", "TRUE")
            .unwrap();
        assert!(!botting_uses_shared_client_profile(&settings));

        settings
            .set("General", "BottingUseSharedClientProfile", "true")
            .unwrap();
        assert!(botting_uses_shared_client_profile(&settings));
    }

    #[test]
    fn effective_launch_profile_collapses_botting_profiles_when_sharing() {
        let settings = temp_settings("effective-shared");
        // Default is "share the Normal profile".
        assert!(matches!(
            effective_launch_profile(&settings, LaunchClientProfile::BottingBot),
            LaunchClientProfile::Normal
        ));
        assert!(matches!(
            effective_launch_profile(&settings, LaunchClientProfile::BottingPlayer),
            LaunchClientProfile::Normal
        ));
        assert!(matches!(
            effective_launch_profile(&settings, LaunchClientProfile::Normal),
            LaunchClientProfile::Normal
        ));
    }

    #[test]
    fn effective_launch_profile_keeps_botting_profiles_when_not_sharing() {
        let settings = temp_settings("effective-split");
        settings
            .set("General", "BottingUseSharedClientProfile", "false")
            .unwrap();
        assert!(matches!(
            effective_launch_profile(&settings, LaunchClientProfile::BottingBot),
            LaunchClientProfile::BottingBot
        ));
        assert!(matches!(
            effective_launch_profile(&settings, LaunchClientProfile::BottingPlayer),
            LaunchClientProfile::BottingPlayer
        ));
        assert!(matches!(
            effective_launch_profile(&settings, LaunchClientProfile::Normal),
            LaunchClientProfile::Normal
        ));
    }

    /// Perfis separados de main/alt vieram do projeto original: valem sem a
    /// licença PRO também (build grátis ou licença vencida), 14/11/2026.
    #[test]
    fn without_pro_main_and_alts_keep_their_own_profiles() {
        crate::license::set_test_pro(Some(false));
        let settings = temp_settings("effective-split-free");
        settings
            .set("General", "BottingUseSharedClientProfile", "false")
            .unwrap();
        assert!(!botting_uses_shared_client_profile(&settings));
        assert!(matches!(
            effective_launch_profile(&settings, LaunchClientProfile::BottingBot),
            LaunchClientProfile::BottingBot
        ));
        assert!(matches!(
            effective_launch_profile(&settings, LaunchClientProfile::BottingPlayer),
            LaunchClientProfile::BottingPlayer
        ));
        assert!(!shared_client_profile(Some("false")));
        assert!(shared_client_profile(None));
        crate::license::set_test_pro(None);
    }


    // ---- exceções de cliente por conta ------------------------------------

    fn campos(pares: &[(&str, &str)]) -> HashMap<String, String> {
        pares
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    #[test]
    fn account_client_overrides_needs_the_switch_turned_on() {
        crate::license::set_test_pro(Some(true));
        // Os valores estão lá, mas o interruptor não: guardar uma configuração
        // desligada tem que ser possível sem ela vazar para o launch.
        let fields = campos(&[
            ("ClientOverrideMaxFPS", "240"),
            ("ClientOverrideFullscreen", "true"),
        ]);
        assert_eq!(account_client_overrides(&fields), None);

        let fields = campos(&[
            ("ClientOverridesEnabled", "false"),
            ("ClientOverrideMaxFPS", "240"),
        ]);
        assert_eq!(account_client_overrides(&fields), None);
    }

    #[test]
    fn account_client_overrides_reads_the_whole_exception() {
        crate::license::set_test_pro(Some(true));
        let fields = campos(&[
            ("ClientOverridesEnabled", "true"),
            ("ClientOverrideMaxFPS", "240"),
            ("ClientOverrideVolume", "0.2"),
            ("ClientOverrideGraphics", "auto"),
            ("ClientOverrideFullscreen", "true"),
            ("ClientOverrideStartMinimized", "false"),
        ]);
        let o = account_client_overrides(&fields).expect("conta com exceção");
        assert_eq!(o.max_fps, Some(240));
        assert_eq!(o.master_volume, Some(0.2));
        assert_eq!(o.graphics, Some(GraphicsQuality::Automatic));
        assert_eq!(o.fullscreen, Some(true));
        assert_eq!(o.start_minimized, Some(false));
        assert_eq!(o.window_size, None);
    }

    #[test]
    fn account_client_overrides_ignores_an_empty_or_broken_value() {
        crate::license::set_test_pro(Some(true));
        let fields = campos(&[
            ("ClientOverridesEnabled", "true"),
            ("ClientOverrideMaxFPS", "   "),
            ("ClientOverrideVolume", "alto"),
            ("ClientOverrideGraphics", "11"),
            ("ClientOverrideFullscreen", "talvez"),
        ]);
        assert_eq!(account_client_overrides(&fields), None);
    }

    #[test]
    fn account_client_overrides_takes_a_fixed_graphics_level() {
        crate::license::set_test_pro(Some(true));
        let fields = campos(&[
            ("ClientOverridesEnabled", "true"),
            ("ClientOverrideGraphics", "7"),
        ]);
        let o = account_client_overrides(&fields).expect("nível fixo");
        assert_eq!(o.graphics, Some(GraphicsQuality::Level(7)));
    }

    #[test]
    fn account_client_overrides_clamps_the_volume() {
        crate::license::set_test_pro(Some(true));
        let fields = campos(&[
            ("ClientOverridesEnabled", "true"),
            ("ClientOverrideVolume", "5"),
        ]);
        let o = account_client_overrides(&fields).expect("volume");
        assert_eq!(o.master_volume, Some(1.0));
    }

    #[test]
    fn account_client_overrides_needs_both_sides_of_the_window() {
        crate::license::set_test_pro(Some(true));
        // Largura sem altura é configuração incompleta: aplicar só uma deixaria
        // o cliente num tamanho que ninguém pediu.
        let fields = campos(&[
            ("ClientOverridesEnabled", "true"),
            ("ClientOverrideWindowWidth", "1920"),
        ]);
        assert_eq!(account_client_overrides(&fields), None);

        let fields = campos(&[
            ("ClientOverridesEnabled", "true"),
            ("ClientOverrideWindowWidth", "1920"),
            ("ClientOverrideWindowHeight", "1080"),
        ]);
        let o = account_client_overrides(&fields).expect("janela");
        assert_eq!(o.window_size, Some((1920, 1080)));
    }

    /// "Tela: janela maximizada" (pedido do dono, 14/11/2026): ocupa o monitor
    /// com a moldura. É janela (`Fullscreen=false`), sem tamanho — o W×H
    /// guardado de antes fica no arquivo, mas não vale enquanto ela for
    /// maximizada — e fica fora da grade como as outras janelas próprias.
    #[test]
    fn account_client_overrides_reads_a_maximized_window() {
        crate::license::set_test_pro(Some(true));
        let fields = campos(&[
            ("ClientOverridesEnabled", "true"),
            ("ClientOverrideFullscreen", "maximized"),
            ("ClientOverrideWindowWidth", "1280"),
            ("ClientOverrideWindowHeight", "720"),
        ]);
        let o = account_client_overrides(&fields).expect("maximizada");
        assert!(o.maximized);
        assert_eq!(o.fullscreen, Some(false));
        assert_eq!(o.window_size, None);
        assert!(o.keeps_own_window());
        assert!(account_keeps_own_window(&fields));
        let by_user: HashMap<i64, HashMap<String, String>> =
            [(7_i64, fields.clone())].into_iter().collect();
        assert_eq!(
            pids_keeping_own_window(&[(7, 700), (8, 800)], &by_user),
            [700_u32].into_iter().collect::<HashSet<u32>>()
        );
        crate::license::set_test_pro(None);
    }

    /// Os valores antigos continuam valendo do mesmo jeito: `true`/`false` e o
    /// W×H solto.
    #[test]
    fn account_client_overrides_keeps_the_legacy_screen_values() {
        crate::license::set_test_pro(Some(true));
        let windowed = account_client_overrides(&campos(&[
            ("ClientOverridesEnabled", "true"),
            ("ClientOverrideFullscreen", "false"),
            ("ClientOverrideWindowWidth", "1000"),
            ("ClientOverrideWindowHeight", "700"),
        ]))
        .expect("em janela");
        assert!(!windowed.maximized);
        assert_eq!(windowed.fullscreen, Some(false));
        assert_eq!(windowed.window_size, Some((1000, 700)));
        let full = account_client_overrides(&campos(&[
            ("ClientOverridesEnabled", "true"),
            ("ClientOverrideFullscreen", "TRUE"),
        ]))
        .expect("tela cheia");
        assert!(!full.maximized);
        assert_eq!(full.fullscreen, Some(true));
        crate::license::set_test_pro(None);
    }

    /// A maximizada passa para o XML como janela sem tamanho, e o tamanho do
    /// perfil global não entra por baixo dela.
    #[cfg(target_os = "windows")]
    #[test]
    fn windows_client_overrides_open_a_maximized_account_without_a_size() {
        let settings = temp_settings("acc-override-maximized");
        settings.set("General", "OverrideClientWindowSize", "true").unwrap();
        settings.set("General", "ClientWindowWidth", "800").unwrap();
        settings.set("General", "ClientWindowHeight", "600").unwrap();
        let conta = AccountClientOverrides {
            fullscreen: Some(false),
            maximized: true,
            ..AccountClientOverrides::default()
        };
        let o = windows_client_overrides(&settings, true, LaunchClientProfile::Normal, Some(&conta));
        assert!(o.maximized);
        assert_eq!(o.fullscreen, Some(false));
        assert_eq!(o.window_size, None);
        assert!(o.from_account.window);
    }

    /// Uma conta com tudo: exceção ligada, FPS, volume, qualidade, tela cheia,
    /// janela própria e minimizar.
    fn every_exception() -> HashMap<String, String> {
        campos(&[
            ("ClientOverridesEnabled", "true"),
            ("ClientOverrideMaxFPS", "240"),
            ("ClientOverrideVolume", "0.2"),
            ("ClientOverrideGraphics", "7"),
            ("ClientOverrideFullscreen", "true"),
            ("ClientOverrideStartMinimized", "true"),
            ("ClientOverrideWindowWidth", "1000"),
            ("ClientOverrideWindowHeight", "1000"),
            ("ClientOverrideFastFlagsMode", "off"),
        ])
    }

    /// Grátis desde 05/12/2026 (era PRO): sem licença nenhuma, em qualquer
    /// build, as exceções gravadas na conta valem e a conta com janela própria
    /// fica fora da grade. Nada é reescrito.
    #[test]
    fn account_exceptions_apply_without_a_license() {
        let fields = every_exception();
        let by_user: HashMap<i64, HashMap<String, String>> =
            [(1_i64, fields.clone())].into_iter().collect();
        for forced in [Some(false), Some(true), None] {
            crate::license::set_test_pro(forced);
            let o = account_client_overrides(&fields).expect("no licence needed");
            assert_eq!(o.max_fps, Some(240));
            assert_eq!(o.start_minimized, Some(true));
            assert_eq!(o.fast_flags, Some(AccountFastFlags::Off));
            assert!(account_keeps_own_window(&fields));
            assert_eq!(
                pids_keeping_own_window(&[(1, 100)], &by_user),
                [100_u32].into_iter().collect()
            );
        }
        crate::license::set_test_pro(None);
        assert_eq!(fields, every_exception());
    }

    // ---- FastFlags por conta (13/11/2026) -------------------------------------

    #[test]
    fn account_fast_flags_follow_the_global_profile_by_default() {
        crate::license::set_test_pro(Some(true));
        // Modo ausente ou `global`: o JSON guardado não vale (dá para deixar
        // uma configuração guardada sem ela vazar para o launch).
        for mode in [None, Some("global"), Some("nonsense")] {
            let mut pares = vec![
                ("ClientOverridesEnabled", "true"),
                ("ClientOverrideMaxFPS", "240"),
                ("ClientOverrideFastFlags", r#"{"FFlagDebugSkyGray": "True"}"#),
            ];
            if let Some(mode) = mode {
                pares.push(("ClientOverrideFastFlagsMode", mode));
            }
            let o = account_client_overrides(&campos(&pares)).expect("FPS");
            assert_eq!(o.fast_flags, None, "{mode:?}");
        }
        crate::license::set_test_pro(None);
    }

    #[test]
    fn account_fast_flags_can_be_turned_off_for_one_account() {
        crate::license::set_test_pro(Some(true));
        let o = account_client_overrides(&campos(&[
            ("ClientOverridesEnabled", "true"),
            ("ClientOverrideFastFlagsMode", "off"),
        ]))
        .expect("off sozinho já é exceção");
        assert_eq!(o.fast_flags, Some(AccountFastFlags::Off));
        crate::license::set_test_pro(None);
    }

    #[test]
    fn account_fast_flags_read_the_custom_json() {
        crate::license::set_test_pro(Some(true));
        let o = account_client_overrides(&campos(&[
            ("ClientOverridesEnabled", "true"),
            ("ClientOverrideFastFlagsMode", "Custom"),
            ("ClientOverrideFastFlags", r#"{"FFlagDebugSkyGray": "True", "NotAFlag": 1}"#),
        ]))
        .expect("custom");
        let Some(AccountFastFlags::Custom(map)) = o.fast_flags else {
            panic!("custom esperado: {:?}", o.fast_flags);
        };
        // A lista do Roblox é aplicada no launch (Windows), não aqui.
        assert_eq!(map.len(), 2);
        assert_eq!(map["FFlagDebugSkyGray"], "True");
        crate::license::set_test_pro(None);
    }

    #[test]
    fn broken_or_empty_custom_fast_flags_follow_the_global_profile() {
        crate::license::set_test_pro(Some(true));
        for raw in ["", "   ", "{", "[1,2]", "\"x\"", "{}"] {
            let fields = campos(&[
                ("ClientOverridesEnabled", "true"),
                ("ClientOverrideFastFlagsMode", "custom"),
                ("ClientOverrideFastFlags", raw),
            ]);
            // Regra nº 1: JSON quebrado não trava o launch, só não vale (sem FastFlags da
            // conta, vale o perfil global); o log do launch pode dizer por quê.
            let overrides = account_client_overrides(&fields);
            assert!(overrides.as_ref().map_or(true, |o| o.fast_flags.is_none()), "{raw:?}: {overrides:?}");
        }
        crate::license::set_test_pro(None);
    }

    #[test]
    fn account_fast_flags_need_the_exception_switch() {
        crate::license::set_test_pro(Some(true));
        let fields = campos(&[
            ("ClientOverrideFastFlagsMode", "off"),
            ("ClientOverrideFastFlags", r#"{"FFlagDebugSkyGray": "True"}"#),
        ]);
        assert_eq!(account_client_overrides(&fields), None);
        crate::license::set_test_pro(None);
    }

    #[cfg(target_os = "windows")]
    fn global_fast_flags(settings: &SettingsStore, json: &str) {
        settings.set("Optimization", "NormalEnableFastFlags", "true").unwrap();
        settings.set("Optimization", "NormalFastFlagsJson", json).unwrap();
    }

    #[cfg(target_os = "windows")]
    fn custom_flags(json: &str) -> AccountClientOverrides {
        let serde_json::Value::Object(map) = serde_json::from_str(json).unwrap() else {
            panic!("objeto");
        };
        AccountClientOverrides {
            fast_flags: Some(AccountFastFlags::Custom(map)),
            ..Default::default()
        }
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn windows_client_overrides_put_the_account_flags_over_the_global_ones() {
        let settings = temp_settings("acc-flags-merge");
        global_fast_flags(
            &settings,
            r#"{"FIntDebugForceMSAASamples": "0", "DFFlagDebugPauseVoxelizer": "True"}"#,
        );
        let conta = custom_flags(
            r#"{"FIntDebugForceMSAASamples": "8", "FFlagDebugSkyGray": "True", "DFFlagDebugPauseVoxelizer": "True", "NotAFlag": 1}"#,
        );
        let o = windows_client_overrides(&settings, true, LaunchClientProfile::Normal, Some(&conta));
        let flags = o.fast_flags.expect("flags");
        assert_eq!(flags["FIntDebugForceMSAASamples"], "8", "a conta vence");
        assert_eq!(flags["DFFlagDebugPauseVoxelizer"], "True", "o global fica");
        assert_eq!(flags["FFlagDebugSkyGray"], "True");
        assert!(!flags.contains_key("NotAFlag"), "fora da lista do Roblox sai");
        // Só o que a conta mudou é dela (o mesmo valor do global é do global).
        let from_account: Vec<&str> = o.fast_flags_source.from_account.iter().map(String::as_str).collect();
        assert_eq!(from_account, ["FFlagDebugSkyGray", "FIntDebugForceMSAASamples"]);
        assert!(!o.fast_flags_source.off);
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn windows_client_overrides_apply_custom_account_flags_with_the_global_ones_off() {
        let settings = temp_settings("acc-flags-global-off");
        settings
            .set("Optimization", "NormalFastFlagsJson", r#"{"FIntDebugForceMSAASamples": "0"}"#)
            .unwrap();
        let conta = custom_flags(r#"{"FFlagDebugSkyGray": "True"}"#);
        let o = windows_client_overrides(&settings, true, LaunchClientProfile::Normal, Some(&conta));
        let flags = o.fast_flags.expect("flags da conta");
        assert_eq!(flags.len(), 1);
        assert_eq!(flags["FFlagDebugSkyGray"], "True");
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn windows_client_overrides_drop_every_app_flag_for_an_account_with_them_off() {
        let settings = temp_settings("acc-flags-off");
        global_fast_flags(&settings, r#"{"FIntDebugForceMSAASamples": "0"}"#);
        let conta = AccountClientOverrides {
            fast_flags: Some(AccountFastFlags::Off),
            ..Default::default()
        };
        let o = windows_client_overrides(&settings, true, LaunchClientProfile::Normal, Some(&conta));
        assert!(o.fast_flags.is_none());
        assert!(o.fast_flags_source.off);
        assert!(o.fast_flags_source.from_account.is_empty());

        // Sem a exceção, o global continua.
        let o = windows_client_overrides(&settings, true, LaunchClientProfile::Normal, None);
        assert_eq!(o.fast_flags.expect("global")["FIntDebugForceMSAASamples"], "0");
        assert!(!o.fast_flags_source.off);
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn windows_client_overrides_leave_account_flags_out_under_a_custom_settings_file() {
        // allow_fps_override = false: o perfil copiou o ClientAppSettings próprio.
        // Ele decide tudo — nem as FastFlags da conta nem o "off" mexem nele.
        let settings = temp_settings("acc-flags-custom-file");
        let conta = custom_flags(r#"{"FFlagDebugSkyGray": "True"}"#);
        let o = windows_client_overrides(&settings, false, LaunchClientProfile::Normal, Some(&conta));
        assert!(o.fast_flags.is_none());
        assert!(o.fast_flags_source.file_replaced);
        assert!(o.fast_flags_source.from_account.is_empty());

        let off = AccountClientOverrides {
            fast_flags: Some(AccountFastFlags::Off),
            ..Default::default()
        };
        let o = windows_client_overrides(&settings, false, LaunchClientProfile::Normal, Some(&off));
        assert!(!o.fast_flags_source.off);
        assert!(o.fast_flags_source.file_replaced);
    }

    // ---- windows_client_overrides: global embaixo, conta em cima -----------

    #[cfg(target_os = "windows")]
    #[test]
    fn windows_client_overrides_keeps_the_global_when_the_account_is_silent() {
        let settings = temp_settings("acc-override-silent");
        settings.set("General", "UnlockFPS", "true").unwrap();
        settings.set("General", "MaxFPSValue", "60").unwrap();
        settings
            .set("General", "OverrideClientGraphics", "true")
            .unwrap();
        settings.set("General", "ClientGraphicsLevel", "1").unwrap();

        let conta = AccountClientOverrides {
            master_volume: Some(0.2),
            ..Default::default()
        };
        let o = windows_client_overrides(&settings, true, LaunchClientProfile::Normal, Some(&conta));
        assert_eq!(o.max_fps, Some(60));
        assert_eq!(o.graphics, Some(GraphicsQuality::Level(1)));
        assert_eq!(o.master_volume, Some(0.2));
        // Só o volume veio da conta: é só ele que o registro de exceções guarda
        // para desfazer na próxima conta sem exceção.
        assert_eq!(
            o.from_account,
            AccountSourced { volume: true, ..Default::default() }
        );
        let sem_conta = windows_client_overrides(&settings, true, LaunchClientProfile::Normal, None);
        assert_eq!(sem_conta.from_account, AccountSourced::default());
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn windows_client_overrides_lets_the_account_win() {
        let settings = temp_settings("acc-override-wins");
        settings.set("General", "UnlockFPS", "true").unwrap();
        settings.set("General", "MaxFPSValue", "60").unwrap();
        settings
            .set("General", "OverrideClientGraphics", "true")
            .unwrap();
        settings.set("General", "ClientGraphicsLevel", "1").unwrap();
        settings
            .set("General", "OverrideClientWindowSize", "true")
            .unwrap();
        settings.set("General", "ClientWindowWidth", "320").unwrap();
        settings.set("General", "ClientWindowHeight", "240").unwrap();

        let conta = AccountClientOverrides {
            max_fps: Some(240),
            graphics: Some(GraphicsQuality::Automatic),
            fullscreen: Some(true),
            ..Default::default()
        };
        let o = windows_client_overrides(&settings, true, LaunchClientProfile::Normal, Some(&conta));
        assert_eq!(o.max_fps, Some(240));
        assert_eq!(o.graphics, Some(GraphicsQuality::Automatic));
        assert_eq!(o.fullscreen, Some(true));
        // Tela cheia pedida sem tamanho próprio descarta a janelinha global —
        // senão o XML gravaria Fullscreen=false junto e a tela cheia sumiria.
        assert_eq!(o.window_size, None);
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn windows_client_overrides_keeps_the_account_window_size_next_to_fullscreen() {
        let settings = temp_settings("acc-override-size");
        let conta = AccountClientOverrides {
            fullscreen: Some(true),
            window_size: Some((1920, 1080)),
            ..Default::default()
        };
        let o = windows_client_overrides(&settings, true, LaunchClientProfile::Normal, Some(&conta));
        assert_eq!(o.fullscreen, Some(true));
        assert_eq!(o.window_size, Some((1920, 1080)));
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn windows_client_overrides_respects_a_custom_settings_file_over_the_account_fps() {
        // allow_fps_override = false quer dizer "o usuário apontou o próprio
        // ClientAppSettings.json". Nem o global nem a conta mexem no FPS dele.
        let settings = temp_settings("acc-override-custom");
        settings.set("General", "UnlockFPS", "true").unwrap();
        settings.set("General", "MaxFPSValue", "60").unwrap();

        let conta = AccountClientOverrides {
            max_fps: Some(240),
            ..Default::default()
        };
        let o =
            windows_client_overrides(&settings, false, LaunchClientProfile::Normal, Some(&conta));
        assert_eq!(o.max_fps, None);
    }

    // ---- start_minimized_for_profile / custom_client_settings_path ---------

    #[test]
    fn start_minimized_for_profile_reads_the_per_profile_key() {
        let settings = temp_settings("minimized");
        settings
            .set("General", "BottingBotStartRobloxMinimized", "true")
            .unwrap();

        assert!(!start_minimized_for_profile(
            &settings,
            LaunchClientProfile::Normal
        ));
        assert!(!start_minimized_for_profile(
            &settings,
            LaunchClientProfile::BottingPlayer
        ));
        assert!(start_minimized_for_profile(
            &settings,
            LaunchClientProfile::BottingBot
        ));
    }

    #[test]
    fn custom_client_settings_path_reads_the_per_profile_key() {
        let settings = temp_settings("custom-path");
        settings
            .set("General", "CustomClientSettings", "C:/normal.json")
            .unwrap();
        settings
            .set(
                "General",
                "BottingPlayerCustomClientSettings",
                "C:/player.json",
            )
            .unwrap();

        assert_eq!(
            custom_client_settings_path(&settings, LaunchClientProfile::Normal),
            "C:/normal.json"
        );
        assert_eq!(
            custom_client_settings_path(&settings, LaunchClientProfile::BottingPlayer),
            "C:/player.json"
        );
        assert_eq!(
            custom_client_settings_path(&settings, LaunchClientProfile::BottingBot),
            ""
        );
    }

    // ---- windows_client_overrides ------------------------------------------

    #[cfg(target_os = "windows")]
    #[test]
    fn windows_client_overrides_are_all_off_by_default() {
        let settings = temp_settings("overrides-default");
        let overrides = windows_client_overrides(&settings, true, LaunchClientProfile::Normal, None);

        assert_eq!(overrides.max_fps, None);
        assert_eq!(overrides.master_volume, None);
        assert_eq!(overrides.graphics, None);
        assert_eq!(overrides.window_size, None);
        assert!(overrides.fast_flags.is_none());
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn windows_client_overrides_reads_every_enabled_override() {
        let settings = temp_settings("overrides-on");
        settings.set("General", "UnlockFPS", "true").unwrap();
        settings.set("General", "MaxFPSValue", "240").unwrap();
        settings.set("General", "OverrideClientVolume", "true").unwrap();
        settings.set("General", "ClientVolume", "0.25").unwrap();
        settings.set("General", "OverrideClientGraphics", "true").unwrap();
        settings.set("General", "ClientGraphicsLevel", "7").unwrap();
        settings.set("General", "OverrideClientWindowSize", "true").unwrap();
        settings.set("General", "ClientWindowWidth", "800").unwrap();
        settings.set("General", "ClientWindowHeight", "600").unwrap();

        let overrides = windows_client_overrides(&settings, true, LaunchClientProfile::Normal, None);
        assert_eq!(overrides.max_fps, Some(240));
        assert_eq!(overrides.master_volume, Some(0.25));
        assert_eq!(overrides.graphics, Some(GraphicsQuality::Level(7)));
        assert_eq!(overrides.window_size, Some((800, 600)));
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn windows_client_overrides_skips_fps_when_the_caller_disallows_it() {
        // A valid custom ClientAppSettings file wins over the FPS unlock.
        let settings = temp_settings("overrides-no-fps");
        settings.set("General", "UnlockFPS", "true").unwrap();
        settings.set("General", "MaxFPSValue", "240").unwrap();

        let overrides = windows_client_overrides(&settings, false, LaunchClientProfile::Normal, None);
        assert_eq!(overrides.max_fps, None);
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn windows_client_overrides_rejects_non_positive_numbers() {
        let settings = temp_settings("overrides-zero");
        settings.set("General", "UnlockFPS", "true").unwrap();
        settings.set("General", "MaxFPSValue", "0").unwrap();
        settings.set("General", "OverrideClientGraphics", "true").unwrap();
        settings.set("General", "ClientGraphicsLevel", "0").unwrap();
        settings.set("General", "OverrideClientWindowSize", "true").unwrap();
        settings.set("General", "ClientWindowWidth", "0").unwrap();
        settings.set("General", "ClientWindowHeight", "600").unwrap();

        let overrides = windows_client_overrides(&settings, true, LaunchClientProfile::Normal, None);
        assert_eq!(overrides.max_fps, None);
        assert_eq!(overrides.graphics, None);
        assert_eq!(overrides.window_size, None);
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn windows_client_overrides_clamps_volume_and_graphics_into_range() {
        let settings = temp_settings("overrides-clamp");
        settings.set("General", "OverrideClientVolume", "true").unwrap();
        settings.set("General", "ClientVolume", "9.5").unwrap();
        settings.set("General", "OverrideClientGraphics", "true").unwrap();
        settings.set("General", "ClientGraphicsLevel", "99").unwrap();

        let overrides = windows_client_overrides(&settings, true, LaunchClientProfile::Normal, None);
        assert_eq!(overrides.master_volume, Some(1.0));
        assert_eq!(overrides.graphics, Some(GraphicsQuality::Level(10)));

        settings.set("General", "ClientVolume", "-3").unwrap();
        let overrides = windows_client_overrides(&settings, true, LaunchClientProfile::Normal, None);
        assert_eq!(overrides.master_volume, Some(0.0));
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn windows_client_overrides_falls_back_to_defaults_for_unparsable_numbers() {
        let settings = temp_settings("overrides-garbage");
        settings.set("General", "UnlockFPS", "true").unwrap();
        settings.set("General", "MaxFPSValue", "not-a-number").unwrap();
        settings.set("General", "OverrideClientVolume", "true").unwrap();
        settings.set("General", "ClientVolume", "loud").unwrap();

        let overrides = windows_client_overrides(&settings, true, LaunchClientProfile::Normal, None);
        assert_eq!(overrides.max_fps, Some(120));
        assert_eq!(overrides.master_volume, Some(0.5));
    }

    /// Build grátis ou PRO vencido (14/11/2026): o perfil de otimização veio
    /// do projeto original e vale sem licença — FPS, volume, gráficos e
    /// FastFlags vão para os arquivos do Roblox, com o tamanho de janela.
    #[cfg(target_os = "windows")]
    #[test]
    fn windows_client_overrides_apply_the_profile_without_pro() {
        crate::license::set_test_pro(Some(false));
        let settings = temp_settings("overrides-free");
        settings.set("General", "UnlockFPS", "true").unwrap();
        settings.set("General", "MaxFPSValue", "240").unwrap();
        settings.set("General", "OverrideClientVolume", "true").unwrap();
        settings.set("General", "ClientVolume", "0.25").unwrap();
        settings.set("General", "OverrideClientGraphics", "true").unwrap();
        settings.set("General", "ClientGraphicsLevel", "7").unwrap();
        settings.set("Optimization", "NormalEnableFastFlags", "true").unwrap();
        settings
            .set("Optimization", "NormalFastFlagsJson", r#"{"FIntDebugForceMSAASamples": "0"}"#)
            .unwrap();
        settings.set("General", "OverrideClientWindowSize", "true").unwrap();
        settings.set("General", "ClientWindowWidth", "800").unwrap();
        settings.set("General", "ClientWindowHeight", "600").unwrap();

        let overrides = windows_client_overrides(&settings, true, LaunchClientProfile::Normal, None);
        assert_eq!(overrides.max_fps, Some(240));
        assert_eq!(overrides.master_volume, Some(0.25));
        assert_eq!(overrides.graphics, Some(GraphicsQuality::Level(7)));
        assert!(overrides.fast_flags.as_ref().is_some_and(|f| f.contains_key("FIntDebugForceMSAASamples")));
        assert_eq!(overrides.window_size, Some((800, 600)));
        crate::license::set_test_pro(None);
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn windows_client_overrides_uses_the_bot_profile_keys() {
        let settings = temp_settings("overrides-bot");
        settings.set("General", "BottingBotUnlockFPS", "true").unwrap();
        settings.set("General", "BottingBotMaxFPSValue", "30").unwrap();
        // The Normal keys must not leak into the bot profile.
        settings.set("General", "MaxFPSValue", "240").unwrap();

        let overrides = windows_client_overrides(&settings, true, LaunchClientProfile::BottingBot, None);
        assert_eq!(overrides.max_fps, Some(30));

        let normal = windows_client_overrides(&settings, true, LaunchClientProfile::Normal, None);
        assert_eq!(normal.max_fps, None, "Normal has UnlockFPS off");
    }

    // ---- browser tracker id -------------------------------------------------

    /// Decisão do dono (22/12/2026): o `browserTrackerId` é fixo por conta, como era antes de
    /// 20/12 — cada conta tem o seu "navegador". Dois launches da mesma conta mandam o mesmo.
    #[cfg(target_os = "windows")]
    #[test]
    fn two_launches_of_one_account_send_the_same_tracker_id() {
        let store = temp_accounts("btid-same");
        store.add(data::accounts::Account::new("TOK".into(), "u".into(), 5)).unwrap();
        let first = account_browser_tracker_id(&store, 5);
        let second = account_browser_tracker_id(&store, 5);
        assert!(first.chars().all(|c| c.is_ascii_digit()) && (11..=13).contains(&first.len()), "{first}");
        assert_eq!(first, second, "the same account keeps its browser id between launches");
        assert_eq!(store.get_all().unwrap()[0].browser_tracker_id, first, "the id is saved on the account");
    }

    /// Cada conta tem o seu: contas diferentes não dividem o id.
    #[cfg(target_os = "windows")]
    #[test]
    fn different_accounts_send_different_tracker_ids() {
        let store = temp_accounts("btid-different");
        let mut seen = std::collections::HashSet::new();
        for user_id in 1..=12 {
            store.add(data::accounts::Account::new("TOK".into(), format!("u{user_id}"), user_id)).unwrap();
            assert!(seen.insert(account_browser_tracker_id(&store, user_id)), "two accounts got the same id");
        }
    }

    /// A conta que já tem um id (de uma versão anterior) continua com ele, sem espaços.
    #[cfg(target_os = "windows")]
    #[test]
    fn an_account_keeps_the_tracker_id_it_already_has() {
        let store = temp_accounts("btid-existing");
        let mut account = data::accounts::Account::new("TOK".into(), "u".into(), 1);
        account.browser_tracker_id = "  1234567  ".to_string();
        store.add(account).unwrap();
        let mut stored = store.get_all().unwrap().remove(0);
        stored.browser_tracker_id = "  1234567  ".to_string();
        store.update(stored).unwrap();
        assert_eq!(account_browser_tracker_id(&store, 1), "1234567");
    }

    /// Item 2 da decisão: o que se grava depois de o cliente abrir (inclusive o id do launch que o
    /// instalador assumiu) nunca troca o id fixo da conta; só preenche a conta que ainda não tem um.
    #[cfg(target_os = "windows")]
    #[test]
    fn remembering_a_client_id_never_replaces_the_accounts_fixed_id() {
        let store = temp_accounts("btid-remember");
        let mut account = data::accounts::Account::new("TOK".into(), "u".into(), 5);
        account.browser_tracker_id = "A".into();
        store.add(account).unwrap();
        remember_browser_tracker_id(&store, 5, "B"); // id de uma instância qualquer
        assert_eq!(store.get_all().unwrap()[0].browser_tracker_id, "A");

        store.add(data::accounts::Account::new("TOK".into(), "v".into(), 6)).unwrap();
        remember_browser_tracker_id(&store, 6, "C"); // conta sem id: passa a ter o do cliente
        assert_eq!(store.get_all().unwrap()[0..2].iter().find(|a| a.user_id == 6).unwrap().browser_tracker_id, "C");
    }

    /// Todo caminho de launch pega o id da conta; nenhum sorteia um id por conta própria.
    #[test]
    fn every_launch_path_uses_the_accounts_tracker_id() {
        for (name, source) in [
            ("launch.rs", include_str!("launch.rs")),
            ("botting.rs", include_str!("botting.rs")),
            ("launch_routes.rs", include_str!("../api/server/launch_routes.rs")),
        ] {
            // Só a parte de produção: o módulo de testes começa em `#[cfg(test)]` na coluna 0.
            let production = source.split("\n#[cfg(test)]").next().unwrap();
            assert!(production.contains("account_browser_tracker_id("), "{name}: launches use the account's browser id");
            assert!(!production.contains("fresh_browser_tracker_id("), "{name}: no launch draws a new id");
            assert!(!production.contains("generate_browser_tracker_id"), "{name}: only launch_shared generates ids");
        }
    }

    /// Regra nº 1 (auditoria, 05/12/2026): com o disco sem gravar, o launch segue e o aviso
    /// vai para o log do launch.
    #[cfg(target_os = "windows")]
    #[test]
    fn a_disk_that_cannot_save_the_tracker_id_never_refuses_the_launch() {
        crypto::init();
        let nanos = std::time::UNIX_EPOCH.elapsed().unwrap_or_default().as_nanos();
        let path = std::env::temp_dir().join(format!("ram-lshared-btid-disk-{nanos}.json"));
        let store = AccountStore::new(path.clone());
        store.add(data::accounts::Account::new("TOK".into(), "u".into(), 77)).unwrap();
        let temp = path.with_extension("json.tmp");
        std::fs::create_dir(&temp).unwrap();

        assert!(!account_browser_tracker_id(&store, 77).is_empty(), "the launch goes on with an id from memory");
        let warned = crate::log_msg::launch_log_since(None)
            .into_iter()
            .any(|line| line.user_id == Some(77) && line.level == "warn");
        assert!(warned, "the launch log says the id could not be saved");

        std::fs::remove_dir(&temp).unwrap();
        for extra in ["json", "key", "json.1"] {
            let _ = std::fs::remove_file(path.with_extension(extra));
        }
    }

    #[test]
    fn save_browser_tracker_id_is_a_no_op_for_a_missing_account() {
        let store = temp_accounts("btid-save-missing");
        assert!(save_browser_tracker_id(&store, 999, "1").is_ok());
        assert!(store.get_all().unwrap().is_empty());
    }

    // ---- now_ms -------------------------------------------------------------

    #[test]
    fn now_ms_returns_a_plausible_unix_millisecond_timestamp() {
        let now = now_ms();
        // 2023-01-01 .. 2100-01-01 in milliseconds.
        assert!(now > 1_672_531_200_000, "now_ms looks too small: {now}");
        assert!(now < 4_102_444_800_000, "now_ms looks too large: {now}");
        assert!(now_ms() >= now, "now_ms must be monotonic in wall-clock terms");
    }

    // ---- decode_url_component / strip_ascii_prefix -------------------------

    #[test]
    fn decode_url_component_decodes_percent_escapes() {
        assert_eq!(decode_url_component("a%20b"), "a b");
        assert_eq!(decode_url_component("roblox%3A%2F%2F"), "roblox://");
        assert_eq!(decode_url_component("%C3%A9"), "é");
    }

    #[test]
    fn decode_url_component_returns_invalid_input_unchanged() {
        assert_eq!(decode_url_component("100%"), "100%");
        assert_eq!(decode_url_component("%ZZ"), "%ZZ");
        assert_eq!(decode_url_component(""), "");
        assert_eq!(decode_url_component("já-decodificado"), "já-decodificado");
    }

    #[test]
    fn strip_ascii_prefix_is_case_insensitive_and_bounds_safe() {
        assert_eq!(strip_ascii_prefix("vip:ABC", "vip:"), Some("ABC"));
        assert_eq!(strip_ascii_prefix("VIP:ABC", "vip:"), Some("ABC"));
        assert_eq!(strip_ascii_prefix("vi", "vip:"), None);
        assert_eq!(strip_ascii_prefix("", "vip:"), None);
        assert_eq!(strip_ascii_prefix("nope:ABC", "vip:"), None);
        // Must not panic when the prefix length lands inside a multi-byte char.
        assert_eq!(strip_ascii_prefix("éé", "vip:"), None);
        assert_eq!(strip_ascii_prefix("ép:x", "vip:"), None);
    }

    // ---- looks_like_share_link ---------------------------------------------

    #[test]
    fn looks_like_share_link_matches_every_known_share_shape() {
        assert!(looks_like_share_link("https://www.roblox.com/share?code=x"));
        assert!(looks_like_share_link("https://ro.blox.com/share-links/abc"));
        assert!(looks_like_share_link("roblox://navigation/share_links?code=x"));
        assert!(looks_like_share_link("https://x/y?type=Server"));
        assert!(looks_like_share_link("https://x/y?pid=Server"));
        // Case-insensitive.
        assert!(looks_like_share_link("HTTPS://WWW.ROBLOX.COM/SHARE?CODE=X"));
    }

    #[test]
    fn looks_like_share_link_rejects_plain_game_and_vip_links() {
        assert!(!looks_like_share_link("https://www.roblox.com/games/123/Name"));
        assert!(!looks_like_share_link("vip:ABC"));
        assert!(!looks_like_share_link(""));
    }

    // ---- extract_private_server_link_code ----------------------------------

    #[test]
    fn extract_private_server_link_code_reads_the_vip_prefix() {
        assert_eq!(
            extract_private_server_link_code("vip:ABC123").as_deref(),
            Some("ABC123")
        );
        assert_eq!(
            extract_private_server_link_code("VIP:  ABC%20123 ").as_deref(),
            Some("ABC 123")
        );
        assert_eq!(extract_private_server_link_code("vip:"), None);
        assert_eq!(extract_private_server_link_code("vip:   "), None);
    }

    #[test]
    fn extract_private_server_link_code_prefers_private_server_link_code() {
        assert_eq!(
            extract_private_server_link_code(
                "https://www.roblox.com/games/1/x?privateServerLinkCode=AAA&linkCode=BBB"
            )
            .as_deref(),
            Some("AAA")
        );
    }

    #[test]
    fn extract_private_server_link_code_falls_back_to_link_code() {
        assert_eq!(
            extract_private_server_link_code("https://www.roblox.com/games/1/x?linkCode=BBB")
                .as_deref(),
            Some("BBB")
        );
    }

    #[test]
    fn extract_private_server_link_code_reads_code_only_from_share_shaped_input() {
        // A bare `code=` query on a non-share URL is not a private server code.
        assert_eq!(
            extract_private_server_link_code("https://www.roblox.com/games/1/x?code=CCC"),
            None
        );
        assert_eq!(
            extract_private_server_link_code("code=CCC").as_deref(),
            Some("CCC")
        );
        assert_eq!(
            extract_private_server_link_code("https://www.roblox.com/share?code=CCC").as_deref(),
            Some("CCC")
        );
    }

    #[test]
    fn extract_private_server_link_code_returns_none_for_plain_input() {
        assert_eq!(extract_private_server_link_code(""), None);
        assert_eq!(extract_private_server_link_code("   "), None);
        assert_eq!(
            extract_private_server_link_code("11111111-2222-3333-4444-555555555555"),
            None
        );
    }

    // ---- resolve_private_join (no network on these paths) ------------------

    #[tokio::test]
    async fn resolve_private_join_on_a_public_target_uses_the_requested_place() {
        let launch = resolve_launch_job("", false, "");
        let resolved = resolve_private_join("", 606849621, &launch).await.unwrap();

        assert_eq!(resolved.place_id, 606849621);
        assert!(resolved.link_code.is_empty());
        assert!(resolved.access_code.is_empty());
        assert!(!resolved.use_private_join);
    }

    #[tokio::test]
    async fn resolve_private_join_moves_an_access_code_shaped_value_into_access_code() {
        let launch = resolve_launch_job("vip:11111111-2222-3333-4444-555555555555", false, "");
        let resolved = resolve_private_join("", 1, &launch).await.unwrap();

        assert_eq!(resolved.access_code, "11111111-2222-3333-4444-555555555555");
        assert!(resolved.link_code.is_empty());
        assert!(resolved.use_private_join);
    }

    #[tokio::test]
    async fn resolve_private_join_keeps_a_plain_link_code() {
        let launch = resolve_launch_job("vip:SHORTCODE", false, "");
        let resolved = resolve_private_join("", 42, &launch).await.unwrap();

        assert_eq!(resolved.link_code, "SHORTCODE");
        assert!(resolved.access_code.is_empty());
        assert!(resolved.use_private_join);
        assert_eq!(resolved.place_id, 42);
    }

    #[tokio::test]
    async fn resolve_private_join_takes_the_place_id_from_a_games_url() {
        let launch = resolve_launch_job(
            "https://www.roblox.com/games/606849621/Jailbreak?privateServerLinkCode=SHORT",
            false,
            "",
        );
        let resolved = resolve_private_join("", 1, &launch).await.unwrap();

        assert_eq!(
            resolved.place_id, 606849621,
            "the URL's place id must win over the one passed in"
        );
        assert_eq!(resolved.link_code, "SHORT");
        assert!(resolved.use_private_join);
    }

    #[tokio::test]
    async fn resolve_private_join_marks_join_vip_even_without_a_code() {
        let launch = ResolvedLaunchJob {
            job_id: String::new(),
            join_vip: true,
            link_code: String::new(),
        };
        let resolved = resolve_private_join("", 5, &launch).await.unwrap();
        assert!(resolved.use_private_join);
        assert_eq!(resolved.place_id, 5);
    }

    // ---- backoff / 429 detection -------------------------------------------

    #[cfg(target_os = "windows")]
    #[test]
    fn backoff_delay_seconds_doubles_and_clamps_to_the_5_to_300_window() {
        assert_eq!(backoff_delay_seconds(8, 1, 6), 8);
        assert_eq!(backoff_delay_seconds(8, 2, 6), 16);
        assert_eq!(backoff_delay_seconds(8, 3, 6), 32);
        assert_eq!(backoff_delay_seconds(8, 4, 6), 64);
        assert_eq!(backoff_delay_seconds(8, 5, 6), 128);
        assert_eq!(backoff_delay_seconds(8, 6, 6), 256);
        // Capped at 300 seconds however many retries pile up.
        assert_eq!(backoff_delay_seconds(8, 7, 6), 300);
        assert_eq!(backoff_delay_seconds(8, u32::MAX, 6), 300);
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn backoff_delay_seconds_never_returns_less_than_five_seconds() {
        assert_eq!(backoff_delay_seconds(0, 1, 6), 5);
        assert_eq!(backoff_delay_seconds(1, 1, 6), 5);
        assert_eq!(backoff_delay_seconds(1, 3, 6), 5);
        assert_eq!(backoff_delay_seconds(1, 4, 6), 8);
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn backoff_delay_seconds_treats_retry_count_zero_as_the_first_attempt() {
        assert_eq!(backoff_delay_seconds(10, 0, 6), 10);
        assert_eq!(backoff_delay_seconds(10, 1, 6), 10);
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn backoff_delay_seconds_handles_degenerate_retry_max_without_overflowing() {
        assert_eq!(backoff_delay_seconds(10, 5, 0), 20);
        assert_eq!(backoff_delay_seconds(u64::MAX, 3, 6), 300);
        assert_eq!(backoff_delay_seconds(10, 40, u32::MAX), 300);
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn is_429_related_error_matches_every_rate_limit_phrasing() {
        assert!(is_429_related_error("HTTP 429 Too Many Requests"));
        assert!(is_429_related_error("TOO MANY REQUESTS"));
        assert!(is_429_related_error("Authentifizierung fehlgeschlagen"));
        assert!(is_429_related_error("Authentication Failed"));
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn is_429_related_error_ignores_unrelated_failures() {
        assert!(!is_429_related_error(""));
        assert!(!is_429_related_error("network timeout"));
        assert!(!is_429_related_error("User is moderated"));
        assert!(!is_429_related_error("status 403"));
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn title_looks_auth_failure_matches_the_german_and_english_dialogs() {
        assert!(title_looks_auth_failure("Authentifizierung fehlgeschlagen"));
        assert!(title_looks_auth_failure("Authentication failed"));
        assert!(title_looks_auth_failure("Fehlercode: 429"));
        assert!(title_looks_auth_failure("Roblox — Error Code: 429"));
        assert!(!title_looks_auth_failure("Roblox"));
        // O título com o nome da conta (client_health.rs) não é falha.
        assert!(!title_looks_auth_failure("Main — Roblox"));
        assert!(!title_looks_auth_failure("Roblox — Main"));
        assert!(!title_looks_auth_failure(""));
        // A plain 429 in a window title is not enough on its own.
        assert!(!title_looks_auth_failure("429"));
    }

    // ---- wait_for_launch_slot ----------------------------------------------

    #[cfg(target_os = "windows")]
    #[tokio::test]
    async fn wait_for_launch_slot_does_not_wait_on_the_first_launch() {
        // No previous launch means no spacing to honour, however large the
        // configured delay is.
        let start = std::time::Instant::now();
        let mut last: Option<std::time::Instant> = None;
        wait_for_launch_slot(&mut last, 3600).await;

        assert!(last.is_some(), "the slot must be stamped for the next launch");
        assert!(start.elapsed() < std::time::Duration::from_secs(1));
    }

    #[cfg(target_os = "windows")]
    #[tokio::test]
    async fn wait_for_launch_slot_spaces_consecutive_launches_by_the_delay() {
        let mut last: Option<std::time::Instant> = None;
        wait_for_launch_slot(&mut last, 1).await;
        let first_stamp = last.expect("first launch stamps the slot");

        let start = std::time::Instant::now();
        wait_for_launch_slot(&mut last, 1).await;
        let waited = start.elapsed();

        assert!(
            waited >= std::time::Duration::from_millis(900),
            "expected roughly a 1s gap, waited {waited:?}"
        );
        assert!(
            last.expect("second launch re-stamps the slot") > first_stamp,
            "the slot timestamp must move forward"
        );
    }

    #[cfg(target_os = "windows")]
    #[tokio::test]
    async fn wait_for_launch_slot_with_a_zero_delay_never_blocks() {
        let mut last: Option<std::time::Instant> = None;
        wait_for_launch_slot(&mut last, 0).await;
        let start = std::time::Instant::now();
        wait_for_launch_slot(&mut last, 0).await;
        assert!(start.elapsed() < std::time::Duration::from_millis(500));
    }

    // ---- wait_for_new_roblox_pid -------------------------------------------

    #[cfg(target_os = "windows")]
    #[tokio::test]
    async fn wait_for_new_roblox_pid_times_out_when_no_new_client_appears() {
        // Baseline = every client already running, so nothing can look "new".
        let baseline = platform::windows::get_roblox_pids();
        let found =
            wait_for_new_roblox_pid(&baseline, std::time::Duration::from_millis(1)).await;
        assert_eq!(found, None);
    }

    // ---- apply_windows_post_launch_profile ---------------------------------

    #[cfg(target_os = "windows")]
    #[tokio::test]
    async fn apply_windows_post_launch_profile_returns_early_with_no_policy_configured() {
        // With the shipped defaults there is nothing to apply, so the function
        // must not touch the (here: nonexistent) process at all.
        let settings = temp_settings("post-launch-noop");
        let started = std::time::Instant::now();
        apply_windows_post_launch_profile(None, &settings, LaunchClientProfile::Normal, 0).await;
        assert!(started.elapsed() < std::time::Duration::from_secs(1));
    }

    #[cfg(target_os = "windows")]
    #[tokio::test]
    async fn a_client_reopened_by_the_installer_gets_the_launch_profile_cap() {
        let settings = temp_settings("reclaim-profile");
        settings.set("General", "BottingUseSharedClientProfile", "false").unwrap();
        // The account launched as an Auto Rejoin bot; the installer later reopens it under a new PID.
        platform::windows::remember_account_launch_profile(910_001, LaunchClientProfile::BottingBot);
        let new_pid = 4_000_123;
        assert_eq!(platform::windows::launch_profile_of(new_pid), None);
        apply_profile_to_reclaimed_client(None, &settings, 910_001, new_pid).await;
        assert_eq!(
            platform::windows::launch_profile_of(new_pid),
            Some(LaunchClientProfile::BottingBot)
        );
        // An account never launched here falls back to the Normal profile.
        apply_profile_to_reclaimed_client(None, &settings, 910_002, new_pid + 1).await;
        assert_eq!(
            platform::windows::launch_profile_of(new_pid + 1),
            Some(LaunchClientProfile::Normal)
        );
    }

    #[cfg(target_os = "windows")]
    #[tokio::test]
    async fn a_reopened_client_after_an_app_restart_gets_its_own_profile() {
        let settings = temp_settings("reclaim-restart");
        settings.set("General", "BottingUseSharedClientProfile", "false").unwrap();
        // Auto Rejoin bot and player launched before the restart; a third account has no role (Normal launch).
        platform::windows::remember_account_launch_profile(910_101, LaunchClientProfile::BottingBot);
        platform::windows::remember_account_launch_profile(910_102, LaunchClientProfile::BottingPlayer);
        platform::windows::remember_account_launch_profile(910_103, LaunchClientProfile::Normal);
        platform::windows::simulate_app_restart_for_launch_profiles();
        let pid = 4_100_000;
        for (offset, user_id) in [(0, 910_101), (1, 910_102), (2, 910_103), (3, 910_104)] {
            apply_profile_to_reclaimed_client(None, &settings, user_id, pid + offset).await;
        }
        let got = |offset| platform::windows::launch_profile_of(pid + offset);
        assert_eq!(got(0), Some(LaunchClientProfile::BottingBot), "bot lost its profile after the restart");
        assert_eq!(got(1), Some(LaunchClientProfile::BottingPlayer), "player lost its profile after the restart");
        // No Auto Rejoin role / never launched here: Normal.
        assert_eq!(got(2), Some(LaunchClientProfile::Normal));
        assert_eq!(got(3), Some(LaunchClientProfile::Normal));
    }

    #[cfg(target_os = "windows")]
    #[tokio::test]
    async fn deleting_an_account_removes_its_saved_launch_profile() {
        let settings = temp_settings("forget-profile");
        settings.set("General", "BottingUseSharedClientProfile", "false").unwrap();
        for id in [910_201, 910_202, 910_203] {
            platform::windows::remember_account_launch_profile(id, LaunchClientProfile::BottingBot);
        }
        // One account deleted, then two at once (bulk delete); 910_203 stays.
        platform::windows::forget_account_launch_profiles(&[910_201]);
        platform::windows::forget_account_launch_profiles(&[910_202, 910_999]);
        platform::windows::simulate_app_restart_for_launch_profiles();
        assert_eq!(platform::windows::account_launch_profile(910_201), None, "single delete left its profile in the file");
        assert_eq!(platform::windows::account_launch_profile(910_202), None, "bulk delete left its profile in the file");
        assert_eq!(
            platform::windows::account_launch_profile(910_203),
            Some(LaunchClientProfile::BottingBot),
            "another account's profile must stay"
        );
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn a_failed_cpu_cap_shows_in_the_launch_log() {
        report_optimization_failure(None, 4_000_777, "Access is denied");
        let lines = log_msg::launch_log_since(None);
        assert!(
            lines
                .iter()
                .any(|l| l.level == "warn" && l.message.contains("4000777") && l.message.contains("Access is denied")),
            "no warn line in the launch log: {lines:?}"
        );
    }

    // ---- the launch log tells what the settings patch did ------------------

    #[cfg(target_os = "windows")]
    fn overrides_with_flags(tag: &str, json: &str) -> WindowsClientOverrides {
        let settings = temp_settings(tag);
        settings.set("Optimization", "NormalEnableFastFlags", "true").unwrap();
        settings.set("Optimization", "NormalFastFlagsJson", json).unwrap();
        windows_client_overrides(&settings, true, LaunchClientProfile::Normal, None)
    }

    #[cfg(target_os = "windows")]
    fn log_of(user_id: i64) -> Vec<(String, String)> {
        log_msg::launch_log_since(None)
            .into_iter()
            .filter(|l| l.user_id == Some(user_id))
            .map(|l| (l.level, l.message))
            .collect()
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn the_launch_log_lists_ignored_fast_flags() {
        let overrides = overrides_with_flags(
            "ignored-flags",
            r#"{"FFlagDebugSkyGray":"True","DFIntTaskSchedulerTargetFps":30}"#,
        );
        assert_eq!(overrides.fast_flags.as_ref().map(|f| f.len()), Some(1));
        let notes = client_settings_notes(&overrides, &platform::windows::AppliedClientSettings::default());
        record_client_settings_notes(Some(930_001), &notes);
        let log = log_of(930_001);
        assert!(
            log.iter().any(|(level, msg)| level == "warn"
                && msg.contains("DFIntTaskSchedulerTargetFps")
                && msg.contains("not on its allowed list")),
            "the ignored flag is not named in the launch log: {log:?}"
        );
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn a_broken_entry_is_listed_in_the_launch_log_and_the_rest_still_applies() {
        let overrides = overrides_with_flags(
            "broken-entry",
            r#"{"FFlagDebugSkyGray":"True","FIntDebugForceMSAASamples": tru,"DFFlagDisableDPIScale":"True"}"#,
        );
        assert_eq!(overrides.fast_flags.as_ref().map(|f| f.len()), Some(2), "the two good flags apply");
        let notes = client_settings_notes(&overrides, &platform::windows::AppliedClientSettings::default());
        record_client_settings_notes(Some(930_005), &notes);
        let log = log_of(930_005);
        assert!(
            log.iter().any(|(level, msg)| level == "warn"
                && msg.contains("FIntDebugForceMSAASamples")
                && msg.contains("not a string, number or true/false")),
            "the broken entry is not named in the launch log: {log:?}"
        );
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn the_launch_log_names_the_client_settings_file_written() {
        let overrides = overrides_with_flags(
            "file-written",
            r#"{"FFlagDebugSkyGray":"True","DFFlagDisableDPIScale":"True"}"#,
        );
        let applied = platform::windows::AppliedClientSettings {
            json_written: Some(std::path::PathBuf::from("C:/Roblox/ClientSettings/ClientAppSettings.json")),
            ..Default::default()
        };
        let notes = client_settings_notes(&overrides, &applied);
        record_client_settings_notes(Some(930_002), &notes);
        let log = log_of(930_002);
        assert!(
            log.iter().any(|(level, msg)| level == "info"
                && msg.contains("ClientAppSettings.json")
                && msg.contains("2 FastFlags applied")),
            "the written file is not in the launch log: {log:?}"
        );
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn a_missing_global_basic_settings_is_reported_not_silent() {
        let overrides = WindowsClientOverrides { graphics: Some(GraphicsQuality::Level(3)), ..Default::default() };
        for status in [platform::windows::XmlStatus::Missing, platform::windows::XmlStatus::NoSection] {
            let applied = platform::windows::AppliedClientSettings { xml: status, ..Default::default() };
            let notes = client_settings_notes(&overrides, &applied);
            assert!(notes.contains(&ClientSettingsNote::GraphicsFileMissing), "{status:?}: {notes:?}");
        }
        let notes = client_settings_notes(
            &overrides,
            &platform::windows::AppliedClientSettings { xml: platform::windows::XmlStatus::Written, ..Default::default() },
        );
        assert!(notes.contains(&ClientSettingsNote::GraphicsWritten(3)), "{notes:?}");
        assert!(!notes.contains(&ClientSettingsNote::GraphicsFileMissing));
        record_client_settings_notes(Some(930_003), &[ClientSettingsNote::GraphicsFileMissing]);
        assert!(log_of(930_003).iter().any(|(level, msg)| level == "warn"
            && msg.contains("GlobalBasicSettings_13.xml not found; Roblox creates it after the first close")));
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn the_web_server_launch_reports_a_settings_error() {
        let window = ResolvedClientWindow {
            settings_error: Some("denied by the disk".into()),
            notes: vec![ClientSettingsNote::RobloxPlayerFallback],
            ..Default::default()
        };
        report_web_launch_settings(930_004, &window);
        let log = log_of(930_004);
        assert!(log.iter().any(|(level, msg)| level == "warn" && msg.contains("denied by the disk")), "{log:?}");
        assert!(log.iter().any(|(level, msg)| level == "warn" && msg.contains("its own handler")), "{log:?}");
    }

    // ---- botting status payload --------------------------------------------

    #[cfg(target_os = "windows")]
    fn test_session(stopped: bool) -> BottingSession {
        let mut players = HashSet::new();
        players.insert(20);
        let cfg = BottingConfig {
            user_ids: vec![30, 10, 20],
            place_id: 606849621,
            job_id: "job-1".to_string(),
            launch_data: "data".to_string(),
            player_user_ids: players,
            interval_minutes: 19,
            interval_max_minutes: 0,
            launch_delay_seconds: 20,
            launch_delay_max_seconds: 0,
            retry_max: 6,
            retry_base_seconds: 8,
            player_grace_minutes: 15,
            adopt_running: false,
        };
        let mut runtime = HashMap::new();
        for uid in [30_i64, 10, 20] {
            runtime.insert(
                uid,
                BottingAccountRuntime {
                    user_id: uid,
                    is_player: uid == 20,
                    disconnected: false,
                    manual_restart_pending: false,
                    manual_restart_keep_schedule: false,
                    manual_restart_saved_next_restart_at_ms: None,
                    phase: "queued",
                    retry_count: 0,
                    next_restart_at_ms: None,
                    player_grace_until_ms: None,
                    last_error: None,
                },
            );
        }
        BottingSession {
            id: 7,
            stop_flag: Arc::new(AtomicBool::new(stopped)),
            stopped_notify: Arc::new(tokio::sync::Notify::new()),
            started_at_ms: 1_700_000_000_000,
            config: Arc::new(Mutex::new(cfg)),
            accounts: Arc::new(Mutex::new(runtime)),
        }
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn botting_status_from_session_sorts_accounts_and_player_ids() {
        let payload = botting_status_from_session(&test_session(false));

        assert!(payload.active);
        assert_eq!(payload.started_at_ms, Some(1_700_000_000_000));
        assert_eq!(payload.place_id, 606849621);
        assert_eq!(payload.job_id, "job-1");
        assert_eq!(payload.launch_data, "data");
        assert_eq!(payload.interval_minutes, 19);
        assert_eq!(payload.launch_delay_seconds, 20);
        assert_eq!(payload.player_grace_minutes, 15);
        assert_eq!(payload.player_user_ids, vec![20]);
        // user_ids keeps the configured order; accounts are sorted for the UI.
        assert_eq!(payload.user_ids, vec![30, 10, 20]);
        let ids: Vec<i64> = payload.accounts.iter().map(|a| a.user_id).collect();
        assert_eq!(ids, vec![10, 20, 30]);
        assert!(payload.accounts.iter().any(|a| a.user_id == 20 && a.is_player));
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn botting_status_from_session_reports_a_stopping_session_as_inactive() {
        let payload = botting_status_from_session(&test_session(true));
        assert!(!payload.active);
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn botting_status_payload_serializes_with_camel_case_keys() {
        let payload = botting_status_from_session(&test_session(false));
        let json = serde_json::to_value(&payload).unwrap();
        assert_eq!(json["startedAtMs"], 1_700_000_000_000_i64);
        assert_eq!(json["intervalMinutes"], 19);
        assert_eq!(json["launchDelaySeconds"], 20);
        assert_eq!(json["playerGraceMinutes"], 15);
        assert_eq!(json["playerUserIds"], serde_json::json!([20]));
        assert_eq!(json["accounts"][0]["userId"], 10);
        assert_eq!(json["accounts"][0]["retryCount"], 0);
    }

    #[test]
    fn botting_status_payload_default_is_an_inactive_session() {
        let payload = BottingStatusPayload::default();
        assert!(!payload.active);
        assert_eq!(payload.started_at_ms, None);
        assert!(payload.accounts.is_empty());
        assert!(payload.user_ids.is_empty());
    }
}

#[cfg(test)]
mod client_window_plan_tests {
    use super::*;

    fn inputs() -> ClientWindowInputs {
        ClientWindowInputs::default()
    }

    /// O bug de 03/10/2026: a alt abria com o tamanho da conta principal porque
    /// o XML é compartilhado e o cliente da principal o reescrevia antes de a
    /// alt ler. O tamanho resolvido para ESTA conta passa a ser imposto na
    /// janela dela, pelo PID.
    #[test]
    fn the_size_resolved_for_this_account_is_enforced_on_its_window() {
        let plan = client_window_plan(ClientWindowInputs {
            window_size: Some((520, 420)),
            ..inputs()
        });
        assert_eq!(plan.size, Some((520, 420)));
        assert!(!plan.is_noop());
    }

    #[test]
    fn the_enforced_size_has_the_same_floor_the_xml_gets() {
        let plan = client_window_plan(ClientWindowInputs {
            window_size: Some((100, 50)),
            ..inputs()
        });
        assert_eq!(plan.size, Some((320, 240)));
    }

    #[test]
    fn without_a_size_nothing_is_enforced() {
        let plan = client_window_plan(inputs());
        assert_eq!(plan.size, None);
        assert!(plan.is_noop());
    }

    #[test]
    fn a_fullscreen_launch_is_left_alone() {
        let plan = client_window_plan(ClientWindowInputs {
            fullscreen: Some(true),
            window_size: Some((1920, 1080)),
            saved_rect: Some((0, 0, 800, 600)),
            ..inputs()
        });
        assert!(plan.is_noop(), "{plan:?}");
    }

    #[test]
    fn an_explicitly_windowed_launch_still_gets_its_size() {
        let plan = client_window_plan(ClientWindowInputs {
            fullscreen: Some(false),
            window_size: Some((800, 600)),
            ..inputs()
        });
        assert_eq!(plan.size, Some((800, 600)));
    }

    /// Começar minimizado é pedido do usuário: mexer na janela a traria de
    /// volta, ou brigaria com o `minimize_new_roblox_windows`.
    #[test]
    fn a_start_minimized_launch_is_left_alone() {
        let plan = client_window_plan(ClientWindowInputs {
            window_size: Some((520, 420)),
            start_minimized: true,
            saved_rect: Some((10, 10, 520, 420)),
            ..inputs()
        });
        assert!(plan.is_noop(), "{plan:?}");
    }

    #[test]
    fn the_saved_window_rectangle_is_carried_into_the_plan() {
        let plan = client_window_plan(ClientWindowInputs {
            saved_rect: Some((-1910, 20, 800, 600)),
            ..inputs()
        });
        assert_eq!(plan.saved_rect, Some((-1910, 20, 800, 600)));
        assert!(!plan.is_noop());
    }

    // ── grade automática ────────────────────────────────────────────────────

    #[test]
    fn an_account_without_its_own_size_goes_into_the_grid() {
        let plan = client_window_plan(ClientWindowInputs {
            window_size: Some((520, 420)),
            auto_arrange_grid: true,
            ..inputs()
        });
        assert!(plan.grid);
        assert_eq!(plan.size, Some((520, 420)));
    }

    /// Sem tamanho global, a janela entra na grade com o tamanho que abriu.
    #[test]
    fn the_grid_alone_is_a_plan() {
        let plan = client_window_plan(ClientWindowInputs {
            auto_arrange_grid: true,
            ..inputs()
        });
        assert!(plan.grid);
        assert_eq!(plan.size, None);
        assert!(!plan.is_noop());
    }

    /// Relato do Discord (25/10/2026), reproduzido: sem tamanho configurado, o
    /// Roblox abre como foi fechado — quem joga maximizado pelo site tem
    /// `StartMaximized=true` — e a grade desistia da janela maximizada (as
    /// quatro ficavam uma por cima da outra no monitor principal).
    #[test]
    fn the_grid_takes_the_window_out_of_maximized() {
        let plan = client_window_plan(ClientWindowInputs {
            auto_arrange_grid: true,
            ..inputs()
        });
        assert!(plan.leave_maximized);
        // Sem grade e sem tamanho, maximizado é escolha do jogador.
        let plan = client_window_plan(inputs());
        assert!(!plan.leave_maximized);
    }

    /// "Janela maximizada" (14/11/2026): fora da grade, sem tamanho, sem posição
    /// salva a impor e sem sair de maximizada — a conferência maximiza a janela
    /// se ela nascer normal (ou em tela cheia herdada, que sai antes).
    #[test]
    fn a_maximized_account_is_maximized_after_launch_and_kept_out_of_the_grid() {
        let plan = client_window_plan(ClientWindowInputs {
            fullscreen: Some(false),
            maximized: true,
            keeps_own_window: true,
            auto_arrange_grid: true,
            saved_rect: Some((40, 40, 536, 459)),
            ..inputs()
        });
        assert!(plan.maximize);
        assert!(!plan.grid);
        assert!(!plan.leave_maximized);
        assert!(plan.leave_fullscreen);
        assert_eq!(plan.size, None);
        assert_eq!(plan.saved_rect, None);
        assert!(!plan.is_noop());
    }

    /// Começar minimizada vence: a janela não é tocada.
    #[test]
    fn a_maximized_account_that_starts_minimized_is_left_alone() {
        let plan = client_window_plan(ClientWindowInputs {
            maximized: true,
            start_minimized: true,
            ..inputs()
        });
        assert!(plan.is_noop(), "{plan:?}");
    }

    /// A conta principal com tamanho próprio fica fora da grade: mantém o
    /// tamanho e a posição dela.
    #[test]
    fn an_account_with_its_own_window_size_stays_out_of_the_grid() {
        let plan = client_window_plan(ClientWindowInputs {
            window_size: Some((1000, 1000)),
            keeps_own_window: true,
            auto_arrange_grid: true,
            saved_rect: Some((40, 40, 1016, 1039)),
            ..inputs()
        });
        assert!(!plan.grid);
        assert_eq!(plan.size, Some((1000, 1000)));
        assert_eq!(plan.saved_rect, Some((40, 40, 1016, 1039)));
    }

    #[test]
    fn the_grid_switched_off_places_nothing() {
        let plan = client_window_plan(ClientWindowInputs {
            window_size: Some((520, 420)),
            auto_arrange_grid: false,
            ..inputs()
        });
        assert!(!plan.grid);
    }

    #[test]
    fn the_grid_wins_over_the_saved_window_position() {
        let plan = client_window_plan(ClientWindowInputs {
            auto_arrange_grid: true,
            saved_rect: Some((40, 40, 536, 459)),
            ..inputs()
        });
        assert!(plan.grid);
        assert_eq!(plan.saved_rect, None);
    }

    #[test]
    fn a_start_minimized_account_is_not_pulled_into_the_grid() {
        let plan = client_window_plan(ClientWindowInputs {
            auto_arrange_grid: true,
            start_minimized: true,
            ..inputs()
        });
        assert!(plan.is_noop(), "{plan:?}");
    }

    #[test]
    fn a_fullscreen_account_is_not_pulled_into_the_grid() {
        let plan = client_window_plan(ClientWindowInputs {
            auto_arrange_grid: true,
            fullscreen: Some(true),
            ..inputs()
        });
        assert!(plan.is_noop(), "{plan:?}");
    }

    // ── tela cheia herdada de outra conta ───────────────────────────────────
    //
    // O bug de 03/10/2026: a principal com a exceção "Tela: cheia" e as alts
    // sem exceção. O cliente da principal regrava `Fullscreen=true` no XML
    // compartilhado, a alt nasce em tela cheia, e a conferência pelo PID
    // pulava janela em tela cheia — a alt ficava assim.

    /// O cenário do dono: perfil global 520x420. Com tamanho no plano, a conta
    /// é "em janela" por definição — tela cheia na janela dela veio de outra.
    #[test]
    fn an_alt_with_the_global_size_leaves_a_fullscreen_it_inherited() {
        let plan = client_window_plan(ClientWindowInputs {
            window_size: Some((520, 420)),
            auto_arrange_grid: true,
            ..inputs()
        });
        assert!(plan.leave_fullscreen, "{plan:?}");
        assert!(plan.grid);
    }

    /// Sem tamanho global: o registro das exceções devolveu `Fullscreen=false`
    /// (o valor do jogador) e o launch passa isso adiante como "em janela".
    #[test]
    fn an_alt_resolved_as_windowed_leaves_fullscreen_even_without_a_size() {
        let plan = client_window_plan(ClientWindowInputs {
            fullscreen: Some(false),
            ..inputs()
        });
        assert!(plan.leave_fullscreen, "{plan:?}");
        assert!(!plan.is_noop());
    }

    /// Nada resolvido para a janela: a tela cheia é a preferência do próprio
    /// jogador no Roblox, e o app não mexe nela.
    #[test]
    fn an_alt_with_nothing_resolved_keeps_the_players_own_fullscreen() {
        let plan = client_window_plan(ClientWindowInputs {
            auto_arrange_grid: true,
            ..inputs()
        });
        assert!(!plan.leave_fullscreen, "{plan:?}");
    }

    /// A conta principal com a exceção continua em tela cheia e fora da grade.
    #[test]
    fn the_fullscreen_main_account_still_opens_fullscreen_out_of_the_grid() {
        let plan = client_window_plan(ClientWindowInputs {
            fullscreen: Some(true),
            keeps_own_window: true,
            auto_arrange_grid: true,
            ..inputs()
        });
        assert!(plan.is_noop(), "{plan:?}");
        assert!(!plan.leave_fullscreen);
    }

    #[test]
    fn a_start_minimized_alt_never_leaves_fullscreen() {
        let plan = client_window_plan(ClientWindowInputs {
            window_size: Some((520, 420)),
            start_minimized: true,
            ..inputs()
        });
        assert!(!plan.leave_fullscreen, "{plan:?}");
    }

    // ── quem fica fora da grade ─────────────────────────────────────────────
    // Janela própria vem da exceção da conta (grátis desde 05/12/2026).

    fn campos(pares: &[(&str, &str)]) -> HashMap<String, String> {
        pares.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    }

    #[test]
    fn an_account_window_size_exception_keeps_its_own_window() {
        crate::license::set_test_pro(Some(true));
        assert!(account_keeps_own_window(&campos(&[
            ("ClientOverridesEnabled", "true"),
            ("ClientOverrideWindowWidth", "1000"),
            ("ClientOverrideWindowHeight", "1000"),
        ])));
    }

    #[test]
    fn an_account_fullscreen_exception_keeps_its_own_window() {
        crate::license::set_test_pro(Some(true));
        assert!(account_keeps_own_window(&campos(&[
            ("ClientOverridesEnabled", "true"),
            ("ClientOverrideFullscreen", "true"),
        ])));
    }

    #[test]
    fn an_exception_that_does_not_touch_the_window_joins_the_grid() {
        crate::license::set_test_pro(Some(true));
        assert!(!account_keeps_own_window(&campos(&[
            ("ClientOverridesEnabled", "true"),
            ("ClientOverrideMaxFPS", "240"),
        ])));
        // Exceção desligada não vale, nem para a janela.
        assert!(!account_keeps_own_window(&campos(&[
            ("ClientOverridesEnabled", "false"),
            ("ClientOverrideWindowWidth", "1000"),
            ("ClientOverrideWindowHeight", "1000"),
        ])));
        assert!(!account_keeps_own_window(&HashMap::new()));
    }

    #[test]
    fn only_the_pids_of_accounts_with_their_own_window_are_excluded() {
        crate::license::set_test_pro(Some(true));
        let mut fields = HashMap::new();
        fields.insert(
            1_i64,
            campos(&[
                ("ClientOverridesEnabled", "true"),
                ("ClientOverrideWindowWidth", "1000"),
                ("ClientOverrideWindowHeight", "1000"),
            ]),
        );
        fields.insert(2_i64, campos(&[]));
        // A conta 3 está rastreada mas não existe mais na lista: entra na grade.
        let tracked = [(1_i64, 100_u32), (2, 200), (3, 300)];

        let excluded = pids_keeping_own_window(&tracked, &fields);
        assert_eq!(excluded, [100_u32].into_iter().collect());
    }

    // ── configuração da grade ───────────────────────────────────────────────

    fn temp_settings(tag: &str) -> SettingsStore {
        let nanos = std::time::UNIX_EPOCH.elapsed().unwrap_or_default().as_nanos();
        SettingsStore::new(std::env::temp_dir().join(format!("ram-cwplan-{tag}-{nanos}.ini")))
    }

    #[test]
    fn the_automatic_grid_is_on_by_default() {
        let settings = temp_settings("grid-default");
        assert!(auto_arrange_grid_enabled(&settings));
        // Chave apagada do INI: continua o padrão.
        settings.set("General", "AutoArrangeGrid", "").unwrap();
        assert!(auto_arrange_grid_enabled(&settings));
    }

    #[test]
    fn the_automatic_grid_turns_off_only_with_false() {
        let settings = temp_settings("grid-off");
        settings.set("General", "AutoArrangeGrid", "false").unwrap();
        assert!(!auto_arrange_grid_enabled(&settings));
    }

    /// Ideia 22: célula menor que o mínimo e sem moldura, as duas opcionais.
    #[cfg(target_os = "windows")]
    #[test]
    fn small_and_borderless_grid_windows_are_off_by_default() {
        let settings = temp_settings("grid-style");
        assert_eq!(grid_window_style(&settings), platform::windows::GridWindowStyle::default());
        settings.set("General", "GridAllowSmallWindows", "true").unwrap();
        settings.set("General", "GridBorderless", "true").unwrap();
        assert_eq!(
            grid_window_style(&settings),
            platform::windows::GridWindowStyle {
                allow_small: true,
                borderless: true,
                auto_fit: false,
                align: platform::windows::GridAlign::Start,
                cover_taskbar: false,
                keep_landscape: false,
            }
        );
        // Cobrir a barra de tarefas (lote RAM+, onda 2): desligado até ligar.
        settings.set("General", "GridCoverTaskbar", "true").unwrap();
        assert!(grid_window_style(&settings).cover_taskbar);
        // Manter deitadas (item 7 da referência): desligado até ligar.
        assert!(!grid_window_style(&settings).keep_landscape);
        settings.set("General", "GridKeepLandscape", "true").unwrap();
        assert!(grid_window_style(&settings).keep_landscape);
    }

    /// Pedido do dono (14/11/2026): a grade começa no canto de cima à esquerda
    /// por padrão; `center` é a grade centralizada de antes.
    #[cfg(target_os = "windows")]
    #[test]
    fn grid_starts_at_the_top_left_unless_centered_is_chosen() {
        use platform::windows::GridAlign;
        let settings = temp_settings("grid-align");
        assert_eq!(settings.get_string("General", "GridAlign"), "start");
        assert_eq!(grid_window_style(&settings).align, GridAlign::Start);
        settings.set("General", "GridAlign", "center").unwrap();
        assert_eq!(grid_window_style(&settings).align, GridAlign::Center);
        settings.set("General", "GridAlign", "garbage").unwrap();
        assert_eq!(grid_window_style(&settings).align, GridAlign::Start);
    }

    /// "Best size for each monitor" é grátis nas duas edições (03/12/2026): a
    /// grade lê o `GridAutoFit` gravado e nunca pergunta pela licença, valendo
    /// ou não, e o resto da grade continua.
    #[cfg(target_os = "windows")]
    #[test]
    fn the_best_size_for_each_monitor_is_free_and_ignores_the_license() {
        let settings = temp_settings("grid-auto-fit-free");
        settings.set("General", "GridAutoFit", "true").unwrap();
        settings.set("General", "GridBorderless", "true").unwrap();
        for forced in [Some(true), Some(false), None] {
            crate::license::set_test_pro(forced);
            let style = grid_window_style(&settings);
            assert!(style.auto_fit, "licence state {forced:?}");
            assert!(style.small_cells());
            assert!(style.borderless);
        }
        settings.set("General", "GridAutoFit", "false").unwrap();
        crate::license::set_test_pro(Some(true));
        assert!(!grid_window_style(&settings).auto_fit);
        crate::license::set_test_pro(None);
    }

    /// Pelo fonte: a leitura do `GridAutoFit` não tem `cfg` de edição nem
    /// chamada à licença.
    #[test]
    fn the_grid_reads_the_best_size_option_without_asking_the_license() {
        let source = include_str!("launch_shared.rs").replace("\r\n", "\n");
        let body = &source[source.find("pub(crate) fn grid_window_style(").unwrap()..];
        let body = &body[..body.find("\n}\n").unwrap()];
        assert!(body.contains("auto_fit: settings.get_bool(\"General\", \"GridAutoFit\"),"));
        assert!(!body.contains("cfg(feature"));
        assert!(!body.contains("license"));
    }

    #[test]
    fn the_grid_layout_reads_the_monitors_and_the_gap_of_the_windows_tab() {
        let settings = temp_settings("grid-layout");
        settings.set("General", "GridMonitors", "2, 3,x,0").unwrap();
        settings.set("General", "GridGap", "12").unwrap();
        assert_eq!(grid_layout_settings(&settings), (vec![2, 3], 12));
    }

    #[test]
    fn the_grid_layout_defaults_to_every_monitor_and_a_20px_gap() {
        let settings = temp_settings("grid-layout-default");
        assert_eq!(grid_layout_settings(&settings), (vec![], 20));
        settings.set("General", "GridGap", "9999").unwrap();
        assert_eq!(grid_layout_settings(&settings).1, 200);
        settings.set("General", "GridGap", "-5").unwrap();
        assert_eq!(grid_layout_settings(&settings).1, 0);
    }

    #[test]
    fn the_global_window_size_follows_the_profile() {
        let settings = temp_settings("global-size");
        assert_eq!(global_window_size(&settings, LaunchClientProfile::Normal), None);

        settings.set("General", "OverrideClientWindowSize", "true").unwrap();
        settings.set("General", "ClientWindowWidth", "520").unwrap();
        settings.set("General", "ClientWindowHeight", "420").unwrap();
        assert_eq!(
            global_window_size(&settings, LaunchClientProfile::Normal),
            Some((520, 420))
        );
        assert_eq!(global_window_size(&settings, LaunchClientProfile::BottingBot), None);
    }
}

/// A ordem dentro dos três caminhos de launch do Windows. Não dá para rodar o
/// launch num teste (precisa de Roblox, de rede e de conta), então o teste lê o
/// próprio código: o patch do XML compartilhado tem de ser o último passo
/// antes do spawn — depois do fechamento gracioso e das idas à rede, que são
/// justamente o intervalo em que um cliente já aberto reescrevia o arquivo — e
/// a janela tem de ser conferida pelo PID depois que ele aparece.
#[cfg(test)]
mod client_window_order_tests {
    /// Só o código de produção, sem os módulos de teste do fim do arquivo.
    fn producao(tudo: &'static str) -> &'static str {
        let fim = tudo.find("\n#[cfg(test)]").unwrap_or(tudo.len());
        &tudo[..fim]
    }

    /// Da assinatura até a `}` de coluna zero que fecha a função (`\n` ou
    /// `\r\n`: a CI faz checkout com CRLF).
    fn corpo(fonte: &'static str, assinatura: &str) -> &'static str {
        let inicio = fonte
            .find(assinatura)
            .unwrap_or_else(|| panic!("não achei `{assinatura}`"));
        let resto = &fonte[inicio..];
        let fim = resto
            .match_indices("\n}")
            .map(|(i, _)| i)
            .find(|&i| matches!(resto.as_bytes().get(i + 2), Some(b'\n' | b'\r')))
            .unwrap_or(resto.len());
        &resto[..fim]
    }

    fn pos(corpo: &str, trecho: &str, onde: &str) -> usize {
        corpo
            .find(trecho)
            .unwrap_or_else(|| panic!("`{trecho}` não aparece em {onde}"))
    }

    fn caminhos() -> [(&'static str, &'static str); 3] {
        let launch = producao(include_str!("launch.rs"));
        let botting = producao(include_str!("botting.rs"));
        [
            ("launch_roblox_windows", corpo(launch, "async fn launch_roblox_windows(")),
            // O laço da fila, que lança as contas do lote e as que entram no fim dele.
            ("run_launch_queue_windows", corpo(launch, "async fn run_launch_queue_windows(")),
            ("launch_account_for_cycle", corpo(botting, "async fn launch_account_for_cycle(")),
        ]
    }

}

#[cfg(test)]
mod launch_anyway_tests {
    use super::*;

    /// A pergunta pendente é global: um teste por vez.
    static SERIAL: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

    // "Abrir mesmo assim?" (23/10/2026): o launch espera a resposta da tela.

    #[tokio::test]
    async fn a_yes_from_the_screen_lets_the_launch_go_on() {
        let _serial = SERIAL.lock().await;
        let rx = register_launch_anyway_question();
        assert!(answer_launch_anyway(true));
        assert!(wait_launch_anyway_answer(rx, std::time::Duration::from_secs(1)).await);
    }

    #[tokio::test]
    async fn no_or_no_answer_keeps_the_old_safe_path() {
        let _serial = SERIAL.lock().await;
        let rx = register_launch_anyway_question();
        assert!(answer_launch_anyway(false));
        assert!(!wait_launch_anyway_answer(rx, std::time::Duration::from_secs(1)).await);

        let rx = register_launch_anyway_question();
        assert!(!wait_launch_anyway_answer(rx, std::time::Duration::from_millis(50)).await);
        // A pergunta que expirou não aceita resposta atrasada.
        assert!(!answer_launch_anyway(true));
    }

    #[tokio::test]
    async fn a_new_question_answers_no_to_the_old_one() {
        let _serial = SERIAL.lock().await;
        let old = register_launch_anyway_question();
        let new = register_launch_anyway_question();
        assert!(!wait_launch_anyway_answer(old, std::time::Duration::from_secs(1)).await);
        assert!(answer_launch_anyway(true));
        assert!(wait_launch_anyway_answer(new, std::time::Duration::from_secs(1)).await);
    }

    #[tokio::test]
    async fn a_refused_phone_yes_hands_the_question_to_the_pc_instead_of_cancelling() {
        let _serial = SERIAL.lock().await;
        let mut rx = register_launch_anyway_question_for(QuestionOwner::Remote(31), "admin");
        let (id, _) = pending_remote_anyway(31).unwrap();
        let (kind, _) = hand_question_to_pc(31, id).expect("the question moves to the PC");
        assert_eq!(kind, "admin");
        // Segue aberta (nao foi cancelada) e o celular nao a alcanca mais.
        assert!(rx.try_recv().is_err());
        assert_eq!(pending_remote_anyway(31), None);
        assert!(!answer_remote_anyway(31, id, true));
        // Quem decide e o dono, na tela do PC.
        assert!(answer_launch_anyway(true));
        assert!(wait_launch_anyway_answer(rx, std::time::Duration::from_secs(1)).await);
    }

    #[tokio::test]
    async fn a_handed_over_question_never_replaces_one_the_pc_already_shows() {
        let _serial = SERIAL.lock().await;
        let pc = register_launch_anyway_question();
        let _phone = register_launch_anyway_question_for(QuestionOwner::Remote(32), "admin");
        let (id, _) = pending_remote_anyway(32).unwrap();
        assert!(hand_question_to_pc(32, id).is_none());
        assert!(answer_launch_anyway(true));
        assert!(wait_launch_anyway_answer(pc, std::time::Duration::from_secs(1)).await);
    }

    // Auditoria 09/12/2026, A1: cada pergunta tem dono.

    #[tokio::test]
    async fn the_phone_cannot_answer_a_launch_anyway_raised_by_the_pc() {
        let _serial = SERIAL.lock().await;
        let rx = register_launch_anyway_question();
        // O celular tenta pelo lote dele, com qualquer número: nada chega à pergunta do PC.
        for id in 0..5 {
            assert!(!answer_remote_anyway(7, id, true));
        }
        assert!(!answer_launch_anyway_for(QuestionOwner::Remote(7), true));
        assert_eq!(pending_remote_anyway(7), None);
        // A pergunta do PC segue de pé e só a tela dele a responde.
        assert!(answer_launch_anyway(true));
        assert!(wait_launch_anyway_answer(rx, std::time::Duration::from_secs(1)).await);
    }

    #[tokio::test]
    async fn a_phone_launch_never_cancels_the_pc_question() {
        let _serial = SERIAL.lock().await;
        let pc = register_launch_anyway_question();
        let phone = register_launch_anyway_question_for(QuestionOwner::Remote(9), "admin");
        let other_phone = register_launch_anyway_question_for(QuestionOwner::Remote(10), "admin");
        assert!(pending_remote_anyway(9).is_some() && pending_remote_anyway(10).is_some());
        // A do PC ainda espera a pessoa (um "não" automático seria cancelar).
        assert!(answer_launch_anyway(true));
        assert!(wait_launch_anyway_answer(pc, std::time::Duration::from_secs(1)).await);
        // Um celular novo no mesmo lote só substitui a do mesmo dono.
        let again = register_launch_anyway_question_for(QuestionOwner::Remote(9), "admin");
        assert!(!wait_launch_anyway_answer(phone, std::time::Duration::from_secs(1)).await);
        // Outro celular não é cancelado por ele.
        assert!(pending_remote_anyway(10).is_some());
        drop(other_phone);
        let (id, _) = pending_remote_anyway(9).unwrap();
        assert!(answer_remote_anyway(9, id, true));
        assert!(wait_launch_anyway_answer(again, std::time::Duration::from_secs(1)).await);
    }

    #[tokio::test]
    async fn the_phone_answers_only_the_question_number_it_was_shown() {
        let _serial = SERIAL.lock().await;
        let first = register_launch_anyway_question_for(QuestionOwner::Remote(3), "admin");
        let (old_id, _) = pending_remote_anyway(3).unwrap();
        let second = register_launch_anyway_question_for(QuestionOwner::Remote(3), "program");
        assert!(!wait_launch_anyway_answer(first, std::time::Duration::from_secs(1)).await);
        // Resposta atrasada à pergunta velha não vale para a nova.
        assert!(!answer_remote_anyway(3, old_id, true));
        let (new_id, kind) = pending_remote_anyway(3).unwrap();
        assert_eq!(kind, "program");
        assert!(answer_remote_anyway(3, new_id, false));
        assert!(!wait_launch_anyway_answer(second, std::time::Duration::from_secs(1)).await);
        assert_eq!(pending_remote_anyway(3), None, "answered: no question left");
    }

    #[test]
    fn the_phone_question_waits_60_seconds_and_the_pc_one_120() {
        assert_eq!(QuestionOwner::Remote(1).wait(), std::time::Duration::from_secs(60));
        assert_eq!(QuestionOwner::Pc.wait(), LAUNCH_ANYWAY_WAIT);
        assert_eq!(QuestionOwner::of_request(true, 5), QuestionOwner::Remote(5));
        assert_eq!(QuestionOwner::of_request(false, 5), QuestionOwner::Pc);
    }

    #[tokio::test]
    async fn the_phone_question_with_no_answer_expires_as_a_no() {
        let _serial = SERIAL.lock().await;
        let rx = register_launch_anyway_question_for(QuestionOwner::Remote(4), "admin");
        assert!(!wait_launch_anyway_answer(rx, std::time::Duration::from_millis(50)).await);
        assert_eq!(pending_remote_anyway(4), None, "an expired question is not offered to the phone");
    }

    #[test]
    fn a_launch_from_the_phone_never_raises_a_question_on_the_pc_screen() {
        let src = include_str!("launch.rs");
        let production = src;
        // O aviso "ligar o Multi Roblox?" e o "outra versão aberta?" não são feitos pelo celular.
        assert!(production.contains("if remote_launch_batch().is_none() {"));
        assert!(production.contains("request.remote || !ask_version_conflict("));
    }
}

#[cfg(test)]
mod outdated_version_choice_tests {
    use super::*;

    /// A pergunta pendente é uma só no processo: os testes que mexem nela não rodam juntos.
    #[cfg(target_os = "windows")]
    static OUTDATED_QUESTION_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn an_unknown_answer_opens_the_current_roblox() {
        assert_eq!(OutdatedVersionChoice::parse("open-old"), OutdatedVersionChoice::OpenOld);
        assert_eq!(OutdatedVersionChoice::parse("switch"), OutdatedVersionChoice::SwitchToCurrent);
        assert_eq!(OutdatedVersionChoice::parse("current"), OutdatedVersionChoice::UseCurrent);
        assert_eq!(OutdatedVersionChoice::parse(""), OutdatedVersionChoice::UseCurrent);
        assert_eq!(OutdatedVersionChoice::parse("yes"), OutdatedVersionChoice::UseCurrent);
        assert_eq!(OutdatedVersionChoice::parse("keep"), OutdatedVersionChoice::Keep);
    }

    const MANUAL: OutdatedPrompt = OutdatedPrompt::Manual { batch: 7 };
    const AUTO_REJOIN: OutdatedPrompt = OutdatedPrompt::Unattended { can_ask: false, attempt: 1 };
    const RECONNECT: OutdatedPrompt = OutdatedPrompt::Unattended { can_ask: true, attempt: 1 };
    const OLD: Option<RememberedAnswer> = Some(RememberedAnswer::Old);
    const CURRENT: Option<RememberedAnswer> = Some(RememberedAnswer::Current);

    /// Cliente PRO (01/12/2026): a ferramenta só roda numa versão velha. "Keep" abre sem perguntar em todo
    /// caminho, inclusive no manual.
    #[test]
    fn a_kept_version_opens_everywhere_without_asking() {
        for prompt in [MANUAL, AUTO_REJOIN, RECONNECT, OutdatedPrompt::Unattended { can_ask: true, attempt: 9 }] {
            for last in [None, OLD, CURRENT] {
                assert_eq!(decide_outdated(true, prompt, last, None), OutdatedDecision::OpenKept);
            }
        }
    }

    /// Dono, 02/12/2026: a abertura manual mostra o aviso de novo toda vez, mesmo depois de um "anyway" (só o "Keep"
    /// não pergunta). A resposta anterior da conta não conta para ela.
    #[test]
    fn a_manual_launch_asks_again_even_after_open_anyway() {
        for last in [None, OLD, CURRENT] {
            assert_eq!(decide_outdated(false, MANUAL, last, None), OutdatedDecision::Ask);
        }
    }

    /// Um clique em várias contas é uma abertura manual: a pergunta sai uma vez por versão e a resposta vale para as
    /// outras contas do mesmo clique.
    #[test]
    fn one_click_on_several_accounts_asks_once_per_version() {
        assert_eq!(decide_outdated(false, MANUAL, None, OLD), OutdatedDecision::OpenConfirmed);
        assert_eq!(decide_outdated(false, MANUAL, OLD, CURRENT), OutdatedDecision::CurrentAnswered);
    }

    /// Os caminhos automáticos usam a última resposta da pessoa para aquela conta e versão, a antiga ou a atual.
    #[test]
    fn an_automatic_launch_uses_the_last_answer() {
        for prompt in [AUTO_REJOIN, RECONNECT] {
            assert_eq!(decide_outdated(false, prompt, OLD, None), OutdatedDecision::OpenConfirmed);
            assert_eq!(decide_outdated(false, prompt, CURRENT, None), OutdatedDecision::CurrentAnswered);
        }
        // Sem resposta ainda (app reaberto): como antes — a reconexão e o preset agendado perguntam, o Auto Rejoin
        // abre a atual.
        assert_eq!(decide_outdated(false, RECONNECT, None, None), OutdatedDecision::Ask);
        assert_eq!(decide_outdated(false, AUTO_REJOIN, None, None), OutdatedDecision::UseCurrent);
    }

    /// Uma resposta nova (a da próxima abertura manual) substitui a anterior, para a conta e a versão dela; a outra
    /// conta e a outra versão não mudam.
    #[cfg(target_os = "windows")]
    #[test]
    fn a_new_answer_replaces_the_previous_one() {
        let version = "LIVE:version-replace-answer-test";
        let other_version = "LIVE:version-replace-answer-other";
        remember_answer(9_001, version, RememberedAnswer::Old);
        remember_answer(9_002, version, RememberedAnswer::Old);
        remember_answer(9_001, other_version, RememberedAnswer::Old);
        assert_eq!(last_answer(9_001, version), OLD);
        remember_answer(9_001, version, RememberedAnswer::Current);
        assert_eq!(last_answer(9_001, version), CURRENT);
        assert_eq!(last_answer(9_002, version), OLD);
        assert_eq!(last_answer(9_001, other_version), OLD);
        assert_eq!(last_answer(9_003, version), None);
        assert_eq!(decide_outdated(false, AUTO_REJOIN, last_answer(9_001, version), None), OutdatedDecision::CurrentAnswered);
    }

    /// O que vira resposta lembrada: "anyway" e "Keep" são a antiga; "atual" e "trocar" são a atual. A pergunta sem
    /// resposta (2 min) não é resposta da pessoa e não é lembrada.
    #[test]
    fn what_the_person_answered_is_what_is_remembered() {
        assert_eq!(RememberedAnswer::from_choice(OutdatedVersionChoice::OpenOld), RememberedAnswer::Old);
        assert_eq!(RememberedAnswer::from_choice(OutdatedVersionChoice::Keep), RememberedAnswer::Old);
        assert_eq!(RememberedAnswer::from_choice(OutdatedVersionChoice::UseCurrent), RememberedAnswer::Current);
        assert_eq!(RememberedAnswer::from_choice(OutdatedVersionChoice::SwitchToCurrent), RememberedAnswer::Current);
    }

    /// As respostas de um clique ficam com o clique: outro clique na mesma versão pergunta de novo.
    #[cfg(target_os = "windows")]
    #[test]
    fn the_answer_of_one_click_does_not_carry_to_the_next_click() {
        let version = "LIVE:version-batch-answer-test";
        let first = next_launch_batch();
        let second = next_launch_batch();
        assert_ne!(first, second);
        remember_batch_answer(first, version, RememberedAnswer::Old);
        assert_eq!(batch_answer(first, version), OLD);
        assert_eq!(batch_answer(second, version), None);
        assert_eq!(batch_answer(first, "LIVE:version-batch-answer-other"), None);
    }

    /// Dono, 06/12/2026 (final): depois de "Open the old version anyway", Auto Rejoin e reconexão entram exatamente
    /// na versão escolhida, em toda tentativa, até o app fechar — nunca perguntam e nunca passam para a atual (o teto
    /// de 3 tentativas de 02/12 saiu).
    #[test]
    fn open_old_anyway_holds_for_every_background_relaunch() {
        for can_ask in [false, true] {
            for attempt in [1, 3, 4, 100] {
                let prompt = OutdatedPrompt::Unattended { can_ask, attempt };
                assert_eq!(
                    decide_outdated(false, prompt, OLD, None),
                    OutdatedDecision::OpenConfirmed,
                    "can_ask {can_ask} attempt {attempt}"
                );
                assert_eq!(decide_outdated(false, prompt, CURRENT, None), OutdatedDecision::CurrentAnswered);
                assert_eq!(decide_outdated(true, prompt, OLD, None), OutdatedDecision::OpenKept);
            }
        }
    }

    /// Quem abre como: o clique (launch avulso, lote) é manual; reconexão e Auto Rejoin são automáticos (o preset
    /// agendado tem a trava dele em launch_preset_runs.rs). Nenhum caminho resolve a pasta por conta própria.
    #[test]
    fn each_path_says_whether_it_is_manual() {
        let botting = include_str!("botting.rs");
        let cycle = botting.split("async fn launch_account_for_cycle(").nth(1).expect("launch_account_for_cycle");
        assert!(cycle.contains("OutdatedPrompt::Unattended { can_ask: false, attempt: 1 }"));
        let reconnect = include_str!("reconnect.rs");
        let attempt = reconnect.split("async fn run_reconnect_attempt(").nth(1).expect("run_reconnect_attempt");
        assert!(attempt.contains("OutdatedPrompt::Unattended { can_ask: true, attempt }"));
        let launch = include_str!("launch.rs");
        let single = launch.split("async fn launch_roblox(").nth(1).expect("launch_roblox");
        assert!(single.contains("batch: next_launch_batch(),"));
        assert!(single.contains("request.outdated_prompt(),"));
        let queue = launch.split("async fn run_launch_queue_windows(").nth(1).expect("queue");
        assert!(queue.contains("request.outdated_prompt()"));
    }

    /// Duas aberturas da mesma versão velha ao mesmo tempo (a fila de uma conta e a reconexão de outra, 02/12/2026):
    /// a segunda respondia "atual" à primeira, que abria a build nova antes de a pessoa responder. As duas esperam a
    /// mesma pergunta, que vai uma vez só para a tela, e recebem a mesma resposta.
    #[cfg(target_os = "windows")]
    #[test]
    fn two_launches_of_the_same_old_version_wait_for_the_same_answer() {
        let _guard = OUTDATED_QUESTION_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let version = "LIVE:version-same-question-test";
        let (mut first, show_first) = join_outdated_question(version);
        let (mut second, show_second) = join_outdated_question(version);
        assert!(show_first);
        assert!(!show_second, "a pergunta da mesma versão já está na tela");
        assert!(first.try_recv().is_err(), "a primeira não pode receber \"atual\" da segunda");
        assert!(answer_outdated_question(OutdatedVersionChoice::OpenOld));
        assert_eq!(first.try_recv().ok(), Some(OutdatedVersionChoice::OpenOld));
        assert_eq!(second.try_recv().ok(), Some(OutdatedVersionChoice::OpenOld));
    }

    /// Quem esperava desistiu (os 2 min passaram): a próxima abertura da mesma versão pergunta de novo, em vez de
    /// esperar uma pergunta que ninguém mais responde para ela. E uma versão diferente continua tomando a tela.
    #[cfg(target_os = "windows")]
    #[test]
    fn a_question_nobody_waits_for_is_asked_again_and_another_version_takes_the_screen() {
        let _guard = OUTDATED_QUESTION_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let version = "LIVE:version-gave-up-question-test";
        let (gave_up, _) = join_outdated_question(version);
        drop(gave_up);
        let (mut again, show_again) = join_outdated_question(version);
        assert!(show_again);

        let (mut other, show_other) = join_outdated_question("LIVE:version-other-question-test");
        assert!(show_other);
        assert_eq!(
            again.try_recv(),
            Err(tokio::sync::oneshot::error::TryRecvError::Closed),
            "a pergunta tirada da tela não é resposta da pessoa"
        );
        assert!(answer_outdated_question(OutdatedVersionChoice::Keep));
        assert_eq!(other.try_recv().ok(), Some(OutdatedVersionChoice::Keep));
        assert!(!answer_outdated_question(OutdatedVersionChoice::OpenOld), "nada mais pendente");
    }

    /// Auditoria B1 (02/12/2026): a pergunta de uma versão empurrada da tela pela de outra versão mandava
    /// `UseCurrent`, igual a um clique, e isso ficava lembrado como a resposta da pessoa — daí em diante a reconexão e
    /// o Auto Rejoin daquela conta abriam a atual sem perguntar (a ferramenta não injeta). Agora quem esperava fica
    /// **sem resposta**, na hora (o canal fecha: ninguém espera os 2 min por uma pergunta que saiu da tela), e o
    /// caminho abre a atual sem lembrar nada, como no tempo esgotado.
    #[cfg(target_os = "windows")]
    #[test]
    fn a_question_pushed_off_the_screen_is_no_answer_and_never_waits() {
        let _guard = OUTDATED_QUESTION_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let (mut reconnect, _) = join_outdated_question("LIVE:version-pushed-off-a");
        let (mut same_version, joined) = join_outdated_question("LIVE:version-pushed-off-a");
        assert!(!joined);
        let (mut click, show_click) = join_outdated_question("LIVE:version-pushed-off-b");
        assert!(show_click);
        for displaced in [&mut reconnect, &mut same_version] {
            assert_eq!(displaced.try_recv(), Err(tokio::sync::oneshot::error::TryRecvError::Closed));
        }
        assert!(answer_outdated_question(OutdatedVersionChoice::OpenOld));
        assert_eq!(click.try_recv().ok(), Some(OutdatedVersionChoice::OpenOld));

        // O que `ask_outdated_version` faz com o canal fechado: `None` (abre a atual, nada lembrado), sem esperar.
        let rt = tokio::runtime::Builder::new_current_thread().enable_time().build().unwrap();
        let (rx, _) = join_outdated_question("LIVE:version-pushed-off-c");
        let _ = join_outdated_question("LIVE:version-pushed-off-d");
        let started = std::time::Instant::now();
        let got = rt.block_on(async { tokio::time::timeout(LAUNCH_ANYWAY_WAIT, rx).await.ok().and_then(Result::ok) });
        assert_eq!(got, None);
        assert!(started.elapsed() < std::time::Duration::from_secs(1), "a pergunta deslocada não espera o teto");
        answer_outdated_question(OutdatedVersionChoice::UseCurrent);
    }

    /// O caminho inteiro: com a resposta vindo de uma pergunta deslocada (`None`), nada é lembrado — nem para a
    /// conta (caminhos automáticos) nem para o clique (as outras contas do lote).
    #[cfg(target_os = "windows")]
    #[test]
    fn no_answer_is_never_remembered() {
        let source = include_str!("launch_shared.rs");
        let ask = source.find("OutdatedDecision::Ask => match ask_outdated_version(app, &outdated).await {").unwrap();
        let none = source[ask..].find("None => OutdatedVersionChoice::UseCurrent,").unwrap();
        assert!(!source[ask + none..ask + none + 80].contains("remember"), "sem resposta não grava nada");
    }

    /// Todo launch diz no Console qual versão abriu e de que pasta (suporte, 01/12/2026).
    #[test]
    fn every_launch_names_the_version_and_the_folder() {
        let catalog = client_folder_line(Some("LIVE:version-2c6fd5e09aaf4cfa"), "C:/MultiAlt/Versions/LIVE/version-2c6fd5e09aaf4cfa", None);
        assert_eq!(catalog.key(), "Opening Roblox {{version}} from the Versions list: {{folder}}");
        assert_eq!(catalog.params()["version"], "LIVE:version-2c6fd5e09aaf4cfa");

        let install = client_folder_line(None, "C:\\Users\\p\\AppData\\Local\\Roblox\\Versions\\version-abc123\\", None);
        assert_eq!(install.key(), "Opening Roblox {{version}} from the Roblox install: {{folder}}");
        assert_eq!(install.params()["version"], "version-abc123");

        let bloxstrap = client_folder_line(None, "C:/Bloxstrap/Versions/version-def456", Some("Bloxstrap"));
        assert_eq!(bloxstrap.key(), "Opening Roblox {{version}} from {{name}}: {{folder}}");
        assert_eq!(bloxstrap.params()["name"], "Bloxstrap");
        assert_eq!(bloxstrap.params()["version"], "version-def456");
    }
}

#[cfg(all(test, target_os = "windows"))]
mod multi_roblox_off_tests {
    use super::*;

    /// Pedido do dono (04/11/2026): quem abre várias contas com o Multi Roblox
    /// desligado recebe a pergunta, em vez de perguntar no Discord.
    #[test]
    fn asks_only_for_several_clients_with_multi_roblox_off() {
        assert!(should_ask_enable_multi_roblox(false, None, 5), "five accounts, option never touched");
        assert!(should_ask_enable_multi_roblox(false, Some("true"), 2));
        assert!(should_ask_enable_multi_roblox(false, None, 2), "one launch beside one already open");
        assert!(!should_ask_enable_multi_roblox(false, None, 1), "a single client never asks");
        assert!(!should_ask_enable_multi_roblox(true, None, 5), "already on");
        assert!(!should_ask_enable_multi_roblox(false, Some("false"), 5), "asked not to ask again");
    }

    #[test]
    fn the_answer_releases_the_launch_that_was_waiting() {
        let (tx, mut rx) = tokio::sync::oneshot::channel();
        *MULTI_ROBLOX_OFF_ANSWER.lock().unwrap() = Some(tx);
        assert!(answer_multi_roblox_off());
        assert!(rx.try_recv().is_ok());
        assert!(!answer_multi_roblox_off(), "nothing pending any more");
    }
}

/// Roblox's 403 "User is moderated" on the ticket: the launch error is typed
/// (`AccountModerated`), the Console speaks plainly and keeps Roblox's text, the
/// Discord alert says "banned", and nothing retries it.
#[cfg(test)]
mod moderated_ticket_tests {
    use super::*;

    const RAW: &str = r#"Failed to get authentication ticket (status 403): {"errors":[{"code":0,"message":"User is moderated"}]}"#;

    fn moderated() -> String {
        crate::api::auth::account_moderated_error(RAW)
    }

    fn status(state: ModerationState) -> ModerationStatus {
        ModerationStatus { state, until: None, note: None, punishment: None }
    }

    /// Bug (04/12/2026): a captcha lock ("confirm you're human") also answers
    /// 403 "User is moderated". Before Roblox's real state is known, the ticket
    /// error must not be called a ban.
    #[test]
    fn a_locked_account_is_told_it_is_not_a_ban() {
        let locked = status(ModerationState::Locked);
        let lines = auth_ticket_failure_lines(&moderated(), Some(&locked));
        let first = lines[0].2.render();
        assert!(first.contains("Not a ban") && first.contains("human"), "{first}");
        assert!(!first.contains("banned or restricted"), "{first}");
        assert!(matches!(auth_ticket_webhook_reason(&moderated(), Some(&locked)), WebhookReason::AuthTicketFailed));
    }

    #[test]
    fn an_unknown_state_is_not_called_a_ban_either() {
        let lines = auth_ticket_failure_lines(&moderated(), None);
        let first = lines[0].2.render();
        assert!(first.contains("locked") && first.contains("banned"), "{first}");
        assert!(!first.starts_with("Roblox says this account is banned or restricted"), "{first}");
        assert!(matches!(auth_ticket_webhook_reason(&moderated(), None), WebhookReason::AuthTicketFailed));
    }

    /// The move to `moderadas` only happens once Roblox's real state is read
    /// (`fetch_moderation`, any moderation but clean): the ticket paths never
    /// move the account on the error text alone.
    #[test]
    fn the_ticket_paths_never_move_the_account_on_the_error_text() {
        let source = include_str!("launch.rs");
        assert_eq!(source.matches("mark_account_moderated(").count(), 0);
        assert!(!source.contains("is_moderated_error(&e)"));
    }

    #[test]
    fn a_moderated_ticket_logs_a_plain_sentence_and_keeps_roblox_text_apart() {
        let banned = status(ModerationState::Banned);
        let lines = auth_ticket_failure_lines(&moderated(), Some(&banned));
        assert_eq!(lines.len(), 2);
        let (level, step, first) = &lines[0];
        assert_eq!((*level, *step), ("error", "moderated"));
        let first = first.render();
        assert!(first.contains("banned or restricted"), "{first}");
        assert!(!first.contains("403") && !first.contains("errors"), "raw text leaked into the sentence: {first}");
        let (level, _, detail) = &lines[1];
        assert_eq!(*level, "info");
        let detail = detail.render();
        assert!(detail.contains("User is moderated") && detail.contains("status 403"), "{detail}");
        assert!(!detail.contains("account-moderated"), "the marker is not Roblox's text: {detail}");
    }

    #[test]
    fn any_other_ticket_failure_keeps_the_single_raw_line() {
        let lines = auth_ticket_failure_lines("Failed to get authentication ticket (status 500): boom", None);
        assert_eq!(lines.len(), 1);
        assert_eq!((lines[0].0, lines[0].1), ("error", "auth"));
        assert!(lines[0].2.render().contains("status 500"));
    }

    #[test]
    fn the_discord_alert_says_banned_for_a_moderated_ticket_only() {
        let banned = status(ModerationState::Banned);
        assert!(matches!(auth_ticket_webhook_reason(&moderated(), Some(&banned)), WebhookReason::Banned));
        assert!(matches!(
            auth_ticket_webhook_reason("Failed to get authentication ticket (status 500): ", Some(&banned)),
            WebhookReason::AuthTicketFailed
        ));
    }

    /// Banned is a legitimate stop (product rule): no session refresh, no
    /// rate-limit backoff loop, and the Auto Rejoin gives the account up.
    #[test]
    fn a_moderated_ticket_is_never_retried() {
        let error = moderated();
        assert!(is_moderated_error(&error));
        assert!(!launch_error_means_dead_session(&error));
        assert!(!is_429_related_error(&error));
        assert!(matches!(
            attempt_outcome_for_launch_error(&error),
            AttemptOutcome::Stop(ReconnectStopReason::Banned, _)
        ));
        // The Auto Rejoin path wraps the text; the marker still shows.
        let wrapped = format!("Failed to get auth ticket for launch: {error}");
        assert!(matches!(
            attempt_outcome_for_launch_error(&wrapped),
            AttemptOutcome::Stop(ReconnectStopReason::Banned, _)
        ));
    }

    /// The two Windows ticket paths (one account, queue) share the same
    /// handling: plain log, Discord reason, moderated group and status refresh.
    #[test]
    fn both_windows_ticket_paths_use_the_plain_handling() {
        let source = include_str!("launch.rs");
        assert_eq!(source.matches("auth_ticket_failure_lines(&e, ").count(), 2);
        assert_eq!(source.matches("auth_ticket_webhook_reason(&e, ").count(), 2);
        assert_eq!(source.matches("refresh_moderation_after_ticket_failure(").count(), 2);
    }

    /// A real ban with a cold cache must still reach Discord as "banned": the
    /// alert of a moderated ticket is sent only after the state is read.
    #[test]
    fn the_moderated_ticket_alert_waits_for_the_real_state() {
        let source = include_str!("launch.rs");
        assert_eq!(source.matches("refresh_moderation_after_ticket_failure(&app, user_id, e.clone())").count(), 1);
        assert_eq!(source.matches("refresh_moderation_after_ticket_failure(app, uid, e.clone())").count(), 1);
        let shared = include_str!("launch_shared.rs");
        let start = shared.find("pub(crate) fn refresh_moderation_after_ticket_failure(").expect("fn");
        let body = &shared[start..start + shared[start..].find("\n}\n").expect("end")];
        assert!(body.contains("auth_ticket_webhook_reason(&error, known.as_ref())"), "{body}");
        assert!(body.contains("WebhookEventKind::LaunchFailed"), "{body}");
    }
}

// Contrato do lote B02 (docs/gpl-rewrite/specs/B02-launch-multiroblox-tracking.md, §13.1).
#[cfg(all(test, target_os = "windows"))]
#[path = "__contract__/b02_launch_shared_contract_tests.rs"]
mod b02_launch_shared_contract_tests;

// ── "Por que esta conta não entra neste jogo?" (ideia 83, 02/12/2026) ───────
//
// Junto com cada launch, sem atrasá-lo nem recusá-lo (regra nº 1), o app
// pergunta ao Roblox se a conta pode jogar aquele jogo
// (`games/v1/games/multiget-playability-status`, com o cookie, sem refresh de
// sessão) e, quando não pode, diz o motivo no Console da conta. O launch segue
// do mesmo jeito: o Roblox é quem decide na hora de entrar.

/// Por que o Roblox diz que a conta não pode jogar, agrupado no que a pessoa
/// consegue resolver.
#[derive(Debug, Clone, PartialEq, Eq)]
enum PlayabilityBlock {
    Private,
    FriendsOnly,
    GroupOnly,
    Purchase,
    AccountRestricted,
    AgeCheck,
    ParentalControls,
    Region,
    Unavailable,
    /// Outro motivo: o nome que o Roblox mandou.
    Other(String),
}

/// O nome do status a partir do número (a API manda nome ou número, conforme a
/// implantação). Os números são os do enum público `PlayabilityStatus`.
fn playability_status_name(value: &serde_json::Value) -> Option<String> {
    if let Some(name) = value.as_str() {
        return Some(name.trim().to_string()).filter(|n| !n.is_empty());
    }
    let name = match value.as_i64()? {
        0 => "UnplayableOtherReason",
        1 => "Playable",
        2 => "GuestProhibited",
        3 => "GameUnapproved",
        4 => "IncorrectConfiguration",
        5 => "UniverseRootPlaceIsPrivate",
        6 => "InsufficientPermissionFriendsOnly",
        7 => "InsufficientPermissionGroupOnly",
        8 => "DeviceRestricted",
        9 => "UnderReview",
        10 => "PurchaseRequired",
        11 => "AccountRestricted",
        12 => "TemporarilyUnavailable",
        13 => "PlaceHasNoPublishedVersion",
        14 => "ComplianceBlocked",
        15 => "ContextualPlayabilityRegionalAvailability",
        16 => "ContextualPlayabilityRegionalCompliance",
        17 => "ContextualPlayabilityAgeRecommendationParentalControls",
        18 => "ContextualPlayabilityExperienceBlockedParentalControls",
        19 => "ContextualPlayabilityAgeGated",
        20 => "ContextualPlayabilityUnverifiedSeventeenPlusUser",
        21 => "FiatPurchaseRequired",
        22 => "FiatPurchaseDeviceRestricted",
        23 => "ContextualPlayabilityUnrated",
        24 => "ContextualPlayabilityAgeGatedByDescriptor",
        26 => "ContextualPlayabilityAgeCheckRequired",
        27 => "ContextualPlayabilityRequireParentApproval",
        28 => "ContextualPlayabilityCoreGated",
        other => return Some(format!("status {other}")),
    };
    Some(name.to_string())
}

/// A resposta do `multiget-playability-status` para `universe_id`: `None` =
/// pode jogar (ou a resposta não diz nada que se use).
fn playability_block(doc: &serde_json::Value, universe_id: i64) -> Option<PlayabilityBlock> {
    let entry = doc
        .as_array()?
        .iter()
        .find(|e| e.get("universeId").and_then(|v| v.as_i64()) == Some(universe_id))?;
    let playable = entry.get("isPlayable").and_then(|v| v.as_bool())?;
    let status = entry.get("playabilityStatus").and_then(playability_status_name).unwrap_or_default();
    let purchase = matches!(status.as_str(), "PurchaseRequired" | "FiatPurchaseRequired");
    if playable && !purchase {
        return None;
    }
    Some(match status.as_str() {
        "UniverseRootPlaceIsPrivate" => PlayabilityBlock::Private,
        "InsufficientPermissionFriendsOnly" => PlayabilityBlock::FriendsOnly,
        "InsufficientPermissionGroupOnly" => PlayabilityBlock::GroupOnly,
        "PurchaseRequired" | "FiatPurchaseRequired" | "FiatPurchaseDeviceRestricted" => PlayabilityBlock::Purchase,
        "AccountRestricted" => PlayabilityBlock::AccountRestricted,
        "ContextualPlayabilityAgeGated"
        | "ContextualPlayabilityAgeGatedByDescriptor"
        | "ContextualPlayabilityCoreGated"
        | "ContextualPlayabilityAgeCheckRequired"
        | "ContextualPlayabilityUnverifiedSeventeenPlusUser" => PlayabilityBlock::AgeCheck,
        "ContextualPlayabilityAgeRecommendationParentalControls"
        | "ContextualPlayabilityExperienceBlockedParentalControls"
        | "ContextualPlayabilityRequireParentApproval" => PlayabilityBlock::ParentalControls,
        "ComplianceBlocked" | "ContextualPlayabilityRegionalAvailability" | "ContextualPlayabilityRegionalCompliance" => {
            PlayabilityBlock::Region
        }
        "UnderReview" | "TemporarilyUnavailable" | "GameUnapproved" | "PlaceHasNoPublishedVersion" | "IncorrectConfiguration" => {
            PlayabilityBlock::Unavailable
        }
        "" => PlayabilityBlock::Other("unknown".to_string()),
        other => PlayabilityBlock::Other(other.chars().filter(|c| c.is_ascii_alphanumeric() || *c == ' ').take(60).collect()),
    })
}

/// A linha do Console para o motivo.
fn playability_line(block: &PlayabilityBlock) -> LogMsg {
    match block {
        PlayabilityBlock::Private => log_msg!("This account may not get into this game: the game is private."),
        PlayabilityBlock::FriendsOnly => log_msg!("This account may not get into this game: only friends of the owner can join."),
        PlayabilityBlock::GroupOnly => log_msg!("This account may not get into this game: only members of its group can join."),
        PlayabilityBlock::Purchase => log_msg!("This account may not get into this game: it has to be bought first."),
        PlayabilityBlock::AccountRestricted => log_msg!("This account may not get into this game: Roblox restricted this account."),
        PlayabilityBlock::AgeCheck => log_msg!("This account may not get into this game: it needs an age check on the account."),
        PlayabilityBlock::ParentalControls => log_msg!("This account may not get into this game: parental controls block it."),
        PlayabilityBlock::Region => log_msg!("This account may not get into this game: it is not available in this region."),
        PlayabilityBlock::Unavailable => log_msg!("This account may not get into this game: the game is under review or unavailable right now."),
        PlayabilityBlock::Other(status) => {
            log_msg!("This account may not get into this game (Roblox says {{status}}).", status = status.as_str())
        }
    }
}

/// A mesma conta no mesmo jogo é conferida no máximo uma vez por hora (3.3.1;
/// eram 10 min). A fila e o Auto Rejoin abrem a mesma conta várias vezes.
static PLAYABILITY_CHECKED: std::sync::LazyLock<std::sync::Mutex<std::collections::HashMap<(i64, i64), std::time::Instant>>> =
    std::sync::LazyLock::new(|| std::sync::Mutex::new(std::collections::HashMap::new()));
const PLAYABILITY_RECHECK: std::time::Duration = std::time::Duration::from_secs(3600);

fn playability_due(user_id: i64, place_id: i64) -> bool {
    let Ok(mut checked) = PLAYABILITY_CHECKED.lock() else { return false };
    let now = std::time::Instant::now();
    checked.retain(|_, at| now.duration_since(*at) < PLAYABILITY_RECHECK);
    if checked.contains_key(&(user_id, place_id)) {
        return false;
    }
    checked.insert((user_id, place_id), now);
    true
}

/// Confere, em paralelo ao launch, se a conta pode jogar o jogo do place e, se
/// não puder, diz o motivo no Console. Qualquer erro (rede, cookie, resposta
/// estranha) fica calado: isto só informa.
pub(crate) fn spawn_playability_note(app: &tauri::AppHandle, store: &AccountStore, user_id: i64, place_id: i64) {
    if place_id <= 0 || !playability_due(user_id, place_id) {
        return;
    }
    let Ok(cookie) = get_cookie(store, user_id) else { return };
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let Ok(universe_id) = api::roblox::get_universe_of_place(place_id).await else { return };
        let url = format!("{}/v1/games/multiget-playability-status?universeIds={universe_id}", api::endpoints::host("games"));
        let client = api::http_client::client();
        let Ok(response) = api::http_client::send(client.get(url).header("Cookie", format!(".ROBLOSECURITY={cookie}"))).await else { return };
        if !response.status().is_success() {
            return;
        }
        let Ok(doc) = response.json::<serde_json::Value>().await else { return };
        if let Some(block) = playability_block(&doc, universe_id) {
            emit_launch_log(&app, user_id, "warn", "playability", playability_line(&block));
        }
    });
}

#[cfg(test)]
mod playability_note_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_playable_game_says_nothing() {
        let doc = json!([{ "universeId": 7, "isPlayable": true, "playabilityStatus": "Playable" }]);
        assert_eq!(playability_block(&doc, 7), None);
        assert_eq!(playability_block(&json!([]), 7), None, "nothing about this game: nothing to say");
        assert_eq!(playability_block(&json!({ "error": 1 }), 7), None);
    }

    #[test]
    fn each_reason_maps_to_what_the_person_can_do_with_names_or_numbers() {
        let cases = [
            (json!("UniverseRootPlaceIsPrivate"), PlayabilityBlock::Private),
            (json!(6), PlayabilityBlock::FriendsOnly),
            (json!("InsufficientPermissionGroupOnly"), PlayabilityBlock::GroupOnly),
            (json!(11), PlayabilityBlock::AccountRestricted),
            (json!("ContextualPlayabilityUnverifiedSeventeenPlusUser"), PlayabilityBlock::AgeCheck),
            (json!(18), PlayabilityBlock::ParentalControls),
            (json!("ComplianceBlocked"), PlayabilityBlock::Region),
            (json!(9), PlayabilityBlock::Unavailable),
            (json!("SomethingNew"), PlayabilityBlock::Other("SomethingNew".into())),
            (json!(99), PlayabilityBlock::Other("status 99".into())),
        ];
        for (status, want) in cases {
            let doc = json!([{ "universeId": 7, "isPlayable": false, "playabilityStatus": status }]);
            assert_eq!(playability_block(&doc, 7), Some(want), "{status}");
        }
    }

    #[test]
    fn a_game_to_buy_is_reported_even_when_marked_playable() {
        let doc = json!([{ "universeId": 7, "isPlayable": true, "playabilityStatus": "PurchaseRequired" }]);
        assert_eq!(playability_block(&doc, 7), Some(PlayabilityBlock::Purchase));
    }

    #[test]
    fn the_same_account_and_game_is_checked_at_most_every_ten_minutes() {
        assert!(playability_due(-77, 1234));
        assert!(!playability_due(-77, 1234));
        assert!(playability_due(-77, 5678), "another game is another check");
    }

    /// 3.3.1: "o jogo deixa entrar" é lido no máximo 1 vez por hora por conta e jogo.
    #[test]
    fn the_playability_read_is_due_once_an_hour_per_account_and_game() {
        assert_eq!(PLAYABILITY_RECHECK, std::time::Duration::from_secs(3600));
        assert!(playability_due(-9101, -9201), "the first time is due");
        assert!(!playability_due(-9101, -9201), "the second one, within the hour, is not");
        assert!(playability_due(-9101, -9202), "another game is due");
    }

    /// 3.3.1: toda falha do ticket do launch esquece a moderação guardada da conta,
    /// para a leitura de 6 h não esconder uma conta que acabou de falhar.
    #[test]
    fn a_failed_ticket_forgets_the_cached_moderation_of_the_account() {
        let source = include_str!("launch_shared.rs");
        let body = &source[source.find("pub(crate) fn mark_account_session_dead(").unwrap()..];
        let body = &body[..body.find("\n}\n").unwrap()];
        assert!(body.contains("forget_moderation(user_id)"), "{body}");
    }

    #[test]
    fn the_check_never_holds_or_refuses_the_launch() {
        let source = include_str!("launch_shared.rs");
        let body = &source[source.find("pub(crate) fn spawn_playability_note(").unwrap()..];
        let body = &body[..body.find("\n}\n").unwrap()];
        assert!(body.contains("tauri::async_runtime::spawn("), "runs beside the launch");
        assert!(!body.contains("run_with_session_retry") && !body.contains("refresh_account_session"), "never refreshes the session");
        assert!(!body.contains("return Err"), "only informs");
    }
}

// Item 17 (dono, 06/12): as duas perguntas da atualização do Roblox e a vigia
// da build velha (docs/features/launch.md, "Atualizar o Roblox?").
#[cfg(all(test, target_os = "windows"))]
mod old_build_watch_tests {
    use super::*;
    use std::time::Duration;

    /// O corpo de uma função deste arquivo, sem comentários.
    fn body_of(signature: &str) -> String {
        let source = include_str!("launch_shared.rs");
        let production = source.split("mod old_build_watch_tests {").next().unwrap();
        let start = production.find(signature).unwrap_or_else(|| panic!("{signature}"));
        let rest = &production[start..];
        let end = rest.find("\n}\n").unwrap_or(rest.len());
        rest[..end]
            .lines()
            .filter(|l| !l.trim_start().starts_with("//"))
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn launch_body(signature: &str) -> String {
        let source = include_str!("launch.rs");
        let start = source.find(signature).unwrap_or_else(|| panic!("{signature}"));
        let rest = &source[start..];
        let end = rest.find("\n}\n").unwrap_or(rest.len());
        rest[..end].to_string()
    }

    /// Dono, 06/12/2026 (final): depois de "Open the old version anyway" o item 17 nunca pergunta nem troca a build
    /// em relançamento de fundo (Auto Rejoin, reconexão, fila). A versão escolhida é do catálogo: o item 17 a ignora,
    /// com ou sem old join, e os caminhos de fundo nunca levam a escolha de manter/perguntar.
    #[test]
    fn item_17_never_overrides_a_chosen_catalog_version() {
        use platform::windows::{build_question_applies, client_source};
        assert!(!build_question_applies(client_source(true, true)));
        let plan = body_of("pub(crate) async fn plan_kept_build_for_account(");
        let guard = &plan[..plan.find("keep_installed_player_exe()").expect("kept build lookup")];
        assert!(guard.contains("has_catalog_version ||"), "a catalog version always takes today's path");
        assert!(guard.contains("KeptBuildPlan::Today"));
        let reconnect = include_str!("reconnect.rs");
        assert!(reconnect.contains("LaunchBuildChoice::default()"));
        for source in [reconnect, include_str!("botting.rs")] {
            assert!(!source.contains("keep_installed: true"));
            assert!(!source.contains("may_ask: true"));
            assert!(!source.contains("plan_kept_build_for_account("));
            assert!(!source.contains("decide_launch_build_choice("));
        }
    }

    /// Dono, 06/12/2026: um "No" simples no "Update Roblox?" também segura a sessão inteira. Fila, Auto Rejoin e
    /// reconexão (que levam `LaunchBuildChoice::default()`) abrem a versão instalada sem perguntar de novo; um "Yes"
    /// depois solta. "Don't ask again" continua sendo o que guarda entre sessões.
    /// Dono, 06/12/2026: depois de a pessoa escolher a versão, nem relançamento de fundo com outros clientes abertos
    /// atualiza sozinho. A build talvez aposentada abre e é vigiada; se fechar antes do jogo (ou já tiver fechado),
    /// vem o aviso do item 17, sempre, e sem resposta nada atualiza. "No" guardado também conta no fundo.
    #[test]
    fn a_chosen_version_never_updates_on_its_own_even_in_the_background() {
        let plan = body_of("pub(crate) async fn plan_kept_build_for_account(");
        assert!(plan.contains("windows::OldBuildStep::OpenOldAndWatch | windows::OldBuildStep::AskBeforeLaunch => {"));
        assert!(!plan.contains("AskBeforeLaunch if !choice.may_ask"));
        assert!(plan.contains("KeepInstalledRobloxBuild"), "a saved No counts in the background too");
        let failed = &plan[plan.find("build_failed_to_start(").expect("failed branch")..];
        let failed = &failed[..failed.find("return chosen_build_answer(").expect("asks after a failed start")];
        assert!(failed.contains("ask_build_unsupported("));
        assert!(!failed.contains("KeptBuildPlan::Today"));
        let watch = body_of("async fn watch_old_build_start(");
        assert!(!watch.contains("if may_ask"), "the notice shows in background relaunches too");
        assert_eq!(unsupported_answer_plan(None), UnsupportedAnswer::Skip);
    }

    #[test]
    fn a_plain_no_holds_for_every_launch_of_the_session() {
        let background = LaunchBuildChoice::default();
        assert!(!effective_keep_installed(background, false), "no answer yet: today's path");
        assert!(effective_keep_installed(background, true), "after a plain No: the installed build, in the background too");
        assert!(effective_keep_installed(LaunchBuildChoice { keep_installed: true, may_ask: true }, false));
        assert!(platform::windows::roblox_update_answer_effect(false, false).use_old);
        assert!(!platform::windows::roblox_update_answer_effect(false, false).set_keep_installed, "a plain No is not saved across sessions");
        let decide = body_of("async fn decide_launch_build_choice(");
        let short = decide.find("update_no_holds_for_session()").expect("decide reads the session No");
        assert!(short < decide.find("roblox_client_card()").expect("card"), "the session No answers before any question");
        assert!(decide.contains("remember_update_answer_for_session(effect.use_old);"));
        let plan = body_of("pub(crate) async fn plan_kept_build_for_account(");
        assert!(plan.contains("effective_keep_installed(choice, update_no_holds_for_session() || saved_keep)"));
    }

    #[tokio::test]
    async fn early_exit_before_in_game_emits_the_notice_and_clears_the_seen_mark() {
        let got = run_old_build_watch(|| (false, false), Duration::from_millis(5), Duration::from_secs(1)).await;
        assert_eq!(got, OldBuildWatch::ExitedEarly);
        let watch = body_of("async fn watch_old_build_start(");
        let exited = &watch[watch.find("OldBuildWatch::ExitedEarly =>").expect("early exit branch")..];
        assert!(exited.contains("mark_build_failed_to_start(version)"), "the seen mark is cleared");
        assert!(exited.contains("ask_build_unsupported("), "the notice is shown");
    }

    #[tokio::test]
    async fn reaching_the_game_marks_the_version_seen() {
        let got = run_old_build_watch(|| (true, true), Duration::from_millis(5), Duration::from_secs(1)).await;
        assert_eq!(got, OldBuildWatch::ReachedGame);
        assert!(body_of("async fn watch_old_build_start(").contains("OldBuildWatch::ReachedGame => platform::windows::mark_build_seen_in_game(version)"));
        // Ainda carregando no prazo: nada muda.
        let got = run_old_build_watch(|| (false, true), Duration::from_millis(5), Duration::from_millis(30)).await;
        assert_eq!(got, OldBuildWatch::Inconclusive);
        assert_eq!(OLD_BUILD_WATCH_LIMIT, Duration::from_secs(90));
    }

    #[test]
    fn notice_yes_downloads_through_the_wave_five_flow_then_joins() {
        assert_eq!(unsupported_answer_plan(Some(true)), UnsupportedAnswer::UpdateThenJoin);
        let download = body_of("async fn download_current_build_for_launch(");
        assert!(download.contains("platform::windows::download_current_roblox_build()"));
        let plan = body_of("async fn chosen_build_answer(");
        let yes = &plan[plan.find("UnsupportedAnswer::UpdateThenJoin =>").unwrap()..];
        let yes = &yes[..yes.find("UnsupportedAnswer::Skip").unwrap()];
        assert!(yes.contains("download_current_build_for_launch("));
        assert!(yes.contains("KeptBuildPlan::Today"), "then joins on the current build");
        // Depois da vigia: baixa e a conta volta para a fila.
        let watch = body_of("async fn watch_old_build_start(");
        assert!(watch.contains("download_current_build_for_launch("));
        assert!(watch.contains("requeue_for_roblox_update(user_id)"));
    }

    #[test]
    fn notice_no_skips_only_this_account_and_logs_it() {
        assert_eq!(unsupported_answer_plan(Some(false)), UnsupportedAnswer::Skip);
        assert_eq!(SKIPPED_FOR_ROBLOX_UPDATE, "Skipped: this Roblox version needs an update");
        let plan = body_of("async fn chosen_build_answer(");
        let no = &plan[plan.find("UnsupportedAnswer::Skip =>").unwrap()..];
        assert!(no.contains("Skipped: this Roblox version needs an update"));
        assert!(no.contains("KeptBuildPlan::Skip"));
        // Só esta conta: a fila marca a conta e segue (o erro é dela).
        for function in ["async fn launch_roblox_windows(", "async fn run_launch_queue_windows("] {
            let body = launch_body(function);
            assert!(body.contains("KeptBuildPlan::Skip"), "{function}");
            assert!(body.contains("SKIPPED_FOR_ROBLOX_UPDATE"), "{function}");
        }
    }

    #[tokio::test]
    async fn notice_no_answer_never_updates_on_its_own() {
        // Dono, 06/12/2026: a pessoa já escolheu a versão nesta sessão; sem resposta, nada atualiza sozinho.
        assert_eq!(unsupported_answer_plan(None), UnsupportedAnswer::Skip);
        // Sem resposta no prazo = None.
        let (_tx, rx) = tokio::sync::oneshot::channel::<bool>();
        assert_eq!(wait_roblox_answer(rx, Duration::from_millis(20)).await, None);
    }

    #[tokio::test]
    async fn no_answer_within_the_wait_updates_as_today() {
        // A primeira pergunta: uma resposta entregue chega; uma pergunta nova
        // fecha a anterior sem resposta (= atualiza como hoje).
        let first = register_roblox_update_question();
        let second = register_roblox_update_question();
        assert_eq!(wait_roblox_answer(first, Duration::from_millis(50)).await, None);
        assert!(answer_roblox_update_confirm(false, true));
        assert_eq!(wait_roblox_answer(second, Duration::from_millis(50)).await, Some((false, true)));
        assert!(!answer_roblox_update_confirm(true, false), "nothing pending");
        let decide = body_of("async fn decide_launch_build_choice(");
        let none = &decide[decide.find("None => {").unwrap()..];
        assert!(none.contains("today"), "no answer keeps today's flow");
    }

    #[tokio::test]
    async fn the_unsupported_question_delivers_one_answer() {
        let rx = register_build_unsupported_question();
        assert!(answer_roblox_build_unsupported(true));
        assert_eq!(wait_roblox_answer(rx, Duration::from_millis(50)).await, Some(true));
        assert!(!answer_roblox_build_unsupported(false));
    }

    #[test]
    fn queue_waits_for_the_first_watch_instead_of_asking_twice() {
        // A vigia roda dentro do launch da conta (awaited), então a próxima
        // conta da fila só começa depois dela; e uma build que chegou ao jogo
        // abre sem pergunta nenhuma.
        for function in ["async fn launch_roblox_windows(", "async fn run_launch_queue_windows("] {
            let body = launch_body(function);
            let watch = body.find("watch_old_build_start(").unwrap_or_else(|| panic!("{function}: watch"));
            assert!(body[watch..].contains(".await"), "{function}: the watch is awaited");
        }
        assert_eq!(
            platform::windows::old_build_step(platform::windows::BuildSupport::Supported, true),
            platform::windows::OldBuildStep::OpenOld
        );
    }

    #[test]
    fn without_a_click_or_a_remembered_no_nothing_is_fetched() {
        assert!(!update_question_needs_card(false, true, false, false), "no click, no remembered No");
        assert!(!update_question_needs_card(true, true, true, true), "auto update on");
        assert!(!update_question_needs_card(false, false, false, true), "ask setting off");
        assert!(update_question_needs_card(false, true, false, true));
        assert!(update_question_needs_card(false, false, true, false), "remembered No");
    }

    #[test]
    fn the_chosen_build_opens_when_its_installer_is_locked_or_no_client_is_open() {
        assert_eq!(kept_installer_step(true, true, false, None), KeptInstallerStep::Open);
        assert_eq!(kept_installer_step(false, false, false, None), KeptInstallerStep::Open);
        assert_eq!(kept_installer_step(false, true, false, Some(true)), KeptInstallerStep::Open, "confirmed earlier this session");
    }

    #[test]
    fn an_unlockable_installer_with_clients_open_asks_once_or_skips_in_background() {
        assert_eq!(kept_installer_step(false, true, true, None), KeptInstallerStep::Ask);
        assert_eq!(kept_installer_step(false, true, false, None), KeptInstallerStep::Skip, "background: nobody to answer");
        assert_eq!(kept_installer_step(false, true, true, Some(false)), KeptInstallerStep::Skip, "asked once already");
    }

    #[test]
    fn every_open_of_the_chosen_build_goes_through_the_installer_lock() {
        let source = include_str!("launch_shared.rs");
        let start = source.find("pub(crate) async fn plan_kept_build_for_account(").unwrap();
        let end = source[start..].find("\n}\n").unwrap() + start;
        let plan = &source[start..end];
        assert_eq!(plan.matches("guard_kept_build_installer(app, user_id, &kept, choice.may_ask)").count(), 2);
        assert_eq!(plan.matches("open(true)").count() + plan.matches("open(false)").count(), 2);
    }

    #[test]
    fn the_choice_defaults_to_todays_flow() {
        let choice = LaunchBuildChoice::default();
        assert!(!choice.keep_installed && !choice.may_ask);
    }

    #[test]
    fn the_update_paths_never_close_a_client_or_touch_the_channel() {
        let source = include_str!("launch_shared.rs");
        let start = source.find("// ── \"Atualizar o Roblox?\" (item 17").expect("block");
        let end = source[start..].find("// ── \"Outra versão do Roblox").expect("block end") + start;
        let code: String = source[start..end]
            .lines()
            .filter(|l| !l.trim_start().starts_with("//"))
            .collect::<Vec<_>>()
            .join("\n");
        for forbidden in [
            "set_player_channel",
            "RobloxPlayerInstaller",
            "roblox-player:",
            "resume_installer",
            "stop_installer",
            "kill",
            "TerminateProcess",
            "refresh_account_session",
            "run_with_session_retry",
        ] {
            assert!(!code.contains(forbidden), "{forbidden}");
        }
    }
}
