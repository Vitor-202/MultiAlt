// Saúde de cada cliente que o app acompanha: a queda lida do log do Roblox,
// com o motivo, e o nome da conta no título da janela. Ver
// docs/features/watcher.md ("Quedas" e "Nome da conta na janela").
//
// Tudo aqui só **lê**: o log (aberto só para leitura) e a lista de processos.
// Quem fecha cliente continua sendo só o Watcher, e só os que o app abriu
// (`only_launched_by_app`). Cliente adotado do site só ganha o aviso na tela.
//
// O classificador e a máquina de estados são puros (testados abaixo); o laço
// do Windows só junta as peças: acha o log de cada PID pelo mesmo casamento da
// varredura de clientes de fora (`platform::windows::locate_logs_for_pids`) e
// lê só os bytes novos a cada passada.

/// Carência depois de um teleporte: a desconexão do servidor antigo não é
/// queda. Se a conta entrar no jogo novo dentro dela, nada é mostrado.
const TELEPORT_GRACE_MS: i64 = 8_000;
/// A conexão com o servidor fechou (`Time to disconnect replication data`),
/// a pessoa não saiu e nenhuma outra conexão foi aceita: passado isto, é queda,
/// com ou sem linha de motivo (dono, 28/11/2026: teleporte que falha e deixa o
/// cliente no aviso "Error Code: 256"). Num teleporte de verdade a conexão nova
/// é aceita em menos de 1 s (medido nos logs do 0.748).
const LINK_DOWN_GRACE_MS: i64 = 45_000;
/// Entrando num servidor com uma linha de falha e sem conexão aceita: queda
/// depois disto (o cliente pode tentar de novo e conseguir).
const ARRIVAL_FAILURE_GRACE_MS: i64 = 10_000;
/// `Joining game` sem conexão aceita por isto é queda, mesmo sem nenhuma outra
/// linha (o AltDeck usa os mesmos 90 s). Só vale num log que já mostrou uma
/// conexão aceita: prova de que o marcador existe nesta versão do Roblox.
const ARRIVAL_TIMEOUT_MS: i64 = 90_000;
/// Teto de leitura do log por cliente por passada (o resto fica para a próxima).
const CLIENT_LOG_READ_MAX: u64 = 8 * 1024 * 1024;
/// Sem log achado, tenta de novo depois disto (listar a pasta tem custo).
const CLIENT_LOG_RETRY_MS: i64 = 10_000;
/// Mensagem de kick vem do jogo: corta para não virar parágrafo na tela.
const KICK_MESSAGE_MAX_CHARS: usize = 200;

/// Por que a conta caiu, quando o código diz.
#[derive(serde::Deserialize, serde::Serialize, Copy, Clone, PartialEq, Eq, Debug)]
#[serde(rename_all = "camelCase")]
pub enum DropReason {
    /// 277, 279, 266, 260–262: a conexão com o servidor caiu.
    ConnectionLost,
    /// 264, 273 (e 276, só pelos concorrentes): a mesma conta entrou em outro lugar.
    JoinedElsewhere,
    /// 278: parada tempo demais (kick de inatividade do próprio Roblox).
    Idle,
    /// O Roblox tirou a conta ou não a deixa entrar (ver [`NO_ACCESS_CODES`]):
    /// relançar só repetiria a recusa.
    NoAccess,
    Other,
}

/// O que uma linha do log diz sobre a sessão.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClientLogEvent {
    /// `! Joining game '<job>' place <place> at <ip>`.
    JoinedGame {
        place_id: Option<i64>,
        job_id: Option<String>,
    },
    /// `doTeleport:` / `finishTeleportWithJoinScriptPayload` / `Teleported.`.
    TeleportStarted,
    /// `Connection accepted from <ip>|<porta>`, `serverId:` ou `Replicator
    /// created`: a conexão com o servidor do último `Joining game` abriu de
    /// verdade (o `Joining game` sai antes de conectar). `address`: o
    /// `<ip>|<porta>` da linha, quando ela traz (`Replicator created` não traz).
    ConnectedToServer { address: Option<String> },
    /// `[FLog::CreatorOutput] Disconnect from <ip>|<porta>`: fecha a conexão
    /// só quando o endereço é o do servidor atual (a limpeza da conexão antiga
    /// chega fora de ordem, depois de um teleporte que deu certo).
    DisconnectFrom { address: String },
    /// `Time to disconnect replication data`: a conexão com o servidor fechou.
    /// Sai em toda saída, todo teleporte e toda queda: quem diz qual é o que
    /// vem em volta (`ClientLogSession::settle`).
    ConnectionClosed,
    /// A pessoa saiu do jogo (fechou a janela, voltou para a home).
    LeftVoluntarily,
    Disconnected { code: u32, reason: DropReason },
    Kicked {
        code: Option<u32>,
        message: Option<String>,
    },
    ServerShutdown { code: u32 },
    /// `[FLog::GameJoinLoadTime] ... userid:<conta>`: com que conta o cliente
    /// entrou no jogo (ver `roblox_log::game_join_user_id`).
    JoinedAs { user_id: i64 },
    /// `UDMUX Address = <ip>, ...`: o IP **público** do servidor em que entrou
    /// (só vira evento se for público — IP interno nunca é geolocalizado).
    ServerAddress { address: String },
    /// `Server Prefix: ..._<AAAAMMDDTHHMMSSZ>_RCC_...`: quando o servidor subiu.
    ServerStarted { started_at_ms: i64 },
    /// A tela "confirme que é humano" do Roblox apareceu na janela
    /// (`"feature":"challengeDisplayed"` do navegador embutido do cliente).
    ChallengeShown,
    /// A pessoa resolveu a verificação (`"feature":"challengeCompleted"`).
    ChallengeCompleted,
    /// `LogWin32BTId, App, web launch, websiteBTId is <id>`: o browser tracker
    /// id da URL de launch, isto é, de qual launch (de qual conta) é este log.
    LaunchedWith { browser_tracker_id: String },
    /// A entrada no jogo falhou, com o código quando a linha traz (ideia 54,
    /// lida pela reconexão em commands/reconnect.rs). Só conta **antes** de o
    /// cliente entrar num jogo: dentro dele as mesmas linhas acompanham a
    /// queda (que já vem pelas linhas de desconexão) ou um teleporte recusado,
    /// que deixa o cliente onde está.
    JoinFailed { code: Option<u32> },
}

/// Texto depois de `marker`, se houver.
fn text_after<'a>(line: &'a str, marker: &str) -> Option<&'a str> {
    line.find(marker).map(|i| &line[i + marker.len()..])
}

/// Primeiro número logo depois de `marker` (pula espaços e um rótulo curto,
/// como em `for reason: Player: 285`).
fn number_after(line: &str, marker: &str) -> Option<u32> {
    let rest = text_after(line, marker)?;
    let start = rest.find(|c: char| c.is_ascii_digit())?;
    // O número tem que estar perto do marcador: `Reason: 285`, `Player: 285`.
    if start > 16 {
        return None;
    }
    let digits: String = rest[start..].chars().take_while(|c| c.is_ascii_digit()).collect();
    digits.parse().ok()
}

/// O Roblox tirou a conta do jogo ou não a deixa entrar (`Enum.ConnectionError`):
/// 268 comportamento inesperado do cliente, 281 política de segurança, 282 IP
/// bloqueado, 286 tirada do servidor privado, 287 jogo moderado, 515 jogo
/// desativado, 523 jogo restrito, 524 sem permissão, 533 privacidade, 600 banida
/// pelo criador do jogo. Relançar repetiria a recusa. Os de teleporte (770, 773)
/// ficam de fora de propósito: teleporte recusado deixa o cliente onde está.
const NO_ACCESS_CODES: [u32; 10] = [268, 281, 282, 286, 287, 515, 523, 524, 533, 600];

fn drop_reason_for_code(code: u32) -> DropReason {
    match code {
        code if NO_ACCESS_CODES.contains(&code) => DropReason::NoAccess,
        264 | 273 | 276 => DropReason::JoinedElsewhere,
        260..=262 | 266 | 277 | 279 => DropReason::ConnectionLost,
        278 => DropReason::Idle,
        _ => DropReason::Other,
    }
}

/// O evento de um código de desconexão (`Enum.ConnectionError` do Roblox).
/// 285 é a saída pedida pelo próprio cliente: aparece em **toda** saída e em
/// **todo** teleporte (no 0.742, depois até do join do servidor novo), então
/// não diz nada sozinho — a saída é reconhecida pelas linhas de saída.
pub fn event_for_disconnect_code(code: u32) -> Option<ClientLogEvent> {
    match code {
        285 => None,
        267 => Some(ClientLogEvent::Kicked {
            code: Some(code),
            message: None,
        }),
        274 | 275 => Some(ClientLogEvent::ServerShutdown { code }),
        _ => Some(ClientLogEvent::Disconnected {
            code,
            reason: drop_reason_for_code(code),
        }),
    }
}

fn disconnect_code(line: &str) -> Option<u32> {
    // Cliente 0.740/0.741 (transporte antigo).
    // Os dois últimos: logs de 2026 (`Disconnect reason received: 301`) e o
    // bloxkeep (`setting replicator disconnect reason to N`).
    for marker in [
        "Disconnection Notification. Reason: ",
        "Sending disconnect with reason: ",
        "Disconnect reason received: ",
        "setting replicator disconnect reason to ",
    ] {
        if let Some(code) = number_after(line, marker) {
            return Some(code);
        }
    }
    // 0.742 (RbxTransport): `Disconnected from server for reason: Player: 285 (DisconnectClientInitiated)`.
    if let Some(code) = number_after(line, "Disconnected from server for reason: ") {
        return Some(code);
    }
    // Texto do aviso de erro (`Error Code: 277`), visto nos concorrentes. Só a
    // faixa das desconexões e os joins recusados: "error code: 403" de um asset
    // não é queda.
    let lower = line.to_ascii_lowercase();
    number_after(&lower, "error code: ").filter(|code| (256..=321).contains(code) || NO_ACCESS_CODES.contains(code))
}

/// `You were kicked from this experience: <mensagem> (Error Code: 267)`.
fn kick_message(line: &str) -> Option<Option<String>> {
    let lower = line.to_ascii_lowercase();
    let marker = "kicked from this experience";
    let at = lower.find(marker)?;
    let rest = line[at + marker.len()..].trim_start_matches([':', ' ']);
    let rest = match rest.to_ascii_lowercase().find("(error code") {
        Some(end) => &rest[..end],
        None => rest,
    };
    let message: String = rest.trim().chars().take(KICK_MESSAGE_MAX_CHARS).collect();
    Some((!message.is_empty()).then_some(message))
}

/// Código de "entrada recusada por excesso" que a reconexão trata como recusa
/// (ideia 59): não é `Enum.ConnectionError`, é o HTTP da autenticação do join.
pub const JOIN_REFUSED_CODE: u32 = 403;

/// A falha de entrada no jogo que a linha conta (ideia 54). Formatos:
/// `Connection error N` e `Connection attempt failed` (vistos pelo RoDock em
/// logs reais), `[DFLog::NetworkClient] Failed to connect to server` (o
/// servidor nunca respondeu: o aviso da tela é o 279, visto pelo AltDeck),
/// `[FLog::Output] Session Transition FSM: Error Occurred.` (conferido nos logs
/// da máquina do dono em 14/11/2026, ao lado da queda) e a autenticação do join
/// recusada (`... encountered during authentication`, `Authentication failed
/// (Error Code: 403)`, vistos pelo LRAM). "error code: 403" sozinho não conta:
/// pode ser de um asset.
fn join_failure(line: &str) -> Option<ClientLogEvent> {
    let lower = line.to_ascii_lowercase();
    // O teleporte falhou (`raiseTeleportInitFailedEvent: Teleport failed because
    // ...`, visto no DevForum e no S4US): 769 é o TeleportFailure. Com a conexão
    // de pé o cliente fica onde está; só conta se ele já saiu do servidor.
    if lower.contains("raiseteleportinitfailedevent") || lower.contains("teleport failed because") {
        return Some(ClientLogEvent::JoinFailed { code: Some(769) });
    }
    if lower.contains("encountered during authentication")
        || (lower.contains("authentication failed") && lower.contains("403"))
    {
        return Some(ClientLogEvent::JoinFailed {
            code: Some(JOIN_REFUSED_CODE),
        });
    }
    if lower.contains("authentication failed") && lower.contains("429") {
        return Some(ClientLogEvent::JoinFailed { code: Some(429) });
    }
    if let Some(rest) = text_after(&lower, "connection error ") {
        let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
        if let Ok(code) = digits.parse::<u32>() {
            return Some(ClientLogEvent::JoinFailed { code: Some(code) });
        }
    }
    if line.contains("[DFLog::NetworkClient] Failed to connect to server") {
        return Some(ClientLogEvent::JoinFailed { code: Some(279) });
    }
    if line.contains("Connection attempt failed") || line.contains("Session Transition FSM: Error Occurred") {
        return Some(ClientLogEvent::JoinFailed { code: None });
    }
    None
}

/// O `<ip>|<porta>` logo depois de `marker` (`Disconnect from 10.0.0.9|63865`,
/// `Connection accepted from ...`, `serverId: ...`), e não o
/// `[FLog::Network] Disconnect from 1` que vem junto.
fn address_after(line: &str, marker: &str) -> Option<String> {
    let addr = text_after(line, marker)?.split_whitespace().next()?;
    let (host, port) = addr.rsplit_once('|')?;
    (!host.is_empty() && !port.is_empty() && port.chars().all(|c| c.is_ascii_digit())).then(|| addr.to_string())
}

/// Classifica uma linha do log do cliente. Puro: nada aqui guarda a linha
/// (ela pode trazer ticket, IP e Job ID).
pub fn classify_log_line(line: &str) -> Option<ClientLogEvent> {
    if let Some(rest) = text_after(line, "websiteBTId is ") {
        let id: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
        return (!id.is_empty()).then_some(ClientLogEvent::LaunchedWith { browser_tracker_id: id });
    }
    if line.contains("\"feature\":\"challengeDisplayed\"") {
        return Some(ClientLogEvent::ChallengeShown);
    }
    if line.contains("\"feature\":\"challengeCompleted\"") {
        return Some(ClientLogEvent::ChallengeCompleted);
    }
    if let Some(user_id) = crate::roblox_log::game_join_user_id(line) {
        return Some(ClientLogEvent::JoinedAs { user_id });
    }
    if line.contains("UDMUX Address = ") {
        return crate::roblox_log::udmux_address(line)
            .filter(|address| crate::api::roblox::is_public_ip(address))
            .map(|address| ClientLogEvent::ServerAddress { address });
    }
    if line.contains("Server Prefix: ") {
        return crate::roblox_log::server_started_at_ms(line)
            .map(|started_at_ms| ClientLogEvent::ServerStarted { started_at_ms });
    }
    if let Some(rest) = text_after(line, "! Joining game '") {
        let end = rest.find('\'')?;
        let job = &rest[..end];
        let place_id = text_after(&rest[end..], "' place ").and_then(|p| {
            p.chars()
                .take_while(|c| c.is_ascii_digit())
                .collect::<String>()
                .parse()
                .ok()
        });
        return Some(ClientLogEvent::JoinedGame {
            place_id,
            job_id: (!job.is_empty()).then(|| job.to_string()),
        });
    }
    if line.contains("UgcExperienceController: doTeleport:")
        || line.contains("finishTeleportWithJoinScriptPayload")
        || line.contains("[FLog::SessionTransitionFSM] Teleported.")
    {
        return Some(ClientLogEvent::TeleportStarted);
    }
    if line.contains("[FLog::SingleSurfaceApp] leaveUGCGameInternal")
        || line.contains("[FLog::SessionTransitionFSM] Tearing down.")
        || line.contains("[FLog::SingleSurfaceApp] returnToLuaApp")
    {
        return Some(ClientLogEvent::LeftVoluntarily);
    }
    if line.contains("] Connection accepted from ")
        || line.contains("[FLog::Network] serverId: ")
        || line.contains("[FLog::Network] Replicator created")
    {
        let address = address_after(line, "] Connection accepted from ")
            .or_else(|| address_after(line, "[FLog::Network] serverId: "));
        return Some(ClientLogEvent::ConnectedToServer { address });
    }
    // `[FLog::CreatorOutput] Disconnect from <ip>|<porta>` também é a conexão
    // fechando (relato de 05/12/2026: 256 logo depois do teleporte, às vezes sem
    // a linha acima). Sai num teleporte que dá certo também (observação do
    // referência), e por isso é só "fechou": a carência espera a conexão nova. E só
    // conta com o endereço do servidor atual (`ClientLogSession::apply`).
    if line.contains("[FLog::Network] Time to disconnect replication data") {
        return Some(ClientLogEvent::ConnectionClosed);
    }
    if let Some(address) = address_after(line, "[FLog::CreatorOutput] Disconnect from ") {
        return Some(ClientLogEvent::DisconnectFrom { address });
    }
    if let Some(message) = kick_message(line) {
        return Some(ClientLogEvent::Kicked {
            code: Some(267),
            message,
        });
    }
    if let Some(code) = disconnect_code(line) {
        return event_for_disconnect_code(code);
    }
    if let Some(event) = disconnect_reason_text(line).and_then(event_for_disconnect_code) {
        return Some(event);
    }
    join_failure(line)
}

/// A queda que o log conta só em texto, sem código: é assim que o cliente
/// registra a perda de conexão de verdade (internet caiu → aviso "Error Code:
/// 277" na tela, mas no log só `Lost connection with reason : Lost connection
/// to the game server, please reconnect`). Lê o motivo e devolve o código
/// equivalente. Motivo que o app não conhece é queda do mesmo jeito, com o 256
/// (o "unknown error" do próprio Roblox): até 28/11/2026 não virava queda, e a
/// conta ficava "em jogo" presa no aviso. O bloxkeep anota que o 0.744 muitas
/// vezes só escreve as palavras.
fn disconnect_reason_text(line: &str) -> Option<u32> {
    let lower = line.to_ascii_lowercase();
    let reason = ["client has been disconnected with reason", "lost connection with reason"]
        .iter()
        .find_map(|marker| text_after(&lower, marker))?;
    if reason.contains("lost connection") || reason.contains("internet connection") {
        Some(277)
    } else if reason.contains("different device") || reason.contains("another device") {
        // As duas redações do 273 (entrou em outro lugar): "Same account launched
        // experience from different device" e "you have joined a game from another
        // device". Esta última caía no 256 e a reconexão relançava em loop (20/12/2026).
        Some(273)
    } else if reason.contains("shut down") || reason.contains("shutdown") {
        Some(274)
    } else if reason.contains("being idle") {
        Some(278)
    } else if reason.contains("kicked") {
        Some(267)
    } else {
        Some(256)
    }
}

/// O texto que o Roblox escreve junto da queda, para o relatório de quedas do
/// histórico ("Lost connection due to an unknown error (Error Code: 256)" →
/// "Lost connection due to an unknown error"). Duas formas: o texto antes de
/// `(Error Code: N)` e o depois de `disconnected with reason:`. Linha só com o
/// número (`Disconnection Notification. Reason: 277`) não tem texto. Robusto a
/// mudança de formato: sem os marcadores, `None` — a queda continua com o código.
pub fn disconnect_message(line: &str) -> Option<String> {
    // Minúsculas ASCII têm os mesmos bytes: os índices valem para a linha original.
    let lower = line.to_ascii_lowercase();
    let raw: &str = if let Some(end) = lower.find("(error code") {
        let before = &line[..end];
        // Depois da última etiqueta do log (`[FLog::Error] `).
        match before.rfind("] ") {
            Some(i) => &before[i + 2..],
            None => before,
        }
    } else if let Some(start) = ["disconnected with reason", "lost connection with reason"]
        .iter()
        .find_map(|marker| lower.find(marker).map(|i| i + marker.len()))
    {
        line[start..].trim_start_matches([' ', ':'])
    } else {
        return None;
    };
    clean_drop_message(raw)
}

/// Parece um IPv4 (`128.116.21.33`)? O texto da queda nunca leva endereço.
fn has_ipv4(text: &str) -> bool {
    text.split(|c: char| !(c.is_ascii_digit() || c == '.'))
        .any(|chunk| {
            // "…to 128.116.21.33." — o ponto final da frase não salva o IP.
            let parts: Vec<&str> = chunk.trim_matches('.').split('.').collect();
            parts.len() == 4 && parts.iter().all(|p| !p.is_empty() && p.len() <= 3)
        })
}

/// Só texto de gente: sem caractere de controle, sem endereço, caminho ou
/// link (o log pode trazê-los), até `KICK_MESSAGE_MAX_CHARS`.
fn clean_drop_message(raw: &str) -> Option<String> {
    let text: String = raw
        .chars()
        .filter(|c| !c.is_control())
        .collect::<String>()
        .trim()
        .trim_end_matches([',', ';'])
        .trim()
        .chars()
        .take(KICK_MESSAGE_MAX_CHARS)
        .collect();
    let lower = text.to_ascii_lowercase();
    let letters = text.chars().filter(|c| c.is_alphabetic()).count();
    if letters < 4
        || lower.contains("http")
        || lower.contains("://")
        || text.contains('\\')
        || lower.contains(".exe")
        || has_ipv4(&text)
    {
        return None;
    }
    Some(text)
}

/// Teto do texto de uma caixa de erro ou linha de erro do log no histórico.
const DIALOG_TEXT_MAX_CHARS: usize = 200;

/// Pedaço que não vai para o histórico: endereço, link, caminho, executável.
fn sensitive_token(token: &str) -> bool {
    let lower = token.to_ascii_lowercase();
    lower.contains("://")
        || lower.contains("www.")
        || token.contains('\\')
        || token.contains('/')
        || lower.contains(".exe")
        || lower.contains(".dll")
        || has_ipv4(token)
}

/// O texto de uma caixa de erro do Roblox (ou de uma linha de erro do log)
/// como vai para o histórico (ideias 37 e 57): sem caractere de controle, e
/// **sem** os pedaços com IP, link, caminho ou executável — o resto da frase
/// fica, ao contrário do texto da queda, que some inteiro. Até
/// `DIALOG_TEXT_MAX_CHARS`; sem pelo menos 4 letras, nada.
pub fn clean_dialog_text(raw: &str) -> Option<String> {
    let words: Vec<&str> = raw
        .split(|c: char| c.is_whitespace() || c.is_control())
        .filter(|w| !w.is_empty() && !sensitive_token(w))
        .collect();
    let text: String = words.join(" ").chars().take(DIALOG_TEXT_MAX_CHARS).collect();
    let text = text.trim().to_string();
    (text.chars().filter(|c| c.is_alphabetic()).count() >= 4).then_some(text)
}

/// Uma linha de erro do log do cliente (canal `Error`/`Crash`, ou texto com
/// "error code", "exception", "fatal", "crash"), sem o prefixo de data e
/// limpa como a caixa de erro. A última vista vai na autópsia (ideia 57).
pub fn log_error_text(line: &str) -> Option<String> {
    let open = line.find('[')?;
    let close = open + line[open..].find(']')?;
    let channel = line[open + 1..close].to_ascii_lowercase();
    let body = line[close + 1..].trim();
    let lower = body.to_ascii_lowercase();
    let is_error = channel.contains("error")
        || channel.contains("crash")
        || lower.contains("error code")
        || lower.contains("exception")
        || lower.contains("fatal")
        || lower.contains("crash");
    if !is_error {
        return None;
    }
    clean_dialog_text(body)
}

/// Uma caixa de diálogo (`#32770`) do processo do cliente: título e texto,
/// crus (quem limpa é o monitor).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ClientDialog {
    pub title: String,
    pub text: String,
}

/// O que explica um cliente que fechou (ou quebrou) sozinho — a autópsia das
/// ideias 37 e 57. Só fatos: as conclusões são do diagnóstico PRO. Tudo limpo
/// (sem IP, link, caminho nem nome de arquivo).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DropAutopsy {
    /// Título da caixa de erro do Roblox, se uma abriu.
    pub dialog_title: Option<String>,
    /// Texto da caixa de erro.
    pub dialog_text: Option<String>,
    /// A última linha de erro do log do cliente.
    pub last_log_error: Option<String>,
    /// Quanto tempo o cliente rodou (desde que o monitor o viu).
    pub ran_ms: Option<i64>,
    /// O Roblox gravou um crash dump durante a vida dele (`None`: não se olhou).
    pub crash_dump: Option<bool>,
}

/// Como o app percebeu a queda (relatório de quedas do histórico).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub enum DropDetection {
    /// Uma linha do log do cliente (desconexão, kick, servidor fechou).
    Log,
    /// A caixa "Roblox Crash" / "An unexpected error occurred" abriu.
    CrashDialog,
    /// Outra caixa de erro (`#32770`) do processo do cliente abriu (ideia 37).
    ErrorDialog,
    /// O processo terminou dentro do jogo, sem a pessoa sair.
    ProcessEnded,
    /// O próprio app fechou o cliente por estar doente (travado, memória, sem conexão).
    ClosedByApp,
    /// O log não deu motivo: a conexão com o servidor fechou e não voltou, ou
    /// a entrada nunca conectou (`ClientLogSession::settle_link`).
    ConnectionClosed,
    /// O log dizia "em jogo" e o Roblox respondeu três vezes seguidas que a
    /// conta não está num jogo (reconnect.rs, `PresenceWatch`).
    Presence,
}

#[derive(serde::Deserialize, serde::Serialize, Copy, Clone, PartialEq, Eq, Debug)]
#[serde(rename_all = "camelCase")]
pub enum DropKind {
    Disconnected,
    Kicked,
    ServerShutdown,
    /// O processo terminou sem a conta sair do jogo (e sem o app fechá-lo).
    Crashed,
}

/// A conta caiu: o que a Sessão mostra (e o que a reconexão grava em disco).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClientDrop {
    pub kind: DropKind,
    pub reason: Option<DropReason>,
    pub code: Option<u32>,
    pub message: Option<String>,
    pub since_ms: i64,
}

impl ClientDrop {
    fn same_drop(&self, other: &ClientDrop) -> bool {
        self.kind == other.kind && self.code == other.code
    }
}

/// Onde a conta entrou por último (`! Joining game '<job>' place <place>`).
/// A reconexão (commands/reconnect.rs) volta para cá; place e Job ID nunca vão
/// para a tela.
///
/// O servidor do mesmo join vem nas linhas seguintes: o IP público do proxy
/// UDMUX (para a região) e o carimbo do `Server Prefix` (há quanto tempo o
/// servidor está no ar) — ver `ClientServerView`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct JoinedDestination {
    pub place_id: i64,
    pub job_id: Option<String>,
    /// IP público do servidor (`UDMUX Address`), nunca um interno.
    pub udmux_address: Option<String>,
    /// Quando o servidor subiu (ms Unix), pelo `Server Prefix`.
    pub server_started_ms: Option<i64>,
}

/// O que o log disse até agora sobre a sessão de um cliente.
#[derive(Debug, Clone, Default)]
pub struct ClientLogSession {
    /// Queda vista, esperando a carência do teleporte.
    pending: Option<ClientDrop>,
    drop: Option<ClientDrop>,
    last_teleport_ms: Option<i64>,
    /// Há uma conexão aceita com um servidor (`ConnectedToServer`), e nenhum
    /// fechamento depois dela.
    link_up: bool,
    /// Este log já mostrou uma conexão aceita alguma vez.
    connected_once: bool,
    /// Os `<ip>|<porta>` da conexão aceita com o servidor do último `Joining
    /// game` (`Connection accepted` e `serverId:`; vazio até a linha chegar).
    server_addresses: Vec<String>,
    /// Os do servidor anterior: o "Disconnect from" atrasado dele não conta
    /// nem enquanto o endereço do atual não chegou.
    previous_server_addresses: Vec<String>,
    /// A conexão fechou sem a pessoa sair e nenhuma outra abriu: desde quando.
    link_down_since: Option<i64>,
    /// `Joining game` visto e a conexão com esse servidor ainda não aceita.
    arriving_since: Option<i64>,
    /// Linha de falha lida enquanto a conexão não abre.
    arrival_failure: Option<JoinFailure>,
    /// Como a queda de agora foi percebida, quando não foi por uma linha de
    /// motivo (`None`: pelo log).
    drop_source: Option<DropDetection>,
    left: bool,
    /// Já entrou num jogo alguma vez (cliente parado no mutex nunca entra).
    joined: bool,
    /// Place e servidor do último `Joining game` (histórico de sessões).
    place_id: Option<i64>,
    job_id: Option<String>,
    destination: Option<JoinedDestination>,
    /// A conta com que o cliente entrou no jogo, pelo log (a última vista).
    logged_user_id: Option<i64>,
    /// A verificação "confirme que é humano" está na tela, esperando a pessoa.
    challenge: bool,
    /// O browser tracker id do launch que abriu este cliente, pelo log.
    browser_tracker_id: Option<String>,
    /// A última linha de erro do log, limpa (`log_error_text`): a autópsia.
    last_error: Option<String>,
    /// A entrada no jogo falhou (antes de entrar em algum): o código e quando.
    join_failure: Option<JoinFailure>,
    /// As últimas linhas lidas (cruas, cortadas): o "antes" do trecho de uma
    /// queda e o fim do log de um cliente que quebrou (Report a problem).
    tail: std::collections::VecDeque<String>,
    /// O trecho do log da queda de agora (cru; quem grava limpa).
    excerpt: Vec<String>,
    /// Quantas linhas depois da queda ainda entram no trecho.
    excerpt_after: usize,
}

/// Linhas antes e depois da queda que vão no trecho do log (Report a problem).
const EXCERPT_BEFORE: usize = 4;
const EXCERPT_AFTER: usize = 4;
/// Teto do trecho em memória (o histórico corta de novo ao gravar).
const EXCERPT_MAX_LINES: usize = 12;
/// Linhas do fim do log guardadas para o cliente que quebrou sem linha de queda.
const EXCERPT_TAIL_LINES: usize = 6;
/// Caracteres de cada linha crua guardada em memória.
const EXCERPT_RAW_LINE_CHARS: usize = 600;

fn excerpt_line(line: &str) -> String {
    line.chars().take(EXCERPT_RAW_LINE_CHARS).collect()
}

/// A entrada no jogo falhou (ideia 54): o código, quando a linha traz, e desde
/// quando. A reconexão (commands/reconnect.rs) decide o que fazer com ele.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JoinFailure {
    pub code: Option<u32>,
    pub since_ms: i64,
}

impl ClientLogSession {
    pub fn apply(&mut self, event: &ClientLogEvent, now_ms: i64) {
        match event {
            ClientLogEvent::JoinedGame { place_id, job_id } => {
                // Entrou num jogo (de novo): o que caiu antes já não vale.
                self.place_id = *place_id;
                self.job_id = job_id.clone();
                self.pending = None;
                self.drop = None;
                self.left = false;
                self.joined = true;
                self.last_teleport_ms = None;
                // Entrou: a verificação (se havia) passou.
                self.challenge = false;
                self.join_failure = None;
                // A conexão com este servidor ainda não abriu (ver `settle_link`).
                self.arriving_since = Some(now_ms);
                if !self.server_addresses.is_empty() {
                    self.previous_server_addresses = std::mem::take(&mut self.server_addresses);
                }
                self.arrival_failure = None;
                if self.link_down_since.is_some() {
                    self.link_down_since = Some(now_ms);
                }
                match (place_id, self.destination.as_mut()) {
                    (Some(place_id), _) => {
                        self.destination = Some(JoinedDestination {
                            place_id: *place_id,
                            job_id: job_id.clone(),
                            ..JoinedDestination::default()
                        });
                    }
                    // Servidor novo sem place na linha: o destino fica (é para
                    // lá que a reconexão volta), o servidor de antes não vale.
                    (None, Some(destination)) => {
                        destination.udmux_address = None;
                        destination.server_started_ms = None;
                    }
                    (None, None) => {}
                }
            }
            ClientLogEvent::ServerAddress { address } => {
                if let Some(destination) = self.destination.as_mut() {
                    destination.udmux_address = Some(address.clone());
                }
            }
            ClientLogEvent::ServerStarted { started_at_ms } => {
                if let Some(destination) = self.destination.as_mut() {
                    destination.server_started_ms = Some(*started_at_ms);
                }
            }
            ClientLogEvent::JoinedAs { user_id } => self.logged_user_id = Some(*user_id),
            ClientLogEvent::ChallengeShown => self.challenge = true,
            ClientLogEvent::ChallengeCompleted => self.challenge = false,
            ClientLogEvent::LaunchedWith { browser_tracker_id } => {
                self.browser_tracker_id = Some(browser_tracker_id.clone())
            }
            ClientLogEvent::JoinFailed { code } => {
                // Entrando num servidor (ou saindo de um, num teleporte) sem
                // conexão aceita: a falha é desta entrada.
                if self.joined && !self.left && (self.arriving_since.is_some() || self.link_down_since.is_some()) {
                    match self.arrival_failure.as_mut() {
                        Some(failure) => {
                            if failure.code.is_none() {
                                failure.code = *code;
                            }
                        }
                        None => {
                            self.arrival_failure = Some(JoinFailure {
                                code: *code,
                                since_ms: now_ms,
                            })
                        }
                    }
                }
                // Com a conexão de pé é a queda ou um teleporte recusado: nada.
                if !self.joined && !self.left {
                    match self.join_failure.as_mut() {
                        // A primeira linha marca a hora; o código pode vir depois.
                        Some(failure) => {
                            if failure.code.is_none() {
                                failure.code = *code;
                            }
                        }
                        None => {
                            self.join_failure = Some(JoinFailure {
                                code: *code,
                                since_ms: now_ms,
                            })
                        }
                    }
                }
            }
            ClientLogEvent::TeleportStarted => self.last_teleport_ms = Some(now_ms),
            ClientLogEvent::ConnectedToServer { address } => {
                if let Some(address) = address {
                    if !self.server_addresses.contains(address) {
                        self.server_addresses.push(address.clone());
                    }
                }
                // Chegou: o que o servidor antigo escreveu no caminho não vale.
                if self.arriving_since.is_some() || self.link_down_since.is_some() {
                    self.pending = None;
                    self.drop = None;
                }
                self.link_up = true;
                self.connected_once = true;
                self.link_down_since = None;
                self.arriving_since = None;
                self.arrival_failure = None;
            }
            ClientLogEvent::ConnectionClosed => self.close_link(now_ms),
            // Auditoria de 05/12/2026: um "Disconnect from" do servidor antigo
            // que chega depois da conexão nova não fecha nada.
            // Sem endereço conhecido do atual, conta, menos o do anterior.
            ClientLogEvent::DisconnectFrom { address } => {
                let current = if self.server_addresses.is_empty() {
                    !self.previous_server_addresses.contains(address)
                } else {
                    self.server_addresses.contains(address)
                };
                if current {
                    self.close_link(now_ms);
                }
            }
            ClientLogEvent::LeftVoluntarily => {
                self.left = true;
                self.link_down_since = None;
                self.arriving_since = None;
                self.arrival_failure = None;
            }
            ClientLogEvent::Disconnected { code, reason } => self.note_drop(ClientDrop {
                kind: DropKind::Disconnected,
                reason: Some(*reason),
                code: Some(*code),
                message: None,
                since_ms: now_ms,
            }),
            ClientLogEvent::Kicked { code, message } => self.note_drop(ClientDrop {
                kind: DropKind::Kicked,
                reason: None,
                code: *code,
                message: message.clone(),
                since_ms: now_ms,
            }),
            ClientLogEvent::ServerShutdown { code } => self.note_drop(ClientDrop {
                kind: DropKind::ServerShutdown,
                reason: None,
                code: Some(*code),
                message: None,
                since_ms: now_ms,
            }),
        }
    }

    fn close_link(&mut self, now_ms: i64) {
        if self.link_up {
            self.link_up = false;
            if !self.left {
                self.link_down_since = Some(now_ms);
            }
        }
    }

    fn note_drop(&mut self, drop: ClientDrop) {
        // Depois que a pessoa saiu, o que vier é a desmontagem da sessão.
        if self.left {
            return;
        }
        let existing = match (&mut self.pending, &mut self.drop) {
            (Some(pending), _) => pending,
            (None, Some(current)) => current,
            (None, None) => {
                self.pending = Some(drop);
                return;
            }
        };
        // A mensagem do kick pode vir numa linha separada do código.
        if drop.kind == DropKind::Kicked && existing.message.is_none() && drop.message.is_some() {
            existing.kind = DropKind::Kicked;
            existing.reason = None;
            existing.message = drop.message;
        }
    }

    /// Confirma a queda pendente: na hora, ou depois da carência se houve
    /// teleporte perto dela.
    pub fn settle(&mut self, now_ms: i64) {
        if let Some(pending) = &self.pending {
            // O teleporte, ou a entrada num servidor cuja conexão ainda não
            // abriu depois de outra (a linha pode ser do servidor antigo).
            let arriving = self.arriving_since.filter(|_| self.connected_once);
            let teleport = [self.last_teleport_ms, arriving]
                .into_iter()
                .flatten()
                .filter(|t| (pending.since_ms - t).abs() <= TELEPORT_GRACE_MS)
                .max();
            let ready = match teleport {
                Some(t) => now_ms - t.max(pending.since_ms) >= TELEPORT_GRACE_MS,
                None => true,
            };
            if ready {
                self.drop = self.pending.take();
                self.drop_source = None;
            }
        }
        self.settle_link(now_ms);
    }

    /// A queda que nenhuma linha de motivo contou: a conexão fechou e não
    /// voltou, a entrada falhou sem conectar, ou o `Joining game` nunca teve a
    /// conexão aceita (`LINK_DOWN_GRACE_MS`, `ARRIVAL_FAILURE_GRACE_MS`,
    /// `ARRIVAL_TIMEOUT_MS`).
    fn settle_link(&mut self, now_ms: i64) {
        if self.left || self.pending.is_some() || self.drop.is_some() {
            return;
        }
        let failed = self
            .arrival_failure
            .filter(|f| now_ms - f.since_ms >= ARRIVAL_FAILURE_GRACE_MS)
            .map(|f| (f.code, f.since_ms));
        let closed = self
            .link_down_since
            .filter(|since| now_ms - since >= LINK_DOWN_GRACE_MS)
            .map(|since| (None, since));
        let never_arrived = self
            .arriving_since
            .filter(|since| self.connected_once && now_ms - since >= ARRIVAL_TIMEOUT_MS)
            .map(|since| (None, since));
        let Some((code, since_ms)) = failed.or(closed).or(never_arrived) else {
            return;
        };
        self.drop = Some(ClientDrop {
            kind: DropKind::Disconnected,
            reason: Some(code.map_or(DropReason::Other, drop_reason_for_code)),
            code,
            message: None,
            since_ms,
        });
        self.drop_source = Some(DropDetection::ConnectionClosed);
        self.link_down_since = None;
        self.arriving_since = None;
        self.arrival_failure = None;
        // Sem linha de queda, o trecho do Report a problem é o fim do log.
        self.excerpt = self.tail.iter().cloned().collect();
        self.excerpt_after = EXCERPT_AFTER;
    }

    pub fn current_drop(&self) -> Option<&ClientDrop> {
        self.drop.as_ref()
    }

    /// Como a queda de agora foi percebida.
    pub fn drop_detection(&self) -> Option<DropDetection> {
        self.drop.as_ref().map(|_| self.drop_source.unwrap_or(DropDetection::Log))
    }

    /// O Roblox respondeu que a conta não está num jogo e o log não mostra
    /// queda nenhuma (reconnect.rs, `PresenceWatch`): vira queda, sem código.
    /// Só vale para quem o log dá como em jogo; um `Joining game` ou uma
    /// conexão aceita depois apaga, como em qualquer queda.
    pub fn note_out_of_game(&mut self, now_ms: i64) -> bool {
        if !self.in_game() {
            return false;
        }
        self.drop = Some(ClientDrop {
            kind: DropKind::Disconnected,
            reason: Some(DropReason::Other),
            code: None,
            message: None,
            since_ms: now_ms,
        });
        self.drop_source = Some(DropDetection::Presence);
        self.excerpt = self.tail.iter().cloned().collect();
        self.excerpt_after = EXCERPT_AFTER;
        true
    }

    /// Está num jogo agora: entrou, e depois disso não caiu nem saiu. É o
    /// sinal que a fila de launch espera antes da próxima conta (launch.rs).
    pub fn in_game(&self) -> bool {
        self.joined && !self.left && self.drop.is_none() && self.pending.is_none()
    }

    /// A tela "confirme que é humano" está esperando a pessoa (apareceu, e
    /// ainda não foi resolvida nem a conta entrou no jogo).
    pub fn challenge_pending(&self) -> bool {
        self.challenge
    }

    /// A conta com que o cliente entrou no jogo, se o log já disse.
    pub fn logged_user_id(&self) -> Option<i64> {
        self.logged_user_id
    }

    /// De qual launch é este log (`websiteBTId`), se ele já disse.
    pub fn browser_tracker_id(&self) -> Option<&str> {
        self.browser_tracker_id.as_deref()
    }

    /// Onde a conta entrou por último, se o log disse.
    pub fn destination(&self) -> Option<&JoinedDestination> {
        self.destination.as_ref()
    }

    /// A entrada no jogo falhou e o cliente ainda não entrou em nenhum.
    pub fn join_failure(&self) -> Option<JoinFailure> {
        self.join_failure
    }

    /// O processo terminou dentro de um jogo, sem sair e sem queda: fechou
    /// sozinho. Cliente que nunca entrou num jogo (preso no "só um Roblox
    /// aberto", por exemplo) não conta.
    pub fn ended_without_leaving(&self) -> bool {
        self.joined && !self.left && self.drop.is_none() && self.pending.is_none()
    }

    /// A última linha de erro que o log escreveu (autópsia, ideia 57).
    pub fn last_error(&self) -> Option<&str> {
        self.last_error.as_deref()
    }

    pub fn absorb(&mut self, text: &str, now_ms: i64) {
        let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
        for (index, line) in lines.iter().enumerate() {
            let line = *line;
            // As linhas logo depois da queda entram no trecho.
            let mut in_excerpt = false;
            if self.excerpt_after > 0 {
                self.excerpt_after -= 1;
                if self.excerpt.len() < EXCERPT_MAX_LINES {
                    self.excerpt.push(excerpt_line(line));
                }
                in_excerpt = true;
            }
            if let Some(error) = log_error_text(line) {
                self.last_error = Some(error);
            }
            if let Some(event) = classify_log_line(line) {
                let had_drop = self.pending.is_some() || self.drop.is_some();
                self.apply(&event, now_ms);
                // O texto da queda vai junto do código (relatório de quedas).
                if matches!(event, ClientLogEvent::Disconnected { .. } | ClientLogEvent::ServerShutdown { .. }) {
                    if let Some(message) = disconnect_message(line) {
                        self.note_drop_message(message);
                    }
                }
                match event {
                    ClientLogEvent::JoinedGame { .. } => {
                        self.excerpt.clear();
                        self.excerpt_after = 0;
                    }
                    ClientLogEvent::Disconnected { .. } | ClientLogEvent::Kicked { .. } | ClientLogEvent::ServerShutdown { .. } => {
                        let has_drop = self.pending.is_some() || self.drop.is_some();
                        if has_drop && !had_drop {
                            // Queda nova: algumas linhas de antes, a da queda e as seguintes.
                            let from_chunk = &lines[index.saturating_sub(EXCERPT_BEFORE)..index];
                            let from_tail = EXCERPT_BEFORE - from_chunk.len();
                            let skip = self.tail.len().saturating_sub(from_tail);
                            self.excerpt = self.tail.iter().skip(skip).cloned().collect();
                            self.excerpt.extend(from_chunk.iter().map(|l| excerpt_line(l)));
                            self.excerpt.push(excerpt_line(line));
                            self.excerpt_after = EXCERPT_AFTER;
                        } else if has_drop && !in_excerpt && self.excerpt.len() < EXCERPT_MAX_LINES {
                            // Outra linha da mesma queda (a mensagem do kick, o código).
                            self.excerpt.push(excerpt_line(line));
                        }
                    }
                    _ => {}
                }
            }
        }
        for line in lines.iter().skip(lines.len().saturating_sub(EXCERPT_TAIL_LINES)) {
            if self.tail.len() == EXCERPT_TAIL_LINES {
                self.tail.pop_front();
            }
            self.tail.push_back(excerpt_line(line));
        }
    }

    /// As linhas do log em volta da queda de agora (cruas). Cliente que quebrou
    /// ou fechou sozinho (`crashed`) não tem linha de queda: vale o fim do log.
    pub fn drop_excerpt(&self, crashed: bool) -> Option<Vec<String>> {
        let lines: Vec<String> = if crashed {
            self.tail.iter().cloned().collect()
        } else if self.pending.is_some() || self.drop.is_some() {
            self.excerpt.clone()
        } else {
            Vec::new()
        };
        (!lines.is_empty()).then_some(lines)
    }

    /// Põe o texto na queda vista (a primeira linha com texto vale).
    fn note_drop_message(&mut self, message: String) {
        if self.left {
            return;
        }
        if let Some(drop) = self.pending.as_mut().or(self.drop.as_mut()) {
            if drop.message.is_none() {
                drop.message = Some(message);
            }
        }
    }
}

/// Quantos bytes de `bytes` formam linhas completas (até o último `\n`). Um
/// pedaço cheio sem quebra de linha segue assim mesmo, para não travar.
fn complete_line_bytes(bytes: &[u8], max: u64) -> usize {
    match bytes.iter().rposition(|b| *b == b'\n') {
        Some(last_newline) => last_newline + 1,
        None if bytes.len() as u64 >= max => bytes.len(),
        None => 0,
    }
}

/// O cliente que o app abriu para `expected_user_id` entrou no jogo como
/// **outra** conta? Devolve a conta que o log mostrou (`userid:` da linha
/// `[FLog::GameJoinLoadTime]`). Acontece quando o Roblox reaproveita a sessão
/// de outra conta (cookie trocado, login feito à mão no cliente). Cliente
/// adotado do site nunca conta: ele foi reconhecido justamente por essa linha,
/// e a identificação manual é decisão da pessoa. Nada aqui fecha o cliente —
/// ele pode ser a conta principal de quem usa o app.
pub fn wrong_account(expected_user_id: i64, logged_user_id: Option<i64>, adopted: bool) -> Option<i64> {
    if adopted || expected_user_id <= 0 {
        return None;
    }
    logged_user_id.filter(|logged| *logged != expected_user_id)
}

/// O log lido por um cliente é de **outro** launch? Devolve o browser tracker
/// id que o log mostrou quando não é o da URL que o app usou para esta conta.
/// Cada conta tem o seu (`browserTrackerId` salvo), então o log de outra conta
/// nunca bate. Sem o id dos dois lados (old join, cliente do site) não dá para
/// dizer: `None`, e o log fica.
pub fn log_from_another_launch(expected: &str, seen: Option<&str>, adopted: bool) -> Option<String> {
    if adopted || expected.is_empty() {
        return None;
    }
    seen.filter(|seen| *seen != expected).map(str::to_string)
}

/// Um cliente que o app acompanha, como o tracker diz.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrackedClient {
    pub user_id: i64,
    pub pid: u32,
    /// Aberto pelo site e reconhecido: só aviso na tela, nunca ação.
    pub adopted: bool,
    /// O nome que vai no título da janela (já mascarado com os nomes
    /// ocultos). `None`: opção desligada — o título volta a ser "Roblox".
    pub window_label: Option<String>,
    /// O browser tracker id que foi na URL de launch (vazio: não se sabe).
    pub browser_tracker_id: String,
}

// ── Nome da conta no título da janela ──────────────────────────────────────

/// O título que o Roblox põe na janela do cliente em jogo.
pub const ROBLOX_WINDOW_TITLE: &str = "Roblox";
/// O que a tela mostra no lugar de um nome escondido por inteiro (igual a
/// `HIDDEN_NAME` em src/utils/accountName.ts).
const HIDDEN_ACCOUNT_NAME: &str = "************";

/// Espelho de `maskAccountName` (src/utils/accountName.ts), com a mesma conta
/// de letras do JavaScript (unidades UTF-16): com os nomes ocultos, a barra de
/// tarefas não pode mostrar mais do que a tela do app. Os dois lados leem os
/// mesmos casos de `src/utils/accountNameCases.json`.
pub fn mask_account_name(name: &str, hidden: bool, preview_letters: i64) -> String {
    if !hidden {
        return name.to_string();
    }
    let units: Vec<u16> = name.encode_utf16().collect();
    if preview_letters > 0 && (preview_letters as usize) < units.len() {
        let mut shown = String::from_utf16_lossy(&units[..preview_letters as usize]);
        shown.push_str("********");
        return shown;
    }
    HIDDEN_ACCOUNT_NAME.to_string()
}

/// Alias || Username, mascarado como a tela do app mostra.
pub fn window_account_label(alias: &str, username: &str, hidden: bool, preview_letters: i64) -> String {
    let raw = if alias.is_empty() { username } else { alias };
    mask_account_name(raw, hidden, preview_letters)
}

/// Alias || Username **sem máscara**: só o caminho do celular usa (o celular é
/// do dono; decisão de 09/12/2026). Tela do PC, registro e Discord seguem em
/// [`window_account_label`].
pub fn phone_account_label(alias: &str, username: &str) -> String {
    if alias.is_empty() { username } else { alias }.to_string()
}

/// Entre o nome da conta e "Roblox" no título.
const WINDOW_TITLE_SEPARATOR: &str = " — ";

/// `<conta> — Roblox`. O nome vem primeiro (decisão do dono, 10/10/2026): ao
/// passar o mouse na barra de tarefas, o Windows mostra o começo do título, e
/// o nome aparece inteiro.
pub fn client_window_title(label: &str) -> String {
    format!("{label}{WINDOW_TITLE_SEPARATOR}{ROBLOX_WINDOW_TITLE}")
}

/// O mesmo título na ordem que a versão anterior punha (`Roblox — <conta>`).
/// Uma janela renomeada por ela e ainda aberta depois da atualização tem que
/// ser reconhecida como nossa (e passar para a ordem nova), não como título
/// estranho para as regras do Watcher.
fn previous_order_title(desired: &str) -> Option<String> {
    let label = desired.strip_suffix(&format!("{WINDOW_TITLE_SEPARATOR}{ROBLOX_WINDOW_TITLE}"))?;
    Some(format!("{ROBLOX_WINDOW_TITLE}{WINDOW_TITLE_SEPARATOR}{label}"))
}

/// O título como o Roblox o pôs: se o atual é o que o app pôs (ou poria agora,
/// depois de reabrir, inclusive na ordem da versão anterior), vale "Roblox". As
/// regras do Watcher que olham o título (título esperado, beta, sem conexão)
/// comparam isto, nunca o nome da conta.
pub fn effective_client_title<'a>(current: &'a str, applied: Option<&str>, desired: Option<&str>) -> &'a str {
    let ours = !current.is_empty()
        && (applied == Some(current)
            || desired == Some(current)
            || desired.and_then(previous_order_title).as_deref() == Some(current));
    if ours {
        ROBLOX_WINDOW_TITLE
    } else {
        current
    }
}

/// O título a pôr agora, se precisar mudar. Só mexe numa janela que está com o
/// título normal do Roblox (ou o nosso): se o Roblox mostra outra coisa (erro,
/// beta), deixa como está, para as regras do Watcher continuarem vendo.
pub fn plan_window_title(current: &str, applied: Option<&str>, desired: Option<&str>) -> Option<String> {
    if effective_client_title(current, applied, desired) != ROBLOX_WINDOW_TITLE {
        return None;
    }
    let want = desired.unwrap_or(ROBLOX_WINDOW_TITLE);
    (current != want).then(|| want.to_string())
}

/// O que o monitor precisa do sistema (dublê nos testes).
pub trait ClientHealthOs {
    /// Os PIDs dos clientes abertos. `None` quando o Windows não deu a foto
    /// dos processos: "não sei" nunca é "todos fecharam".
    fn alive_pids(&self) -> Option<HashSet<u32>>;
    /// PID → log, para os PIDs sem log. `taken`: logs que já têm dono.
    fn locate_logs(&self, pids: &[u32], taken: &HashSet<std::path::PathBuf>) -> HashMap<u32, std::path::PathBuf>;
    fn read_log(&self, path: &std::path::Path, offset: u64, max: u64) -> Option<Vec<u8>>;
    /// O próprio app fechou este PID (Fechar, Auto Rejoin, Watcher…).
    fn terminated_by_app(&self, pid: u32) -> bool;
    /// Janela principal do cliente (HWND como número).
    fn main_window(&self, pid: u32) -> Option<isize>;
    fn window_title(&self, hwnd: isize) -> String;
    fn set_window_title(&self, hwnd: isize, title: &str) -> bool;
    /// A janela está "Não respondendo" (`IsHungAppWindow`).
    fn is_hung(&self, hwnd: isize) -> bool;
    /// Títulos das janelas visíveis do processo: a caixa de erro do Roblox é
    /// uma janela à parte da principal.
    fn window_titles(&self, pid: u32) -> Vec<String>;
    /// O app fechou este PID porque ele estava doente (travado, memória,
    /// sem conexão). Conta como queda: a reconexão é quem traz de volta.
    fn closed_as_unhealthy(&self, pid: u32) -> bool;
    /// As caixas de diálogo (`#32770`) visíveis do processo, com título e texto.
    fn error_dialogs(&self, pid: u32) -> Vec<ClientDialog>;
    /// O Roblox gravou um crash dump desde `since_ms`? Só sim ou não: o
    /// caminho e o arquivo nunca saem daqui.
    fn crash_dump_since(&self, since_ms: i64) -> bool;
}

/// A caixa que o Roblox abre quando o cliente quebra ("An unexpected error
/// occurred and Roblox needs to quit"). O processo fica vivo até alguém clicar
/// em OK: sem isto a conta seguia "em jogo" com o jogo já morto. Título
/// **exato**: o app põe `<apelido> — Roblox` nas janelas, e um apelido
/// "Roblox Crash" não pode virar queda.
pub fn is_crash_dialog_title(title: &str) -> bool {
    let title = title.trim();
    title.eq_ignore_ascii_case("Roblox Crash")
        || title.to_ascii_lowercase().starts_with("an unexpected error occurred")
}

/// Abaixo disto (e de 10% do total) um cliente novo não cabe: cada cliente do
/// Roblox pede de 1 a 2 GB.
pub const LOW_MEMORY_FLOOR_MB: u64 = 2_048;

/// Abaixo disto (ou de 5% da RAM, o menor) a memória está **crítica**: abrir
/// mais um cliente derruba os outros (relato de 05/12/2026: 24 clientes em
/// 32 GB, quedas com 6 MB livres). Aí até "Open anyway" e a reconexão esperam
/// mais, sempre com teto (regra nº 1).
pub const CRITICAL_MEMORY_FLOOR_MB: u64 = 1_024;

/// Quão apertada está a memória do Windows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MemoryPressure {
    Ok,
    /// Abaixo de `LOW_MEMORY_FLOOR_MB` (ou 10%): `tight_memory`.
    Tight,
    /// Abaixo de `CRITICAL_MEMORY_FLOOR_MB` (ou 5%).
    Critical,
}

/// O nível a partir do (livre, total) que `tight_memory` devolveu.
pub fn memory_pressure_of(tight: Option<(u64, u64)>) -> MemoryPressure {
    match tight {
        None => MemoryPressure::Ok,
        Some((free_mb, total_mb)) if total_mb > 0 && free_mb < (total_mb / 20).min(CRITICAL_MEMORY_FLOOR_MB) => {
            MemoryPressure::Critical
        }
        Some(_) => MemoryPressure::Tight,
    }
}

fn memory_figures_are_tight(free_mb: u64, total_mb: u64) -> bool {
    total_mb > 0 && free_mb < (total_mb / 10).min(LOW_MEMORY_FLOOR_MB)
}

/// O Windows está quase sem memória? Devolve (livre, total) em MB do que
/// faltou. Olha a memória física e a confirmada (RAM + arquivo de paginação):
/// é a confirmada que, ao acabar, faz o programa quebrar, mesmo com RAM livre.
pub fn tight_memory(physical: (u64, u64), commit: (u64, u64)) -> Option<(u64, u64)> {
    if memory_figures_are_tight(commit.0, commit.1) {
        Some(commit)
    } else if memory_figures_are_tight(physical.0, physical.1) {
        Some(physical)
    } else {
        None
    }
}

/// A memória do Windows quando uma conta caiu (relatório de quedas): a RAM
/// livre e total, em MB, e se estava apertada (`tight_memory`, física ou
/// confirmada).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MemoryAtDrop {
    pub free_mb: u64,
    pub total_mb: u64,
    pub tight: bool,
}

/// O retrato que explica a queda, das duas últimas passadas (física e
/// confirmada, `(livre, total)` em MB). Quando o monitor vê o cliente morto a
/// memória dele já voltou: vale o pior das duas — a RAM livre mais baixa, e
/// apertada se alguma estava. Puro.
pub fn memory_at_drop(readings: &[Option<((u64, u64), (u64, u64))>]) -> Option<MemoryAtDrop> {
    let known: Vec<&((u64, u64), (u64, u64))> = readings.iter().flatten().filter(|(p, _)| p.1 > 0).collect();
    let worst = known.iter().min_by_key(|(physical, _)| physical.0)?;
    Some(MemoryAtDrop {
        free_mb: worst.0 .0,
        total_mb: worst.0 .1,
        tight: known.iter().any(|(physical, commit)| tight_memory(*physical, *commit).is_some()),
    })
}

#[derive(Debug, Clone)]
struct ClientHealthEntry {
    pid: u32,
    adopted: bool,
    log: Option<std::path::PathBuf>,
    offset: u64,
    next_locate_ms: i64,
    session: ClientLogSession,
    crashed: Option<ClientDrop>,
    /// Como o `crashed` foi percebido (relatório de quedas).
    crash_source: Option<DropDetection>,
    exit_seen: bool,
    reported: Option<ClientDrop>,
    /// O título que o app pôs na janela (para reconhecê-lo depois).
    applied_title: Option<String>,
    hung: HungWatch,
    not_responding: bool,
    /// A conta que o log mostrou, quando é outra (ver `wrong_account`).
    wrong_account: Option<i64>,
    /// A verificação pendente que já virou aviso (para avisar uma vez só).
    challenge_reported: bool,
    /// O browser tracker id do launch deste cliente (ver `TrackedClient`).
    browser_tracker_id: String,
    /// Logs que este cliente leu e eram de outro launch: nunca mais são dele.
    foreign_logs: HashSet<std::path::PathBuf>,
    /// Quando o monitor viu este processo pela primeira vez.
    first_seen_ms: i64,
    /// A autópsia da queda `crashed` (caixa de erro, fechou sozinho).
    autopsy: Option<DropAutopsy>,
}

impl ClientHealthEntry {
    fn new(client: &TrackedClient, now_ms: i64) -> Self {
        Self {
            first_seen_ms: now_ms,
            autopsy: None,
            pid: client.pid,
            adopted: client.adopted,
            log: None,
            offset: 0,
            next_locate_ms: 0,
            session: ClientLogSession::default(),
            crashed: None,
            crash_source: None,
            exit_seen: false,
            reported: None,
            applied_title: None,
            hung: HungWatch::default(),
            not_responding: false,
            wrong_account: None,
            challenge_reported: false,
            browser_tracker_id: client.browser_tracker_id.clone(),
            foreign_logs: HashSet::new(),
        }
    }

    /// Larga o log (era de outro launch) e volta a procurar o seu. A janela
    /// (título, travamento) é deste processo e fica como está.
    fn forget_log(&mut self) {
        if let Some(path) = self.log.take() {
            self.foreign_logs.insert(path);
        }
        self.offset = 0;
        self.next_locate_ms = 0;
        self.session = ClientLogSession::default();
        self.crashed = None;
        self.crash_source = None;
        self.autopsy = None;
        self.exit_seen = false;
        self.wrong_account = None;
        self.challenge_reported = false;
    }

    fn current_drop(&self) -> Option<&ClientDrop> {
        self.crashed.as_ref().or(self.session.current_drop())
    }

    /// Como a queda de agora foi percebida.
    fn drop_detection(&self) -> Option<DropDetection> {
        if self.crashed.is_some() {
            self.crash_source
        } else {
            self.session.drop_detection()
        }
    }

    fn mark_crashed(&mut self, now_ms: i64, source: DropDetection) {
        self.crashed = Some(crashed_drop(now_ms));
        self.crash_source = Some(source);
    }

    /// Quebrou ou fechou sozinho: a queda leva a autópsia (ideias 37 e 57) —
    /// a caixa de erro (se houve), a última linha de erro do log, quanto
    /// tempo rodou e se o Roblox gravou um crash dump nesse tempo.
    fn mark_crashed_alone(
        &mut self,
        os: &dyn ClientHealthOs,
        now_ms: i64,
        source: DropDetection,
        dialog: Option<&ClientDialog>,
    ) {
        self.mark_crashed(now_ms, source);
        // O título que o app pôs (nome da conta) nunca vai para o histórico.
        let title = dialog
            .map(|d| d.title.trim())
            .filter(|t| !t.is_empty() && self.applied_title.as_deref() != Some(*t))
            .and_then(clean_dialog_text);
        self.autopsy = Some(DropAutopsy {
            dialog_title: title,
            dialog_text: dialog.and_then(|d| clean_dialog_text(&d.text)),
            last_log_error: self.session.last_error().map(str::to_string),
            ran_ms: Some((now_ms - self.first_seen_ms).max(0)),
            crash_dump: Some(os.crash_dump_since(self.first_seen_ms)),
        });
    }
}

/// O que a Sessão e o Watcher leem de um cliente.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClientHealthView {
    pub pid: u32,
    /// O log do cliente foi achado: a queda vem dele, não do título da janela.
    pub log_found: bool,
    pub drop: Option<ClientDrop>,
    /// O título que o app pôs na janela (nome da conta), se pôs.
    pub window_title: Option<String>,
    /// A janela está "Não respondendo" há 30 s ou mais (só clientes do app).
    pub not_responding: bool,
    /// Está num jogo agora (o log disse que entrou, e não caiu nem saiu).
    pub in_game: bool,
    /// O cliente entrou como outra conta do Roblox (a do log). Só clientes que
    /// o app abriu; o cliente continua aberto.
    pub wrong_account_user_id: Option<i64>,
    /// O servidor em que está: região (pelo IP público) e desde quando está no
    /// ar. `None` enquanto o log não disse nada do servidor.
    pub server: Option<ClientServerView>,
    /// A tela "confirme que é humano" do Roblox está esperando a pessoa.
    pub challenge: bool,
    /// Onde entrou por último — só para a reconexão, não vai para a tela.
    #[serde(skip)]
    pub destination: Option<JoinedDestination>,
    /// O processo terminou (e o monitor viu).
    #[serde(skip)]
    pub exited: bool,
}

/// O servidor de um cliente, como a Sessão mostra: a região já formatada por
/// `General.ServerRegionFormat` (quando a geolocalização respondeu) e quando o
/// servidor subiu. Nada aqui chama a API do Roblox: tudo vem do log, e a região
/// da geolocalização com cache (`lookup_ip_region`).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClientServerView {
    pub region: Option<String>,
    pub started_at_ms: Option<i64>,
}

/// O que se sabe do servidor pelo destino, ainda sem a região.
pub fn server_view_of(destination: Option<&JoinedDestination>) -> Option<ClientServerView> {
    let destination = destination?;
    if destination.udmux_address.is_none() && destination.server_started_ms.is_none() {
        return None;
    }
    Some(ClientServerView {
        region: None,
        started_at_ms: destination.server_started_ms,
    })
}

/// Região de um IP de servidor, para a Sessão.
#[derive(Debug, Clone, PartialEq)]
pub enum ServerRegionLookup {
    /// Consulta em andamento (desde quando).
    Pending { since_ms: i64 },
    Resolved(crate::api::roblox::IpRegion),
    /// A geolocalização não respondeu: tenta de novo depois de `SERVER_REGION_RETRY_MS`.
    Failed { at_ms: i64 },
}

/// Falha na geolocalização: espera isto antes de perguntar de novo pelo IP.
pub const SERVER_REGION_RETRY_MS: i64 = 10 * 60 * 1000;
/// Consulta pendurada há mais que isto pode ser refeita (o pedido tem teto de
/// 10 s por serviço; isto só cobre uma tarefa perdida).
const SERVER_REGION_PENDING_MAX_MS: i64 = 60_000;
/// Teto de consultas novas por passada do monitor.
pub const SERVER_REGION_LOOKUPS_PER_TICK: usize = 2;

/// A geolocalização disse onde fica (e não só devolveu o IP).
fn region_has_location(region: &crate::api::roblox::IpRegion) -> bool {
    !region.city.trim().is_empty() || !region.country_code.trim().is_empty()
}

/// Os IPs de servidor que ainda precisam de região, sem repetir e só públicos.
pub fn server_addresses_to_locate(
    views: &HashMap<i64, ClientHealthView>,
    lookups: &HashMap<String, ServerRegionLookup>,
    now_ms: i64,
) -> Vec<String> {
    let mut wanted: Vec<String> = Vec::new();
    let mut ids: Vec<&i64> = views.keys().collect();
    ids.sort();
    for id in ids {
        let Some(address) = views[id]
            .destination
            .as_ref()
            .and_then(|d| d.udmux_address.as_deref())
        else {
            continue;
        };
        if !crate::api::roblox::is_public_ip(address) || wanted.iter().any(|w| w == address) {
            continue;
        }
        let due = match lookups.get(address) {
            None => true,
            Some(ServerRegionLookup::Resolved(_)) => false,
            Some(ServerRegionLookup::Pending { since_ms }) => now_ms - since_ms >= SERVER_REGION_PENDING_MAX_MS,
            Some(ServerRegionLookup::Failed { at_ms }) => now_ms - at_ms >= SERVER_REGION_RETRY_MS,
        };
        if due {
            wanted.push(address.to_string());
        }
    }
    wanted
}

/// O resultado de uma consulta, como fica guardado.
pub fn server_region_outcome(region: crate::api::roblox::IpRegion, now_ms: i64) -> ServerRegionLookup {
    if region_has_location(&region) {
        ServerRegionLookup::Resolved(region)
    } else {
        ServerRegionLookup::Failed { at_ms: now_ms }
    }
}

/// Põe a região já conhecida no servidor de cada retrato.
pub fn apply_server_regions(
    views: &mut HashMap<i64, ClientHealthView>,
    lookups: &HashMap<String, ServerRegionLookup>,
    template: &str,
) {
    for view in views.values_mut() {
        let address = view.destination.as_ref().and_then(|d| d.udmux_address.clone());
        let (Some(server), Some(address)) = (view.server.as_mut(), address) else {
            continue;
        };
        if let Some(ServerRegionLookup::Resolved(region)) = lookups.get(&address) {
            server.region = Some(crate::api::roblox::format_region(region, template));
        }
    }
}

/// Retrato de um cliente para o histórico de sessões: o jogo em que está, se
/// caiu, se a pessoa saiu e se o processo já terminou.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientSessionSnapshot {
    pub pid: u32,
    pub place_id: Option<i64>,
    pub job_id: Option<String>,
    pub drop: Option<ClientDrop>,
    pub left: bool,
    pub exited: bool,
    /// Região do servidor, já formatada (a passada a preenche com o que a
    /// geolocalização respondeu; o monitor sozinho não sabe).
    pub region: Option<String>,
    /// Como a queda (`drop`) foi percebida.
    pub drop_detected: Option<DropDetection>,
    /// A autópsia, quando o cliente quebrou ou fechou sozinho.
    pub autopsy: Option<DropAutopsy>,
    /// As linhas do log em volta da queda, cruas (o histórico limpa ao gravar).
    pub log_excerpt: Option<Vec<String>>,
}

/// Quanto tempo a janela fica "Não respondendo" antes de o app avisar (e de
/// o Watcher poder fechá-la, se a opção estiver ligada).
pub const HUNG_THRESHOLD_MS: i64 = 30_000;

/// Desde quando a janela não responde. O Windows já só chama de travada a
/// janela que passou 5 s sem tratar mensagens (`IsHungAppWindow`); os 30 s
/// daqui tiram do caminho a carga de um jogo pesado.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HungWatch {
    since_ms: Option<i64>,
}

impl HungWatch {
    pub fn update(&mut self, hung: bool, now_ms: i64) {
        if hung {
            self.since_ms.get_or_insert(now_ms);
        } else {
            self.since_ms = None;
        }
    }

    pub fn is_not_responding(&self, now_ms: i64) -> bool {
        self.since_ms
            .is_some_and(|since| now_ms - since >= HUNG_THRESHOLD_MS)
    }
}

/// Mudança que vira evento e linha no Console.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HealthNotice {
    Dropped {
        user_id: i64,
        drop: ClientDrop,
        adopted: bool,
    },
    /// A conta voltou a um jogo depois de uma queda.
    Recovered { user_id: i64 },
    /// A janela ficou (ou deixou de ficar) "Não respondendo" por 30 s.
    NotResponding { user_id: i64, not_responding: bool },
    /// O cliente aberto para `user_id` entrou como `logged_user_id`.
    WrongAccount { user_id: i64, logged_user_id: i64 },
    /// O log que este cliente lia era de outro launch: largado, e o certo
    /// volta a ser procurado.
    ForeignLog { user_id: i64 },
    /// A verificação "confirme que é humano" apareceu (`pending`) ou saiu da
    /// tela (resolvida, entrou no jogo ou o cliente fechou).
    /// `resolved`: saiu porque a pessoa resolveu (ou a conta entrou no jogo),
    /// não porque o cliente fechou com ela na tela.
    Challenge { user_id: i64, pending: bool, resolved: bool },
}

fn crashed_drop(now_ms: i64) -> ClientDrop {
    ClientDrop {
        kind: DropKind::Crashed,
        reason: None,
        code: None,
        message: None,
        since_ms: now_ms,
    }
}

/// Lê o que o cliente escreveu no log desde a última passada.
fn read_new_log_lines(os: &dyn ClientHealthOs, entry: &mut ClientHealthEntry, now_ms: i64) {
    let Some(path) = entry.log.clone() else {
        return;
    };
    if let Some(bytes) = os.read_log(&path, entry.offset, CLIENT_LOG_READ_MAX) {
        let consumed = complete_line_bytes(&bytes, CLIENT_LOG_READ_MAX);
        if consumed > 0 {
            entry
                .session
                .absorb(&String::from_utf8_lossy(&bytes[..consumed]), now_ms);
            entry.offset += consumed as u64;
        }
    }
}

#[derive(Debug, Default)]
pub struct ClientHealthMonitor {
    entries: HashMap<i64, ClientHealthEntry>,
    /// Logs que um cliente largou por serem de outro launch, pelo browser
    /// tracker id que mostraram: o cliente daquele launch os pega direto.
    handed_back: HashMap<String, std::path::PathBuf>,
}

impl ClientHealthMonitor {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn tick(
        &mut self,
        os: &dyn ClientHealthOs,
        tracked: &[TrackedClient],
        now_ms: i64,
    ) -> Vec<HealthNotice> {
        let mut notices = Vec::new();
        if tracked.is_empty() && self.entries.is_empty() {
            return notices;
        }
        // Sem foto dos processos, esta passada não decide nada (nem queda, nem
        // saída): se tratasse a lista vazia como "todos fecharam", a reconexão
        // relançaria clientes vivos. A seguinte vê como as coisas estão.
        let Some(alive) = os.alive_pids() else {
            return notices;
        };
        // Quem limpa o tracker (Watcher, launch) pode passar antes daqui. O
        // cliente que morreu assim ainda é visto uma última vez: sem isso a
        // queda sumia e a reconexão nem começava (relatos de 08/11/2026).
        let forgotten: Vec<TrackedClient> = self
            .entries
            .iter()
            .filter(|(uid, entry)| {
                !entry.exit_seen && !alive.contains(&entry.pid) && !tracked.iter().any(|t| t.user_id == **uid)
            })
            .map(|(uid, entry)| TrackedClient {
                user_id: *uid,
                pid: entry.pid,
                adopted: entry.adopted,
                window_label: None,
                browser_tracker_id: entry.browser_tracker_id.clone(),
            })
            .collect();
        let tracked: Vec<TrackedClient> = tracked.iter().cloned().chain(forgotten).collect();
        let tracked = tracked.as_slice();
        // Conta que saiu do tracker, ou que trocou de PID, começa do zero.
        self.entries.retain(|uid, entry| {
            tracked
                .iter()
                .any(|t| t.user_id == *uid && t.pid == entry.pid)
        });
        if tracked.is_empty() {
            return notices;
        }
        for client in tracked {
            let entry = self
                .entries
                .entry(client.user_id)
                .or_insert_with(|| ClientHealthEntry::new(client, now_ms));
            entry.adopted = client.adopted;
            entry.browser_tracker_id = client.browser_tracker_id.clone();
        }

        // Log devolvido por outro cliente: vai direto para o launch dele.
        if !self.handed_back.is_empty() {
            for entry in self.entries.values_mut() {
                if entry.log.is_some() || entry.browser_tracker_id.is_empty() {
                    continue;
                }
                if let Some(path) = self.handed_back.remove(&entry.browser_tracker_id) {
                    entry.log = Some(path);
                }
            }
            let live: HashSet<&str> = self.entries.values().map(|e| e.browser_tracker_id.as_str()).collect();
            self.handed_back.retain(|id, _| live.contains(id.as_str()));
        }

        let taken: HashSet<std::path::PathBuf> =
            self.entries.values().filter_map(|e| e.log.clone()).collect();
        let need: Vec<u32> = self
            .entries
            .values()
            .filter(|e| e.log.is_none() && alive.contains(&e.pid) && now_ms >= e.next_locate_ms)
            .map(|e| e.pid)
            .collect();
        if !need.is_empty() {
            let found = os.locate_logs(&need, &taken);
            for entry in self.entries.values_mut() {
                if !need.contains(&entry.pid) {
                    continue;
                }
                match found.get(&entry.pid).filter(|path| !entry.foreign_logs.contains(*path)) {
                    Some(path) => entry.log = Some(path.clone()),
                    None => entry.next_locate_ms = now_ms + CLIENT_LOG_RETRY_MS,
                }
            }
        }

        for client in tracked {
            let Some(entry) = self.entries.get_mut(&client.user_id) else {
                continue;
            };
            if alive.contains(&entry.pid) {
                read_new_log_lines(os, entry, now_ms);
                if take_out_of_game_report(client.user_id, entry.pid) && !entry.adopted {
                    entry.session.note_out_of_game(now_ms);
                }
                if entry.crashed.is_none() {
                    // Qualquer caixa de erro do cliente é queda (ideia 37); a
                    // "Roblox Crash" continua com o nome dela.
                    let dialogs = os.error_dialogs(entry.pid);
                    let crash_box = dialogs.iter().find(|d| is_crash_dialog_title(&d.title)).cloned().or_else(|| {
                        os.window_titles(entry.pid)
                            .into_iter()
                            .find(|title| is_crash_dialog_title(title))
                            .map(|title| ClientDialog { title, text: String::new() })
                    });
                    if let Some(dialog) = crash_box {
                        entry.mark_crashed_alone(os, now_ms, DropDetection::CrashDialog, Some(&dialog));
                    } else if let Some(dialog) = dialogs.first() {
                        entry.mark_crashed_alone(os, now_ms, DropDetection::ErrorDialog, Some(dialog));
                    }
                }
            } else if !entry.exit_seen {
                entry.exit_seen = true;
                // O que ele escreveu nos últimos 2 s: fechar a janela escreve a
                // saída e termina antes da passada seguinte.
                read_new_log_lines(os, entry, now_ms);
                // Sem log não dá para saber se a pessoa fechou a janela: não chuta.
                let closed_alone = entry.log.is_some()
                    && entry.session.ended_without_leaving()
                    && !os.terminated_by_app(entry.pid);
                let closed_unhealthy = entry.session.current_drop().is_none() && os.closed_as_unhealthy(entry.pid);
                if entry.crashed.is_none() && closed_unhealthy {
                    entry.mark_crashed(now_ms, DropDetection::ClosedByApp);
                } else if entry.crashed.is_none() && closed_alone {
                    entry.mark_crashed_alone(os, now_ms, DropDetection::ProcessEnded, None);
                }
            }
            entry.session.settle(now_ms);

            // O log é de outro launch (o casamento log → processo errou): ele
            // volta para quem é dele, e este cliente procura o seu de novo.
            // Nunca vira "entrou como outra conta".
            if let Some(other) = log_from_another_launch(
                &entry.browser_tracker_id,
                entry.session.browser_tracker_id(),
                entry.adopted,
            ) {
                if let Some(path) = entry.log.clone() {
                    self.handed_back.insert(other, path);
                }
                entry.forget_log();
                notices.push(HealthNotice::ForeignLog { user_id: client.user_id });
                continue;
            }

            // Entrou como outra conta: avisa uma vez (por conta vista no log).
            let wrong = wrong_account(client.user_id, entry.session.logged_user_id(), entry.adopted);
            if let Some(logged_user_id) = wrong.filter(|_| wrong != entry.wrong_account) {
                notices.push(HealthNotice::WrongAccount {
                    user_id: client.user_id,
                    logged_user_id,
                });
            }
            entry.wrong_account = wrong;

            // Verificação do Roblox na tela: avisa quando aparece e quando sai.
            let still_on_screen = entry.session.challenge_pending();
            let challenge = !entry.exit_seen && still_on_screen;
            if challenge != entry.challenge_reported {
                notices.push(HealthNotice::Challenge {
                    user_id: client.user_id,
                    pending: challenge,
                    resolved: !still_on_screen,
                });
                entry.challenge_reported = challenge;
            }

            let window = alive
                .contains(&entry.pid)
                .then(|| os.main_window(entry.pid))
                .flatten();
            let hung = window.is_some_and(|hwnd| os.is_hung(hwnd));
            // "Não respondendo" só nos clientes que o app abriu: o do site é
            // da pessoa, e o app não tem o que fazer com ele.
            let was_not_responding = entry.not_responding;
            entry.hung.update(hung && !entry.adopted, now_ms);
            let not_responding = entry.hung.is_not_responding(now_ms);
            entry.not_responding = not_responding;
            if not_responding != was_not_responding {
                notices.push(HealthNotice::NotResponding {
                    user_id: client.user_id,
                    not_responding,
                });
            }
            // Janela travada: nem o título se mexe (só volta a conferir quando
            // ela responder).
            if let (Some(hwnd), false) = (window, hung) {
                Self::apply_window_title(os, entry, hwnd, client.window_label.as_deref());
            }

            let current = entry.current_drop().cloned();
            let changed = match (&current, &entry.reported) {
                (Some(now), Some(before)) => !now.same_drop(before),
                (None, None) => false,
                _ => true,
            };
            if changed {
                match &current {
                    Some(drop) => notices.push(HealthNotice::Dropped {
                        user_id: client.user_id,
                        drop: drop.clone(),
                        adopted: entry.adopted,
                    }),
                    None => notices.push(HealthNotice::Recovered {
                        user_id: client.user_id,
                    }),
                }
            }
            entry.reported = current;
        }
        notices
    }

    /// Põe (ou tira) o nome da conta no título. O Roblox pode trocar o título
    /// de volta (teleporte): cada passada confere e põe de novo — ler o título
    /// não custa nada.
    fn apply_window_title(
        os: &dyn ClientHealthOs,
        entry: &mut ClientHealthEntry,
        hwnd: isize,
        label: Option<&str>,
    ) {
        let desired = label
            .filter(|l| !l.trim().is_empty())
            .map(client_window_title);
        let current = os.window_title(hwnd);
        if current != ROBLOX_WINDOW_TITLE
            && effective_client_title(&current, entry.applied_title.as_deref(), desired.as_deref())
                == ROBLOX_WINDOW_TITLE
        {
            // Já é nosso (inclusive o que ficou de antes de o app reabrir).
            entry.applied_title = Some(current.clone());
        }
        if let Some(next) =
            plan_window_title(&current, entry.applied_title.as_deref(), desired.as_deref())
        {
            if os.set_window_title(hwnd, &next) {
                entry.applied_title = (next != ROBLOX_WINDOW_TITLE).then_some(next);
            }
        }
    }

    /// Onde cada cliente está e como a sessão dele terminou, para o histórico
    /// de sessões (commands/session_history.rs). Só leitura do que o monitor já
    /// sabe: nada novo é lido do log por causa disto.
    pub fn session_snapshots(&self) -> HashMap<i64, ClientSessionSnapshot> {
        self.entries
            .iter()
            .map(|(uid, entry)| {
                (
                    *uid,
                    ClientSessionSnapshot {
                        pid: entry.pid,
                        place_id: entry.session.place_id,
                        job_id: entry.session.job_id.clone(),
                        drop: entry.current_drop().cloned(),
                        left: entry.session.left,
                        exited: entry.exit_seen,
                        region: None,
                        drop_detected: entry.drop_detection(),
                        autopsy: entry.crashed.as_ref().and(entry.autopsy.clone()),
                        log_excerpt: entry
                            .current_drop()
                            .and_then(|_| entry.session.drop_excerpt(entry.crashed.is_some())),
                    },
                )
            })
            .collect()
    }

    /// O que a reconexão (commands/reconnect.rs) precisa saber da entrada no
    /// jogo de cada cliente, além do retrato: se já entrou, se a pessoa saiu e
    /// se a entrada falhou. Só leitura do que o monitor já sabe.
    pub fn join_signals(&self) -> HashMap<i64, ClientJoinSignals> {
        self.entries
            .iter()
            .map(|(uid, entry)| {
                (
                    *uid,
                    ClientJoinSignals {
                        pid: entry.pid,
                        joined: entry.session.joined,
                        left: entry.session.left,
                        join_failure: entry.session.join_failure(),
                    },
                )
            })
            .collect()
    }

    pub fn views(&self) -> HashMap<i64, ClientHealthView> {
        self.entries
            .iter()
            .map(|(uid, entry)| {
                (
                    *uid,
                    ClientHealthView {
                        pid: entry.pid,
                        log_found: entry.log.is_some(),
                        drop: entry.current_drop().cloned(),
                        window_title: entry.applied_title.clone(),
                        not_responding: entry.not_responding,
                        // A caixa de erro aberta não é "em jogo": sem isto a
                        // reconexão diria que a conta já voltou.
                        in_game: !entry.exit_seen && entry.crashed.is_none() && entry.session.in_game(),
                        wrong_account_user_id: entry.wrong_account,
                        server: server_view_of(entry.session.destination()),
                        challenge: !entry.exit_seen && entry.session.challenge_pending(),
                        destination: entry.session.destination().cloned(),
                        exited: entry.exit_seen,
                    },
                )
            })
            .collect()
    }
}

/// Clientes que a presença do Roblox deu como fora de jogo (reconnect.rs): a
/// próxima passada do monitor transforma em queda, pelo caminho de sempre.
static OUT_OF_GAME_REPORTS: LazyLock<Mutex<HashSet<(i64, u32)>>> = LazyLock::new(|| Mutex::new(HashSet::new()));

/// A presença do Roblox diz que a conta deste cliente não está num jogo.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(crate) fn report_out_of_game(user_id: i64, pid: u32) {
    if let Ok(mut reports) = OUT_OF_GAME_REPORTS.lock() {
        reports.insert((user_id, pid));
    }
}

fn take_out_of_game_report(user_id: i64, pid: u32) -> bool {
    OUT_OF_GAME_REPORTS
        .lock()
        .map(|mut reports| {
            // Aviso de um cliente que já não é o da conta não vale para o novo.
            reports.retain(|(uid, other)| *uid != user_id || *other == pid);
            reports.remove(&(user_id, pid))
        })
        .unwrap_or(false)
}

/// Último retrato do monitor, para o `get_running_instances` e o Watcher.
static CLIENT_HEALTH_VIEWS: LazyLock<Mutex<HashMap<i64, ClientHealthView>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

/// A entrada no jogo de cada cliente (`ClientHealthMonitor::join_signals`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ClientJoinSignals {
    pub pid: u32,
    /// Já entrou num jogo alguma vez (cliente que morre antes disso quebrou ao carregar).
    pub joined: bool,
    /// A pessoa saiu do jogo (voltou para a home, fechou).
    pub left: bool,
    pub join_failure: Option<JoinFailure>,
}

/// Último retrato de `join_signals`, publicado junto do `CLIENT_HEALTH_VIEWS`.
static CLIENT_JOIN_SIGNALS: LazyLock<Mutex<HashMap<i64, ClientJoinSignals>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

/// A entrada no jogo de cada cliente, na última passada do monitor.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(crate) fn client_join_signals() -> HashMap<i64, ClientJoinSignals> {
    CLIENT_JOIN_SIGNALS.lock().map(|s| s.clone()).unwrap_or_default()
}

/// O processo ainda existe? O tracker só esquece um cliente morto quando o
/// Watcher ou um launch passam: até lá ele não pode aparecer como aberto.
pub(crate) fn client_still_open(view: Option<&ClientHealthView>) -> bool {
    !view.is_some_and(|v| v.exited)
}

/// A saúde do cliente `pid` da conta (`None` se o monitor ainda não o viu).
pub(crate) fn client_health_of(user_id: i64, pid: u32) -> Option<ClientHealthView> {
    CLIENT_HEALTH_VIEWS
        .lock()
        .ok()?
        .get(&user_id)
        .filter(|view| view.pid == pid)
        .cloned()
}

/// Linha do Console para o cliente que entrou como outra conta.
fn wrong_account_console_line(logged_user_id: i64, queue_stopped: bool, queue_asked: bool) -> LogMsg {
    if queue_asked {
        log_msg!(
            "Joined as another Roblox account (user {{userId}}). The launch queue waits for your answer",
            userId = logged_user_id
        )
    } else if queue_stopped {
        log_msg!(
            "Joined as another Roblox account (user {{userId}}). The launch queue was paused",
            userId = logged_user_id
        )
    } else {
        log_msg!("Joined as another Roblox account (user {{userId}})", userId = logged_user_id)
    }
}

/// Linha do Console (traduzível, como as do Watcher) para uma queda. O código
/// do Roblox, quando há, vai como `{{code}}` (cada frase tem a variante com e
/// sem ele).
fn drop_console_line(drop: &ClientDrop) -> LogMsg {
    let code = drop.code;
    match drop.kind {
        DropKind::Disconnected => match (drop.reason, code) {
            (Some(DropReason::ConnectionLost), Some(code)) => {
                log_msg!("Dropped: lost the connection (code {{code}})", code = code)
            }
            (Some(DropReason::ConnectionLost), None) => log_msg!("Dropped: lost the connection"),
            (Some(DropReason::JoinedElsewhere), Some(code)) => {
                log_msg!("Dropped: the account joined somewhere else (code {{code}})", code = code)
            }
            (Some(DropReason::JoinedElsewhere), None) => log_msg!("Dropped: the account joined somewhere else"),
            (Some(DropReason::Idle), Some(code)) => {
                log_msg!("Dropped: it stayed idle for too long (code {{code}})", code = code)
            }
            (Some(DropReason::Idle), None) => log_msg!("Dropped: it stayed idle for too long"),
            (Some(DropReason::NoAccess), Some(code)) => {
                log_msg!("Dropped: Roblox won't let this account back in (code {{code}})", code = code)
            }
            (Some(DropReason::NoAccess), None) => log_msg!("Dropped: Roblox won't let this account back in"),
            (_, Some(code)) => log_msg!("Dropped (code {{code}})", code = code),
            (_, None) => log_msg!("Dropped"),
        },
        DropKind::Kicked => match (&drop.message, code) {
            // A mensagem da expulsão é do jogo (texto de fora): vai como veio.
            (Some(message), _) => log_msg!("Kicked: {{message}}", message = message.clone()),
            (None, Some(code)) => log_msg!("Kicked from the game (code {{code}})", code = code),
            (None, None) => log_msg!("Kicked from the game"),
        },
        DropKind::ServerShutdown => match code {
            Some(code) => log_msg!("The server shut down (code {{code}})", code = code),
            None => log_msg!("The server shut down"),
        },
        DropKind::Crashed => log_msg!("The client closed without leaving the game"),
    }
}

#[cfg(target_os = "windows")]
const CLIENT_HEALTH_TICK: std::time::Duration = std::time::Duration::from_secs(2);

#[cfg(target_os = "windows")]
struct WindowsClientHealthOs;

#[cfg(target_os = "windows")]
impl ClientHealthOs for WindowsClientHealthOs {
    fn alive_pids(&self) -> Option<HashSet<u32>> {
        platform::windows::try_get_roblox_pids().map(|pids| pids.into_iter().collect())
    }
    fn locate_logs(&self, pids: &[u32], taken: &HashSet<std::path::PathBuf>) -> HashMap<u32, std::path::PathBuf> {
        platform::windows::locate_logs_for_pids(pids, taken)
    }
    fn read_log(&self, path: &std::path::Path, offset: u64, max: u64) -> Option<Vec<u8>> {
        platform::windows::read_roblox_log(path, offset, max)
    }
    fn terminated_by_app(&self, pid: u32) -> bool {
        platform::windows::was_terminated_by_app(pid)
    }
    fn main_window(&self, pid: u32) -> Option<isize> {
        platform::windows::find_main_window(pid).map(|hwnd| hwnd as isize)
    }
    fn window_title(&self, hwnd: isize) -> String {
        platform::windows::get_window_title(hwnd as _)
    }
    fn set_window_title(&self, hwnd: isize, title: &str) -> bool {
        platform::windows::set_window_title(hwnd as _, title)
    }
    fn is_hung(&self, hwnd: isize) -> bool {
        platform::windows::is_window_hung(hwnd as _)
    }
    fn window_titles(&self, pid: u32) -> Vec<String> {
        platform::windows::window_titles_of(pid)
    }
    fn closed_as_unhealthy(&self, pid: u32) -> bool {
        platform::windows::was_closed_as_unhealthy(pid)
    }
    fn error_dialogs(&self, pid: u32) -> Vec<ClientDialog> {
        platform::windows::dialogs_of(pid)
            .into_iter()
            .map(|(title, text)| ClientDialog { title, text })
            .collect()
    }
    fn crash_dump_since(&self, since_ms: i64) -> bool {
        platform::windows::roblox_crash_dump_since(since_ms)
    }
}

/// O nome de cada conta para o título da janela, ou nada com a opção
/// desligada. Mesma regra da tela: Alias || Username, mascarado com os nomes
/// ocultos (`General.HideUsernames` + `HiddenNameLetters`, que a tela grava).
#[cfg(target_os = "windows")]
fn window_labels(app: &tauri::AppHandle) -> HashMap<i64, String> {
    let settings = app.state::<SettingsStore>();
    if settings.get_string("General", "ShowAccountNameOnWindow") == "false" {
        return HashMap::new();
    }
    let hidden = settings.get_bool("General", "HideUsernames");
    let letters = settings.get_int("General", "HiddenNameLetters").unwrap_or(0);
    app.state::<AccountStore>()
        .get_all()
        .unwrap_or_default()
        .into_iter()
        .map(|a| (a.user_id, window_account_label(&a.alias, &a.username, hidden, letters)))
        .collect()
}

#[cfg(target_os = "windows")]
static CLIENT_HEALTH_MONITOR: LazyLock<Mutex<ClientHealthMonitor>> =
    LazyLock::new(|| Mutex::new(ClientHealthMonitor::new()));

/// O Windows está quase sem memória agora? (livre, total) em MB do que faltou.
#[cfg(target_os = "windows")]
pub(crate) fn windows_memory_tight_now() -> Option<(u64, u64)> {
    let (physical, commit) = platform::windows::system_memory_detail()?;
    tight_memory(physical, commit)
}

/// O aperto de memória da passada de agora e da anterior. Quando o monitor vê
/// o cliente morto a memória dele já voltou: o que explica a queda é o retrato
/// de antes.
#[cfg(target_os = "windows")]
static RECENT_TIGHT_MEMORY: LazyLock<Mutex<[Option<(u64, u64)>; 2]>> = LazyLock::new(|| Mutex::new([None, None]));

/// As duas últimas leituras da memória do Windows (física, confirmada), para
/// a queda gravada no histórico (`memory_at_drop`).
#[cfg(target_os = "windows")]
static RECENT_MEMORY: LazyLock<Mutex<[Option<((u64, u64), (u64, u64))>; 2]>> = LazyLock::new(|| Mutex::new([None, None]));

#[cfg(target_os = "windows")]
fn remember_tight_memory() {
    let detail = platform::windows::system_memory_detail();
    let now = detail.and_then(|(physical, commit)| tight_memory(physical, commit));
    if let Ok(mut recent) = RECENT_TIGHT_MEMORY.lock() {
        recent[1] = recent[0];
        recent[0] = now;
    }
    if let Ok(mut recent) = RECENT_MEMORY.lock() {
        recent[1] = recent[0];
        recent[0] = detail;
    }
}

#[cfg(target_os = "windows")]
fn recent_memory_at_drop() -> Option<MemoryAtDrop> {
    let recent = RECENT_MEMORY.lock().ok()?;
    memory_at_drop(&recent[..])
}

#[cfg(target_os = "windows")]
fn recent_tight_memory() -> Option<(u64, u64)> {
    let recent = RECENT_TIGHT_MEMORY.lock().ok()?;
    recent[1].or(recent[0])
}

/// Uma passada de verdade: lê o tracker, roda o monitor e publica o retrato.
#[cfg(target_os = "windows")]
fn run_client_health_tick(app: &tauri::AppHandle) -> Vec<HealthNotice> {
    let tracked_processes = platform::windows::tracker().get_all();
    if !tracked_processes.is_empty() {
        remember_tight_memory();
    }
    let mut labels = if tracked_processes.is_empty() {
        HashMap::new()
    } else {
        window_labels(app)
    };
    let tracked: Vec<TrackedClient> = tracked_processes
        .into_iter()
        .map(|p| TrackedClient {
            user_id: p.user_id,
            pid: p.pid,
            adopted: p.adopted,
            window_label: labels.remove(&p.user_id),
            browser_tracker_id: p.browser_tracker_id.clone(),
        })
        .collect();
    let now_ms = chrono::Utc::now().timestamp_millis();
    let Ok(mut monitor) = CLIENT_HEALTH_MONITOR.lock() else {
        return Vec::new();
    };
    let notices = monitor.tick(&WindowsClientHealthOs, &tracked, now_ms);
    let mut fresh = monitor.views();
    if fresh.values().any(|view| view.server.is_some()) {
        let template = server_region_template(app.state::<SettingsStore>().inner());
        if let Ok(lookups) = SERVER_REGION_LOOKUPS.lock() {
            apply_server_regions(&mut fresh, &lookups, &template);
        }
    }
    let in_game = accounts_past_a_human_check(&fresh);
    // A região que a Sessão mostra vai também para o histórico (linha `region`).
    let regions: HashMap<i64, String> = fresh
        .iter()
        .filter_map(|(uid, view)| Some((*uid, view.server.as_ref()?.region.clone()?)))
        .collect();
    if let Ok(mut views) = CLIENT_HEALTH_VIEWS.lock() {
        *views = fresh;
    }
    if let Ok(mut signals) = CLIENT_JOIN_SIGNALS.lock() {
        *signals = monitor.join_signals();
    }
    let mut snapshots = monitor.session_snapshots();
    drop(monitor);
    for (uid, snapshot) in snapshots.iter_mut() {
        snapshot.region = regions.get(uid).cloned();
    }
    // Histórico de sessões (ideia 6): grava cada mudança na hora.
    record_session_history(app, &snapshots, now_ms, recent_memory_at_drop());
    // Entrou no jogo: a marca de verificação humana de antes já não vale.
    clear_human_checks_after_health_tick(app, &in_game);
    notices
}

/// Região de cada IP de servidor visto nos logs (Sessão → servidor).
#[cfg(target_os = "windows")]
static SERVER_REGION_LOOKUPS: LazyLock<Mutex<HashMap<String, ServerRegionLookup>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

/// Pede a região dos IPs de servidor novos, em segundo plano: a geolocalização
/// (com cache em memória e disco, `lookup_ip_region`) não segura o monitor. Só
/// IP público; nenhuma chamada à API do Roblox. Quem mostra é a passada
/// seguinte (`apply_server_regions`).
#[cfg(target_os = "windows")]
fn server_regions_after_health_tick() {
    let now_ms = chrono::Utc::now().timestamp_millis();
    let views = match CLIENT_HEALTH_VIEWS.lock() {
        Ok(views) => views.clone(),
        Err(_) => return,
    };
    let wanted = {
        let Ok(mut lookups) = SERVER_REGION_LOOKUPS.lock() else {
            return;
        };
        let wanted: Vec<String> = server_addresses_to_locate(&views, &lookups, now_ms)
            .into_iter()
            .take(SERVER_REGION_LOOKUPS_PER_TICK)
            .collect();
        for address in &wanted {
            lookups.insert(address.clone(), ServerRegionLookup::Pending { since_ms: now_ms });
        }
        wanted
    };
    for address in wanted {
        tauri::async_runtime::spawn(async move {
            let region = api::roblox::lookup_ip_region(&address).await;
            let outcome = server_region_outcome(region, chrono::Utc::now().timestamp_millis());
            if let Ok(mut lookups) = SERVER_REGION_LOOKUPS.lock() {
                lookups.insert(address, outcome);
            }
        });
    }
}

/// Liga o monitor em segundo plano (sempre, como a varredura de clientes de
/// fora): sem cliente rastreado, cada passada custa só ler o tracker.
#[cfg(target_os = "windows")]
pub(crate) fn start_client_health_monitor(app: tauri::AppHandle) {
    tauri::async_runtime::spawn(async move {
        loop {
            let handle = app.clone();
            let notices = tokio::task::spawn_blocking(move || run_client_health_tick(&handle))
                .await
                .unwrap_or_default();
            for notice in &notices {
                emit_health_notice(&app, notice);
            }
            // Região do servidor de cada cliente (Sessão), pelo IP do log.
            server_regions_after_health_tick();
            // Aviso no Discord (desligado por padrão; só põe na fila).
            webhook_after_health_tick(&app, &notices);
            // Notificação do Windows (desligada por padrão; drop_toast.rs).
            drop_toast_after_health_tick(&app, &notices);
            // Reconexão automática da conta que caiu (commands/reconnect.rs).
            reconnect_after_health_tick(&app, &notices);
            // Conta cujo cliente fechou no meio do jogo (commands/closed_clients.rs).
            closed_clients_after_health_tick(&app);
            // PC acordado durante Modo AFK / Auto Rejoin / reconexão (keep_awake.rs).
            keep_awake_tick(&app);
            // Teto de memória dos clientes do app (commands/memory_ceiling.rs).
            memory_ceiling_tick(&app).await;
            // Cliente cuja memória cresceu N vezes: reinicia (memory_growth.rs).
            memory_growth_tick(&app).await;
            // Controle de CPU dos clientes do app (commands/cpu_control.rs).
            cpu_control_tick(&app).await;
            // Medição de uso das janelas, a cada 30 s com a opção ligada (usage_report.rs).
            usage_recorder_tick(&app).await;
            // Multi Roblox também para quem abre pelo site ou pelo navegador.
            if app.state::<SettingsStore>().get_bool("General", "EnableMultiRbx") {
                let now_ms = chrono::Utc::now().timestamp_millis();
                let _ = tokio::task::spawn_blocking(move || platform::windows::keep_roblox_clients_unlocked(now_ms)).await;
            }
            tokio::time::sleep(CLIENT_HEALTH_TICK).await;
        }
    });
}

#[cfg(target_os = "windows")]
fn emit_health_notice(app: &tauri::AppHandle, notice: &HealthNotice) {
    match notice {
        HealthNotice::Dropped {
            user_id,
            drop,
            adopted,
        } => {
            let _ = app.emit(
                "roblox-client-health",
                serde_json::json!({
                    "userId": user_id,
                    "drop": drop,
                    "adopted": adopted,
                }),
            );
            emit_launch_log(app, *user_id, "warn", "client", drop_console_line(drop));
            // Fechou sem explicação com o Windows sem memória: diz à pessoa.
            if drop.kind == DropKind::Crashed {
                if let Some((free, total)) = recent_tight_memory() {
                    emit_launch_log(
                        app,
                        *user_id,
                        "warn",
                        "client",
                        log_msg!(
                            "Windows was almost out of memory when this client closed ({{free}} MB free of {{total}} MB). Open fewer clients or increase the page file",
                            free = free,
                            total = total
                        ),
                    );
                }
            }
        }
        HealthNotice::NotResponding {
            user_id,
            not_responding,
        } => {
            let _ = app.emit(
                "roblox-client-health",
                serde_json::json!({
                    "userId": user_id,
                    "notResponding": not_responding,
                }),
            );
            let line = if *not_responding {
                log_msg!("Not responding for 30 s")
            } else {
                log_msg!("Responding again")
            };
            emit_launch_log(app, *user_id, if *not_responding { "warn" } else { "info" }, "client", line);
        }
        HealthNotice::WrongAccount {
            user_id,
            logged_user_id,
        } => {
            // Quem ainda espera a vez: pergunta (padrão), segue ou para, como a
            // pessoa escolheu em `General.WrongAccountQueue`. Ninguém é fechado
            // — nem este cliente, que pode ser a conta principal da pessoa.
            let choice = launch_queue_has_queued().then(|| {
                WrongAccountQueue::from_setting(
                    &app.state::<SettingsStore>().get_string("General", "WrongAccountQueue"),
                )
            });
            let (queue_stopped, queue_asked) = match choice {
                Some(WrongAccountQueue::Stop) => (launch_queue_cancel_all_queued(app) > 0, false),
                Some(WrongAccountQueue::Ask) => {
                    hold_launch_queue();
                    (false, true)
                }
                Some(WrongAccountQueue::Continue) | None => (false, false),
            };
            let _ = app.emit(
                "roblox-client-wrong-account",
                serde_json::json!({
                    "userId": user_id,
                    "loggedUserId": logged_user_id,
                    "queueStopped": queue_stopped,
                    "queueAsked": queue_asked,
                }),
            );
            emit_launch_log(
                app,
                *user_id,
                "warn",
                "client",
                wrong_account_console_line(*logged_user_id, queue_stopped, queue_asked),
            );
        }
        HealthNotice::ForeignLog { user_id } => {
            // Fica no Console: é o rastro de que o casamento log → processo
            // errou (relato de 31/10/2026), sem alarme para a pessoa.
            emit_launch_log(
                app,
                *user_id,
                "info",
                "client",
                log_msg!("The Roblox log read for this client was another account's; looking for its own"),
            );
        }
        HealthNotice::Challenge { user_id, pending, resolved } => {
            // A conta guarda a marca para a próxima vez que o app abrir.
            if let Some(mark) = human_check_mark(*pending, *resolved) {
                let store = app.state::<AccountStore>();
                if store.set_human_check(*user_id, mark).unwrap_or(false) {
                    let at = store
                        .get_all()
                        .ok()
                        .and_then(|all| all.into_iter().find(|a| a.user_id == *user_id))
                        .and_then(|a| a.human_check_at);
                    let _ = app.emit("account-human-check", serde_json::json!({ "userId": user_id, "at": at }));
                }
            }
            let _ = app.emit(
                "roblox-client-health",
                serde_json::json!({
                    "userId": user_id,
                    "challenge": pending,
                }),
            );
            let line = if *pending {
                log_msg!("Roblox asked for a verification (confirm you are human): solve it in the game window")
            } else {
                log_msg!("The Roblox verification left the screen")
            };
            emit_launch_log(app, *user_id, if *pending { "warn" } else { "info" }, "client", line);
        }
        HealthNotice::Recovered { user_id } => {
            let _ = app.emit(
                "roblox-client-health",
                serde_json::json!({
                    "userId": user_id,
                    "drop": serde_json::Value::Null,
                }),
            );
            emit_launch_log(app, *user_id, "info", "client", "Joined a game again");
        }
    }
}

/// Contas que estão dentro de um jogo agora, como elas mesmas: a verificação
/// humana de qualquer sessão anterior já passou. O aviso `Challenge` só limpa
/// a marca na sessão em que a verificação apareceu; uma sessão nova que entra
/// direto no jogo não avisava nada, e a marca ficava para sempre (relato de
/// 13/11/2026).
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn accounts_past_a_human_check(views: &HashMap<i64, ClientHealthView>) -> Vec<i64> {
    let mut ids: Vec<i64> = views
        .iter()
        .filter(|(_, view)| view.in_game && !view.challenge && view.wrong_account_user_id.is_none())
        .map(|(user_id, _)| *user_id)
        .collect();
    ids.sort_unstable();
    ids
}

/// Tira a marca das contas que entraram no jogo e avisa a lista.
#[cfg(target_os = "windows")]
fn clear_human_checks_after_health_tick(app: &tauri::AppHandle, in_game: &[i64]) {
    let Ok(cleared) = app.state::<AccountStore>().clear_human_checks(in_game) else {
        return;
    };
    for user_id in cleared {
        let _ = app.emit(
            "account-human-check",
            serde_json::json!({ "userId": user_id, "at": serde_json::Value::Null }),
        );
    }
}

/// O que fazer com a marca de verificação humana da conta a cada aviso:
/// `Some(true)` marca (apareceu), `Some(false)` limpa (resolvida, ou entrou no
/// jogo), `None` deixa como está (o cliente fechou com ela na tela — a próxima
/// abertura vai pedir de novo).
fn human_check_mark(pending: bool, resolved: bool) -> Option<bool> {
    if pending {
        Some(true)
    } else if resolved {
        Some(false)
    } else {
        None
    }
}

#[cfg(test)]
mod client_log_classifier_tests {
    use super::*;

    // Linhas no formato do cliente de verdade (calibrado com os logs da
    // máquina do dono em 09/10/2026), com ids, IPs e Job IDs trocados por
    // falsos. Nunca colar linha real aqui: ela traz ticket, IP e Job ID.
    const PREFIX: &str = "2026-10-09T01:02:03.456Z,12.345678,1a2b,6";

    fn line(body: &str) -> String {
        format!("{PREFIX} {body}")
    }

    // ── verificação do Roblox ("confirme que é humano", 25/10/2026) ────────
    //
    // O navegador embutido do cliente registra cada etapa do desafio num
    // `navigateToFeature`. Formato calibrado com os logs da máquina do dono;
    // ids trocados por falsos.
    fn challenge_line(feature: &str) -> String {
        line(&format!(
            "[FLog::Output] {{\"namespace\":\"Navigation\",\"functionName\":\"navigateToFeature\",\"params\":{{\"params\":{{\"feature\":\"{feature}\",\"data\":{{}}}}}},\"callbackID\":\"00000000-0000-0000-0000-000000000000\"}}"
        ))
    }

    #[test]
    fn the_human_check_on_screen_and_its_completion_are_recognized() {
        assert_eq!(classify_log_line(&challenge_line("challengeDisplayed")), Some(ClientLogEvent::ChallengeShown));
        assert_eq!(classify_log_line(&challenge_line("challengeCompleted")), Some(ClientLogEvent::ChallengeCompleted));
        // As etapas de carregamento não mostram nada ainda.
        assert_eq!(classify_log_line(&challenge_line("challengePageLoaded")), None);
        assert_eq!(classify_log_line(&challenge_line("challengeInitialized")), None);
    }

    #[test]
    fn joining_a_game_carries_the_place_and_the_job() {
        let event = classify_log_line(&line(
            "[FLog::Output] ! Joining game '00000000-1111-2222-3333-444444444444' place 1234567 at 10.0.0.1",
        ));
        assert_eq!(
            event,
            Some(ClientLogEvent::JoinedGame {
                place_id: Some(1234567),
                job_id: Some("00000000-1111-2222-3333-444444444444".into()),
            })
        );
    }

    #[test]
    fn the_game_join_load_time_line_says_which_account_joined() {
        let event = classify_log_line(&line(
            "[FLog::GameJoinLoadTime] Report game_join_loadtime: placeid:1234567, join_time:0.71, universeid:7654321, referral_page:RequestGame, sid:00000000-1111-2222-3333-444444444444, clienttime:1791000000.5, userid:22222222, ",
        ));
        assert_eq!(event, Some(ClientLogEvent::JoinedAs { user_id: 22222222 }));
        // Sem o marcador da linha, `userid:` solto não diz nada.
        assert_eq!(classify_log_line(&line("[FLog::Output] userid:22222222, ")), None);
    }

    #[test]
    fn the_udmux_line_gives_the_public_server_address() {
        assert_eq!(
            classify_log_line(&line(
                "[FLog::Network] UDMUX Address = 128.116.21.33, Port = 54148 | RCC Server Address = 10.0.0.1, Port = 54148"
            )),
            Some(ClientLogEvent::ServerAddress {
                address: "128.116.21.33".into()
            })
        );
        // Endereço interno (ou ilegível) não vira evento: nunca é geolocalizado.
        for body in [
            "[FLog::Network] UDMUX Address = 10.0.0.1, Port = 54148 | RCC Server Address = 10.0.0.1, Port = 54148",
            "[FLog::Network] UDMUX Address = 192.168.0.10, Port = 1",
            "[FLog::Network] UDMUX Address = garbage, Port = 1",
            "[FLog::Network] UDMUX Address = ",
        ] {
            assert_eq!(classify_log_line(&line(body)), None, "{body}");
        }
    }

    #[test]
    fn the_server_prefix_says_when_the_server_started() {
        let Some(ClientLogEvent::ServerStarted { started_at_ms }) = classify_log_line(&line(
            "[FLog::Output] Server Prefix: 0.743.0.7431129_20261014T235657Z_RCC_79c67",
        )) else {
            panic!("expected the server start");
        };
        assert_eq!(
            chrono::DateTime::from_timestamp_millis(started_at_ms).unwrap().to_rfc3339(),
            "2026-10-14T23:56:57+00:00"
        );
        assert_eq!(
            classify_log_line(&line("[FLog::Output] Server Prefix: 0.743.0.7431129_RCC_79c67")),
            None
        );
    }

    #[test]
    fn the_teleport_lines_are_teleports() {
        for body in [
            "[FLog::UgcExperienceController] UgcExperienceController: doTeleport: url ",
            "[FLog::UgcExperienceController] UgcExperienceController: finishTeleportWithJoinScriptPayload: begin",
            "[FLog::SessionTransitionFSM] Teleported.",
        ] {
            assert_eq!(classify_log_line(&line(body)), Some(ClientLogEvent::TeleportStarted), "{body}");
        }
    }

    #[test]
    fn leaving_the_game_is_voluntary() {
        for body in [
            "[FLog::SingleSurfaceApp] leaveUGCGameInternal",
            "[FLog::SessionTransitionFSM] Tearing down.",
            "[FLog::SingleSurfaceApp] returnToLuaApp: (stage:UGCGame).",
        ] {
            assert_eq!(classify_log_line(&line(body)), Some(ClientLogEvent::LeftVoluntarily), "{body}");
        }
    }

    #[test]
    fn reason_285_alone_says_nothing() {
        // Aparece em toda saída e em todo teleporte, nos três formatos.
        for body in [
            "[FLog::Network] Sending disconnect with reason: 285",
            "[FLog::Network] Disconnection Notification. Reason: 285",
            "[DFLog::RbxTransportDummyClient] Disconnected from server for reason: Player: 285 (DisconnectClientInitiated)",
        ] {
            assert_eq!(classify_log_line(&line(body)), None, "{body}");
        }
    }

    #[test]
    fn a_lost_connection_is_a_disconnect_with_its_reason() {
        assert_eq!(
            classify_log_line(&line("[FLog::Network] Disconnection Notification. Reason: 277")),
            Some(ClientLogEvent::Disconnected {
                code: 277,
                reason: DropReason::ConnectionLost
            })
        );
        assert_eq!(
            classify_log_line(&line(
                "[DFLog::RbxTransportDummyClient] Disconnected from server for reason: Server: 279 (DisconnectRaknetErrors)"
            )),
            Some(ClientLogEvent::Disconnected {
                code: 279,
                reason: DropReason::ConnectionLost
            })
        );
    }

    #[test]
    fn a_drop_with_no_way_back_has_its_own_reason() {
        for code in [268, 281, 282, 286, 287] {
            assert_eq!(
                classify_log_line(&line(&format!("[FLog::Network] Disconnection Notification. Reason: {code}"))),
                Some(ClientLogEvent::Disconnected {
                    code,
                    reason: DropReason::NoAccess
                }),
                "{code}"
            );
        }
    }

    /// O join recusado não vem pelas linhas de desconexão: só pelo aviso de erro.
    #[test]
    fn a_refused_join_is_read_from_the_error_notice() {
        for code in [515, 523, 524, 533, 600] {
            assert_eq!(
                classify_log_line(&line(&format!("[FLog::Error] Connection failed (Error Code: {code})"))),
                Some(ClientLogEvent::Disconnected {
                    code,
                    reason: DropReason::NoAccess
                }),
                "{code}"
            );
        }
    }

    /// Teleporte recusado deixa o cliente no jogo onde está; e o resto dos
    /// números de erro nem é queda.
    #[test]
    fn other_error_notices_are_not_drops() {
        for code in [403, 512, 770, 773] {
            assert_eq!(
                classify_log_line(&line(&format!("[FLog::Error] Something failed (Error Code: {code})"))),
                None,
                "{code}"
            );
        }
    }

    #[test]
    fn the_same_account_joining_elsewhere_has_its_own_reason() {
        for code in [264, 273] {
            assert_eq!(
                classify_log_line(&line(&format!("[FLog::Network] Disconnection Notification. Reason: {code}"))),
                Some(ClientLogEvent::Disconnected {
                    code,
                    reason: DropReason::JoinedElsewhere
                })
            );
        }
    }

    #[test]
    fn a_kick_is_a_kick_and_carries_the_message_when_there_is_one() {
        assert_eq!(
            classify_log_line(&line("[FLog::Network] Sending disconnect with reason: 267")),
            Some(ClientLogEvent::Kicked {
                code: Some(267),
                message: None
            })
        );
        assert_eq!(
            classify_log_line(&line(
                "[FLog::Output] You were kicked from this experience: Server is restarting (Error Code: 267)"
            )),
            Some(ClientLogEvent::Kicked {
                code: Some(267),
                message: Some("Server is restarting".into())
            })
        );
    }

    #[test]
    fn a_shutdown_for_maintenance_is_a_server_shutdown() {
        assert_eq!(
            classify_log_line(&line("[FLog::Network] Disconnection Notification. Reason: 274")),
            Some(ClientLogEvent::ServerShutdown { code: 274 })
        );
    }

    // Relatos (21/10/2026): a internet cai, o Roblox mostra "Disconnected
    // (Error Code: 277)", e o app segue dizendo "Playing" sem reconectar. O
    // log de uma queda real **não traz código**: são estas duas linhas (formato
    // de um log de cliente 0.742 de 08/10/2026, publicado por outro
    // gerenciador). Só as linhas com número eram reconhecidas.
    const LOST_CLIENT: &str = "[FLog::Network] Client has been disconnected with reason: Lost connection to the game server, please reconnect";
    const LOST_WARNING: &str = "Warning [FLog::Network] Lost connection with reason : Lost connection to the game server, please reconnect";

    #[test]
    fn a_real_connection_loss_without_a_code_is_a_277() {
        let lost = Some(ClientLogEvent::Disconnected {
            code: 277,
            reason: DropReason::ConnectionLost,
        });
        assert_eq!(classify_log_line(&line(LOST_CLIENT)), lost);
        assert_eq!(classify_log_line(&format!("{PREFIX},{LOST_WARNING}")), lost);
    }

    #[test]
    fn the_disconnect_reason_text_is_read_when_there_is_no_code() {
        assert_eq!(
            classify_log_line(&line(
                "[FLog::Network] Client has been disconnected with reason: Same account launched experience from different device. Reconnect if you prefer to use this device."
            )),
            Some(ClientLogEvent::Disconnected {
                code: 273,
                reason: DropReason::JoinedElsewhere
            })
        );
        assert_eq!(
            classify_log_line(&line(
                "[FLog::Network] Client has been disconnected with reason: The game has shut down"
            )),
            Some(ClientLogEvent::ServerShutdown { code: 274 })
        );
        // Motivo que não sabemos ler: é queda do mesmo jeito, com o código
        // genérico do Roblox (até 28/11/2026 não era, e a conta ficava "em jogo").
        assert_eq!(
            classify_log_line(&line("[FLog::Network] Client has been disconnected with reason: something new")),
            Some(ClientLogEvent::Disconnected {
                code: 256,
                reason: DropReason::Other
            })
        );
    }

    // 20/12/2026: o texto do Roblox para o código 273 (entrou em outro lugar)
    // vem em duas redações. A de "another device" caía no 256 → `Other`, a
    // reconexão relançava, o Roblox derrubava de novo, em loop.
    #[test]
    fn joining_from_another_device_is_a_273_that_stops_the_reconnect() {
        let elsewhere = Some(ClientLogEvent::Disconnected {
            code: 273,
            reason: DropReason::JoinedElsewhere,
        });
        for text in [
            "[FLog::Network] Client has been disconnected with reason: You were disconnected because you have joined a game from another device",
            "Warning [FLog::Network] Lost connection with reason : You have joined a game from another device. Reconnect if you prefer to use this device.",
            "[FLog::Network] Client has been disconnected with reason: Same account launched experience from different device. Reconnect if you prefer to use this device.",
        ] {
            assert_eq!(classify_log_line(&line(text)), elsewhere, "{text}");
        }
    }

    #[test]
    fn a_kick_sent_as_a_disconnect_reason_stays_a_kick() {
        assert_eq!(
            classify_log_line(&line(
                "[FLog::Network] Client has been disconnected with reason: You were kicked from this experience: AFK"
            )),
            Some(ClientLogEvent::Kicked {
                code: Some(267),
                message: Some("AFK".into())
            })
        );
    }

    #[test]
    fn a_real_connection_loss_leaves_the_game_and_drops_the_session() {
        let mut s = ClientLogSession::default();
        s.absorb(
            &[
                line("[FLog::Output] ! Joining game '00000000-1111-2222-3333-444444444444' place 1234567 at 10.0.0.1"),
                line(LOST_CLIENT),
                format!("{PREFIX},{LOST_WARNING}"),
                line("[DFLog::NetworkClient] Client:Disconnect"),
            ]
            .join("\n"),
            1_000,
        );
        s.settle(1_000);
        let drop = s.current_drop().expect("the connection loss is a drop");
        assert_eq!(drop.code, Some(277));
        assert!(!s.in_game(), "a dropped client is not Playing");
    }

    #[test]
    fn noise_that_looks_like_a_disconnect_is_ignored() {
        for body in [
            // Transporte secundário falhando depois de um teleporte: o jogo seguiu.
            "[DFLog::RbxTransportDummyClient] Failed to establish connection to server at 10.0.0.1:1234, reason IO: 12",
            "[FLog::Network] Connection lost: connectMode: Disconnect ASAP, timeMS:123456, connectionTime 1317",
            "[DFLog::SignalRCoreError] ID: 1 Disconnected - stop() called",
            "[FLog::WndProcessCheck] waitForNewPlayerProcess new waiting for mutex result is 0X102, ERROR Unknown error code 0x102.",
            "[FLog::Error] Asset load failed, error code: 403",
            "[DFLog::NetworkClient] Client:Disconnect",
        ] {
            assert_eq!(classify_log_line(&line(body)), None, "{body}");
        }
    }

    /// Ideia 54: a entrada que falhou, lida no log. Formatos dos concorrentes
    /// (RoDock, AltDeck, LRAM) e o do FSM, conferido nos logs do dono.
    #[test]
    fn a_failed_join_is_read_from_the_log_with_its_code() {
        let cases: [(&str, Option<u32>); 7] = [
            ("[FLog::Network] Connection error 517", Some(517)),
            ("[DFLog::NetworkClient] Failed to connect to server 1.2.3.4|5678", Some(279)),
            ("[FLog::Output] Connection attempt failed", None),
            ("[FLog::Output] Session Transition FSM: Error Occurred.", None),
            ("[FLog::Error] An error was encountered during authentication", Some(JOIN_REFUSED_CODE)),
            ("Authentication failed (Error Code: 403)", Some(403)),
            ("Authentication failed (Error Code: 429)", Some(429)),
        ];
        for (body, code) in cases {
            assert_eq!(classify_log_line(&line(body)), Some(ClientLogEvent::JoinFailed { code }), "{body}");
        }
        // 403 de um asset não é a entrada recusada.
        assert_eq!(classify_log_line(&line("[FLog::Output] asset fetch error code: 403")), None);
    }

    #[test]
    fn the_generic_error_code_text_counts_only_in_the_disconnect_range() {
        assert_eq!(
            classify_log_line("Disconnected (Error Code: 277) lost connection"),
            Some(ClientLogEvent::Disconnected {
                code: 277,
                reason: DropReason::ConnectionLost
            })
        );
        assert_eq!(classify_log_line("error code: 503 while fetching"), None);
    }

    /// Sonda dos logs de verdade da máquina, só leitura: conta os eventos e o
    /// estado final de cada log, sem imprimir linha nenhuma (elas têm ticket,
    /// IP e Job ID). Rode à mão com
    /// `cargo test --all-features client_log_real_probe -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn client_log_real_probe() {
        let Some(dir) = std::env::var_os("LOCALAPPDATA")
            .map(|base| std::path::PathBuf::from(base).join("Roblox").join("logs"))
        else {
            return;
        };
        let mut counts: std::collections::BTreeMap<String, usize> = Default::default();
        let mut finals: std::collections::BTreeMap<String, usize> = Default::default();
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if !name.contains("_Player_") || name.contains("CrashHandler") {
                continue;
            }
            let Ok(bytes) = std::fs::read(entry.path()) else { continue };
            let text = String::from_utf8_lossy(&bytes);
            let mut session = ClientLogSession::default();
            for line in text.lines() {
                if let Some(event) = classify_log_line(line) {
                    let key = match &event {
                        ClientLogEvent::JoinedGame { .. } => "joined".to_string(),
                        ClientLogEvent::TeleportStarted => "teleport".to_string(),
                        ClientLogEvent::ConnectedToServer { .. } => "connected".to_string(),
                        ClientLogEvent::DisconnectFrom { .. } => "disconnect from".to_string(),
                        ClientLogEvent::ConnectionClosed => "connection closed".to_string(),
                        ClientLogEvent::LeftVoluntarily => "left".to_string(),
                        ClientLogEvent::Disconnected { code, .. } => format!("disconnected {code}"),
                        ClientLogEvent::Kicked { code, .. } => format!("kicked {code:?}"),
                        ClientLogEvent::ServerShutdown { code } => format!("shutdown {code}"),
                        ClientLogEvent::JoinedAs { .. } => "joined as".to_string(),
                        ClientLogEvent::ServerAddress { .. } => "server address".to_string(),
                        ClientLogEvent::ServerStarted { .. } => "server started".to_string(),
                        ClientLogEvent::ChallengeShown => "human check shown".to_string(),
                        ClientLogEvent::ChallengeCompleted => "human check completed".to_string(),
                        ClientLogEvent::LaunchedWith { .. } => "launched with".to_string(),
                        ClientLogEvent::JoinFailed { code } => format!("join failed {code:?}"),
                    };

                    *counts.entry(key).or_default() += 1;
                    session.apply(&event, 0);
                }
            }
            session.settle(i64::MAX / 2);
            let state = match session.current_drop() {
                Some(drop) => format!("drop {:?} {:?}", drop.kind, drop.code),
                None if session.ended_without_leaving() => "ended without leaving".to_string(),
                None => "left".to_string(),
            };
            *finals.entry(state).or_default() += 1;
        }
        println!("events: {counts:#?}");
        println!("final state per log: {finals:#?}");
    }

    #[test]
    fn a_long_kick_message_is_cut() {
        let long = "x".repeat(500);
        let Some(ClientLogEvent::Kicked { message: Some(m), .. }) =
            classify_log_line(&format!("You were kicked from this experience: {long}"))
        else {
            panic!("expected a kick");
        };
        assert_eq!(m.chars().count(), KICK_MESSAGE_MAX_CHARS);
    }
}

#[cfg(test)]
mod client_log_session_tests {
    use super::*;

    const T0: i64 = 1_791_000_000_000;

    fn joined() -> ClientLogEvent {
        ClientLogEvent::JoinedGame {
            place_id: Some(1),
            job_id: Some("job".into()),
        }
    }

    fn lost() -> ClientLogEvent {
        ClientLogEvent::Disconnected {
            code: 277,
            reason: DropReason::ConnectionLost,
        }
    }

    /// A verificação aparece e fica pendente até ser resolvida ou a conta
    /// entrar no jogo.
    /// A falha de entrada só vale antes de o cliente entrar num jogo: dentro
    /// dele as mesmas linhas acompanham a queda ou um teleporte recusado.
    #[test]
    fn a_join_failure_counts_only_before_joining() {
        let mut s = ClientLogSession::default();
        s.apply(&ClientLogEvent::JoinFailed { code: None }, T0);
        s.apply(&ClientLogEvent::JoinFailed { code: Some(518) }, T0 + 500);
        assert_eq!(s.join_failure(), Some(JoinFailure { code: Some(518), since_ms: T0 }));
        assert_eq!(s.current_drop(), None, "it is not a drop for the monitor");

        s.apply(&joined(), T0 + 1_000);
        assert_eq!(s.join_failure(), None, "it got in after all");
        s.apply(&ClientLogEvent::JoinFailed { code: Some(773) }, T0 + 2_000);
        assert_eq!(s.join_failure(), None, "inside a game it is a refused teleport");
        assert!(s.in_game());
    }

    #[test]
    fn a_human_check_is_pending_until_solved_or_the_account_joins() {

        let mut s = ClientLogSession::default();
        assert!(!s.challenge_pending());
        s.apply(&ClientLogEvent::ChallengeShown, T0);
        assert!(s.challenge_pending());
        assert!(!s.in_game());
        s.apply(&ClientLogEvent::ChallengeCompleted, T0 + 5_000);
        assert!(!s.challenge_pending());

        s.apply(&ClientLogEvent::ChallengeShown, T0 + 10_000);
        s.apply(&joined(), T0 + 20_000);
        assert!(!s.challenge_pending(), "entrou no jogo: a verificação passou");
    }

    #[test]
    fn a_drop_with_no_teleport_shows_at_once() {
        let mut s = ClientLogSession::default();
        s.apply(&joined(), T0);
        s.apply(&lost(), T0 + 1_000);
        s.settle(T0 + 1_000);
        let drop = s.current_drop().expect("dropped");
        assert_eq!(drop.kind, DropKind::Disconnected);
        assert_eq!(drop.reason, Some(DropReason::ConnectionLost));
        assert_eq!(drop.code, Some(277));
    }

    #[test]
    fn a_drop_right_after_a_teleport_waits_the_grace_and_a_join_cancels_it() {
        let mut s = ClientLogSession::default();
        s.apply(&joined(), T0);
        s.apply(&ClientLogEvent::TeleportStarted, T0 + 1_000);
        s.apply(&lost(), T0 + 1_500);
        s.settle(T0 + 3_000);
        assert!(s.current_drop().is_none(), "still inside the teleport grace");
        s.apply(&joined(), T0 + 4_000);
        s.settle(T0 + 20_000);
        assert!(s.current_drop().is_none(), "the teleport landed: not a drop");
    }

    #[test]
    fn a_drop_after_a_teleport_that_never_lands_shows_after_the_grace() {
        let mut s = ClientLogSession::default();
        s.apply(&ClientLogEvent::TeleportStarted, T0);
        s.apply(&lost(), T0 + 500);
        s.settle(T0 + 500 + TELEPORT_GRACE_MS - 1);
        assert!(s.current_drop().is_none());
        s.settle(T0 + 500 + TELEPORT_GRACE_MS);
        assert!(s.current_drop().is_some());
    }

    #[test]
    fn a_client_that_never_joined_a_game_did_not_crash_when_it_ends() {
        let mut s = ClientLogSession::default();
        assert!(!s.ended_without_leaving());
        s.apply(&joined(), T0);
        assert!(s.ended_without_leaving());
    }

    #[test]
    fn joining_again_clears_the_drop() {
        let mut s = ClientLogSession::default();
        s.apply(&lost(), T0);
        s.settle(T0);
        assert!(s.current_drop().is_some());
        s.apply(&joined(), T0 + 30_000);
        assert!(s.current_drop().is_none());
    }

    #[test]
    fn what_comes_after_leaving_is_not_a_drop() {
        let mut s = ClientLogSession::default();
        s.apply(&joined(), T0);
        s.apply(&ClientLogEvent::LeftVoluntarily, T0 + 1_000);
        s.apply(&lost(), T0 + 1_100);
        s.settle(T0 + 2_000);
        assert!(s.current_drop().is_none());
        assert!(!s.ended_without_leaving());
    }

    #[test]
    fn the_kick_message_on_a_later_line_joins_the_kick() {
        let mut s = ClientLogSession::default();
        s.apply(
            &ClientLogEvent::Kicked {
                code: Some(267),
                message: None,
            },
            T0,
        );
        s.settle(T0);
        s.apply(
            &ClientLogEvent::Kicked {
                code: Some(267),
                message: Some("bye".into()),
            },
            T0 + 100,
        );
        let drop = s.current_drop().unwrap();
        assert_eq!(drop.kind, DropKind::Kicked);
        assert_eq!(drop.message.as_deref(), Some("bye"));
        assert_eq!(drop.since_ms, T0, "the first line marks when it dropped");
    }

    #[test]
    fn in_game_means_joined_and_nothing_happened_since() {
        let mut s = ClientLogSession::default();
        assert!(!s.in_game(), "never joined");
        s.apply(&joined(), T0);
        assert!(s.in_game());
        s.apply(&lost(), T0 + 1_000);
        assert!(!s.in_game(), "a pending drop is not in game");
        s.settle(T0 + 1_000);
        assert!(!s.in_game());
        s.apply(&joined(), T0 + 30_000);
        assert!(s.in_game(), "joined again");
        s.apply(&ClientLogEvent::LeftVoluntarily, T0 + 40_000);
        assert!(!s.in_game(), "left");
    }

    #[test]
    fn the_logged_account_is_the_last_one_seen() {
        let mut s = ClientLogSession::default();
        assert_eq!(s.logged_user_id(), None);
        s.absorb(
            "x [FLog::Output] ! Joining game 'a' place 1 at 10.0.0.1\n\
             x [FLog::GameJoinLoadTime] Report game_join_loadtime: placeid:1, userid:10, \n",
            T0,
        );
        assert_eq!(s.logged_user_id(), Some(10));
        assert!(s.in_game(), "the account line does not change the session state");
        s.apply(&ClientLogEvent::JoinedAs { user_id: 20 }, T0 + 1_000);
        assert_eq!(s.logged_user_id(), Some(20));
    }

    #[test]
    fn the_server_of_the_last_join_comes_with_the_destination() {
        let mut s = ClientLogSession::default();
        s.absorb(
            "x [FLog::Output] ! Joining game 'a' place 1 at 10.0.0.1\n\
             x [FLog::Network] UDMUX Address = 128.116.21.33, Port = 1 | RCC Server Address = 10.0.0.1, Port = 1\n\
             x [FLog::Output] Server Prefix: 0.743.0.7431129_20261014T203500Z_RCC_b25e4\n",
            T0,
        );
        let d = s.destination().unwrap();
        assert_eq!(d.place_id, 1);
        assert_eq!(d.udmux_address.as_deref(), Some("128.116.21.33"));
        assert!(d.server_started_ms.is_some());

        // Teleporte para outro servidor: o de antes não vale até as linhas novas.
        s.absorb("x [FLog::Output] ! Joining game 'b' place 2 at 10.0.0.2\n", T0 + 1_000);
        let d = s.destination().unwrap();
        assert_eq!(d.place_id, 2);
        assert_eq!(d.udmux_address, None);
        assert_eq!(d.server_started_ms, None);
        s.absorb(
            "x [FLog::Network] UDMUX Address = 128.116.30.33, Port = 2 | RCC Server Address = 10.0.0.2, Port = 2\n",
            T0 + 1_100,
        );
        assert_eq!(s.destination().unwrap().udmux_address.as_deref(), Some("128.116.30.33"));
    }

    #[test]
    fn server_lines_before_any_join_are_ignored() {
        let mut s = ClientLogSession::default();
        s.absorb(
            "x [FLog::Network] UDMUX Address = 128.116.21.33, Port = 1\n\
             x [FLog::Output] Server Prefix: 0.743.0.7431129_20261014T203500Z_RCC_b25e4\n",
            T0,
        );
        assert_eq!(s.destination(), None);
    }

    #[test]
    fn the_destination_is_the_last_game_joined() {
        let mut s = ClientLogSession::default();
        assert_eq!(s.destination(), None);
        s.apply(
            &ClientLogEvent::JoinedGame {
                place_id: Some(10),
                job_id: Some("a".into()),
            },
            T0,
        );
        s.apply(
            &ClientLogEvent::JoinedGame {
                place_id: Some(20),
                job_id: None,
            },
            T0 + 1_000,
        );
        assert_eq!(
            s.destination(),
            Some(&JoinedDestination {
                place_id: 20,
                job_id: None,
                ..JoinedDestination::default()
            })
        );
        // Uma linha sem place não apaga o destino conhecido.
        s.apply(
            &ClientLogEvent::JoinedGame {
                place_id: None,
                job_id: Some("b".into()),
            },
            T0 + 2_000,
        );
        assert_eq!(s.destination().map(|d| d.place_id), Some(20));
        // A queda também não: é para lá que a reconexão volta.
        s.apply(&lost(), T0 + 3_000);
        s.settle(T0 + 3_000);
        assert_eq!(s.destination().map(|d| d.place_id), Some(20));
    }

    #[test]
    fn replaying_a_whole_log_ends_in_its_last_state() {
        // O monitor lê o log inteiro na 1ª vez (app reaberto com o cliente já
        // em jogo): queda antiga seguida de join não aparece.
        let log = "\
x [FLog::Output] ! Joining game 'a' place 1 at 10.0.0.1
x [FLog::Network] Disconnection Notification. Reason: 277
x [FLog::Output] ! Joining game 'b' place 1 at 10.0.0.2
x [FLog::UgcExperienceController] UgcExperienceController: doTeleport: url
x [DFLog::NetworkClient] Client:Disconnect
x [FLog::SessionTransitionFSM] Teleported.
x [FLog::Output] ! Joining game 'c' place 2 at 10.0.0.3
x [DFLog::RbxTransportDummyClient] Disconnected from server for reason: Player: 285 (DisconnectClientInitiated)
";
        let mut s = ClientLogSession::default();
        s.absorb(log, T0);
        s.settle(T0 + 60_000);
        assert!(s.current_drop().is_none());
        assert!(s.ended_without_leaving());
    }
}

/// O trecho do log de cada queda (Report a problem, 15/11/2026): as linhas em
/// volta da desconexão, mesmo quando ela chega entre duas leituras, e o fim do
/// log para o cliente que quebrou sem linha de queda.
#[cfg(test)]
mod client_log_excerpt_tests {
    use super::*;

    fn l(body: &str) -> String {
        format!("2026-11-15T01:02:03.456Z,12.3,1a2b,6 {body}")
    }

    #[test]
    fn the_excerpt_holds_the_lines_around_the_disconnect() {
        let mut s = ClientLogSession::default();
        let before: Vec<String> = (1..=6).map(|i| l(&format!("[FLog::Output] noise {i}"))).collect();
        s.absorb(&before.join("\n"), 1_000);
        s.absorb(&l("[FLog::Output] ! Joining game 'job' place 1234567 at 10.0.0.1"), 1_500);
        // A queda chega numa leitura nova: o "antes" vem do fim da anterior.
        s.absorb(
            &[
                l("[FLog::Network] about to drop"),
                l("[FLog::Network] Sending disconnect with reason: 273"),
                l("[FLog::Output] after 1"),
            ]
            .join("\n"),
            2_000,
        );
        s.absorb(&[l("after 2"), l("after 3"), l("after 4"), l("too late")].join("\n"), 2_500);
        s.settle(2_500);
        let excerpt = s.drop_excerpt(false).expect("a drop has its excerpt");
        let text = excerpt.join("\n");
        assert!(text.contains("noise 5") && text.contains("noise 6"), "{text}");
        assert!(text.contains("Joining game") && text.contains("about to drop"), "{text}");
        assert!(text.contains("reason: 273"), "{text}");
        assert!(text.contains("after 4") && !text.contains("too late"), "{text}");
        assert!(!text.contains("noise 4"), "only a few lines before: {text}");
    }

    #[test]
    fn joining_again_forgets_the_excerpt_and_a_crash_uses_the_end_of_the_log() {
        let mut s = ClientLogSession::default();
        s.absorb(
            &[
                l("! Joining game 'job' place 1 at 10.0.0.1"),
                l("Sending disconnect with reason: 277"),
                l("! Joining game 'job2' place 1 at 10.0.0.1"),
                l("[FLog::Output] last words"),
            ]
            .join("\n"),
            1_000,
        );
        s.settle(1_000);
        assert_eq!(s.drop_excerpt(false), None, "back in game: no drop, no excerpt");
        let tail = s.drop_excerpt(true).unwrap();
        assert!(tail.last().unwrap().contains("last words"));
        assert!(tail.len() <= EXCERPT_TAIL_LINES);
    }
}

#[cfg(test)]
mod client_health_monitor_tests {
    use super::*;
    use std::cell::RefCell;
    use std::path::{Path, PathBuf};

    const T0: i64 = 1_791_000_000_000;

    #[derive(Default)]
    struct FakeOs {
        alive: RefCell<HashSet<u32>>,
        logs: RefCell<HashMap<u32, (PathBuf, String)>>,
        terminated: RefCell<HashSet<u32>>,
        locate_calls: RefCell<u32>,
        /// PID → título da janela principal (sem entrada: sem janela).
        titles: RefCell<HashMap<u32, String>>,
        set_calls: RefCell<u32>,
        hung: RefCell<HashSet<u32>>,
        /// PID → log de **outro** cliente, devolvido uma vez pelo `locate_logs`
        /// (o casamento errado do relato de 31/10/2026).
        misplaced: RefCell<HashMap<u32, PathBuf>>,
        unhealthy: RefCell<HashSet<u32>>,
        /// PID → caixas de diálogo (`#32770`) abertas.
        dialogs: RefCell<HashMap<u32, Vec<ClientDialog>>>,
        /// Quando o Roblox gravou o último crash dump (nenhum: `None`).
        dump_at: RefCell<Option<i64>>,
        /// A foto dos processos falha (o Windows recusa): `alive_pids` = `None`.
        snapshot_failed: std::cell::Cell<bool>,
    }

    impl FakeOs {
        fn with_client(pid: u32, log: &str) -> Self {
            let os = Self::default();
            os.alive.borrow_mut().insert(pid);
            os.logs
                .borrow_mut()
                .insert(pid, (PathBuf::from(format!("C:/logs/{pid}.log")), log.to_string()));
            os
        }
        fn append(&self, pid: u32, more: &str) {
            self.logs.borrow_mut().get_mut(&pid).unwrap().1.push_str(more);
        }
    }

    impl ClientHealthOs for FakeOs {
        fn alive_pids(&self) -> Option<HashSet<u32>> {
            (!self.snapshot_failed.get()).then(|| self.alive.borrow().clone())
        }
        fn locate_logs(&self, pids: &[u32], taken: &HashSet<PathBuf>) -> HashMap<u32, PathBuf> {
            *self.locate_calls.borrow_mut() += 1;
            let mut found: HashMap<u32, PathBuf> = self
                .logs
                .borrow()
                .iter()
                .filter(|(pid, (path, _))| pids.contains(pid) && !taken.contains(path))
                .map(|(pid, (path, _))| (*pid, path.clone()))
                .collect();
            for pid in pids {
                if let Some(path) = self.misplaced.borrow_mut().remove(pid) {
                    if !taken.contains(&path) {
                        found.retain(|_, p| *p != path);
                        found.insert(*pid, path);
                    }
                }
            }
            found
        }
        fn read_log(&self, path: &Path, offset: u64, max: u64) -> Option<Vec<u8>> {
            let logs = self.logs.borrow();
            let (_, content) = logs.values().find(|(p, _)| p == path)?;
            let bytes = content.as_bytes();
            let start = (offset as usize).min(bytes.len());
            let end = (start + max as usize).min(bytes.len());
            Some(bytes[start..end].to_vec())
        }
        fn terminated_by_app(&self, pid: u32) -> bool {
            self.terminated.borrow().contains(&pid)
        }
        fn main_window(&self, pid: u32) -> Option<isize> {
            self.titles.borrow().contains_key(&pid).then_some(pid as isize)
        }
        fn window_title(&self, hwnd: isize) -> String {
            self.titles.borrow().get(&(hwnd as u32)).cloned().unwrap_or_default()
        }
        fn set_window_title(&self, hwnd: isize, title: &str) -> bool {
            *self.set_calls.borrow_mut() += 1;
            self.titles.borrow_mut().insert(hwnd as u32, title.to_string());
            true
        }
        fn is_hung(&self, hwnd: isize) -> bool {
            self.hung.borrow().contains(&(hwnd as u32))
        }
        fn window_titles(&self, pid: u32) -> Vec<String> {
            self.titles.borrow().get(&pid).cloned().into_iter().collect()
        }
        fn closed_as_unhealthy(&self, pid: u32) -> bool {
            self.unhealthy.borrow().contains(&pid)
        }
        fn error_dialogs(&self, pid: u32) -> Vec<ClientDialog> {
            self.dialogs.borrow().get(&pid).cloned().unwrap_or_default()
        }
        fn crash_dump_since(&self, since_ms: i64) -> bool {
            self.dump_at.borrow().is_some_and(|at| at >= since_ms)
        }
    }

    const JOIN: &str = "x [FLog::Output] ! Joining game 'a' place 1 at 10.0.0.1\n";
    const LOST: &str = "x [FLog::Network] Disconnection Notification. Reason: 277\n";
    const LEAVE: &str = "x [FLog::SingleSurfaceApp] leaveUGCGameInternal\n";

    const CHALLENGE: &str = "x [FLog::Output] {\"feature\":\"challengeDisplayed\"}\n";
    const CHALLENGE_DONE: &str = "x [FLog::Output] {\"feature\":\"challengeCompleted\"}\n";

    fn crash_of(notices: &[HealthNotice]) -> bool {
        notices.iter().any(|n| {
            matches!(n, HealthNotice::Dropped { user_id: 1, drop, .. } if drop.kind == DropKind::Crashed)
        })
    }

    /// Relatos de 08/11/2026: "3 alts just closed … multialt dont tried to
    /// reopen them". Quem limpa o tracker (Watcher, a cada 6 s; qualquer
    /// launch) podia chegar antes da passada de 2 s: o cliente sumia sem nunca
    /// ser visto morto, e a reconexão nem começava.
    #[test]
    fn a_crash_is_not_lost_when_the_tracker_forgets_the_client_first() {
        let os = FakeOs::with_client(10, JOIN);
        let mut monitor = ClientHealthMonitor::new();
        monitor.tick(&os, &[ours(1, 10), ours(2, 20)], T0);
        os.alive.borrow_mut().remove(&10);
        let notices = monitor.tick(&os, &[ours(2, 20)], T0 + 2_000);
        assert!(crash_of(&notices), "{notices:?}");
        // A reconexão lê o destino do retrato desta passada.
        assert!(monitor.views()[&1].exited);
        assert!(monitor.views()[&1].destination.is_some());
        // Avisa uma vez só e esquece.
        assert!(!crash_of(&monitor.tick(&os, &[ours(2, 20)], T0 + 4_000)));
        assert!(!monitor.views().contains_key(&1));
    }

    /// Relatório de quedas: cada queda diz como o app a percebeu.
    #[test]
    fn each_drop_says_how_it_was_noticed() {
        let detected = |monitor: &ClientHealthMonitor| monitor.session_snapshots()[&1].drop_detected;

        let os = FakeOs::with_client(10, JOIN);
        let mut monitor = ClientHealthMonitor::new();
        monitor.tick(&os, &[ours(1, 10)], T0);
        assert_eq!(detected(&monitor), None);
        os.append(10, LOST);
        monitor.tick(&os, &[ours(1, 10)], T0 + 2_000);
        assert_eq!(detected(&monitor), Some(DropDetection::Log));

        let os = FakeOs::with_client(10, JOIN);
        let mut monitor = ClientHealthMonitor::new();
        monitor.tick(&os, &[ours(1, 10)], T0);
        os.titles.borrow_mut().insert(10, "Roblox Crash".into());
        monitor.tick(&os, &[ours(1, 10)], T0 + 2_000);
        assert_eq!(detected(&monitor), Some(DropDetection::CrashDialog));

        let os = FakeOs::with_client(10, JOIN);
        let mut monitor = ClientHealthMonitor::new();
        monitor.tick(&os, &[ours(1, 10)], T0);
        os.alive.borrow_mut().clear();
        monitor.tick(&os, &[ours(1, 10)], T0 + 2_000);
        assert_eq!(detected(&monitor), Some(DropDetection::ProcessEnded));

        let os = FakeOs::with_client(10, JOIN);
        let mut monitor = ClientHealthMonitor::new();
        monitor.tick(&os, &[ours(1, 10)], T0);
        os.alive.borrow_mut().clear();
        os.terminated.borrow_mut().insert(10);
        os.unhealthy.borrow_mut().insert(10);
        monitor.tick(&os, &[ours(1, 10)], T0 + 2_000);
        assert_eq!(detected(&monitor), Some(DropDetection::ClosedByApp));
    }

    /// Se a foto dos processos falha (o Windows recusa a lista), o que sai dela
    /// vem vazio. Isso **não** é "todos os clientes fecharam": nesta passada o
    /// monitor não decide nada, e a seguinte vê os clientes como estão.
    #[test]
    fn a_failed_process_snapshot_is_not_a_crash_of_every_client() {
        let os = FakeOs::with_client(10, JOIN);
        let mut monitor = ClientHealthMonitor::new();
        monitor.tick(&os, &[ours(1, 10)], T0);
        os.snapshot_failed.set(true);
        let notices = monitor.tick(&os, &[ours(1, 10)], T0 + 2_000);
        assert!(notices.is_empty(), "a failed snapshot must not report drops: {notices:?}");
        assert!(!monitor.views()[&1].exited, "the client must not be marked as exited");
        // A foto volta e o cliente continua lá: nada aconteceu.
        os.snapshot_failed.set(false);
        assert!(monitor.tick(&os, &[ours(1, 10)], T0 + 4_000).is_empty());
        assert!(!monitor.views()[&1].exited);
    }

    /// A foto que falhou adia o aviso, não o apaga: o cliente que de fato
    /// fechou continua sendo visto como queda na primeira foto boa.
    #[test]
    fn a_real_crash_is_still_seen_once_the_snapshot_works_again() {
        let os = FakeOs::with_client(10, JOIN);
        let mut monitor = ClientHealthMonitor::new();
        monitor.tick(&os, &[ours(1, 10)], T0);
        os.alive.borrow_mut().clear();
        os.snapshot_failed.set(true);
        assert!(monitor.tick(&os, &[ours(1, 10)], T0 + 2_000).is_empty());
        os.snapshot_failed.set(false);
        assert!(crash_of(&monitor.tick(&os, &[ours(1, 10)], T0 + 4_000)));
    }

    #[test]
    fn a_crash_of_the_last_client_is_not_lost_either() {
        let os = FakeOs::with_client(10, JOIN);
        let mut monitor = ClientHealthMonitor::new();
        monitor.tick(&os, &[ours(1, 10)], T0);
        os.alive.borrow_mut().clear();
        assert!(crash_of(&monitor.tick(&os, &[], T0 + 2_000)));
    }

    #[test]
    fn a_client_the_app_closed_and_forgot_is_not_a_crash() {
        let os = FakeOs::with_client(10, JOIN);
        let mut monitor = ClientHealthMonitor::new();
        monitor.tick(&os, &[ours(1, 10)], T0);
        os.alive.borrow_mut().clear();
        os.terminated.borrow_mut().insert(10);
        assert!(!crash_of(&monitor.tick(&os, &[], T0 + 2_000)));
    }

    #[test]
    fn a_new_client_of_the_account_is_not_a_crash_of_the_old_one() {
        let os = FakeOs::with_client(10, JOIN);
        let mut monitor = ClientHealthMonitor::new();
        monitor.tick(&os, &[ours(1, 10)], T0);
        os.alive.borrow_mut().clear();
        os.alive.borrow_mut().insert(11);
        assert!(!crash_of(&monitor.tick(&os, &[ours(1, 11)], T0 + 2_000)));
    }

    /// Fechar a janela escreve a saída e termina em menos de 2 s: sem ler o
    /// fim do log, a pessoa fechando parecia queda e a conta voltava sozinha.
    #[test]
    fn the_last_lines_of_the_log_count_when_the_client_ends() {
        let os = FakeOs::with_client(10, JOIN);
        let mut monitor = ClientHealthMonitor::new();
        monitor.tick(&os, &[ours(1, 10)], T0);
        os.append(10, LEAVE);
        os.alive.borrow_mut().clear();
        assert!(!crash_of(&monitor.tick(&os, &[ours(1, 10)], T0 + 2_000)));
    }

    #[test]
    fn the_roblox_crash_box_is_a_drop_while_the_process_is_alive() {
        let os = FakeOs::with_client(10, JOIN);
        let mut monitor = ClientHealthMonitor::new();
        monitor.tick(&os, &[ours(1, 10)], T0);
        assert!(monitor.views()[&1].in_game);
        os.titles.borrow_mut().insert(10, "Roblox Crash".to_string());
        assert!(crash_of(&monitor.tick(&os, &[ours(1, 10)], T0 + 2_000)));
        // Sem isto a reconexão diria "já voltou ao jogo" e deixaria como está.
        assert!(!monitor.views()[&1].in_game);
        assert!(!monitor.views()[&1].exited);
    }

    /// Ideia 37: qualquer caixa de erro (`#32770`) do processo do cliente é
    /// queda, não só a "Roblox Crash" — com o título e o texto guardados, sem
    /// IP, link nem caminho.
    #[test]
    fn any_error_dialog_of_the_client_is_a_drop_with_its_title_and_text() {
        let os = FakeOs::with_client(10, JOIN);
        let mut monitor = ClientHealthMonitor::new();
        monitor.tick(&os, &[ours(1, 10)], T0);
        os.dialogs.borrow_mut().insert(
            10,
            vec![ClientDialog {
                title: "Roblox".into(),
                text: "Failed to connect to 128.116.21.33. See https://x.example/help or C:\\Users\\me\\log.txt (error 0x1F)"
                    .into(),
            }],
        );
        assert!(crash_of(&monitor.tick(&os, &[ours(1, 10)], T0 + 2_000)));
        let snap = &monitor.session_snapshots()[&1];
        assert_eq!(snap.drop_detected, Some(DropDetection::ErrorDialog));
        let autopsy = snap.autopsy.clone().expect("the dialog goes with the drop");
        assert_eq!(autopsy.dialog_title.as_deref(), Some("Roblox"));
        let text = autopsy.dialog_text.expect("the dialog text is kept");
        assert!(text.starts_with("Failed to connect to"), "{text}");
        assert!(text.contains("(error 0x1F)"), "{text}");
        assert!(!text.contains("128.116"), "{text}");
        assert!(!text.contains("http"), "{text}");
        assert!(!text.contains("Users"), "{text}");
        // A caixa aberta não é "em jogo", e o processo continua vivo.
        assert!(!monitor.views()[&1].in_game);
        assert!(!monitor.views()[&1].exited);
    }

    #[test]
    fn a_crash_titled_dialog_is_still_the_crash_dialog() {
        let os = FakeOs::with_client(10, JOIN);
        let mut monitor = ClientHealthMonitor::new();
        monitor.tick(&os, &[ours(1, 10)], T0);
        os.dialogs.borrow_mut().insert(
            10,
            vec![ClientDialog {
                title: "Roblox Crash".into(),
                text: "An unexpected error occurred and Roblox needs to quit.  We're sorry!".into(),
            }],
        );
        assert!(crash_of(&monitor.tick(&os, &[ours(1, 10)], T0 + 2_000)));
        let snap = &monitor.session_snapshots()[&1];
        assert_eq!(snap.drop_detected, Some(DropDetection::CrashDialog));
        assert_eq!(snap.autopsy.as_ref().and_then(|a| a.dialog_title.as_deref()), Some("Roblox Crash"));
    }

    /// A caixa de erro antes de entrar no jogo também é o launch que falhou:
    /// o retrato a mostra como queda (a fila e a reconexão a veem).
    #[test]
    fn an_error_dialog_before_joining_is_a_failed_launch() {
        let os = FakeOs::with_client(10, "x [FLog::Output] starting\n");
        let mut monitor = ClientHealthMonitor::new();
        monitor.tick(&os, &[ours(1, 10)], T0);
        os.dialogs.borrow_mut().insert(
            10,
            vec![ClientDialog { title: "Error".into(), text: "An error occurred while starting Roblox".into() }],
        );
        assert!(crash_of(&monitor.tick(&os, &[ours(1, 10)], T0 + 2_000)));
        assert!(monitor.views()[&1].drop.is_some());
    }

    /// Ideia 57: o cliente que fechou sozinho leva a autópsia — quanto tempo
    /// rodou, a última linha de erro do log e se o Roblox gravou um crash dump.
    #[test]
    fn a_client_that_closed_by_itself_carries_its_autopsy() {
        let os = FakeOs::with_client(10, JOIN);
        let mut monitor = ClientHealthMonitor::new();
        monitor.tick(&os, &[ours(1, 10)], T0);
        os.append(
            10,
            "2026-11-14T10:00:00.000Z,12.5,1a2b,6 [FLog::Error] Texture failed to load from C:\\Roblox\\x.png: out of memory\n",
        );
        *os.dump_at.borrow_mut() = Some(T0 + 3_590_000);
        os.alive.borrow_mut().clear();
        assert!(crash_of(&monitor.tick(&os, &[ours(1, 10)], T0 + 3_600_000)));
        let snap = &monitor.session_snapshots()[&1];
        assert_eq!(snap.drop_detected, Some(DropDetection::ProcessEnded));
        let autopsy = snap.autopsy.clone().expect("autopsy");
        assert_eq!(autopsy.ran_ms, Some(3_600_000));
        assert_eq!(autopsy.crash_dump, Some(true));
        let line = autopsy.last_log_error.expect("the last error line");
        assert!(line.starts_with("Texture failed to load"), "{line}");
        assert!(line.contains("out of memory"), "{line}");
        assert!(!line.contains("Roblox\\"), "{line}");
        assert!(!line.contains("2026-11-14"), "the log prefix is cut: {line}");
    }

    #[test]
    fn no_dump_and_no_error_line_say_so_and_the_app_closing_it_has_no_autopsy() {
        let os = FakeOs::with_client(10, JOIN);
        let mut monitor = ClientHealthMonitor::new();
        monitor.tick(&os, &[ours(1, 10)], T0);
        // Um dump velho (de antes do cliente) não conta.
        *os.dump_at.borrow_mut() = Some(T0 - 3_600_000);
        os.alive.borrow_mut().clear();
        monitor.tick(&os, &[ours(1, 10)], T0 + 60_000);
        let autopsy = monitor.session_snapshots()[&1].autopsy.clone().expect("autopsy");
        assert_eq!(autopsy.crash_dump, Some(false));
        assert_eq!(autopsy.last_log_error, None);

        // O app fechou (memória, travado): não é "fechou sozinho".
        let os = FakeOs::with_client(10, JOIN);
        let mut monitor = ClientHealthMonitor::new();
        monitor.tick(&os, &[ours(1, 10)], T0);
        os.alive.borrow_mut().clear();
        os.terminated.borrow_mut().insert(10);
        os.unhealthy.borrow_mut().insert(10);
        monitor.tick(&os, &[ours(1, 10)], T0 + 2_000);
        assert_eq!(monitor.session_snapshots()[&1].autopsy, None);
    }

    #[test]
    fn only_the_real_crash_box_title_counts() {
        assert!(is_crash_dialog_title("Roblox Crash"));
        assert!(is_crash_dialog_title("An unexpected error occurred and Roblox needs to quit."));
        assert!(!is_crash_dialog_title("Roblox"));
        // Apelido da conta no título que o app põe.
        assert!(!is_crash_dialog_title("Roblox Crash — Roblox"));
    }

    /// O Watcher e o teto de memória fecham o cliente doente, e a conta ficava
    /// fechada: nada avisava a reconexão.
    #[test]
    fn a_client_closed_for_being_unhealthy_is_a_drop() {
        let os = FakeOs::with_client(10, JOIN);
        let mut monitor = ClientHealthMonitor::new();
        monitor.tick(&os, &[ours(1, 10)], T0);
        os.alive.borrow_mut().clear();
        os.terminated.borrow_mut().insert(10);
        os.unhealthy.borrow_mut().insert(10);
        assert!(crash_of(&monitor.tick(&os, &[], T0 + 2_000)));
    }

    #[test]
    fn a_client_that_ended_is_not_listed_as_open() {
        let os = FakeOs::with_client(10, JOIN);
        let mut monitor = ClientHealthMonitor::new();
        monitor.tick(&os, &[ours(1, 10)], T0);
        assert!(client_still_open(monitor.views().get(&1)));
        os.alive.borrow_mut().clear();
        monitor.tick(&os, &[ours(1, 10)], T0 + 2_000);
        assert!(!client_still_open(monitor.views().get(&1)));
        assert!(client_still_open(None));
    }

    #[test]
    fn windows_is_tight_on_ram_or_on_committed_memory() {
        // 16 GB: abaixo de 1,6 GB livres.
        assert_eq!(tight_memory((1_500, 16_000), (20_000, 32_000)), Some((1_500, 16_000)));
        assert_eq!(tight_memory((4_000, 16_000), (20_000, 32_000)), None);
        // RAM sobrando, mas o arquivo de paginação acabou: é o que quebra.
        assert_eq!(tight_memory((4_000, 16_000), (900, 18_000)), Some((900, 18_000)));
        // 64 GB: 10% seriam 6,4 GB, mas 3 GB livres ainda cabem clientes.
        assert_eq!(tight_memory((3_000, 64_000), (30_000, 80_000)), None);
        assert_eq!(tight_memory((0, 0), (0, 0)), None);
    }

    /// Bateria de 25/10/2026: 3 de 4 contas pararam na tela "confirme que é
    /// humano" e o app só dizia "ainda fora de um jogo". Agora avisa uma vez
    /// quando ela aparece e outra quando some, e a Sessão mostra.
    #[test]
    fn a_human_check_becomes_a_notice_and_shows_in_the_view() {
        let os = FakeOs::with_client(10, CHALLENGE);
        let mut monitor = ClientHealthMonitor::new();
        let notices = monitor.tick(&os, &[ours(1, 10)], T0);
        assert_eq!(notices, vec![HealthNotice::Challenge { user_id: 1, pending: true, resolved: false }]);
        assert!(monitor.views()[&1].challenge);

        // Nada novo no log: não repete o aviso.
        assert!(monitor.tick(&os, &[ours(1, 10)], T0 + 2_000).is_empty());

        os.append(10, CHALLENGE_DONE);
        let notices = monitor.tick(&os, &[ours(1, 10)], T0 + 4_000);
        assert_eq!(notices, vec![HealthNotice::Challenge { user_id: 1, pending: false, resolved: true }]);
        assert!(!monitor.views()[&1].challenge);
    }

    #[test]
    fn a_closed_client_is_no_longer_waiting_for_a_human_check() {
        let os = FakeOs::with_client(10, CHALLENGE);
        let mut monitor = ClientHealthMonitor::new();
        monitor.tick(&os, &[ours(1, 10)], T0);
        os.alive.borrow_mut().clear();
        let notices = monitor.tick(&os, &[ours(1, 10)], T0 + 2_000);
        // Fechou sem resolver: a marca da conta fica (`human_check_mark`).
        assert!(
            notices.contains(&HealthNotice::Challenge { user_id: 1, pending: false, resolved: false }),
            "{notices:?}"
        );
        assert!(!monitor.views()[&1].challenge);
    }

    /// Pedido do dono (26/10/2026): ao abrir o app, nada dizia quais contas
    /// tinham parado na verificação "confirme que é humano" na última vez. A
    /// conta guarda a marca até a verificação ser resolvida ou ela entrar num jogo.
    #[test]
    fn the_account_keeps_the_human_check_mark_until_it_is_solved() {
        assert_eq!(human_check_mark(true, false), Some(true));
        assert_eq!(human_check_mark(false, true), Some(false));
        // Cliente fechado com a verificação na tela: continua marcada.
        assert_eq!(human_check_mark(false, false), None);
    }

    #[test]
    fn joining_a_game_after_a_human_check_clears_the_mark() {
        let os = FakeOs::with_client(10, CHALLENGE);
        let mut monitor = ClientHealthMonitor::new();
        monitor.tick(&os, &[ours(1, 10)], T0);
        os.append(10, "x [FLog::Output] ! Joining game 'abc' place 123 at 1.2.3.4
");
        let notices = monitor.tick(&os, &[ours(1, 10)], T0 + 2_000);
        let resolved = notices.iter().any(|n| matches!(n, HealthNotice::Challenge { user_id: 1, resolved: true, .. }));
        assert!(resolved, "{notices:?}");
    }

    /// Relato do Discord (13/11/2026): a conta pegou a verificação numa semana e
    /// nas seguintes entrava direto no jogo, mas a marca da lista nunca saía. O
    /// aviso de "resolvida" só nascia na mesma sessão em que ela apareceu; um
    /// cliente novo que entra no jogo sem verificação não avisava nada.
    #[test]
    fn a_later_session_in_game_clears_an_old_human_check() {
        let os = FakeOs::with_client(10, JOIN);
        let mut monitor = ClientHealthMonitor::new();
        monitor.tick(&os, &[ours(1, 10)], T0);
        assert_eq!(accounts_past_a_human_check(&monitor.views()), vec![1]);
    }

    #[test]
    fn only_accounts_really_in_game_clear_the_human_check() {
        // Verificação na tela: ainda não passou.
        let os = FakeOs::with_client(10, CHALLENGE);
        let mut monitor = ClientHealthMonitor::new();
        monitor.tick(&os, &[ours(1, 10)], T0);
        assert!(accounts_past_a_human_check(&monitor.views()).is_empty());

        // Entrou como outra conta: a desta conta não foi provada.
        let mut views = HashMap::new();
        let mut view = in_game_view();
        view.wrong_account_user_id = Some(99);
        views.insert(1, view);
        assert!(accounts_past_a_human_check(&views).is_empty());
    }

    fn in_game_view() -> ClientHealthView {
        ClientHealthView {
            pid: 10,
            log_found: true,
            drop: None,
            window_title: None,
            not_responding: false,
            in_game: true,
            wrong_account_user_id: None,
            server: None,
            challenge: false,
            destination: None,
            exited: false,
        }
    }

    fn ours(user_id: i64, pid: u32) -> TrackedClient {
        TrackedClient {
            user_id,
            pid,
            adopted: false,
            window_label: None,
            browser_tracker_id: String::new(),
        }
    }

    fn launched_with(user_id: i64, pid: u32, tracker_id: &str) -> TrackedClient {
        TrackedClient {
            browser_tracker_id: tracker_id.to_string(),
            ..ours(user_id, pid)
        }
    }

    fn named(user_id: i64, pid: u32, label: &str) -> TrackedClient {
        TrackedClient {
            window_label: Some(label.to_string()),
            ..ours(user_id, pid)
        }
    }

    /// A presença do Roblox (reconnect.rs) avisa por `report_out_of_game`: a
    /// passada seguinte vira queda pelo caminho de sempre. Só o cliente certo,
    /// nunca o do site.
    #[test]
    fn a_client_roblox_says_is_out_of_the_game_drops_on_the_next_pass() {
        let os = FakeOs::with_client(77_100, JOIN);
        let mut monitor = ClientHealthMonitor::new();
        assert!(monitor.tick(&os, &[ours(77_001, 77_100)], T0).is_empty());
        // Aviso de um cliente antigo da conta não vale para o de agora.
        report_out_of_game(77_001, 77_099);
        assert!(monitor.tick(&os, &[ours(77_001, 77_100)], T0 + 2_000).is_empty());

        report_out_of_game(77_001, 77_100);
        let notices = monitor.tick(&os, &[ours(77_001, 77_100)], T0 + 4_000);
        assert!(
            matches!(&notices[..], [HealthNotice::Dropped { user_id: 77_001, drop, adopted: false }] if drop.code.is_none() && drop.kind == DropKind::Disconnected)
        );
        assert_eq!(monitor.session_snapshots()[&77_001].drop_detected, Some(DropDetection::Presence));
        assert!(!monitor.views()[&77_001].in_game);
        assert!(monitor.tick(&os, &[ours(77_001, 77_100)], T0 + 6_000).is_empty(), "reported once");

        // Cliente aberto pelo site: o app não decide nada por ele.
        let os = FakeOs::with_client(77_200, JOIN);
        let mut monitor = ClientHealthMonitor::new();
        let site = TrackedClient { adopted: true, ..ours(77_002, 77_200) };
        monitor.tick(&os, &[site.clone()], T0);
        report_out_of_game(77_002, 77_200);
        assert!(monitor.tick(&os, &[site], T0 + 2_000).is_empty());
    }

    #[test]
    fn a_drop_in_the_log_becomes_one_notice_and_shows_in_the_view() {
        let os = FakeOs::with_client(100, JOIN);
        let mut monitor = ClientHealthMonitor::new();
        assert!(monitor.tick(&os, &[ours(1, 100)], T0).is_empty());

        os.append(100, LOST);
        let notices = monitor.tick(&os, &[ours(1, 100)], T0 + 2_000);
        assert_eq!(notices.len(), 1);
        assert!(matches!(&notices[0], HealthNotice::Dropped { user_id: 1, drop, .. } if drop.code == Some(277)));
        assert!(monitor.tick(&os, &[ours(1, 100)], T0 + 4_000).is_empty(), "reported once");

        let view = monitor.views().remove(&1).unwrap();
        assert!(view.log_found);
        assert_eq!(view.drop.unwrap().reason, Some(DropReason::ConnectionLost));
    }

    #[test]
    fn a_real_internet_loss_is_reported_while_the_window_stays_open() {
        // A janela segue aberta com o aviso 277 e o log só diz "Lost
        // connection" em texto: antes nada era avisado e a tela mostrava
        // "Playing" para sempre, sem reconexão.
        let os = FakeOs::with_client(100, JOIN);
        let mut monitor = ClientHealthMonitor::new();
        monitor.tick(&os, &[ours(1, 100)], T0);
        os.append(
            100,
            "x [FLog::Network] Client has been disconnected with reason: Lost connection to the game server, please reconnect\n\
             x,Warning [FLog::Network] Lost connection with reason : Lost connection to the game server, please reconnect\n",
        );
        let notices = monitor.tick(&os, &[ours(1, 100)], T0 + 2_000);
        assert_eq!(notices.len(), 1);
        assert!(matches!(&notices[0], HealthNotice::Dropped { user_id: 1, drop, .. } if drop.code == Some(277)));
        let view = monitor.views().remove(&1).unwrap();
        assert!(!view.in_game, "a dropped client is not Playing");
    }

    #[test]
    fn the_view_says_in_game_and_where_until_the_client_ends() {
        let os = FakeOs::with_client(100, "");
        let mut monitor = ClientHealthMonitor::new();
        monitor.tick(&os, &[ours(1, 100)], T0);
        let view = &monitor.views()[&1];
        assert!(view.log_found);
        assert!(!view.in_game, "still loading");
        assert!(!view.exited);

        os.append(100, JOIN);
        monitor.tick(&os, &[ours(1, 100)], T0 + 2_000);
        let view = &monitor.views()[&1];
        assert!(view.in_game);
        assert_eq!(
            view.destination,
            Some(JoinedDestination {
                place_id: 1,
                job_id: Some("a".into()),
                ..JoinedDestination::default()
            })
        );

        os.alive.borrow_mut().clear();
        monitor.tick(&os, &[ours(1, 100)], T0 + 4_000);
        let view = &monitor.views()[&1];
        assert!(!view.in_game, "the process is gone");
        assert!(view.exited);
    }

    #[test]
    fn rejoining_clears_the_drop_with_a_notice() {
        let os = FakeOs::with_client(100, &format!("{JOIN}{LOST}"));
        let mut monitor = ClientHealthMonitor::new();
        monitor.tick(&os, &[ours(1, 100)], T0);
        os.append(100, JOIN);
        let notices = monitor.tick(&os, &[ours(1, 100)], T0 + 2_000);
        assert_eq!(notices, vec![HealthNotice::Recovered { user_id: 1 }]);
        assert!(monitor.views()[&1].drop.is_none());
    }

    #[test]
    fn an_adopted_client_is_watched_too_and_flagged_as_adopted() {
        // Só aviso na tela: quem decide fechar é o Watcher, que ignora adotados.
        let os = FakeOs::with_client(100, &format!("{JOIN}{LOST}"));
        let mut monitor = ClientHealthMonitor::new();
        let notices = monitor.tick(
            &os,
            &[TrackedClient {
                user_id: 1,
                pid: 100,
                adopted: true,
                window_label: None,
                browser_tracker_id: String::new(),
            }],
            T0,
        );
        assert!(matches!(&notices[0], HealthNotice::Dropped { adopted: true, .. }));
    }

    #[test]
    fn a_process_that_ends_without_leaving_crashed() {
        let os = FakeOs::with_client(100, JOIN);
        let mut monitor = ClientHealthMonitor::new();
        monitor.tick(&os, &[ours(1, 100)], T0);
        os.alive.borrow_mut().clear();
        let notices = monitor.tick(&os, &[ours(1, 100)], T0 + 2_000);
        assert!(matches!(&notices[0], HealthNotice::Dropped { drop, .. } if drop.kind == DropKind::Crashed));
    }

    #[test]
    fn closing_the_window_or_the_app_closing_it_is_not_a_crash() {
        let os = FakeOs::with_client(100, &format!("{JOIN}{LEAVE}"));
        let mut monitor = ClientHealthMonitor::new();
        monitor.tick(&os, &[ours(1, 100)], T0);
        os.alive.borrow_mut().clear();
        assert!(monitor.tick(&os, &[ours(1, 100)], T0 + 2_000).is_empty());

        let os = FakeOs::with_client(200, JOIN);
        let mut monitor = ClientHealthMonitor::new();
        monitor.tick(&os, &[ours(2, 200)], T0);
        os.alive.borrow_mut().clear();
        os.terminated.borrow_mut().insert(200);
        assert!(monitor.tick(&os, &[ours(2, 200)], T0 + 2_000).is_empty());
    }

    #[test]
    fn without_a_log_nothing_is_guessed() {
        let os = FakeOs::default();
        os.alive.borrow_mut().insert(100);
        let mut monitor = ClientHealthMonitor::new();
        monitor.tick(&os, &[ours(1, 100)], T0);
        assert!(!monitor.views()[&1].log_found);
        os.alive.borrow_mut().clear();
        assert!(monitor.tick(&os, &[ours(1, 100)], T0 + 2_000).is_empty());
    }

    #[test]
    fn a_missing_log_is_looked_for_again_only_after_the_retry_delay() {
        let os = FakeOs::default();
        os.alive.borrow_mut().insert(100);
        let mut monitor = ClientHealthMonitor::new();
        monitor.tick(&os, &[ours(1, 100)], T0);
        monitor.tick(&os, &[ours(1, 100)], T0 + 2_000);
        assert_eq!(*os.locate_calls.borrow(), 1);
        monitor.tick(&os, &[ours(1, 100)], T0 + CLIENT_LOG_RETRY_MS);
        assert_eq!(*os.locate_calls.borrow(), 2);
    }

    #[test]
    fn a_new_pid_for_the_account_starts_clean() {
        let os = FakeOs::with_client(100, &format!("{JOIN}{LOST}"));
        os.alive.borrow_mut().insert(300);
        os.logs
            .borrow_mut()
            .insert(300, (PathBuf::from("C:/logs/300.log"), JOIN.to_string()));
        let mut monitor = ClientHealthMonitor::new();
        monitor.tick(&os, &[ours(1, 100)], T0);
        assert!(monitor.views()[&1].drop.is_some());
        monitor.tick(&os, &[ours(1, 300)], T0 + 2_000);
        let view = &monitor.views()[&1];
        assert_eq!(view.pid, 300);
        assert!(view.drop.is_none());
    }

    #[test]
    fn only_new_bytes_are_read_and_a_half_line_waits() {
        let os = FakeOs::with_client(100, JOIN);
        let mut monitor = ClientHealthMonitor::new();
        monitor.tick(&os, &[ours(1, 100)], T0);
        // Linha ainda sendo escrita: não conta até ganhar o fim de linha.
        os.append(100, "x [FLog::Network] Disconnection Notification. Reason: 27");
        assert!(monitor.tick(&os, &[ours(1, 100)], T0 + 2_000).is_empty());
        os.append(100, "7\n");
        let notices = monitor.tick(&os, &[ours(1, 100)], T0 + 4_000);
        assert!(matches!(&notices[0], HealthNotice::Dropped { drop, .. } if drop.code == Some(277)));
    }

    #[test]
    fn the_console_line_says_why_in_plain_words() {
        let drop = |kind, reason, code, message: Option<&str>| ClientDrop {
            kind,
            reason,
            code,
            message: message.map(String::from),
            since_ms: T0,
        };
        assert_eq!(
            drop_console_line(&drop(DropKind::Disconnected, Some(DropReason::ConnectionLost), Some(277), None)).render(),
            "Dropped: lost the connection (code 277)"
        );
        assert_eq!(
            drop_console_line(&drop(DropKind::Kicked, None, Some(267), Some("bye"))).render(),
            "Kicked: bye"
        );
        assert_eq!(
            drop_console_line(&drop(DropKind::ServerShutdown, None, Some(274), None)).render(),
            "The server shut down (code 274)"
        );
    }

    // ---- conta errada ------------------------------------------------------

    fn joined_as(user_id: i64) -> String {
        format!("x [FLog::GameJoinLoadTime] Report game_join_loadtime: placeid:1, join_time:0.5, userid:{user_id}, \n")
    }

    #[test]
    fn a_client_that_joined_as_another_account_is_flagged_once_and_kept_open() {
        let os = FakeOs::with_client(100, &format!("{JOIN}{}", joined_as(99)));
        let mut monitor = ClientHealthMonitor::new();
        let notices = monitor.tick(&os, &[ours(1, 100)], T0);
        assert_eq!(
            notices,
            vec![HealthNotice::WrongAccount {
                user_id: 1,
                logged_user_id: 99
            }]
        );
        assert_eq!(monitor.views()[&1].wrong_account_user_id, Some(99));
        assert!(monitor.tick(&os, &[ours(1, 100)], T0 + 2_000).is_empty(), "reported once");
        // Nunca fecha: o processo segue vivo e o app não o terminou.
        assert!(os.alive.borrow().contains(&100));
        assert!(os.terminated.borrow().is_empty());
        assert!(monitor.views()[&1].in_game, "it is still in a game");
    }

    fn bt_line(tracker_id: &str) -> String {
        format!("2026-11-01T00:16:31.156Z,1.156450,b5ec,6,Warning [FLog::LogWin32BTId] LogWin32BTId, App, web launch, websiteBTId is {tracker_id}
")
    }

    /// Relato de 31/10/2026: numa fila, o cliente da bazooka_2g1em leu o log da
    /// 6_chablaupequeno (aberta 7 s antes). A Sessão disse "entrou como outra
    /// conta", a fila parou e a 6_chablaupequeno ficou "fora de um jogo", com as
    /// duas jogando certinho. O log diz de qual launch ele é (`websiteBTId`, o
    /// browser tracker id que o app põe na URL de cada conta): log de outro
    /// launch volta para quem é dele, sem aviso de conta errada.
    #[test]
    fn a_log_from_another_launch_is_handed_back_instead_of_flagging_the_wrong_account() {
        let os = FakeOs::default();
        os.alive.borrow_mut().extend([100, 200]);
        let log_a = format!("{}{JOIN}{}", bt_line("111"), joined_as(1));
        let log_b = format!("{}{JOIN}{}", bt_line("222"), joined_as(2));
        os.logs.borrow_mut().insert(100, (PathBuf::from("C:/logs/a.log"), log_a));
        os.logs.borrow_mut().insert(200, (PathBuf::from("C:/logs/b.log"), log_b));
        // O casamento errado: o cliente de B recebe o log de A, e A fica sem.
        os.misplaced.borrow_mut().insert(200, PathBuf::from("C:/logs/a.log"));
        let clients = [launched_with(1, 100, "111"), launched_with(2, 200, "222")];
        let mut monitor = ClientHealthMonitor::new();

        let mut notices = Vec::new();
        for step in 0..4 {
            notices.extend(monitor.tick(&os, &clients, T0 + step * CLIENT_LOG_RETRY_MS));
        }
        assert!(
            !notices.iter().any(|n| matches!(n, HealthNotice::WrongAccount { .. })),
            "{notices:?}"
        );
        let views = monitor.views();
        assert_eq!(views[&2].wrong_account_user_id, None);
        assert!(views[&1].in_game, "A gets its own log back");
        assert!(views[&2].in_game, "B finds its own log");
    }

    /// O caso de verdade continua: o log é do launch desta conta (mesmo
    /// `websiteBTId`) e o Roblox entrou com outra.
    #[test]
    fn a_log_from_this_launch_that_joined_as_another_account_is_still_flagged() {
        let os = FakeOs::with_client(100, &format!("{}{JOIN}{}", bt_line("111"), joined_as(99)));
        let mut monitor = ClientHealthMonitor::new();
        let notices = monitor.tick(&os, &[launched_with(1, 100, "111")], T0);
        assert_eq!(notices, vec![HealthNotice::WrongAccount { user_id: 1, logged_user_id: 99 }]);
    }

    #[test]
    fn the_right_account_is_not_flagged() {
        let os = FakeOs::with_client(100, &format!("{JOIN}{}", joined_as(1)));
        let mut monitor = ClientHealthMonitor::new();
        assert!(monitor.tick(&os, &[ours(1, 100)], T0).is_empty());
        assert_eq!(monitor.views()[&1].wrong_account_user_id, None);
    }

    #[test]
    fn a_website_client_is_never_flagged_as_the_wrong_account() {
        let os = FakeOs::with_client(100, &format!("{JOIN}{}", joined_as(99)));
        let site = TrackedClient {
            adopted: true,
            ..ours(1, 100)
        };
        let mut monitor = ClientHealthMonitor::new();
        assert!(monitor.tick(&os, &[site], T0).is_empty());
        assert_eq!(monitor.views()[&1].wrong_account_user_id, None);
    }

    // ---- nome da conta no título ------------------------------------------

    fn with_window(pid: u32, title: &str) -> FakeOs {
        let os = FakeOs::with_client(pid, JOIN);
        os.titles.borrow_mut().insert(pid, title.to_string());
        os
    }

    #[test]
    fn the_window_gets_the_account_name_and_keeps_it() {
        let os = with_window(100, "Roblox");
        let mut monitor = ClientHealthMonitor::new();
        monitor.tick(&os, &[named(1, 100, "Main")], T0);
        // O nome vem primeiro: a barra de tarefas mostra o começo do título.
        assert_eq!(os.titles.borrow()[&100], "Main — Roblox");
        assert_eq!(monitor.views()[&1].window_title.as_deref(), Some("Main — Roblox"));

        // Nada mudou: não escreve de novo.
        monitor.tick(&os, &[named(1, 100, "Main")], T0 + 2_000);
        assert_eq!(*os.set_calls.borrow(), 1);

        // O Roblox pôs "Roblox" de volta (teleporte): põe o nome de novo.
        os.titles.borrow_mut().insert(100, "Roblox".into());
        monitor.tick(&os, &[named(1, 100, "Main")], T0 + 4_000);
        assert_eq!(os.titles.borrow()[&100], "Main — Roblox");
    }

    #[test]
    fn turning_the_option_off_gives_the_title_back() {
        let os = with_window(100, "Roblox");
        let mut monitor = ClientHealthMonitor::new();
        monitor.tick(&os, &[named(1, 100, "Main")], T0);
        monitor.tick(&os, &[ours(1, 100)], T0 + 2_000);
        assert_eq!(os.titles.borrow()[&100], "Roblox");
        assert_eq!(monitor.views()[&1].window_title, None);
    }

    #[test]
    fn hiding_names_swaps_the_title_for_the_masked_one() {
        let os = with_window(100, "Roblox");
        let mut monitor = ClientHealthMonitor::new();
        monitor.tick(&os, &[named(1, 100, "Main")], T0);
        let masked = window_account_label("Main", "annabelle", true, 1);
        monitor.tick(&os, &[named(1, 100, &masked)], T0 + 2_000);
        assert_eq!(os.titles.borrow()[&100], "M******** — Roblox");
    }

    #[test]
    fn a_title_roblox_set_to_something_else_is_left_alone() {
        // Erro ou beta no título: as regras do Watcher precisam ver o texto.
        let os = with_window(100, "Roblox Beta");
        let mut monitor = ClientHealthMonitor::new();
        monitor.tick(&os, &[named(1, 100, "Main")], T0);
        assert_eq!(os.titles.borrow()[&100], "Roblox Beta");
        assert_eq!(*os.set_calls.borrow(), 0);
    }

    #[test]
    fn after_the_app_reopens_its_own_title_is_recognized() {
        // O app fechou e abriu de novo: o título já tem o nome, o monitor
        // nasce sem memória e reconhece o título como seu.
        let os = with_window(100, "Main — Roblox");
        let mut monitor = ClientHealthMonitor::new();
        monitor.tick(&os, &[named(1, 100, "Main")], T0);
        assert_eq!(*os.set_calls.borrow(), 0);
        assert_eq!(monitor.views()[&1].window_title.as_deref(), Some("Main — Roblox"));
    }

    #[test]
    fn a_title_from_the_previous_version_is_switched_to_the_new_order() {
        // A versão anterior punha "Roblox — <conta>". Depois de atualizar, a
        // janela que ficou aberta é reconhecida como nossa (não é erro nem
        // título estranho) e passa para "<conta> — Roblox".
        let os = with_window(100, "Roblox — Main");
        let mut monitor = ClientHealthMonitor::new();
        monitor.tick(&os, &[named(1, 100, "Main")], T0);
        assert_eq!(os.titles.borrow()[&100], "Main — Roblox");
        assert_eq!(*os.set_calls.borrow(), 1);
        assert_eq!(monitor.views()[&1].window_title.as_deref(), Some("Main — Roblox"));
    }

    #[test]
    fn a_previous_version_title_with_another_name_is_left_alone() {
        // Só o nome que o app poria agora é reconhecido; outro texto depois de
        // "Roblox — " pode ser o Roblox mostrando um erro.
        let os = with_window(100, "Roblox — Error Code: 429");
        let mut monitor = ClientHealthMonitor::new();
        monitor.tick(&os, &[named(1, 100, "Main")], T0);
        assert_eq!(os.titles.borrow()[&100], "Roblox — Error Code: 429");
        assert_eq!(*os.set_calls.borrow(), 0);
    }

    // ---- "Não respondendo" --------------------------------------------------

    #[test]
    fn a_window_hung_for_30_seconds_is_not_responding_once() {
        let os = with_window(100, "Roblox");
        os.hung.borrow_mut().insert(100);
        let mut monitor = ClientHealthMonitor::new();
        assert!(monitor.tick(&os, &[ours(1, 100)], T0).is_empty());
        assert!(monitor.tick(&os, &[ours(1, 100)], T0 + HUNG_THRESHOLD_MS - 1).is_empty());
        assert!(!monitor.views()[&1].not_responding);

        let notices = monitor.tick(&os, &[ours(1, 100)], T0 + HUNG_THRESHOLD_MS);
        assert_eq!(
            notices,
            vec![HealthNotice::NotResponding {
                user_id: 1,
                not_responding: true
            }]
        );
        assert!(monitor.views()[&1].not_responding);
        assert!(monitor.tick(&os, &[ours(1, 100)], T0 + HUNG_THRESHOLD_MS + 2_000).is_empty());

        os.hung.borrow_mut().clear();
        let notices = monitor.tick(&os, &[ours(1, 100)], T0 + HUNG_THRESHOLD_MS + 4_000);
        assert_eq!(
            notices,
            vec![HealthNotice::NotResponding {
                user_id: 1,
                not_responding: false
            }]
        );
        assert!(!monitor.views()[&1].not_responding);
    }

    #[test]
    fn a_short_freeze_resets_the_count() {
        let os = with_window(100, "Roblox");
        let mut monitor = ClientHealthMonitor::new();
        os.hung.borrow_mut().insert(100);
        monitor.tick(&os, &[ours(1, 100)], T0);
        os.hung.borrow_mut().clear();
        monitor.tick(&os, &[ours(1, 100)], T0 + 20_000);
        os.hung.borrow_mut().insert(100);
        monitor.tick(&os, &[ours(1, 100)], T0 + 22_000);
        monitor.tick(&os, &[ours(1, 100)], T0 + 40_000);
        assert!(!monitor.views()[&1].not_responding, "only 18 s since it froze again");
    }

    #[test]
    fn a_website_client_is_never_flagged_as_not_responding() {
        let os = with_window(100, "Roblox");
        os.hung.borrow_mut().insert(100);
        let site = TrackedClient {
            adopted: true,
            ..ours(1, 100)
        };
        let mut monitor = ClientHealthMonitor::new();
        monitor.tick(&os, &[site.clone()], T0);
        assert!(monitor.tick(&os, &[site], T0 + 60_000).is_empty());
        assert!(!monitor.views()[&1].not_responding);
    }

    #[test]
    fn a_hung_window_is_not_renamed() {
        let os = with_window(100, "Roblox");
        os.hung.borrow_mut().insert(100);
        let mut monitor = ClientHealthMonitor::new();
        monitor.tick(&os, &[named(1, 100, "Main")], T0);
        assert_eq!(*os.set_calls.borrow(), 0);
        os.hung.borrow_mut().clear();
        monitor.tick(&os, &[named(1, 100, "Main")], T0 + 2_000);
        assert_eq!(os.titles.borrow()[&100], "Main — Roblox");
    }

    #[test]
    fn a_client_without_a_window_is_skipped() {
        let os = FakeOs::with_client(100, JOIN);
        let mut monitor = ClientHealthMonitor::new();
        monitor.tick(&os, &[named(1, 100, "Main")], T0);
        assert_eq!(*os.set_calls.borrow(), 0);
    }
}

#[cfg(test)]
mod client_window_title_tests {
    use super::*;

    #[derive(serde::Deserialize)]
    struct MaskCase {
        name: String,
        hidden: bool,
        letters: i64,
        expected: String,
    }

    #[test]
    fn masking_matches_the_app_screen_case_by_case() {
        // Os mesmos casos do src/utils/accountName.test.ts.
        let cases: Vec<MaskCase> =
            serde_json::from_str(include_str!("../../../src/utils/accountNameCases.json")).unwrap();
        assert!(!cases.is_empty());
        for case in cases {
            assert_eq!(
                mask_account_name(&case.name, case.hidden, case.letters),
                case.expected,
                "{:?} hidden={} letters={}",
                case.name,
                case.hidden,
                case.letters
            );
        }
    }

    #[test]
    fn the_label_is_the_alias_or_the_username() {
        assert_eq!(window_account_label("Main", "annabelle", false, 0), "Main");
        assert_eq!(window_account_label("", "annabelle", false, 0), "annabelle");
        assert_eq!(window_account_label("", "annabelle", true, 3), "ann********");
        assert_eq!(window_account_label("", "annabelle", true, 0), "************");
    }

    #[test]
    fn the_account_name_comes_first() {
        assert_eq!(client_window_title("Main"), "Main — Roblox");
        assert_eq!(client_window_title("M********"), "M******** — Roblox");
    }

    #[test]
    fn the_effective_title_also_recognizes_the_previous_order() {
        let ours = client_window_title("Main");
        // O título que a versão anterior punha, com o mesmo nome.
        assert_eq!(effective_client_title("Roblox — Main", None, Some(&ours)), "Roblox");
        assert_eq!(effective_client_title("Roblox — Main", Some("Roblox — Main"), Some(&ours)), "Roblox");
        // Outro nome (ou erro) no formato antigo não é nosso.
        assert_eq!(effective_client_title("Roblox — Other", None, Some(&ours)), "Roblox — Other");
        assert_eq!(effective_client_title("Roblox — Main", None, None), "Roblox — Main");
        // O plano troca o antigo pelo novo.
        assert_eq!(plan_window_title("Roblox — Main", None, Some(&ours)), Some(ours.clone()));
    }

    #[test]
    fn the_effective_title_hides_only_our_own_name() {
        let ours = client_window_title("No Connection Bob");
        // O nome da conta nunca chega às regras do Watcher.
        assert_eq!(effective_client_title(&ours, Some(&ours), None), "Roblox");
        assert_eq!(effective_client_title(&ours, None, Some(&ours)), "Roblox");
        // Título que o app não pôs passa como está.
        assert_eq!(effective_client_title("Roblox — Error Code: 429", None, Some(&ours)), "Roblox — Error Code: 429");
        assert_eq!(effective_client_title("Roblox Beta", None, None), "Roblox Beta");
        assert_eq!(effective_client_title("", None, Some("")), "");
    }

    #[test]
    fn the_plan_only_touches_the_normal_title() {
        let main = client_window_title("Main");
        assert_eq!(plan_window_title("Roblox", None, Some(&main)), Some(main.clone()));
        assert_eq!(plan_window_title(&main, Some(&main), Some(&main)), None);
        assert_eq!(plan_window_title(&main, Some(&main), None), Some("Roblox".into()));
        assert_eq!(plan_window_title("Roblox", None, None), None);
        assert_eq!(plan_window_title("Roblox Beta", None, Some(&main)), None);
        assert_eq!(plan_window_title("Disconnected", None, Some(&main)), None);
    }
}

#[cfg(test)]
mod client_wrong_account_tests {
    use super::*;

    #[test]
    fn only_a_different_logged_account_is_the_wrong_account() {
        assert_eq!(wrong_account(1, Some(2), false), Some(2));
        assert_eq!(wrong_account(1, Some(1), false), None);
        assert_eq!(wrong_account(1, None, false), None, "the log has not said yet");
        assert_eq!(wrong_account(1, Some(2), true), None, "website clients are the person's");
        assert_eq!(wrong_account(0, Some(2), false), None, "no expected account");
    }

    #[test]
    fn the_console_line_says_whether_the_queue_was_paused() {
        assert_eq!(
            wrong_account_console_line(42, true, false).render(),
            "Joined as another Roblox account (user 42). The launch queue was paused"
        );
        assert_eq!(
            wrong_account_console_line(42, false, true).render(),
            "Joined as another Roblox account (user 42). The launch queue waits for your answer"
        );
        assert_eq!(
            wrong_account_console_line(42, false, false).render(),
            "Joined as another Roblox account (user 42)"
        );
    }

    /// O aviso de conta errada pergunta (padrão), segue ou para a fila do jeito
    /// do Stop da Sessão (só quem espera a vez) — e nunca fecha cliente nenhum.
    #[test]
    fn the_wrong_account_notice_stops_the_queue_and_closes_nothing() {
        let source = include_str!("client_health.rs");
        let start = source
            .find("        HealthNotice::WrongAccount {\n            user_id,\n            logged_user_id,\n        } => {")
            .expect("the WrongAccount arm of emit_health_notice");
        let end = start + source[start..].find("        HealthNotice::Recovered").unwrap();
        let arm = &source[start..end];
        assert!(arm.contains("launch_queue_cancel_all_queued(app)"));
        assert!(arm.contains("hold_launch_queue()"));
        assert!(arm.contains("\"WrongAccountQueue\""));
        for forbidden in ["kill", "terminate", "close_client", "cancel_launch("] {
            assert!(!arm.contains(forbidden), "{forbidden}");
        }
    }
}

#[cfg(test)]
mod client_server_region_tests {
    use super::*;
    use crate::api::roblox::IpRegion;

    const T0: i64 = 1_791_000_000_000;
    const TEMPLATE: &str = "<city>, <countryCode>";

    fn view(address: Option<&str>, started: Option<i64>) -> ClientHealthView {
        let destination = JoinedDestination {
            place_id: 1,
            job_id: Some("job".into()),
            udmux_address: address.map(String::from),
            server_started_ms: started,
        };
        ClientHealthView {
            pid: 1,
            log_found: true,
            drop: None,
            window_title: None,
            not_responding: false,
            in_game: true,
            wrong_account_user_id: None,
            server: server_view_of(Some(&destination)),
            challenge: false,
            destination: Some(destination),
            exited: false,
        }
    }

    fn miami(ip: &str) -> IpRegion {
        IpRegion {
            ip: ip.into(),
            city: "Miami".into(),
            region: "Florida".into(),
            country: "United States".into(),
            country_code: "US".into(),
        }
    }

    #[test]
    fn the_server_view_exists_only_when_the_log_said_something() {
        assert_eq!(server_view_of(None), None);
        assert_eq!(server_view_of(Some(&JoinedDestination::default())), None);
        assert_eq!(
            server_view_of(Some(&JoinedDestination {
                server_started_ms: Some(T0),
                ..JoinedDestination::default()
            })),
            Some(ClientServerView {
                region: None,
                started_at_ms: Some(T0)
            })
        );
    }

    #[test]
    fn each_public_address_is_located_once() {
        let views = HashMap::from([
            (1, view(Some("128.116.21.33"), None)),
            (2, view(Some("128.116.21.33"), None)),
            (3, view(Some("128.116.30.33"), None)),
            (4, view(None, Some(T0))),
            // Nunca chega aqui pelo log (o classificador filtra), mas a
            // geolocalização também não pergunta por IP interno.
            (5, view(Some("10.0.0.1"), None)),
        ]);
        let mut lookups = HashMap::new();
        assert_eq!(
            server_addresses_to_locate(&views, &lookups, T0),
            vec!["128.116.21.33".to_string(), "128.116.30.33".to_string()]
        );
        lookups.insert("128.116.21.33".to_string(), ServerRegionLookup::Resolved(miami("128.116.21.33")));
        lookups.insert("128.116.30.33".to_string(), ServerRegionLookup::Pending { since_ms: T0 });
        assert!(server_addresses_to_locate(&views, &lookups, T0 + 1_000).is_empty());
    }

    #[test]
    fn a_failed_lookup_waits_before_asking_again() {
        let views = HashMap::from([(1, view(Some("128.116.21.33"), None))]);
        let failed = server_region_outcome(IpRegion {
            ip: "128.116.21.33".into(),
            city: String::new(),
            region: String::new(),
            country: String::new(),
            country_code: String::new(),
        }, T0);
        assert_eq!(failed, ServerRegionLookup::Failed { at_ms: T0 });
        let lookups = HashMap::from([("128.116.21.33".to_string(), failed)]);
        assert!(server_addresses_to_locate(&views, &lookups, T0 + SERVER_REGION_RETRY_MS - 1).is_empty());
        assert_eq!(server_addresses_to_locate(&views, &lookups, T0 + SERVER_REGION_RETRY_MS).len(), 1);
    }

    #[test]
    fn the_region_is_formatted_with_the_user_template() {
        let mut views = HashMap::from([
            (1, view(Some("128.116.21.33"), Some(T0))),
            (2, view(Some("128.116.30.33"), None)),
        ]);
        let lookups = HashMap::from([
            ("128.116.21.33".to_string(), ServerRegionLookup::Resolved(miami("128.116.21.33"))),
            ("128.116.30.33".to_string(), ServerRegionLookup::Pending { since_ms: T0 }),
        ]);
        apply_server_regions(&mut views, &lookups, TEMPLATE);
        assert_eq!(
            views[&1].server,
            Some(ClientServerView {
                region: Some("Miami, US".into()),
                started_at_ms: Some(T0)
            })
        );
        assert_eq!(views[&2].server.as_ref().unwrap().region, None, "still looking it up");
        apply_server_regions(&mut views, &lookups, "<country>");
        assert_eq!(views[&1].server.as_ref().unwrap().region.as_deref(), Some("United States"));
    }

    #[test]
    fn the_view_serializes_the_server_for_the_session_page() {
        let mut views = HashMap::from([(1, view(Some("128.116.21.33"), Some(T0)))]);
        let lookups = HashMap::from([(
            "128.116.21.33".to_string(),
            ServerRegionLookup::Resolved(miami("128.116.21.33")),
        )]);
        apply_server_regions(&mut views, &lookups, TEMPLATE);
        let json = serde_json::to_value(&views[&1]).unwrap();
        assert_eq!(json["server"]["region"], "Miami, US");
        assert_eq!(json["server"]["startedAtMs"], T0);
        // O IP e o destino ficam no backend.
        assert!(json.get("destination").is_none());
        assert!(!json.to_string().contains("128.116"));
    }

    #[test]
    fn the_monitor_reads_the_server_from_the_log() {
        // Monitor completo com um log de verdade em formato: join, UDMUX, prefixo.
        let log = "x [FLog::Output] ! Joining game 'a' place 1 at 10.0.0.1\n\
                   x [FLog::Network] UDMUX Address = 128.116.21.33, Port = 1 | RCC Server Address = 10.0.0.1, Port = 1\n\
                   x [FLog::Output] Server Prefix: 0.743.0.7431129_20261014T203500Z_RCC_b25e4\n";
        let mut session = ClientLogSession::default();
        session.absorb(log, T0);
        let server = server_view_of(session.destination()).unwrap();
        assert_eq!(server.region, None);
        assert_eq!(
            server.started_at_ms,
            crate::roblox_log::server_started_at_ms("Server Prefix: 0.743.0.7431129_20261014T203500Z_RCC_b25e4")
        );
    }
}

/// Relatório de quedas do histórico (14/11/2026): o texto da queda, como ela
/// foi percebida e a memória do Windows na hora.
#[cfg(test)]
mod client_drop_report_tests {
    use super::*;

    // Formato do cliente de verdade, com ids e endereços falsos.
    const PREFIX: &str = "2026-11-14T01:02:03.456Z,12.345678,1a2b,6";

    fn line(body: &str) -> String {
        format!("{PREFIX} {body}")
    }

    #[test]
    fn dialog_text_loses_addresses_links_and_paths_but_keeps_the_words() {
        assert_eq!(
            clean_dialog_text("Could not reach 10.1.2.3:443 — see www.roblox.com/help\r\nor C:/Users/me/x.log (code 279)")
                .as_deref(),
            Some("Could not reach — see or (code 279)")
        );
        assert_eq!(clean_dialog_text("Error launching RobloxPlayerBeta.exe").as_deref(), Some("Error launching"));
        // Só sobra lixo: nada é guardado.
        assert_eq!(clean_dialog_text("C:\\x\\y.dll 1.2.3.4"), None);
        assert_eq!(clean_dialog_text("   "), None);
        assert_eq!(clean_dialog_text(&"a".repeat(500)).map(|t| t.chars().count()), Some(200));
    }

    #[test]
    fn error_lines_of_the_log_are_kept_without_the_prefix() {
        assert_eq!(
            log_error_text(&line("[FLog::Error] Http error 429 for https://x.roblox.com/y")).as_deref(),
            Some("Http error 429 for")
        );
        assert_eq!(
            log_error_text(&line("[FLog::CrashReportLog] Unhandled exception in render thread")).as_deref(),
            Some("Unhandled exception in render thread")
        );
        assert_eq!(log_error_text(&line("[FLog::Output] ! Joining game 'a' place 1")), None);
        assert_eq!(log_error_text(&line("[FLog::Network] all good")), None);
    }

    #[test]
    fn the_error_code_text_keeps_the_message_and_the_code() {
        // As duas telas que um usuário mandou (14/11/2026).
        let unknown = line("[FLog::Error] Lost connection due to an unknown error (Error Code: 256)");
        assert_eq!(
            classify_log_line(&unknown),
            Some(ClientLogEvent::Disconnected { code: 256, reason: DropReason::Other })
        );
        assert_eq!(disconnect_message(&unknown).as_deref(), Some("Lost connection due to an unknown error"));

        let blocked = line("[FLog::Error] Disconnected from the experience. Please reconnect. (Error Code: 282)");
        assert_eq!(
            classify_log_line(&blocked),
            Some(ClientLogEvent::Disconnected { code: 282, reason: DropReason::NoAccess })
        );
        assert_eq!(
            disconnect_message(&blocked).as_deref(),
            Some("Disconnected from the experience. Please reconnect.")
        );
    }

    #[test]
    fn the_reason_text_line_gives_the_message() {
        let lost = line(
            "[FLog::Network] Client has been disconnected with reason: Lost connection to the game server, please reconnect",
        );
        assert_eq!(
            disconnect_message(&lost).as_deref(),
            Some("Lost connection to the game server, please reconnect")
        );
        let warning = line("Warning [FLog::Network] Lost connection with reason : Lost connection to the game server, please reconnect");
        assert_eq!(
            disconnect_message(&warning).as_deref(),
            Some("Lost connection to the game server, please reconnect")
        );
    }

    #[test]
    fn number_only_lines_addresses_paths_and_links_give_no_message() {
        for body in [
            "[FLog::Network] Disconnection Notification. Reason: 277",
            "[FLog::Network] Sending disconnect with reason: 279",
            "[FLog::Error] Failed to connect to 128.116.21.33 (Error Code: 279)",
            "[FLog::Error] See https://example.invalid/help (Error Code: 277)",
            r"[FLog::Error] C:\Users\someone\AppData failed (Error Code: 277)",
            "[FLog::Error] (Error Code: 277)",
            "a line about something else entirely",
        ] {
            assert_eq!(disconnect_message(&line(body)), None, "{body}");
        }
    }

    #[test]
    fn the_log_session_attaches_the_message_to_the_drop() {
        let mut s = ClientLogSession::default();
        s.absorb(
            &format!(
                "{}\n{}\n",
                line("[FLog::Output] ! Joining game '00000000-1111-2222-3333-444444444444' place 1234567 at 10.0.0.1"),
                line("[FLog::Error] Lost connection due to an unknown error (Error Code: 256)")
            ),
            1_000,
        );
        s.settle(1_000);
        let drop = s.current_drop().expect("dropped");
        assert_eq!((drop.kind, drop.code), (DropKind::Disconnected, Some(256)));
        assert_eq!(drop.message.as_deref(), Some("Lost connection due to an unknown error"));
        // Uma segunda linha não troca o texto da primeira.
        s.absorb(&format!("{}\n", line("[FLog::Error] Something else went wrong (Error Code: 277)")), 2_000);
        assert_eq!(
            s.current_drop().and_then(|d| d.message.as_deref()),
            Some("Lost connection due to an unknown error")
        );
    }

    #[test]
    fn the_memory_at_a_drop_is_the_worst_of_the_last_two_readings() {
        let relaxed = Some(((8_000, 16_000), (20_000, 32_000)));
        let tight = Some(((600, 16_000), (20_000, 32_000)));
        assert_eq!(
            memory_at_drop(&[relaxed, tight]),
            Some(MemoryAtDrop { free_mb: 600, total_mb: 16_000, tight: true })
        );
        assert_eq!(
            memory_at_drop(&[relaxed, None]),
            Some(MemoryAtDrop { free_mb: 8_000, total_mb: 16_000, tight: false })
        );
        assert_eq!(memory_at_drop(&[None, None]), None);
        assert_eq!(memory_at_drop(&[Some(((0, 0), (0, 0)))]), None, "no reading");
    }
}

/// Conexão com o servidor acompanhada pelo log (dono, 28/11/2026: contas presas
/// no aviso "Error Code: 256" depois de um teleporte e a Sessão mostrando
/// "em jogo"). As linhas são as do cliente 0.748 desta máquina (lidas em
/// 28/11/2026), com IP e Job ID trocados por falsos.
#[cfg(test)]
mod client_link_state_tests {
    use super::*;

    const T0: i64 = 1_791_000_000_000;
    const JOIN_A: &str = "[FLog::Output] ! Joining game 'aaaaaaaa-1111-2222-3333-444444444444' place 111 at 10.0.0.1";
    const JOIN_B: &str = "[FLog::Output] ! Joining game 'bbbbbbbb-1111-2222-3333-444444444444' place 222 at 10.0.0.2";
    const ACCEPTED: &str = "[DFLog::NetworkClient] Connection accepted from 10.0.0.2|52655";
    const SERVER_ID: &str = "[FLog::Network] serverId: 10.0.0.2|52655";
    const REPLICATOR: &str = "[FLog::Network] Replicator created: 00000197548496B0";
    const DO_TELEPORT: &str = "[FLog::UgcExperienceController] UgcExperienceController: doTeleport: url ";
    const FINISH_TELEPORT: &str =
        "[FLog::UgcExperienceController] UgcExperienceController: finishTeleportWithJoinScriptPayload: begin";
    const CLIENT_DISCONNECT: &str = "[DFLog::NetworkClient] Client:Disconnect";
    const CLOSED: &str = "[FLog::Network] Time to disconnect replication data: 0.133800";
    const DESTROYING: &str = "[DFLog::MegaReplicatorLogDisconnectCleanUpLog] Destroying MegaReplicator.";
    const REPLICATOR_GONE: &str = "[FLog::Network] Replicator destroyed: 00000197686C5D70";
    const TELEPORTED: &str = "[FLog::SessionTransitionFSM] Teleported.";
    const LEAVE: &str = "[FLog::SingleSurfaceApp] leaveUGCGameInternal";

    fn text(bodies: &[&str]) -> String {
        bodies
            .iter()
            .map(|b| format!("2026-11-28T23:33:45.697Z,1878.697021,93c8,6 {b}"))
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// Entrou no jogo A e a conexão foi aceita.
    fn in_game() -> ClientLogSession {
        let mut s = ClientLogSession::default();
        s.absorb(&text(&[JOIN_A, ACCEPTED, SERVER_ID, REPLICATOR]), T0);
        s.settle(T0);
        assert!(s.in_game());
        s
    }

    fn never_a_drop(s: &mut ClientLogSession, from: i64) {
        for after in [0, 1_000, ARRIVAL_FAILURE_GRACE_MS, LINK_DOWN_GRACE_MS, ARRIVAL_TIMEOUT_MS, 3_600_000] {
            s.settle(from + after);
            assert_eq!(s.current_drop(), None, "{after} ms later");
        }
        assert!(s.in_game());
    }

    #[test]
    fn the_new_lines_are_read() {
        let one = |body: &str| classify_log_line(&text(&[body]));
        let at = |a: &str| Some(ClientLogEvent::ConnectedToServer { address: Some(a.to_string()) });
        assert_eq!(one(ACCEPTED), at("10.0.0.2|52655"));
        assert_eq!(one(SERVER_ID), at("10.0.0.2|52655"));
        assert_eq!(one(REPLICATOR), Some(ClientLogEvent::ConnectedToServer { address: None }));
        assert_eq!(one(CLOSED), Some(ClientLogEvent::ConnectionClosed));
        // A limpeza da conexão antiga chega fora de ordem: não é marcador.
        for noise in [CLIENT_DISCONNECT, DESTROYING, REPLICATOR_GONE] {
            assert_eq!(one(noise), None, "{noise}");
        }
        let unknown = |code| {
            Some(ClientLogEvent::Disconnected {
                code,
                reason: DropReason::Other,
            })
        };
        // Formatos vistos em logs de 2026 e nos concorrentes (bloxkeep).
        assert_eq!(one("[FLog::Network] Disconnect reason received: 256"), unknown(256));
        assert_eq!(one("[FLog::Network] setting replicator disconnect reason to 256"), unknown(256));
        assert_eq!(one("[FLog::Error] Disconnected (Error Code: 301)"), unknown(301));
        // Motivo só em palavras que o app não conhece: é queda do mesmo jeito.
        assert_eq!(
            one("[FLog::Network] Client has been disconnected with reason: Something new, please reconnect"),
            unknown(256)
        );
        assert_eq!(
            one("[FLog::Network] Client has been disconnected with reason: You were disconnected for being idle 20 minutes"),
            Some(ClientLogEvent::Disconnected {
                code: 278,
                reason: DropReason::Idle
            })
        );
        assert_eq!(
            one("[FLog::Error] Error: raiseTeleportInitFailedEvent: Teleport failed because A Http error has occurred"),
            Some(ClientLogEvent::JoinFailed { code: Some(769) })
        );
    }

    /// As duas ordens vistas no log de verdade: a limpeza da conexão antiga
    /// antes e depois do `Joining game` do servidor novo.
    #[test]
    fn a_real_teleport_is_never_a_drop() {
        let orders: [&[&str]; 2] = [
            &[
                DO_TELEPORT,
                FINISH_TELEPORT,
                CLIENT_DISCONNECT,
                CLOSED,
                CLIENT_DISCONNECT,
                DESTROYING,
                TELEPORTED,
                JOIN_B,
                ACCEPTED,
                SERVER_ID,
                REPLICATOR,
            ],
            &[
                DO_TELEPORT,
                FINISH_TELEPORT,
                CLIENT_DISCONNECT,
                CLOSED,
                TELEPORTED,
                JOIN_B,
                CLIENT_DISCONNECT,
                DESTROYING,
                REPLICATOR_GONE,
                ACCEPTED,
                SERVER_ID,
                REPLICATOR,
            ],
        ];
        for order in orders {
            let mut s = in_game();
            s.absorb(&text(order), T0 + 60_000);
            never_a_drop(&mut s, T0 + 60_000);
            assert_eq!(s.destination().map(|d| d.place_id), Some(222));
        }
        // Em duas leituras: a conexão antiga fecha numa e a nova abre na seguinte.
        let mut s = in_game();
        s.absorb(&text(&[DO_TELEPORT, FINISH_TELEPORT, CLOSED, TELEPORTED, JOIN_B]), T0 + 60_000);
        s.settle(T0 + 62_000);
        assert_eq!(s.current_drop(), None);
        s.absorb(&text(&[ACCEPTED, SERVER_ID, REPLICATOR]), T0 + 64_000);
        never_a_drop(&mut s, T0 + 64_000);
    }

    /// O relato: o teleporte sai do servidor antigo e nunca conecta no novo.
    #[test]
    fn a_teleport_that_never_connects_is_a_drop_after_the_grace() {
        let mut s = in_game();
        let at = T0 + 60_000;
        s.absorb(&text(&[DO_TELEPORT, FINISH_TELEPORT, CLIENT_DISCONNECT, CLOSED, TELEPORTED, JOIN_B]), at);
        s.settle(at + LINK_DOWN_GRACE_MS - 1);
        assert_eq!(s.current_drop(), None, "still inside the grace");
        s.settle(at + LINK_DOWN_GRACE_MS);
        let drop = s.current_drop().expect("the teleport never arrived");
        assert_eq!((drop.kind, drop.code, drop.reason), (DropKind::Disconnected, None, Some(DropReason::Other)));
        assert!(!s.in_game());
        assert!(!s.ended_without_leaving());
    }

    /// O código do servidor antigo chega antes do `Joining game` do novo, que
    /// apagava a queda: a conta ficava "em jogo" presa no aviso.
    #[test]
    fn a_disconnect_code_before_the_new_join_does_not_hide_a_failed_teleport() {
        let mut s = in_game();
        let at = T0 + 60_000;
        s.absorb(
            &text(&[
                "[FLog::Network] Disconnection Notification. Reason: 256",
                DO_TELEPORT,
                FINISH_TELEPORT,
                CLOSED,
                TELEPORTED,
                JOIN_B,
            ]),
            at,
        );
        s.settle(at + LINK_DOWN_GRACE_MS);
        assert!(s.current_drop().is_some());
    }

    /// Linha de falha depois do teleporte: não espera a carência inteira.
    #[test]
    fn a_teleport_with_a_failure_line_is_a_drop_sooner() {
        let mut s = in_game();
        let at = T0 + 60_000;
        s.absorb(
            &text(&[
                DO_TELEPORT,
                FINISH_TELEPORT,
                CLOSED,
                TELEPORTED,
                JOIN_B,
                "[DFLog::NetworkClient] Failed to connect to server",
            ]),
            at,
        );
        s.settle(at + ARRIVAL_FAILURE_GRACE_MS - 1);
        assert_eq!(s.current_drop(), None);
        s.settle(at + ARRIVAL_FAILURE_GRACE_MS);
        assert_eq!(s.current_drop().and_then(|d| d.code), Some(279));
    }

    #[test]
    fn a_connection_that_closes_without_a_reason_line_is_a_drop_unless_the_person_left() {
        let mut s = in_game();
        let at = T0 + 60_000;
        s.absorb(&text(&[CLIENT_DISCONNECT, CLOSED]), at);
        s.settle(at + LINK_DOWN_GRACE_MS - 1);
        assert_eq!(s.current_drop(), None);
        s.settle(at + LINK_DOWN_GRACE_MS);
        assert!(s.current_drop().is_some(), "closed and nothing came back");

        // Saída pedida: as linhas de saída vêm antes do fechamento.
        let mut s = in_game();
        s.absorb(&text(&[LEAVE, CLIENT_DISCONNECT, CLOSED]), at);
        s.settle(at + 3_600_000);
        assert_eq!(s.current_drop(), None);
        // ...ou depois, numa leitura seguinte.
        let mut s = in_game();
        s.absorb(&text(&[CLOSED]), at);
        s.absorb(&text(&[LEAVE]), at + 2_000);
        s.settle(at + 3_600_000);
        assert_eq!(s.current_drop(), None);
    }

    /// A primeira entrada que escreve `Joining game` e não conecta mostrava
    /// "em jogo": a linha de falha era descartada como teleporte recusado.
    #[test]
    fn a_first_join_that_fails_to_connect_is_a_drop() {
        let mut s = ClientLogSession::default();
        s.absorb(&text(&[JOIN_A, "[DFLog::NetworkClient] Failed to connect to server"]), T0);
        s.settle(T0 + ARRIVAL_FAILURE_GRACE_MS);
        assert_eq!(s.current_drop().and_then(|d| d.code), Some(279));

        // Falhou e conectou em seguida: entrou.
        let mut s = ClientLogSession::default();
        s.absorb(&text(&[JOIN_A, "[FLog::Network] Connection attempt failed"]), T0);
        s.absorb(&text(&[ACCEPTED, SERVER_ID, REPLICATOR]), T0 + 3_000);
        never_a_drop(&mut s, T0 + 3_000);
    }

    /// Teleporte recusado (773) deixa o cliente onde está: sem `Joining game`
    /// e com a conexão de pé, a linha de falha continua não sendo queda.
    #[test]
    fn a_refused_teleport_with_the_connection_up_is_not_a_drop() {
        let mut s = in_game();
        s.absorb(
            &text(&[
                "[FLog::Error] Error: raiseTeleportInitFailedEvent: Teleport failed because Access code for reserved server is not valid. (Unauthorized)",
                "[FLog::Output] Connection error 773",
            ]),
            T0 + 60_000,
        );
        never_a_drop(&mut s, T0 + 60_000);
    }

    /// A linha de queda do servidor antigo depois do `Joining game` do novo
    /// virava queda na hora, com a conta entrando no jogo.
    #[test]
    fn a_stale_disconnect_of_the_old_server_is_cleared_when_the_new_one_accepts() {
        let mut s = in_game();
        let at = T0 + 60_000;
        s.absorb(
            &text(&[
                DO_TELEPORT,
                FINISH_TELEPORT,
                CLOSED,
                TELEPORTED,
                JOIN_B,
                "[FLog::Network] Disconnection Notification. Reason: 266",
            ]),
            at,
        );
        s.absorb(&text(&[ACCEPTED, SERVER_ID, REPLICATOR]), at + 2_000);
        never_a_drop(&mut s, at + 2_000);
    }

    /// Caiu, e muito depois a pessoa clica em Reconnect: a conexão fechada de
    /// antes não vira queda de novo enquanto a nova abre.
    #[test]
    fn rejoining_from_the_dialog_much_later_is_not_a_new_drop() {
        let mut s = in_game();
        let at = T0 + 60_000;
        s.absorb(&text(&["[FLog::Network] Disconnection Notification. Reason: 277", CLOSED]), at);
        s.settle(at);
        assert_eq!(s.current_drop().and_then(|d| d.code), Some(277));
        let later = at + 20 * 60_000;
        s.absorb(&text(&[JOIN_A]), later);
        s.settle(later);
        assert_eq!(s.current_drop(), None, "joining again: the old closed connection is not a drop");
        s.absorb(&text(&[ACCEPTED, SERVER_ID, REPLICATOR]), later + 1_500);
        never_a_drop(&mut s, later + 1_500);
    }

    /// A presença do Roblox (reconnect.rs) só derruba quem o log dá como em
    /// jogo, e a queda diz de onde veio.
    #[test]
    fn roblox_saying_the_account_is_out_of_the_game_is_a_drop_only_for_a_client_in_game() {
        let mut s = in_game();
        assert!(s.note_out_of_game(T0 + 600_000));
        let drop = s.current_drop().expect("out of the game");
        assert_eq!((drop.kind, drop.code, drop.since_ms), (DropKind::Disconnected, None, T0 + 600_000));
        assert_eq!(s.drop_detection(), Some(DropDetection::Presence));
        assert!(!s.in_game());
        // Entrou de novo: a queda some, como qualquer outra.
        s.absorb(&text(&[JOIN_A, ACCEPTED]), T0 + 700_000);
        s.settle(T0 + 700_000);
        assert!(s.in_game());
        assert_eq!(s.drop_detection(), None);

        // Quem saiu, ou já caiu pelo log, não muda.
        let mut left = in_game();
        left.absorb(&text(&[LEAVE]), T0 + 1_000);
        assert!(!left.note_out_of_game(T0 + 2_000));
        assert_eq!(left.current_drop(), None);
        let mut dropped = in_game();
        dropped.absorb(&text(&["[FLog::Network] Disconnection Notification. Reason: 277"]), T0 + 1_000);
        dropped.settle(T0 + 1_000);
        assert!(!dropped.note_out_of_game(T0 + 2_000));
        assert_eq!(dropped.drop_detection(), Some(DropDetection::Log));
    }

    #[test]
    fn a_drop_with_no_reason_line_says_it_came_from_the_closed_connection() {
        let mut s = in_game();
        s.absorb(&text(&[CLOSED]), T0 + 60_000);
        s.settle(T0 + 60_000 + LINK_DOWN_GRACE_MS);
        assert_eq!(s.drop_detection(), Some(DropDetection::ConnectionClosed));
        assert_eq!(s.drop_excerpt(false).map(|lines| lines.len()), Some(5), "the end of the log is the excerpt");
    }

    /// Sem a linha de fechamento (formato mudou): `Joining game` sem conexão
    /// aceita por 90 s é queda, mas só num cliente cujo log já mostrou uma
    /// conexão aceita (prova de que o marcador existe nesta versão do Roblox).
    #[test]
    fn a_join_with_no_accepted_connection_times_out_only_when_the_marker_is_known() {
        let mut s = in_game();
        let at = T0 + 60_000;
        s.absorb(&text(&[DO_TELEPORT, TELEPORTED, JOIN_B]), at);
        s.settle(at + ARRIVAL_TIMEOUT_MS - 1);
        assert_eq!(s.current_drop(), None);
        s.settle(at + ARRIVAL_TIMEOUT_MS);
        assert!(s.current_drop().is_some());

        let mut s = ClientLogSession::default();
        s.absorb(&text(&[JOIN_A]), T0);
        s.settle(T0 + 3_600_000);
        assert_eq!(s.current_drop(), None, "no accepted connection ever seen in this log: no guess");
        assert!(s.in_game());
    }

    /// Relato de 05/12/2026 (24 contas, 3 VIPs): no mesmo servidor 2-3 contas
    /// caem segundos depois de conectar no destino de um teleporte. Linhas
    /// reais do log do cliente (IP trocado, Job ID e ponteiro falsos), na
    /// ordem em que vieram: conecta, "Disconnect from", o motivo, o histórico
    /// da sessão (IPJSPJSPE: o jogo teleportou duas vezes) e o erro da FSM.
    const REAL_REPLICATOR: &str = "[FLog::Network] Replicator created: 000002B104B90050";
    const REAL_DISCONNECT_FROM_1: &str = "[FLog::Network] Disconnect from 1";
    /// Mesmo servidor do `ACCEPTED` (no relato, a linha é do servidor em que conectou).
    const REAL_DISCONNECT_FROM_IP: &str = "Info [FLog::CreatorOutput] Disconnect from 10.0.0.2|52655";
    const REAL_REASON: &str =
        "[FLog::Network] Client has been disconnected with reason: Disconnected from game, please reconnect";
    const REAL_HISTORY: &str = "[FLog::SessionTransitionFSM] Session history: IPJSPJSPE";
    const REAL_FSM_ERROR: &str = "[FLog::Output] Session Transition FSM: Error Occurred.";
    const REAL_MUTEX_WAIT: &str = "Info [FLog::WndProcessCheck] waitForNewPlayerProcess new waiting for mutex result is 0X000102, ERROR The handle is invalid.";

    /// O teleporte até o servidor novo, que chega a conectar.
    fn teleported_into_b(at: i64) -> ClientLogSession {
        let mut s = in_game();
        s.absorb(&text(&[DO_TELEPORT, FINISH_TELEPORT, CLIENT_DISCONNECT, CLOSED, TELEPORTED, JOIN_B]), at);
        s
    }

    #[test]
    fn the_real_256_right_after_a_teleport_is_a_drop_in_one_read() {
        let at = T0 + 60_000;
        let mut s = teleported_into_b(at);
        s.absorb(
            &text(&[
                REAL_REPLICATOR,
                REAL_DISCONNECT_FROM_1,
                REAL_DISCONNECT_FROM_IP,
                REAL_REASON,
                REAL_HISTORY,
                REAL_FSM_ERROR,
                REAL_MUTEX_WAIT,
            ]),
            at + 1_000,
        );
        s.settle(at + 1_000);
        let drop = s.current_drop().expect("dropped right after the teleport");
        assert_eq!((drop.kind, drop.code), (DropKind::Disconnected, Some(256)));
        assert_eq!(s.drop_detection(), Some(DropDetection::Log));
        assert!(!s.in_game());
        // E continua queda: nada de "em jogo" de novo enquanto nada novo conecta.
        s.settle(at + 3_600_000);
        assert_eq!(s.current_drop().and_then(|d| d.code), Some(256));
    }

    /// Mesmas linhas, com a leitura cortada entre o "conectou" e a queda (o
    /// monitor lê o log aos pedaços): a conexão nova não apaga a queda que vem depois.
    #[test]
    fn the_real_256_after_a_teleport_is_a_drop_across_two_reads() {
        let at = T0 + 60_000;
        let mut s = teleported_into_b(at);
        s.absorb(&text(&[ACCEPTED, SERVER_ID, REAL_REPLICATOR]), at + 1_000);
        s.settle(at + 1_000);
        assert!(s.in_game());
        s.absorb(
            &text(&[REAL_DISCONNECT_FROM_1, REAL_DISCONNECT_FROM_IP, REAL_REASON, REAL_HISTORY, REAL_FSM_ERROR]),
            at + 2_000,
        );
        s.settle(at + 2_000);
        assert_eq!(s.current_drop().and_then(|d| d.code), Some(256));
    }

    /// Os casos sem código do relato: o log só mostra a conexão fechando (e o
    /// cliente esperando o mutex). É queda depois da carência, mesmo logo
    /// depois de um teleporte que conectou.
    #[test]
    fn the_real_no_code_drop_after_a_teleport_is_caught_by_the_closed_connection() {
        let at = T0 + 60_000;
        let mut s = teleported_into_b(at);
        s.absorb(&text(&[ACCEPTED, SERVER_ID, REAL_REPLICATOR]), at + 1_000);
        s.absorb(&text(&[CLIENT_DISCONNECT, CLOSED, REAL_MUTEX_WAIT, REAL_MUTEX_WAIT]), at + 2_000);
        s.settle(at + 2_000 + LINK_DOWN_GRACE_MS);
        let drop = s.current_drop().expect("closed and never came back");
        assert_eq!((drop.kind, drop.code), (DropKind::Disconnected, None));
        assert_eq!(s.drop_detection(), Some(DropDetection::ConnectionClosed));
    }

    /// Sem a linha de fechamento: só "Disconnect from" e o erro da FSM, e o
    /// cliente parado no aviso. Também é queda (sem esperar a pessoa).
    #[test]
    fn the_disconnect_from_and_fsm_error_alone_are_a_drop_after_connecting() {
        let one = |body: &str| classify_log_line(&text(&[body]));
        assert_eq!(
            one(REAL_DISCONNECT_FROM_IP),
            Some(ClientLogEvent::DisconnectFrom { address: "10.0.0.2|52655".to_string() })
        );
        assert_eq!(one(REAL_DISCONNECT_FROM_1), None, "the bare counter line is not an address");
        let at = T0 + 60_000;
        let mut s = teleported_into_b(at);
        s.absorb(&text(&[ACCEPTED, SERVER_ID, REAL_REPLICATOR]), at + 1_000);
        s.absorb(
            &text(&[REAL_DISCONNECT_FROM_1, REAL_DISCONNECT_FROM_IP, REAL_HISTORY, REAL_FSM_ERROR, REAL_MUTEX_WAIT]),
            at + 2_000,
        );
        s.settle(at + 2_000 + LINK_DOWN_GRACE_MS.max(ARRIVAL_FAILURE_GRACE_MS));
        assert!(s.current_drop().is_some(), "connection gone after the teleport");
        assert!(!s.in_game());
    }

    /// "Disconnect from" sozinho também sai num teleporte que dá certo (a
    /// conexão antiga): não pode virar queda (observação da referência, logwatch.rs).
    #[test]
    fn disconnect_from_during_a_good_teleport_is_not_a_drop() {
        let mut s = in_game();
        let at = T0 + 60_000;
        s.absorb(
            &text(&[
                DO_TELEPORT,
                FINISH_TELEPORT,
                REAL_DISCONNECT_FROM_1,
                REAL_DISCONNECT_FROM_IP,
                CLOSED,
                TELEPORTED,
                JOIN_B,
                ACCEPTED,
                SERVER_ID,
                REPLICATOR,
            ]),
            at,
        );
        never_a_drop(&mut s, at);
    }

    /// Auditoria de 05/12/2026: a limpeza da conexão antiga chega fora de
    /// ordem. Um teleporte bom de A para B e, depois do "Connection accepted"
    /// de B, um "Disconnect from <A>" atrasado: o cliente está jogando em B e
    /// não pode contar como caído (a reconexão fecharia um cliente em jogo).
    #[test]
    fn a_late_disconnect_from_the_old_server_after_a_good_teleport_is_not_a_drop() {
        let mut s = ClientLogSession::default();
        s.absorb(
            &text(&[
                JOIN_A,
                "[DFLog::NetworkClient] Connection accepted from 10.0.0.1|50001",
                "[FLog::Network] serverId: 10.0.0.1|50001",
                REPLICATOR,
            ]),
            T0,
        );
        s.settle(T0);
        assert!(s.in_game());
        let at = T0 + 60_000;
        s.absorb(
            &text(&[
                DO_TELEPORT,
                FINISH_TELEPORT,
                TELEPORTED,
                JOIN_B,
                "[DFLog::NetworkClient] Connection accepted from 10.0.0.2|50002",
                "[FLog::Network] serverId: 10.0.0.2|50002",
                REPLICATOR,
            ]),
            at,
        );
        s.settle(at);
        assert!(s.in_game());
        s.absorb(&text(&["Info [FLog::CreatorOutput] Disconnect from 10.0.0.1|50001"]), at + 2_000);
        never_a_drop(&mut s, at + 2_000);
        // A mesma linha com o endereço do servidor atual continua sendo queda.
        s.absorb(&text(&["Info [FLog::CreatorOutput] Disconnect from 10.0.0.2|50002"]), at + 10_000);
        s.settle(at + 10_000 + LINK_DOWN_GRACE_MS);
        assert!(s.current_drop().is_some(), "the current server's connection closed");
    }

    /// Sem endereço conhecido do servidor atual (só `Replicator created`), o
    /// "Disconnect from" ainda conta, menos o do servidor anterior; e as duas
    /// linhas de conexão (`Connection accepted` e `serverId:`) valem.
    #[test]
    fn disconnect_from_with_no_known_address_counts_unless_it_is_the_old_server() {
        let accepted_a = "[DFLog::NetworkClient] Connection accepted from 10.0.0.1|50001";
        let old = "Info [FLog::CreatorOutput] Disconnect from 10.0.0.1|50001";
        let other = "Info [FLog::CreatorOutput] Disconnect from 10.0.0.7|50007";
        let at = T0 + 60_000;
        // Conectou em B só com "Replicator created": o do servidor A não conta.
        let mut s = ClientLogSession::default();
        s.absorb(&text(&[JOIN_A, accepted_a, REPLICATOR]), T0);
        s.absorb(&text(&[DO_TELEPORT, TELEPORTED, JOIN_B, REPLICATOR]), at);
        s.absorb(&text(&[old]), at + 2_000);
        never_a_drop(&mut s, at + 2_000);
        // Outro endereço, com o atual desconhecido: conta.
        s.absorb(&text(&[other]), at + 5_000);
        s.settle(at + 5_000 + LINK_DOWN_GRACE_MS);
        assert!(s.current_drop().is_some());
        // Endereço de `serverId:` diferente do de `Connection accepted`: os dois valem.
        let mut s = ClientLogSession::default();
        s.absorb(
            &text(&[JOIN_A, accepted_a, "[FLog::Network] serverId: 10.0.0.9|9", REPLICATOR]),
            T0,
        );
        s.absorb(&text(&[old]), T0 + 1_000);
        s.settle(T0 + 1_000 + LINK_DOWN_GRACE_MS);
        assert!(s.current_drop().is_some(), "the accepted address still counts");
    }

    /// Segundo relato (06/12/2026), quedas #4 e #5: o jogo teleportou três
    /// vezes (IPJSPJSPJSPE), conectou e caiu na hora, na mesma porta do mesmo
    /// servidor. Linhas reais, IP trocado, ponteiro falso.
    #[test]
    fn the_second_report_256_after_three_teleports_is_a_drop() {
        for history in ["IPJSPJSPJSPE", "IPJSPJSPE"] {
            let at = T0 + 60_000;
            let mut s = teleported_into_b(at);
            s.absorb(
                &text(&[
                    "[FLog::Network] Replicator created: 000001F19B273570",
                    "Info [FLog::AppMemUsageStatus] 3748799858.1",
                    REAL_DISCONNECT_FROM_1,
                    "Info [FLog::CreatorOutput] Disconnect from 10.0.0.9|54626",
                    REAL_REASON,
                    &format!("[FLog::SessionTransitionFSM] Session history: {history}"),
                    REAL_FSM_ERROR,
                    "Info [FLog::AppMemUsageStatus] 3784003596.0",
                    REAL_MUTEX_WAIT,
                ]),
                at + 1_000,
            );
            s.settle(at + 1_000);
            assert_eq!(s.current_drop().and_then(|d| d.code), Some(256), "{history}");
            assert!(!s.in_game(), "{history}");
        }
    }

    /// O 278 do relato (inativo): "setting replicator disconnect reason to 278".
    #[test]
    fn the_real_idle_kick_lines_are_a_278() {
        let mut s = in_game();
        s.absorb(
            &text(&[
                "[FLog::SessionTransitionFSM] Session history: IPE",
                REAL_FSM_ERROR,
                CLIENT_DISCONNECT,
                "Info [DFLog::NetworkClient] Client:Disconnect setting replicator disconnect reason to 278",
                "[FLog::SessionTransitionFSM] Session history: IPEE",
                CLOSED,
            ]),
            T0 + 60_000,
        );
        s.settle(T0 + 60_000);
        assert_eq!(s.current_drop().and_then(|d| d.code), Some(278));
    }
}
