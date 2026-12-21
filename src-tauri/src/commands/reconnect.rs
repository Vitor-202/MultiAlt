// Reconexão automática: quando o monitor de quedas (client_health.rs) diz que
// a conta caiu, relança **só aquela conta**, no mesmo destino, com espera
// crescente. Ver docs/features/watcher.md ("Reconexão automática").
//
// Regras que não podem se perder:
// - Só cliente que o app abriu. Cliente do site (adotado) nunca é fechado nem
//   relançado; o app também nunca fecha cliente de outra conta: o único
//   cliente fechado aqui é o da própria conta que caiu, e só se ele não
//   estiver em jogo.
// - Para (e não tenta de novo) quando a conta entrou em outro lugar (as duas
//   sessões se derrubariam em laço), quando a pessoa fechou o cliente, quando
//   a conta está banida e quando a sessão expirou.
// - Cada tentativa pega um ticket novo pelo launch normal, **sem** renovar a
//   sessão (`allow_session_refresh = false`): o refresh desloga a conta de
//   todo lugar, e aqui ninguém está olhando.
// - Auto Rejoin manda na conta que ele gerencia: a reconexão fica de fora.
// - Sem teto de tentativas (ideia 55); recusa do Roblox (403/429) esfria todas
//   (ideia 59); entrada que falhou é lida do log e decide pelo código (ideia
//   54); cliente travado e cliente que quebra carregando também são queda
//   (`ClientTroubleWatch`), só nos clientes do app.
// - As reconexões em andamento ficam em `RAMReconnect.json`: reabrir o app (ou
//   ele cair) continua de onde parou (ver "Reconexões pendentes em disco").
// - **Grátis nas duas builds** desde 05/12/2026 (decisão do dono). Foi PRO de
//   14/11 a 05/12/2026 (`ProFeature::AutoReconnect`), com o laço só na build
//   PRO. Hoje a passada, a tentativa (`run_reconnect_attempt`), o arquivo
//   `RAMReconnect.json` e os comandos Stop / Try now entram nas duas builds, e
//   nenhum passo pede licença. As escolhas gravadas na época do PRO (o padrão
//   `General.AutoReconnect`, o campo de cada conta e as reconexões pendentes do
//   `RAMReconnect.json`) valem como estão.
//
// A máquina de estados (`ReconnectBook`) é pura e testada abaixo; o laço do
// Windows só junta as peças, a cada passada do monitor de quedas.

/// Espera antes de cada tentativa: 10 s, 30 s, 1, 2, 5 e 10 min, e daí em
/// diante de 15 em 15 min, **sem teto de tentativas** (ideia 55, 14/11/2026: o
/// dono leu "o MultiAlt não relançou as contas" e disse que isso não pode). Até
/// a v0.x desistia depois de 5 tentativas (~8 min): uma queda longa do Roblox
/// de madrugada deixava a conta de fora para sempre. Só para quando a conta
/// volta, quando a pessoa para, ou por um motivo que não tem volta (ban, sessão
/// expirada, o Roblox recusando a conta — ideia 53).
pub const RECONNECT_BACKOFF_SECS: [i64; 7] = [10, 30, 60, 120, 300, 600, 900];
/// O Roblox recusou uma entrada (403/429, "Authentication failed", fila
/// cheia): todas as reconexões esperam no mínimo isto antes de tentar de novo,
/// crescendo a cada recusa seguida (ideia 59). Bater de novo logo em seguida é
/// o que vira captcha e bloqueio.
pub const RECONNECT_REFUSAL_COOLDOWN_SECS: [i64; 4] = [120, 300, 600, 900];
/// Recusa mais velha que isto não soma com a seguinte (o ritmo volta ao normal).
pub const RECONNECT_REFUSAL_RESET_MS: i64 = 30 * 60_000;
/// Depois de uma recusa, as contas que esperam saem uma por vez, com isto entre elas.
pub const RECONNECT_REFUSAL_STAGGER_MS: i64 = 20_000;
/// Um lote de launch espera no máximo isto a mais por uma recusa recente do
/// Roblox (ideia 59): esfriar sem segurar a fila por 15 min.
pub const RECONNECT_BATCH_REFUSAL_WAIT_MAX_MS: i64 = 180_000;

/// Quanto o lote ainda espera, além do intervalo de sempre, pela recusa recente.
pub fn batch_refusal_wait_ms(refused_until_ms: i64, now_ms: i64) -> i64 {
    (refused_until_ms - now_ms).clamp(0, RECONNECT_BATCH_REFUSAL_WAIT_MAX_MS)
}

/// A espera extra do lote agora (launch.rs, entre uma conta e outra).
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(crate) fn roblox_refusal_wait_ms() -> i64 {
    let until = with_reconnect_book(|book| book.refused_until_ms());
    batch_refusal_wait_ms(until, chrono::Utc::now().timestamp_millis())
}

/// Falha de entrada que não é da rede ("jogo cheio", erro HTTP do Roblox): a
/// próxima tentativa espera no mínimo isto.
pub const RECONNECT_RETRY_LATER_MS: i64 = 120_000;
/// Tempo no jogo para a reconexão contar como bem-sucedida (zera as tentativas).
pub const RECONNECT_STABLE_MS: i64 = 120_000;
/// Relançou e não entrou no jogo neste tempo (com o log achado): tentativa falhou.
pub const RECONNECT_JOIN_TIMEOUT_MS: i64 = 120_000;
/// Sem internet: confere de novo depois disto, sem gastar tentativa.
pub const RECONNECT_OFFLINE_RETRY_MS: i64 = 10_000;
/// Windows sem memória: confere de novo a cada 10 s, sem gastar tentativa.
pub const RECONNECT_MEMORY_RETRY_MS: i64 = 10_000;
/// Espera no máximo isto pela memória e abre mesmo assim: é só um respiro, e a
/// regra é nunca deixar a conta de fora quando daria para jogar.
pub const RECONNECT_MEMORY_WAIT_MAX_MS: i64 = 5 * 60_000;
/// Memória só apertada (abaixo de 2 GB, não crítica): espera no máximo isto.
/// O relato de 06/12/2026 mostrou a reconexão esperando os 5 min inteiros com
/// ~2,1 GB livres e entrando bem depois; os 5 min ficam para a memória
/// crítica (`MemoryPressure::Critical`, abaixo de 1 GB).
pub const RECONNECT_MEMORY_WAIT_TIGHT_MAX_MS: i64 = 60_000;
/// A fila de launch está ocupada (outro launch rodando): tenta de novo depois disto.
pub const RECONNECT_BUSY_RETRY_MS: i64 = 5_000;
/// Contas que esperavam a fila de launch saem dela uma por vez, com isto entre
/// elas: quando a fila solta, pedir os tickets todos juntos é o que vira
/// 429/captcha (relato de 05/12/2026). Também é o ritmo da conferência
/// enquanto a fila segue ocupada (ela é local, sem rede).
pub const RECONNECT_QUEUE_STAGGER_MS: i64 = 20_000;

// O erro de uma tentativa, como vai para a tela (`error` da entrada). Em inglês
// porque a tradução é do front (`reconnectErrorText` em
// src/utils/autoReconnect.ts, que lê esta lista no teste): frase nova aqui
// precisa entrar lá, senão aparece crua na tela em português.
/// O cliente relançado foi fechado pelo próprio app antes de ficar no jogo.
pub const RECONNECT_ERROR_CLIENT_CLOSED: &str = "The client was closed";
/// Relançado, não entrou no jogo em `RECONNECT_JOIN_TIMEOUT_MS`.
pub const RECONNECT_ERROR_NOT_IN_GAME: &str = "It did not get into the game in 2 minutes";
/// O cliente caído da própria conta não fechou antes do relaunch.
#[allow(dead_code)]
pub const RECONNECT_ERROR_OLD_CLIENT_OPEN: &str = "The old client did not close";
/// O launch terminou sem cliente do app aberto.
#[allow(dead_code)]
pub const RECONNECT_ERROR_DID_NOT_START: &str = "The Roblox client did not start";
/// O Roblox recusou a entrada (403/429): as tentativas esperam mais (ideia 59).
pub const RECONNECT_ERROR_REFUSED: &str = "Roblox refused the join, so the next tries wait longer";
/// A entrada no jogo falhou, lida no log do cliente (ideia 54).
pub const RECONNECT_ERROR_JOIN_FAILED: &str = "Joining the game failed";

/// Falha de entrada lida no log há este tanto, e o cliente ainda fora do
/// jogo: é falha (o próprio cliente às vezes tenta de novo na hora).
pub const RECONNECT_JOIN_FAILURE_GRACE_MS: i64 = 5_000;

/// O que fazer com uma entrada que falhou, pelo código lido no log (ideia 54).
/// O agrupamento dos códigos é o mesmo do relatório de quedas
/// (`category_for_code`, data/session_history/drops.rs): nada duplicado aqui.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JoinFailureAction {
    /// Rede ou cliente: a próxima tentativa na espera de sempre.
    RetrySoon,
    /// O jogo não aceitou agora (cheio, erro HTTP do Roblox, teleporte): espera mais.
    RetryLater,
    /// O Roblox recusou por excesso (403/429, fila "flooded"): esfria todas (ideia 59).
    Refused,
    /// Não tem volta (ideia 53): relançar só repetiria a recusa.
    Stop(ReconnectStopReason),
}

pub fn join_failure_action(code: Option<u32>) -> JoinFailureAction {
    use crate::data::session_history::{category_for_code, DropCategory};
    let Some(code) = code else {
        return JoinFailureAction::RetrySoon;
    };
    // 403/429: a autenticação do join; 525: Placelaunch Flooded.
    if code == JOIN_REFUSED_CODE || code == 429 || code == 525 {
        return JoinFailureAction::Refused;
    }
    match category_for_code(code) {
        Some((DropCategory::Blocked, _)) => JoinFailureAction::Stop(ReconnectStopReason::NoAccess),
        Some((DropCategory::Elsewhere, false)) => JoinFailureAction::Stop(ReconnectStopReason::JoinedElsewhere),
        Some((DropCategory::JoinFailed, _)) => JoinFailureAction::RetryLater,
        _ => JoinFailureAction::RetrySoon,
    }
}

/// A queda que uma entrada que falhou vira para a reconexão, e o ritmo dela.
pub fn join_failure_drop(code: Option<u32>, now_ms: i64) -> (ClientDrop, AttemptPace) {
    let action = join_failure_action(code);
    let reason = match action {
        JoinFailureAction::Stop(ReconnectStopReason::NoAccess) => DropReason::NoAccess,
        JoinFailureAction::Stop(ReconnectStopReason::JoinedElsewhere) => DropReason::JoinedElsewhere,
        _ => DropReason::Other,
    };
    let pace = match action {
        JoinFailureAction::RetryLater => AttemptPace::Later,
        JoinFailureAction::Refused => AttemptPace::Refused,
        JoinFailureAction::RetrySoon | JoinFailureAction::Stop(_) => AttemptPace::Normal,
    };
    let drop = ClientDrop {
        kind: DropKind::Disconnected,
        reason: Some(reason),
        code,
        message: None,
        since_ms: now_ms,
    };
    (drop, pace)
}

/// Um cliente do jeito que o vigia de problemas o vê numa passada (dublê nos testes).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WatchedClient {
    pub user_id: i64,
    pub pid: u32,
    /// `None`: o tracker já não tem o cliente (terminou); vale o que o vigia lembra.
    pub adopted: Option<bool>,
    pub exited: bool,
    pub log_found: bool,
    pub in_game: bool,
    pub not_responding: bool,
    /// O monitor de quedas já mostra uma queda deste cliente (ela segue pelo caminho de sempre).
    pub has_drop: bool,
    /// O próprio app fechou o cliente.
    pub closed_by_app: bool,
    /// Já entrou num jogo alguma vez.
    pub joined: bool,
    /// A pessoa saiu do jogo.
    pub left: bool,
    pub join_failure: Option<JoinFailure>,
}

/// Problema que o monitor de quedas não chama de queda, mas que deixa a conta
/// fora do jogo do mesmo jeito.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClientTrouble {
    /// A entrada no jogo falhou (lida no log, ideia 54).
    JoinFailed { code: Option<u32> },
    /// A janela está "Não respondendo" há `RECONNECT_HUNG_DROP_MS` depois do
    /// aviso do monitor (~5 min ao todo). O Roblox costuma matar o cliente
    /// congelado em ~3,5 min (medido em 29/10/2026); este passou disso.
    Hung,
    /// O processo terminou antes de entrar no jogo, sem o app fechá-lo e sem a
    /// pessoa sair: quebrou ao carregar (falta de memória, sobretudo).
    ClosedWhileLoading,
    /// Cliente cujo log não pôde ser lido e que o Roblox, depois de já tê-lo
    /// mostrado em jogo, deu como fora de jogo `PRESENCE_STRIKES` vezes seguidas
    /// (a reserva da presença, `presence_reserve_watched`).
    PresenceOut,
}

/// Janela "Não respondendo" por mais isto, depois dos 30 s do monitor
/// (`HUNG_THRESHOLD_MS`): cliente travado conta como queda.
pub const RECONNECT_HUNG_DROP_MS: i64 = 270_000;
/// Cliente travado (relançar fecha só ele, o da própria conta).
pub const RECONNECT_ERROR_NOT_RESPONDING: &str = "The client stopped responding for 5 minutes";
/// Cliente que quebrou antes de entrar no jogo.
pub const RECONNECT_ERROR_CLOSED_WHILE_LOADING: &str = "The client closed while loading the game";

#[derive(Debug, Clone, Default)]
struct TroubleState {
    pid: u32,
    adopted: bool,
    /// Já avisou deste cliente (um aviso por cliente).
    reported: bool,
    /// Desde quando o vigia vê a janela "Não respondendo".
    not_responding_since_ms: Option<i64>,
    /// Quando o vigia viu este cliente pela primeira vez.
    first_seen_ms: i64,
}

/// O vigia de problemas: só clientes que o app abriu, um aviso por cliente.
#[derive(Debug, Default)]
pub struct ClientTroubleWatch {
    clients: HashMap<i64, TroubleState>,
}

impl ClientTroubleWatch {
    pub fn observe(&mut self, clients: &[WatchedClient], now_ms: i64) -> Vec<(i64, u32, ClientTrouble)> {
        let mut found = Vec::new();
        let mut sorted: Vec<&WatchedClient> = clients.iter().collect();
        sorted.sort_by_key(|c| c.user_id);
        for c in sorted {
            let state = self.clients.entry(c.user_id).or_default();
            if state.pid != c.pid {
                *state = TroubleState {
                    pid: c.pid,
                    first_seen_ms: now_ms,
                    ..TroubleState::default()
                };
            }
            if let Some(adopted) = c.adopted {
                state.adopted = adopted;
            }
            // Janela que volta a responder zera a contagem.
            if c.not_responding && !c.exited {
                state.not_responding_since_ms.get_or_insert(now_ms);
            } else {
                state.not_responding_since_ms = None;
            }
            // Cliente do site nunca; queda que o monitor já viu segue o caminho dela.
            if state.adopted || state.reported || c.has_drop {
                continue;
            }
            let hung = state
                .not_responding_since_ms
                .is_some_and(|since| now_ms - since >= RECONNECT_HUNG_DROP_MS);
            // Sem log, só o cliente morto nos primeiros 2 min: o log ainda não
            // foi achado (morreu nos primeiros segundos) e ele não pode ter
            // entrado. Depois disso, sem log, ele pode estar no jogo (a
            // reconexão conta 2 min abertos sem log como reconectado): não chuta.
            // Fechar a janela e o processo sumir são iguais aqui; na dúvida,
            // reconecta (o botão Parar existe).
            let log_or_young = c.log_found || now_ms - state.first_seen_ms < RECONNECT_JOIN_TIMEOUT_MS;
            let closed_while_loading =
                c.exited && !c.joined && !c.left && !c.in_game && log_or_young && !c.closed_by_app;
            let join_failed = c
                .join_failure
                .filter(|f| !c.exited && !c.joined && !c.in_game && now_ms - f.since_ms >= RECONNECT_JOIN_FAILURE_GRACE_MS);
            let trouble = if hung {
                Some(ClientTrouble::Hung)
            } else if closed_while_loading {
                Some(ClientTrouble::ClosedWhileLoading)
            } else {
                join_failed.map(|f| ClientTrouble::JoinFailed { code: f.code })
            };
            if let Some(trouble) = trouble {
                state.reported = true;
                found.push((c.user_id, c.pid, trouble));
            }
        }
        self.clients.retain(|uid, _| clients.iter().any(|c| c.user_id == *uid));
        found
    }
}

// ── Presença do Roblox: a reserva rara (dono, 28/11/2026; 21/12/2026) ─────
//
// 21/12/2026: "Account locked" nas contas pagas vinha das chamadas que ligam as
// contas umas às outras. A queda passou a ser decidida só pelo log e pelo
// processo do cliente (client_health.rs, `ClientTroubleWatch`); a presença virou
// uma reserva SEM cookie, de 5 em 5 min, uma conta por pedido, e só para o
// cliente cujo log NÃO pôde ser lido (`presence_reserve_watched`). Com o log lido
// — o caso de quase todo cliente — o Roblox não é perguntado. Antes: lotes de 50
// com o cookie da primeira conta, a cada 90 s, mais até 8 conferências com o
// cookie de cada conta, para todo cliente que o log dava como em jogo.
//
// O texto abaixo é de 28/11 (as travas continuam valendo):
//
// A queda vem do log do cliente (client_health.rs). Para o que o log não
// contar (formato novo, aviso que não escreve linha nenhuma), a reconexão
// pergunta ao Roblox, de 90 em 90 s, se cada conta que o log dá como "em
// jogo" está mesmo num jogo. É o que o RoDock, o bloxkeep e o
// multi-roblox-manager fazem (docs/investigacao-reconexao-teleporte-2026-11-28.md),
// com as travas que eles ensinam e mais duas:
// - só conta resposta de quem o Roblox **já mostrou em jogo** neste cliente
//   (conta com a presença escondida nunca cai por isto);
// - "fora de jogo" só vale respondido pela **própria conta** (a de outra pode
//   não ver, por privacidade);
// - erro, 429 ou resposta velha é "não sei": nunca conta;
// - todas as contas "fora" ao mesmo tempo é o Roblox fora do ar, não as contas.
// Derrubar um cliente bom é pior que demorar: três respostas seguidas (~4 min e
// meio), e só depois de 3 min no jogo.

/// De quanto em quanto tempo a presença é perguntada. Era 30 s; 90 s em
/// 20/12/2026; 5 min desde 21/12/2026, quando virou reserva só para cliente sem
/// log. A queda de verdade vem do log e do processo do cliente.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub const PRESENCE_POLL_MS: i64 = 300_000;
/// O cliente tem de estar no jogo (pelo log) há pelo menos isto.
pub const PRESENCE_MIN_IN_GAME_MS: i64 = 180_000;
/// Respostas seguidas "fora de jogo" que viram queda.
pub const PRESENCE_STRIKES: u32 = 3;
/// Resposta mais velha que isto não é usada (mais que um intervalo da pergunta).
pub const PRESENCE_ANSWER_MAX_AGE_MS: i64 = 360_000;
/// `userPresenceType` de quem está num jogo.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub const PRESENCE_IN_GAME: i32 = 2;

/// O que decide se um cliente entra na reserva da presença, numa passada.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PresenceReserveInput {
    /// `General.ReconnectPresenceCheck` (só o texto "false" desliga).
    pub check_on: bool,
    /// Cliente do site que o app só reconheceu (não é dele reabrir).
    pub adopted: bool,
    /// A reconexão automática está ligada para a conta.
    pub reconnect_on: bool,
    /// O Auto Rejoin cuida da conta.
    pub auto_rejoin: bool,
    /// O monitor de quedas já tem o retrato deste cliente (mesmo pid).
    pub has_view: bool,
    /// O log do cliente foi achado e é lido.
    pub log_found: bool,
    pub exited: bool,
    pub not_responding: bool,
    pub has_drop: bool,
}

/// O cliente entra na reserva da presença? Só o que o app abriu, com a reconexão
/// ligada, vivo, respondendo, sem queda — e cujo log NÃO pôde ser lido. Com o
/// log lido, o log e o processo decidem sozinhos e o Roblox não é perguntado.
pub fn presence_reserve_watched(input: PresenceReserveInput) -> bool {
    input.check_on
        && !input.adopted
        && input.reconnect_on
        && !input.auto_rejoin
        && input.has_view
        && !input.log_found
        && !input.exited
        && !input.not_responding
        && !input.has_drop
}

/// O que o Roblox respondeu de uma conta, e quando.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PresenceAnswer {
    pub in_game: bool,
    pub at_ms: i64,
}

/// Um cliente do jeito que a presença o vê numa passada.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PresenceClient {
    pub user_id: i64,
    pub pid: u32,
    /// Cliente na reserva da presença (`presence_reserve_watched`).
    pub watched: bool,
}

#[derive(Debug, Clone, Copy, Default)]
struct PresenceState {
    pid: u32,
    /// Desde quando este cliente é vigiado (na reserva).
    in_game_since_ms: Option<i64>,
    /// O Roblox já mostrou a conta em jogo neste cliente.
    seen_in_game: bool,
    strikes: u32,
    last_answer_ms: i64,
    reported: bool,
}

/// A presença de cada cliente vigiado: puro, testado abaixo.
#[derive(Debug, Default)]
pub struct PresenceWatch {
    clients: HashMap<i64, PresenceState>,
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
impl PresenceWatch {
    /// As contas a perguntar na próxima rodada: vigiadas há pelo menos
    /// `PRESENCE_MIN_IN_GAME_MS` (21/12/2026: o cliente recém-aberto ainda sem
    /// log achado não dispara pergunta) e ainda sem aviso.
    pub fn wanted(&self, now_ms: i64) -> Vec<i64> {
        let mut ids: Vec<i64> = self
            .clients
            .iter()
            .filter(|(_, state)| {
                state.in_game_since_ms.is_some_and(|since| now_ms - since >= PRESENCE_MIN_IN_GAME_MS) && !state.reported
            })
            .map(|(uid, _)| *uid)
            .collect();
        ids.sort_unstable();
        ids
    }

    /// Uma passada: devolve os clientes que o Roblox deu como fora de jogo
    /// `PRESENCE_STRIKES` vezes seguidas (um aviso por cliente).
    pub fn observe(
        &mut self,
        clients: &[PresenceClient],
        answers: &HashMap<i64, PresenceAnswer>,
        now_ms: i64,
    ) -> Vec<(i64, u32)> {
        let mut sorted: Vec<&PresenceClient> = clients.iter().collect();
        sorted.sort_by_key(|c| c.user_id);
        // As respostas novas desta passada, de quem está sendo vigiado.
        let mut fresh: Vec<(i64, PresenceAnswer)> = Vec::new();
        for c in &sorted {
            let state = self.clients.entry(c.user_id).or_default();
            if state.pid != c.pid || !c.watched {
                *state = PresenceState {
                    pid: c.pid,
                    ..PresenceState::default()
                };
            }
            if !c.watched {
                continue;
            }
            let since = *state.in_game_since_ms.get_or_insert(now_ms);
            let answer = answers.get(&c.user_id).copied().filter(|a| {
                a.at_ms > state.last_answer_ms && a.at_ms >= since && now_ms - a.at_ms <= PRESENCE_ANSWER_MAX_AGE_MS
            });
            if let Some(answer) = answer {
                state.last_answer_ms = answer.at_ms;
                fresh.push((c.user_id, answer));
            }
        }
        // Todas "fora" de uma vez: é a presença do Roblox fora do ar.
        let everyone_out = fresh.len() >= 2 && fresh.iter().all(|(_, a)| !a.in_game);
        let mut gone = Vec::new();
        for (user_id, answer) in fresh {
            let Some(state) = self.clients.get_mut(&user_id) else {
                continue;
            };
            if answer.in_game {
                state.seen_in_game = true;
                state.strikes = 0;
                continue;
            }
            let since = state.in_game_since_ms.unwrap_or(now_ms);
            if everyone_out || !state.seen_in_game || answer.at_ms - since < PRESENCE_MIN_IN_GAME_MS {
                continue;
            }
            state.strikes += 1;
            if state.strikes >= PRESENCE_STRIKES && !state.reported {
                state.reported = true;
                gone.push((user_id, state.pid));
            }
        }
        self.clients.retain(|uid, _| clients.iter().any(|c| c.user_id == *uid));
        gone
    }
}

/// A queda que o problema vira para a reconexão: o ritmo, o erro que a Sessão
/// mostra embaixo do estado e a linha do Console.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(crate) fn trouble_drop(trouble: ClientTrouble, now_ms: i64) -> (ClientDrop, AttemptPace, &'static str, LogMsg) {
    match trouble {
        ClientTrouble::JoinFailed { code } => {
            let (drop, pace) = join_failure_drop(code, now_ms);
            let error = if pace == AttemptPace::Refused {
                RECONNECT_ERROR_REFUSED
            } else {
                RECONNECT_ERROR_JOIN_FAILED
            };
            let line = match code {
                Some(code) => log_msg!(
                    "Joining the game failed (code {{code}}): treating it as a drop",
                    code = code
                ),
                None => log_msg!("Joining the game failed: treating it as a drop"),
            };
            (drop, pace, error, line)
        }
        ClientTrouble::Hung => (
            ClientDrop {
                kind: DropKind::Crashed,
                reason: None,
                code: None,
                message: None,
                since_ms: now_ms,
            },
            AttemptPace::Normal,
            RECONNECT_ERROR_NOT_RESPONDING,
            log_msg!("The client stopped responding for 5 minutes: treating it as a drop"),
        ),
        ClientTrouble::ClosedWhileLoading => (
            ClientDrop {
                kind: DropKind::Crashed,
                reason: None,
                code: None,
                message: None,
                since_ms: now_ms,
            },
            AttemptPace::Normal,
            RECONNECT_ERROR_CLOSED_WHILE_LOADING,
            log_msg!("The client closed while loading the game: treating it as a drop"),
        ),
        // Sem texto de erro: a Sessão mostra só a queda (nenhuma frase nova a traduzir).
        ClientTrouble::PresenceOut => (
            ClientDrop {
                kind: DropKind::Disconnected,
                reason: Some(DropReason::Other),
                code: None,
                message: None,
                since_ms: now_ms,
            },
            AttemptPace::Normal,
            "",
            log_msg!("Roblox says the account is not in a game and the log shows no drop: treating it as a drop"),
        ),
    }
}



/// Como a falha de uma tentativa mexe no ritmo das seguintes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AttemptPace {
    /// A espera de sempre (`reconnect_backoff_ms`).
    #[default]
    Normal,
    /// Falha que não é da rede ("jogo cheio", erro HTTP): no mínimo `RECONNECT_RETRY_LATER_MS`.
    Later,
    /// O Roblox recusou (403/429): todas as reconexões esfriam (`RECONNECT_REFUSAL_COOLDOWN_SECS`).
    Refused,
}

/// É uma recusa do Roblox por excesso (403/429, "Authentication failed")? Mesmas
/// frases que `is_429_related_error` (launch_shared.rs, só no Windows) e o 403.
pub fn is_refusal_error(error: &str) -> bool {
    let lower = error.to_ascii_lowercase();
    ["429", "too many requests"].iter().any(|code| lower.contains(code))
        || lower.contains("authentication failed")
        || lower.contains("authentifizierung fehlgeschlagen")
        || lower.contains("status 403")
        || lower.contains("error code: 403")
        || lower.contains("(403)")
        || lower.contains("[403")
}

/// Espera antes da tentativa `attempt` (1, 2, ...), na lista padrão.
pub fn reconnect_backoff_ms(attempt: u32) -> i64 {
    reconnect_backoff_ms_in(&[], attempt)
}

/// Espera antes da tentativa `attempt` na lista da pessoa
/// (`General.ReconnectDelays`); vazia = a padrão. A última se repete.
pub fn reconnect_backoff_ms_in(delays_secs: &[i64], attempt: u32) -> i64 {
    let list: &[i64] = if delays_secs.is_empty() { &RECONNECT_BACKOFF_SECS } else { delays_secs };
    let index = (attempt.max(1) - 1).min(list.len() as u32 - 1) as usize;
    list[index] * 1_000
}

/// Menor espera que a lista da pessoa aceita (dono, 28/11/2026: "a cada 5 segundos").
pub const RECONNECT_DELAY_MIN_SECS: i64 = 5;
/// Maior espera de uma tentativa: um dia.
pub const RECONNECT_DELAY_MAX_SECS: i64 = 86_400;
/// Itens da lista além deste número são ignorados.
pub const RECONNECT_DELAYS_MAX: usize = 20;

/// Lê `General.ReconnectDelays` (dono, 28/11/2026): esperas separadas por
/// vírgula, espaço ou ponto e vírgula, em segundos ou com `s`/`m`/`h`
/// ("5, 30s, 2m"). Fora de 5 s..24 h vai para o limite; item ilegível é pulado.
/// Nada legível = lista vazia, que é a padrão (`RECONNECT_BACKOFF_SECS`).
pub fn parse_reconnect_delays(text: &str) -> Vec<i64> {
    text.split(|c: char| c == ',' || c == ';' || c.is_whitespace())
        .filter_map(|item| {
            let item = item.trim().to_ascii_lowercase();
            let (digits, unit) = match item.char_indices().find(|(_, c)| !c.is_ascii_digit()) {
                Some((at, _)) => (&item[..at], &item[at..]),
                None => (item.as_str(), ""),
            };
            let factor = match unit {
                "" | "s" | "sec" | "secs" => 1,
                "m" | "min" | "mins" => 60,
                "h" => 3_600,
                _ => return None,
            };
            let value: i64 = digits.parse().ok()?;
            Some(value.saturating_mul(factor).clamp(RECONNECT_DELAY_MIN_SECS, RECONNECT_DELAY_MAX_SECS))
        })
        .take(RECONNECT_DELAYS_MAX)
        .collect()
}

/// Por que a reconexão parou de vez.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ReconnectStopReason {
    /// A mesma conta entrou em outro lugar: relançar faria as duas sessões se
    /// derrubarem em laço.
    JoinedElsewhere,
    /// A pessoa fechou o cliente (ou saiu do jogo) por conta própria.
    ClosedByUser,
    /// O Roblox baniu ou encerrou a conta.
    Banned,
    /// O Roblox trava a conta até a pessoa confirmar que é humana (captcha).
    /// O ticket responde o mesmo 403 do ban; não é ban, mas tentar de novo
    /// sozinho só gera mais verificação. A pessoa pode tentar de novo à mão.
    Locked,
    /// O Roblox invalidou a sessão: precisa entrar de novo na conta.
    SessionExpired,
    /// Nem o log nem o launch dizem para onde voltar.
    NoDestination,
    /// A conta está aberta num cliente de fora do app (site): o app não o fecha.
    OpenedOutsideApp,
    /// O Roblox tirou a conta do jogo ou não a deixa entrar nele.
    NoAccess,
}

/// A queda que relançar não resolve, e o motivo de parar de vez.
fn final_stop_of(drop: &ClientDrop) -> Option<ReconnectStopReason> {
    match drop.reason {
        Some(DropReason::JoinedElsewhere) => Some(ReconnectStopReason::JoinedElsewhere),
        Some(DropReason::NoAccess) => Some(ReconnectStopReason::NoAccess),
        _ => None,
    }
}

/// Para onde o app mandou a conta no último launch (launch.rs grava).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaunchedTarget {
    pub place_id: i64,
    /// O Job ID como foi pedido (pode ser `vip:<código>` ou um link privado).
    pub job_id: String,
    pub launch_data: String,
    pub join_vip: bool,
    pub link_code: String,
    /// O launch foi para um servidor privado/VIP.
    pub private: bool,
}

/// Por que a reconexão entra pelo jogo (o place, sem Job ID: o Roblox escolhe
/// o servidor) e não pelo servidor onde a conta estava. Cada um vira uma linha
/// no Console (`rejoin_by_game_line`).
#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub enum RejoinByGame {
    /// O jogo mandou a conta para outro place (ou outro servidor do mesmo
    /// place) logo depois de entrar: entrar direto no destino costuma ser
    /// recusado ("you don't have permission").
    Teleported,
    /// A pessoa desligou `General.ReconnectSameServer`.
    SettingOff,
    /// A tentativa anterior àquele servidor não chegou a entrar no jogo.
    ServerRefused,
}

/// O destino da reconexão, nos termos do launch normal.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReconnectTarget {
    pub place_id: i64,
    pub job_id: String,
    pub launch_data: String,
    pub join_vip: bool,
    pub link_code: String,
    /// Servidor privado/VIP: o destino nunca perde o Job ID (é a única porta).
    pub private: bool,
    /// Entra pelo jogo, sem Job ID, e por quê (para o Console).
    pub by_game: Option<RejoinByGame>,
}

/// Parece um Job ID do Roblox (GUID)? Só com isso o servidor que o app pediu
/// no launch é comparado com o do log; texto livre não se compara.
fn looks_like_job_id(text: &str) -> bool {
    text.len() == 36 && text.chars().all(|c| c.is_ascii_hexdigit() || c == '-')
}

/// Para onde voltar. Servidor privado: os mesmos dados que o app usou no
/// launch (nunca um link inventado), sempre. Público: o place e o Job ID do
/// último "Joining game" do log — com estas exceções, em que entra pelo jogo
/// (o place, sem Job ID; ver `RejoinByGame`):
/// - a conta foi teleportada: o place do log difere do que o app abriu (o
///   destino é o jogo aberto, com o launch data dele), ou o app pediu um
///   servidor e o log mostra outro do mesmo place. O log não marca servidor
///   reservado, então o teleporte para dentro do mesmo place, sem servidor
///   pedido, não se distingue;
/// - `same_server` desligado (`General.ReconnectSameServer`);
/// - o servidor fechou (aí não há o que evitar: nada a avisar).
///
/// Sem log, o que o app pediu no launch.
pub fn reconnect_target(
    launched: Option<&LaunchedTarget>,
    seen: Option<&JoinedDestination>,
    kind: DropKind,
    same_server: bool,
) -> Option<ReconnectTarget> {
    let server_gone = kind == DropKind::ServerShutdown;
    if let Some(l) = launched.filter(|l| l.private) {
        return Some(ReconnectTarget {
            place_id: l.place_id,
            job_id: l.job_id.clone(),
            launch_data: l.launch_data.clone(),
            join_vip: l.join_vip,
            link_code: l.link_code.clone(),
            private: true,
            by_game: None,
        });
    }
    if let Some(seen) = seen {
        // Outro place que o do launch: foi teleporte. Volta ao jogo aberto.
        if let Some(l) = launched.filter(|l| l.place_id > 0 && seen.place_id > 0 && l.place_id != seen.place_id) {
            return Some(ReconnectTarget {
                place_id: l.place_id,
                job_id: String::new(),
                launch_data: l.launch_data.clone(),
                join_vip: false,
                link_code: String::new(),
                private: false,
                by_game: Some(RejoinByGame::Teleported),
            });
        }
        // O launch data é do jogo que o app abriu: só vale no mesmo place.
        let launch_data = launched
            .filter(|l| l.place_id == seen.place_id)
            .map(|l| l.launch_data.clone())
            .unwrap_or_default();
        let seen_job = seen.job_id.clone().filter(|_| !server_gone);
        let hopped = launched.is_some_and(|l| {
            looks_like_job_id(&l.job_id)
                && seen_job
                    .as_deref()
                    .is_some_and(|job| looks_like_job_id(job) && !job.eq_ignore_ascii_case(&l.job_id))
        });
        let by_game = match seen_job {
            None => None,
            Some(_) if hopped => Some(RejoinByGame::Teleported),
            Some(_) if !same_server => Some(RejoinByGame::SettingOff),
            Some(_) => None,
        };
        return Some(ReconnectTarget {
            place_id: seen.place_id,
            job_id: if by_game.is_some() {
                String::new()
            } else {
                seen_job.unwrap_or_default()
            },
            launch_data,
            join_vip: false,
            link_code: String::new(),
            private: false,
            by_game,
        });
    }
    let l = launched?;
    let asked_for_a_server = !server_gone && !l.job_id.is_empty();
    let by_game = (asked_for_a_server && !same_server).then_some(RejoinByGame::SettingOff);
    Some(ReconnectTarget {
        place_id: l.place_id,
        job_id: if server_gone || by_game.is_some() {
            String::new()
        } else {
            l.job_id.clone()
        },
        launch_data: l.launch_data.clone(),
        join_vip: false,
        link_code: String::new(),
        private: false,
        by_game,
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum ReconnectPhase {
    /// Esperando a hora da próxima tentativa.
    Waiting { at_ms: i64 },
    /// Sem internet: confere de novo em `at_ms`, sem gastar tentativa.
    WaitingForInternet { at_ms: i64 },
    /// Windows quase sem memória: confere de novo em `at_ms`, sem gastar
    /// tentativa, até `RECONNECT_MEMORY_WAIT_MAX_MS`.
    WaitingForMemory { at_ms: i64 },
    /// A fila de launch está com outro launch (um lote, um preset): confere de
    /// novo em `at_ms`, sem gastar tentativa, e sai assim que ela soltar. Duas
    /// sequências nunca rodam juntas (mutex do Multi Roblox, registro).
    WaitingForLaunchQueue { at_ms: i64 },
    /// Tentativa em andamento (checagens + launch).
    Launching,
    /// Relançou: conferindo se fica no jogo por 2 min.
    Checking {
        launched_at_ms: i64,
        in_game_since_ms: Option<i64>,
    },
    Stopped(ReconnectStopReason),
}

impl ReconnectPhase {
    fn is_final(&self) -> bool {
        matches!(self, Self::Stopped(_))
    }
}

#[derive(Debug, Clone)]
struct ReconnectEntry {
    phase: ReconnectPhase,
    /// A tentativa que espera, roda ou está sendo conferida (1, 2, ...).
    attempt: u32,
    /// A queda que começou (ou recomeçou) a reconexão.
    drop: ClientDrop,
    /// O cliente que o estado acompanha: o que caiu, enquanto espera; o
    /// relançado, enquanto confere.
    watched_pid: Option<u32>,
    /// O cliente que caiu continuou aberto (queda de rede, kick): se a pessoa
    /// o fechar enquanto espera, a reconexão para.
    watched_was_open: bool,
    target: Option<ReconnectTarget>,
    error: Option<String>,
    /// Desde quando esta tentativa espera o Windows liberar memória.
    memory_wait_since_ms: Option<i64>,
    /// O teto da espera de memória desta tentativa (1 min apertada, 5 min crítica).
    memory_wait_cap_ms: i64,
    /// Desde quando esta tentativa espera a fila de launch (o aviso sai uma vez).
    queue_wait_since_ms: Option<i64>,
}

/// Uma queda que o monitor reportou, com o que o laço sabe da conta.
#[derive(Debug, Clone)]
pub struct ReconnectDrop {
    pub user_id: i64,
    pub pid: Option<u32>,
    pub adopted: bool,
    pub drop: ClientDrop,
    /// A opção está ligada para esta conta.
    pub enabled: bool,
    /// O Auto Rejoin gerencia esta conta agora.
    pub auto_rejoin: bool,
    pub target: Option<ReconnectTarget>,
    /// Como esta queda mexe no ritmo das tentativas (falha de entrada lida do log).
    pub pace: AttemptPace,
    /// O que a Sessão mostra embaixo do estado (queda que o próprio laço viu:
    /// cliente travado, fechado ao carregar, entrada recusada).
    pub error: Option<String>,
    /// O cliente que caiu nunca entrou num jogo (ou não se sabe): se ele
    /// fechar depois, não é a pessoa largando o jogo, e a reconexão segue.
    pub never_joined: bool,
}

/// O que o laço vê da conta numa passada (dublê nos testes).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReconnectObservation {
    pub enabled: bool,
    pub auto_rejoin: bool,
    /// O cliente que o tracker tem para a conta agora.
    pub tracked_pid: Option<u32>,
    pub tracked_adopted: bool,
    /// Esse cliente está num jogo (log).
    pub tracked_in_game: bool,
    /// O cliente acompanhado terminou.
    pub watched_exited: bool,
    /// Foi o app que o fechou (Fechar, Watcher, a própria reconexão…).
    pub watched_closed_by_app: bool,
    /// O cliente acompanhado está num jogo (log).
    pub watched_in_game: bool,
    /// O log do cliente acompanhado foi achado.
    pub watched_log_found: bool,
    /// A queda que o monitor mostra agora para o cliente acompanhado (reserva
    /// para um aviso que chegou enquanto a tentativa rodava).
    pub watched_drop: Option<ClientDrop>,
}

/// O que fazer agora.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReconnectAction {
    Attempt {
        user_id: i64,
        attempt: u32,
        target: ReconnectTarget,
        /// Confere a memória do Windows antes (já esperou o máximo: abre).
        check_memory: bool,
    },
}

/// Como terminou uma tentativa.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AttemptOutcome {
    /// O cliente novo abriu (PID detectado).
    Launched { pid: u32 },
    /// Sem internet: espera ela voltar sem gastar tentativa.
    NoInternet,
    /// Windows quase sem memória: abrir agora derrubaria mais clientes.
    /// `critical`: abaixo de 1 GB (espera até 5 min; senão, até 1 min).
    LowMemory { critical: bool },
    /// Outro launch está rodando: tenta logo depois.
    Busy,
    /// O cliente já voltou ao jogo sozinho (o Roblox reconectou).
    AlreadyInGame,
    Failed(String),
    /// O Roblox recusou (403/429): conta como falha e esfria todas (ideia 59).
    Refused(String),
    Stop(ReconnectStopReason, Option<String>),
}

/// Mudança que vira linha no Console.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReconnectNotice {
    Scheduled { user_id: i64, attempt: u32, in_ms: i64 },
    Offline { user_id: i64 },
    LowMemory { user_id: i64, critical: bool },
    /// A fila de launch está com outro launch: a tentativa espera ela soltar.
    WaitingForLaunchQueue { user_id: i64 },
    Relaunched { user_id: i64, attempt: u32 },
    Reconnected { user_id: i64 },
    BackByItself { user_id: i64 },
    /// Não sai mais desde 14/11/2026 (sem teto de tentativas, ideia 55). Fica
    /// porque o histórico e o aviso do Discord ainda sabem ler o "desistiu".
    #[allow(dead_code)]
    GaveUp { user_id: i64, attempts: u32 },
    /// O Roblox recusou uma entrada: todas as reconexões esperam `wait_ms`.
    Refused { user_id: i64, wait_ms: i64 },
    Stopped { user_id: i64, reason: ReconnectStopReason },
    /// O Auto Rejoin assumiu a conta, ou a opção foi desligada.
    Cancelled { user_id: i64 },
}

/// O que a Sessão mostra de cada conta.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReconnectEntryView {
    pub user_id: i64,
    /// `waiting`, `waitingForInternet`, `waitingForMemory`, `waitingForLaunchQueue`,
    /// `launching`, `checking`, `stopped`.
    pub phase: &'static str,
    /// A tentativa (1, 2, ...): não há teto.
    pub attempt: u32,
    pub next_attempt_at_ms: Option<i64>,
    pub reason: Option<ReconnectStopReason>,
    pub error: Option<String>,
    pub drop: ClientDrop,
}

/// Por que uma queda nem entrou na reconexão (Report a problem, 15/11/2026):
/// vira a linha `reconnect` com `outcome: notAttempted` no histórico.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub enum NotAttempted {
    /// Sem o PRO valendo (build grátis ou licença vencida), quando a reconexão
    /// era PRO (até 05/12/2026). Não é mais produzido; fica para ler o
    /// histórico gravado antes.
    #[allow(dead_code)]
    NotPro,
    /// A opção está desligada para esta conta.
    Off,
    /// O Auto Rejoin gerencia a conta (ele relança no tempo dele).
    AutoRejoin,
    /// Cliente aberto fora do app (pelo site): o app nunca fecha nem relança.
    OutsideApp,
}

/// O que a reconexão sabe de uma conta quando ela termina (tentativas, último
/// erro): vai junto da linha `reconnect` do histórico.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReconnectFacts {
    pub attempts: Option<u32>,
    pub error: Option<String>,
}

#[derive(Debug, Default)]
pub struct ReconnectBook {
    entries: HashMap<i64, ReconnectEntry>,
    /// A tentativa e o erro das reconexões que acabaram de sair do livro,
    /// até o histórico gravar o desfecho (`take_facts`).
    finished: HashMap<i64, ReconnectFacts>,
    /// Recusas do Roblox seguidas (cada uma a menos de `RECONNECT_REFUSAL_RESET_MS` da anterior).
    refusals: u32,
    last_refusal_ms: Option<i64>,
    /// Nenhuma tentativa sai antes disto (a última recusa).
    refused_until_ms: i64,
    /// A lista de esperas da pessoa (`General.ReconnectDelays`); vazia = a padrão.
    delays_secs: Vec<i64>,
    /// Nenhuma conta que espera a fila de launch sai antes disto (uma por vez,
    /// `RECONNECT_QUEUE_STAGGER_MS`).
    queue_turn_not_before_ms: i64,
}

impl ReconnectBook {
    pub fn new() -> Self {
        Self::default()
    }

    /// A lista de esperas que vale a partir da próxima tentativa agendada.
    pub fn set_delays(&mut self, delays_secs: Vec<i64>) {
        self.delays_secs = delays_secs;
    }

    /// Tira a conta do livro guardando a tentativa e o erro para o histórico.
    fn forget(&mut self, user_id: i64) {
        if let Some(entry) = self.entries.remove(&user_id) {
            self.finished.insert(
                user_id,
                ReconnectFacts {
                    attempts: Some(entry.attempt),
                    error: entry.error,
                },
            );
        }
    }

    /// A tentativa e o último erro da conta, para a linha do histórico: o que
    /// acabou de sair do livro, ou o que ainda está nele (parada).
    pub fn take_facts(&mut self, user_id: i64) -> ReconnectFacts {
        // A que ainda está no livro (parada) vale mais que uma que saiu antes.
        if let Some(e) = self.entries.get(&user_id) {
            self.finished.remove(&user_id);
            return ReconnectFacts {
                attempts: Some(e.attempt),
                error: e.error.clone(),
            };
        }
        self.finished.remove(&user_id).unwrap_or_default()
    }

    /// Por que esta queda nem entra na reconexão (`None`: entra, ou a conta
    /// já está sendo reconectada e a decisão é dessa reconexão). Chamado antes
    /// de `on_drop`, que muda o livro; segue a mesma ordem dele.
    pub fn not_attempted(&self, input: &ReconnectDrop) -> Option<NotAttempted> {
        if input.auto_rejoin {
            return Some(NotAttempted::AutoRejoin);
        }
        if input.adopted {
            return Some(NotAttempted::OutsideApp);
        }
        if let Some(entry) = self.entries.get(&input.user_id) {
            if !entry.phase.is_final() || entry.watched_pid == input.pid {
                return None;
            }
        }
        if input.enabled {
            return None;
        }
        Some(NotAttempted::Off)
    }

    /// `on_drop` com a decisão de não reconectar, quando é o caso.
    pub fn on_drop_decided(
        &mut self,
        input: ReconnectDrop,
        now_ms: i64,
    ) -> (Option<ReconnectNotice>, Option<NotAttempted>) {
        let skipped = self.not_attempted(&input);
        let notice = self.on_drop(input, now_ms);
        let skipped = if notice.is_some() { None } else { skipped };
        (notice, skipped)
    }

    /// O Roblox recusou uma entrada (desta reconexão ou de um lote): todas as
    /// reconexões que esperam passam a esperar até o fim do esfriamento, uma
    /// por vez. Devolve quanto tempo ele dura.
    pub fn note_refusal(&mut self, now_ms: i64) -> i64 {
        let fresh = self
            .last_refusal_ms
            .is_some_and(|at| now_ms - at < RECONNECT_REFUSAL_RESET_MS);
        self.refusals = if fresh { self.refusals.saturating_add(1) } else { 1 };
        self.last_refusal_ms = Some(now_ms);
        let index = (self.refusals - 1).min(RECONNECT_REFUSAL_COOLDOWN_SECS.len() as u32 - 1) as usize;
        let wait_ms = RECONNECT_REFUSAL_COOLDOWN_SECS[index] * 1_000;
        self.refused_until_ms = self.refused_until_ms.max(now_ms + wait_ms);
        let mut ids: Vec<i64> = self.entries.keys().copied().collect();
        ids.sort_unstable();
        for user_id in ids {
            let slot = self.refusal_slot(user_id);
            if let Some(entry) = self.entries.get_mut(&user_id) {
                if let ReconnectPhase::Waiting { at_ms } = entry.phase {
                    entry.phase = ReconnectPhase::Waiting { at_ms: at_ms.max(slot) };
                }
            }
        }
        wait_ms
    }

    /// Até quando o esfriamento de uma recusa segura as tentativas (0 = livre).
    pub fn refused_until_ms(&self) -> i64 {
        self.refused_until_ms
    }

    /// A vez da conta depois do esfriamento: em fila (pelo id), com
    /// `RECONNECT_REFUSAL_STAGGER_MS` entre uma e outra, para não baterem todas
    /// juntas quando ele acaba. Conta que ainda não está no livro fica no fim.
    fn refusal_slot(&self, user_id: i64) -> i64 {
        if self.refused_until_ms == 0 {
            return 0;
        }
        let mut ids: Vec<i64> = self.entries.keys().copied().collect();
        ids.sort_unstable();
        let index = ids.iter().position(|id| *id == user_id).unwrap_or(ids.len()) as i64;
        self.refused_until_ms + index * RECONNECT_REFUSAL_STAGGER_MS
    }

    /// O monitor disse que a conta caiu.
    pub fn on_drop(&mut self, input: ReconnectDrop, now_ms: i64) -> Option<ReconnectNotice> {
        let user_id = input.user_id;
        let final_stop = final_stop_of(&input.drop);
        // Recusa do Roblox lida no log (de qualquer conta, inclusive de um lote
        // ou do Auto Rejoin): esfria todas as reconexões antes de agendar.
        let refused = (input.pace == AttemptPace::Refused && final_stop.is_none()).then(|| self.note_refusal(now_ms));
        // Auto Rejoin gerencia a conta: ele relança, a reconexão fica de fora.
        // Cliente do site: o app não fecha nem relança.
        if input.auto_rejoin || input.adopted {
            return None;
        }
        // Só o cliente que já estava no jogo e continua aberto (queda de rede,
        // kick) conta: se ele fechar na espera, foi a pessoa largando o jogo.
        // Cliente que nunca entrou e fecha depois é só mais um que quebrou.
        let watched_was_open = input.drop.kind != DropKind::Crashed && !input.never_joined;
        let error = match refused {
            Some(_) => Some(RECONNECT_ERROR_REFUSED.to_string()),
            None => input.error.clone(),
        };
        let not_before = self.refusal_slot(user_id);

        if let Some(entry) = self.entries.get_mut(&user_id) {
            let same_client = entry.watched_pid == input.pid;
            match entry.phase.clone() {
                // O cliente relançado caiu de novo: a tentativa não ficou.
                ReconnectPhase::Checking { in_game_since_ms, .. } if same_client => {
                    entry.drop = input.drop.clone();
                    entry.watched_was_open = watched_was_open && in_game_since_ms.is_some();
                    if let Some(reason) = final_stop {
                        entry.phase = ReconnectPhase::Stopped(reason);
                        return Some(ReconnectNotice::Stopped { user_id, reason });
                    }
                    let notice = Self::fail_attempt(
                        entry,
                        &self.delays_secs,
                        user_id,
                        error,
                        now_ms,
                        in_game_since_ms.is_none(),
                        input.pace,
                        not_before,
                    );
                    return Some(match refused {
                        Some(wait_ms) => ReconnectNotice::Refused { user_id, wait_ms },
                        None => notice,
                    });
                }
                // Já está reconectando esta queda: só um motivo final (que pode
                // chegar depois de outra linha) muda alguma coisa.
                phase if !phase.is_final() => {
                    if let Some(reason) = final_stop {
                        entry.drop = input.drop.clone();
                        entry.phase = ReconnectPhase::Stopped(reason);
                        return Some(ReconnectNotice::Stopped { user_id, reason });
                    }
                    return None;
                }
                // Estado final do mesmo cliente: nada muda até a pessoa agir.
                _ if same_client => return None,
                // Estado final de um cliente antigo: esta é uma queda nova.
                _ => {}
            }
        }

        if !input.enabled {
            self.forget(user_id);
            return None;
        }
        let stop = if final_stop.is_some() {
            final_stop
        } else if input.target.is_none() {
            Some(ReconnectStopReason::NoDestination)
        } else {
            None
        };
        // A conta nova entra no livro antes de pegar a vez no esfriamento. O
        // que sobrou de uma reconexão antiga não vale para esta.
        self.finished.remove(&user_id);
        self.entries.insert(
            user_id,
            ReconnectEntry {
                phase: ReconnectPhase::Waiting { at_ms: now_ms },
                attempt: 1,
                drop: input.drop,
                watched_pid: input.pid,
                watched_was_open,
                target: input.target,
                error,
                memory_wait_since_ms: None,
                memory_wait_cap_ms: 0,
                queue_wait_since_ms: None,
            },
        );
        let at_ms = Self::next_try_at(&self.delays_secs, 1, now_ms, input.pace, self.refusal_slot(user_id));
        if let Some(entry) = self.entries.get_mut(&user_id) {
            entry.phase = match stop {
                Some(reason) => ReconnectPhase::Stopped(reason),
                None => ReconnectPhase::Waiting { at_ms },
            };
        }
        Some(match (stop, refused) {
            (Some(reason), _) => ReconnectNotice::Stopped { user_id, reason },
            (None, Some(wait_ms)) => ReconnectNotice::Refused { user_id, wait_ms },
            (None, None) => ReconnectNotice::Scheduled {
                user_id,
                attempt: 1,
                in_ms: at_ms - now_ms,
            },
        })
    }

    /// Quando sai a tentativa `attempt`: a espera dela, mais o piso do ritmo e
    /// a vez da conta no esfriamento de uma recusa.
    fn next_try_at(delays: &[i64], attempt: u32, now_ms: i64, pace: AttemptPace, not_before_ms: i64) -> i64 {
        let wait = match pace {
            AttemptPace::Normal | AttemptPace::Refused => reconnect_backoff_ms_in(delays, attempt),
            AttemptPace::Later => reconnect_backoff_ms_in(delays, attempt).max(RECONNECT_RETRY_LATER_MS),
        };
        (now_ms + wait).max(not_before_ms)
    }

    /// A tentativa não ficou: agenda a próxima, sem teto (ideia 55).
    ///
    /// `never_joined`: o cliente relançado nunca chegou a entrar no jogo. Se a
    /// tentativa pedia um servidor, ele pode ter sido recusado (jogos que
    /// movem a conta para uma instância reservada: "you don't have permission"):
    /// a tentativa seguinte, e as depois dela, entram pelo jogo. Nunca se
    /// repete o mesmo servidor recusado. Servidor privado fica como está.
    #[allow(clippy::too_many_arguments)]
    fn fail_attempt(
        entry: &mut ReconnectEntry,
        delays: &[i64],
        user_id: i64,
        error: Option<String>,
        now_ms: i64,
        never_joined: bool,
        pace: AttemptPace,
        not_before_ms: i64,
    ) -> ReconnectNotice {
        if error.is_some() {
            entry.error = error;
        }
        if never_joined {
            if let Some(target) = entry.target.as_mut().filter(|t| !t.private && !t.job_id.is_empty()) {
                target.job_id.clear();
                target.by_game = Some(RejoinByGame::ServerRefused);
            }
        }
        entry.attempt = entry.attempt.saturating_add(1);
        let at_ms = Self::next_try_at(delays, entry.attempt, now_ms, pace, not_before_ms);
        entry.phase = ReconnectPhase::Waiting { at_ms };
        ReconnectNotice::Scheduled {
            user_id,
            attempt: entry.attempt,
            in_ms: at_ms - now_ms,
        }
    }

    /// Uma passada: confere cada conta e devolve as tentativas a disparar.
    pub fn tick(
        &mut self,
        now_ms: i64,
        observe: impl Fn(i64, Option<u32>) -> ReconnectObservation,
    ) -> (Vec<ReconnectAction>, Vec<ReconnectNotice>) {
        let mut actions = Vec::new();
        let mut notices = Vec::new();
        let mut remove = Vec::new();
        let mut queue_turn_not_before = self.queue_turn_not_before_ms;
        let mut ids: Vec<i64> = self.entries.keys().copied().collect();
        ids.sort_unstable();
        for user_id in ids {
            // A vez da conta no esfriamento de uma recusa (antes de emprestar a entrada).
            let slot = self.refusal_slot(user_id);
            let Some(entry) = self.entries.get_mut(&user_id) else {
                continue;
            };
            if entry.phase.is_final() {
                continue;
            }
            let obs = observe(user_id, entry.watched_pid);
            // Auto Rejoin assumiu, ou a pessoa desligou a opção.
            if obs.auto_rejoin || !obs.enabled {
                if entry.phase != ReconnectPhase::Launching {
                    remove.push(user_id);
                    notices.push(ReconnectNotice::Cancelled { user_id });
                }
                continue;
            }
            match entry.phase.clone() {
                ReconnectPhase::Waiting { at_ms }
                | ReconnectPhase::WaitingForInternet { at_ms }
                | ReconnectPhase::WaitingForMemory { at_ms }
                | ReconnectPhase::WaitingForLaunchQueue { at_ms } => {
                    // Esperando a internet, a memória ou a fila: também respeita o
                    // esfriamento de uma recusa ("Tentar agora" põe em `Waiting`).
                    // Quem espera a fila sai uma conta por vez.
                    let from_queue = matches!(entry.phase, ReconnectPhase::WaitingForLaunchQueue { .. });
                    let at_ms = match entry.phase {
                        ReconnectPhase::Waiting { .. } => at_ms,
                        ReconnectPhase::WaitingForLaunchQueue { .. } => at_ms.max(slot).max(queue_turn_not_before),
                        _ => at_ms.max(slot),
                    };
                    if obs.tracked_in_game {
                        // Voltou ao jogo sozinho (o Roblox reconectou), ou a
                        // pessoa abriu a conta de novo.
                        remove.push(user_id);
                        notices.push(ReconnectNotice::BackByItself { user_id });
                    } else if entry.watched_was_open && obs.watched_exited && !obs.watched_closed_by_app {
                        entry.phase = ReconnectPhase::Stopped(ReconnectStopReason::ClosedByUser);
                        notices.push(ReconnectNotice::Stopped {
                            user_id,
                            reason: ReconnectStopReason::ClosedByUser,
                        });
                    } else if obs.tracked_adopted {
                        entry.phase = ReconnectPhase::Stopped(ReconnectStopReason::OpenedOutsideApp);
                        notices.push(ReconnectNotice::Stopped {
                            user_id,
                            reason: ReconnectStopReason::OpenedOutsideApp,
                        });
                    } else if now_ms >= at_ms {
                        match entry.target.clone() {
                            Some(target) => {
                                if from_queue {
                                    queue_turn_not_before = now_ms + RECONNECT_QUEUE_STAGGER_MS;
                                }
                                entry.phase = ReconnectPhase::Launching;
                                actions.push(ReconnectAction::Attempt {
                                    user_id,
                                    attempt: entry.attempt,
                                    target,
                                    check_memory: !entry.memory_wait_since_ms.is_some_and(|since| {
                                        let cap = if entry.memory_wait_cap_ms > 0 {
                                            entry.memory_wait_cap_ms
                                        } else {
                                            RECONNECT_MEMORY_WAIT_MAX_MS
                                        };
                                        now_ms - since >= cap
                                    }),
                                });
                            }
                            None => {
                                entry.phase = ReconnectPhase::Stopped(ReconnectStopReason::NoDestination);
                                notices.push(ReconnectNotice::Stopped {
                                    user_id,
                                    reason: ReconnectStopReason::NoDestination,
                                });
                            }
                        }
                    }
                }
                ReconnectPhase::Launching => {}
                ReconnectPhase::Checking {
                    launched_at_ms,
                    in_game_since_ms,
                } => {
                    let since = match (in_game_since_ms, obs.watched_in_game) {
                        (Some(t), _) => Some(t),
                        (None, true) => Some(now_ms),
                        (None, false) => None,
                    };
                    entry.phase = ReconnectPhase::Checking {
                        launched_at_ms,
                        in_game_since_ms: since,
                    };
                    if let Some(drop) = obs.watched_drop.clone() {
                        // O relançado caiu e o aviso passou enquanto a
                        // tentativa rodava: vale como se tivesse chegado agora.
                        entry.drop = drop.clone();
                        if let Some(reason) = final_stop_of(&drop) {
                            entry.phase = ReconnectPhase::Stopped(reason);
                            notices.push(ReconnectNotice::Stopped { user_id, reason });
                        } else {
                            entry.watched_was_open = drop.kind != DropKind::Crashed && since.is_some();
                            notices.push(Self::fail_attempt(
                                entry,
                                &self.delays_secs,
                                user_id,
                                None,
                                now_ms,
                                since.is_none(),
                                AttemptPace::Normal,
                                slot,
                            ));
                        }
                    } else if since.is_some_and(|t| now_ms - t >= RECONNECT_STABLE_MS) {
                        remove.push(user_id);
                        notices.push(ReconnectNotice::Reconnected { user_id });
                    } else if obs.watched_exited {
                        // A queda (inclusive "fechou sozinho") já chegou por
                        // `on_drop`. Depois de entrar no jogo, terminar sem
                        // queda é a pessoa fechando; antes de entrar é o cliente
                        // quebrando ao carregar (falta de memória, sobretudo),
                        // e a tentativa só não deu certo. O botão Parar existe.
                        //
                        // Não há como saber se a janela foi fechada pela pessoa
                        // (WM_CLOSE) ou se o processo sumiu: o app só sabe dos
                        // clientes que ele mesmo fechou. Na dúvida, segue.
                        if obs.watched_closed_by_app || since.is_none() {
                            // O cliente acompanhado já não existe: na espera,
                            // "terminou e não foi o app" não pode virar "a
                            // pessoa fechou" (era isso que parava a reconexão
                            // do relançado morto carregando, relato de 14/11/2026).
                            entry.watched_was_open = false;
                            let error = if obs.watched_closed_by_app {
                                RECONNECT_ERROR_CLIENT_CLOSED
                            } else {
                                RECONNECT_ERROR_CLOSED_WHILE_LOADING
                            };
                            let notice = Self::fail_attempt(
                                entry,
                                &self.delays_secs,
                                user_id,
                                Some(error.to_string()),
                                now_ms,
                                since.is_none(),
                                AttemptPace::Normal,
                                slot,
                            );
                            notices.push(notice);
                        } else {
                            entry.phase = ReconnectPhase::Stopped(ReconnectStopReason::ClosedByUser);
                            notices.push(ReconnectNotice::Stopped {
                                user_id,
                                reason: ReconnectStopReason::ClosedByUser,
                            });
                        }
                    } else if since.is_none() && now_ms - launched_at_ms >= RECONNECT_JOIN_TIMEOUT_MS {
                        if obs.watched_log_found {
                            // Preso carregando: se morrer na espera, não foi a
                            // pessoa largando um jogo (ele nunca entrou).
                            entry.watched_was_open = false;
                            let notice = Self::fail_attempt(
                                entry,
                                &self.delays_secs,
                                user_id,
                                Some(RECONNECT_ERROR_NOT_IN_GAME.to_string()),
                                now_ms,
                                true,
                                AttemptPace::Normal,
                                slot,
                            );
                            notices.push(notice);
                        } else {
                            // Sem log não dá para ver o jogo: o cliente está
                            // aberto há 2 min, então conta como reconectado.
                            remove.push(user_id);
                            notices.push(ReconnectNotice::Reconnected { user_id });
                        }
                    }
                }
                ReconnectPhase::Stopped(_) => {}
            }
        }
        self.queue_turn_not_before_ms = queue_turn_not_before;
        for user_id in remove {
            self.forget(user_id);
        }
        (actions, notices)
    }

    /// O resultado de uma tentativa. Ignorado se a pessoa parou a reconexão
    /// enquanto ela rodava.
    pub fn attempt_finished(
        &mut self,
        user_id: i64,
        outcome: AttemptOutcome,
        now_ms: i64,
    ) -> Option<ReconnectNotice> {
        if self.entries.get(&user_id)?.phase != ReconnectPhase::Launching {
            return None;
        }
        // Recusa do Roblox: esfria todas antes de agendar a próxima desta.
        let refused = matches!(outcome, AttemptOutcome::Refused(_)).then(|| self.note_refusal(now_ms));
        let slot = self.refusal_slot(user_id);
        let entry = self.entries.get_mut(&user_id)?;
        if outcome != AttemptOutcome::Busy {
            entry.queue_wait_since_ms = None;
        }
        match outcome {
            AttemptOutcome::Launched { pid } => {
                entry.memory_wait_since_ms = None;
                entry.watched_pid = Some(pid);
                entry.watched_was_open = true;
                entry.phase = ReconnectPhase::Checking {
                    launched_at_ms: now_ms,
                    in_game_since_ms: None,
                };
                Some(ReconnectNotice::Relaunched {
                    user_id,
                    attempt: entry.attempt,
                })
            }
            AttemptOutcome::NoInternet => {
                entry.phase = ReconnectPhase::WaitingForInternet {
                    at_ms: now_ms + RECONNECT_OFFLINE_RETRY_MS,
                };
                Some(ReconnectNotice::Offline { user_id })
            }
            AttemptOutcome::LowMemory { critical } => {
                let cap = if critical {
                    RECONNECT_MEMORY_WAIT_MAX_MS
                } else {
                    RECONNECT_MEMORY_WAIT_TIGHT_MAX_MS
                };
                // Avisa ao começar e quando passa de apertada para crítica
                // (o teto cresce); nunca diminui o teto no meio da espera.
                let say = entry.memory_wait_since_ms.is_none() || cap > entry.memory_wait_cap_ms;
                entry.memory_wait_since_ms.get_or_insert(now_ms);
                entry.memory_wait_cap_ms = entry.memory_wait_cap_ms.max(cap);
                entry.phase = ReconnectPhase::WaitingForMemory {
                    at_ms: now_ms + RECONNECT_MEMORY_RETRY_MS,
                };
                say.then_some(ReconnectNotice::LowMemory { user_id, critical })
            }
            // Antes isto voltava a `Waiting` em silêncio: com um lote de 24
            // contas segurando a fila, a reconexão ficou ~15 min em "attempt 1
            // in 10 s" sem mais nada (relato de 05/12/2026). Agora a espera tem
            // nome na tela e uma linha no Console.
            AttemptOutcome::Busy => {
                let first = entry.queue_wait_since_ms.is_none();
                entry.queue_wait_since_ms.get_or_insert(now_ms);
                entry.phase = ReconnectPhase::WaitingForLaunchQueue {
                    at_ms: now_ms + RECONNECT_BUSY_RETRY_MS,
                };
                first.then_some(ReconnectNotice::WaitingForLaunchQueue { user_id })
            }
            AttemptOutcome::AlreadyInGame => {
                self.forget(user_id);
                Some(ReconnectNotice::BackByItself { user_id })
            }
            // O launch falhou antes de o cliente abrir: nada diz que o servidor foi recusado.
            AttemptOutcome::Failed(error) => Some(Self::fail_attempt(
                entry,
                &self.delays_secs,
                user_id,
                Some(error),
                now_ms,
                false,
                AttemptPace::Normal,
                slot,
            )),
            AttemptOutcome::Refused(error) => {
                Self::fail_attempt(entry,&self.delays_secs, user_id, Some(error), now_ms, false, AttemptPace::Refused, slot);
                refused.map(|wait_ms| ReconnectNotice::Refused { user_id, wait_ms })
            }
            AttemptOutcome::Stop(reason, error) => {
                entry.error = error;
                entry.phase = ReconnectPhase::Stopped(reason);
                Some(ReconnectNotice::Stopped { user_id, reason })
            }
        }
    }

    /// O monitor viu a conta voltar a um jogo depois da queda (o Roblox
    /// reconectou sozinho, ou a pessoa clicou em "Reconnect").
    pub fn on_recovered(&mut self, user_id: i64) -> Option<ReconnectNotice> {
        let entry = self.entries.get(&user_id)?;
        if matches!(
            entry.phase,
            ReconnectPhase::Waiting { .. }
                | ReconnectPhase::WaitingForInternet { .. }
                | ReconnectPhase::WaitingForMemory { .. }
                | ReconnectPhase::WaitingForLaunchQueue { .. }
        ) {
            self.forget(user_id);
            return Some(ReconnectNotice::BackByItself { user_id });
        }
        None
    }

    /// "Parar": esquece a reconexão desta conta (o cliente fica como está).
    pub fn stop(&mut self, user_id: i64) -> bool {
        match self.entries.get(&user_id) {
            // A tentativa em andamento termina; o resultado é ignorado.
            Some(_) => {
                self.forget(user_id);
                true
            }
            None => false,
        }
    }

    /// "Tentar agora" (e "Tentar de novo" depois de parar). Conta banida não
    /// tem tentativa: o launch nem passaria. A pessoa pediu: não espera nem o
    /// esfriamento de uma recusa.
    pub fn try_now(&mut self, user_id: i64, now_ms: i64) -> bool {
        let Some(entry) = self.entries.get_mut(&user_id) else {
            return false;
        };
        match entry.phase {
            ReconnectPhase::Waiting { .. } | ReconnectPhase::WaitingForInternet { .. } => {
                entry.phase = ReconnectPhase::Waiting { at_ms: now_ms };
                true
            }
            // A pessoa pediu: abre sem esperar a memória.
            ReconnectPhase::WaitingForMemory { .. } => {
                entry.memory_wait_since_ms = Some(now_ms - RECONNECT_MEMORY_WAIT_MAX_MS);
                entry.phase = ReconnectPhase::Waiting { at_ms: now_ms };
                true
            }
            ReconnectPhase::Stopped(_) => {
                if entry.phase == ReconnectPhase::Stopped(ReconnectStopReason::Banned) || entry.target.is_none() {
                    return false;
                }
                entry.attempt = 1;
                entry.error = None;
                entry.phase = ReconnectPhase::Waiting { at_ms: now_ms };
                true
            }
            // Outro launch está rodando: duas sequências não rodam juntas. A
            // tentativa sai sozinha assim que a fila soltar.
            ReconnectPhase::WaitingForLaunchQueue { .. } | ReconnectPhase::Launching | ReconnectPhase::Checking { .. } => {
                false
            }
        }
    }

    /// Alguma reconexão em andamento (para manter o PC acordado).
    pub fn is_active(&self) -> bool {
        self.entries.values().any(|e| !e.phase.is_final())
    }

    /// O que vai para o disco: cada reconexão ainda em andamento, com o destino.
    /// As que pararam (só aparecem na tela) ficam de fora.
    pub fn saved_entries(&self) -> Vec<SavedReconnect> {
        let mut saved: Vec<SavedReconnect> = self
            .entries
            .iter()
            .filter(|(_, e)| !e.phase.is_final())
            .filter_map(|(user_id, e)| {
                let next_attempt_at_ms = match e.phase {
                    ReconnectPhase::Waiting { at_ms }
                    | ReconnectPhase::WaitingForInternet { at_ms }
                    | ReconnectPhase::WaitingForMemory { at_ms }
                    | ReconnectPhase::WaitingForLaunchQueue { at_ms } => Some(at_ms),
                    _ => None,
                };
                Some(SavedReconnect {
                    user_id: *user_id,
                    attempt: e.attempt,
                    next_attempt_at_ms,
                    pid: e.watched_pid,
                    target: e.target.clone()?,
                    error: e.error.clone(),
                    drop: e.drop.clone(),
                })
            })
            .collect();
        saved.sort_by_key(|s| s.user_id);
        saved
    }

    /// Ao reabrir o app: as reconexões que estavam em andamento continuam, na
    /// tentativa em que estavam, nunca antes de `RECONNECT_RESUME_MIN_WAIT_MS`.
    /// Arquivo velho demais (`RECONNECT_RESUME_MAX_AGE_MS`) ou de outra versão
    /// é ignorado. Devolve as contas retomadas.
    pub fn restore(&mut self, saved: &SavedReconnects, now_ms: i64) -> Vec<i64> {
        if saved.version != RECONNECT_STATE_VERSION || now_ms - saved.saved_at_ms > RECONNECT_RESUME_MAX_AGE_MS {
            return Vec::new();
        }
        let mut restored = Vec::new();
        for s in &saved.entries {
            if self.entries.contains_key(&s.user_id) {
                continue;
            }
            let at_ms = s
                .next_attempt_at_ms
                .unwrap_or(now_ms)
                .max(now_ms + RECONNECT_RESUME_MIN_WAIT_MS);
            self.entries.insert(
                s.user_id,
                ReconnectEntry {
                    phase: ReconnectPhase::Waiting { at_ms },
                    attempt: s.attempt.max(1),
                    drop: s.drop.clone(),
                    watched_pid: s.pid,
                    // Ninguém sabe o que aconteceu com ele enquanto o app esteve fechado.
                    watched_was_open: false,
                    target: Some(s.target.clone()),
                    error: s.error.clone(),
                    memory_wait_since_ms: None,
                    memory_wait_cap_ms: 0,
                    queue_wait_since_ms: None,
                },
            );
            restored.push(s.user_id);
        }
        restored
    }

    pub fn views(&self) -> Vec<ReconnectEntryView> {
        let mut views: Vec<ReconnectEntryView> = self
            .entries
            .iter()
            .map(|(user_id, e)| {
                let (phase, next, reason) = match &e.phase {
                    ReconnectPhase::Waiting { at_ms } => ("waiting", Some(*at_ms), None),
                    ReconnectPhase::WaitingForInternet { at_ms } => ("waitingForInternet", Some(*at_ms), None),
                    ReconnectPhase::WaitingForMemory { at_ms } => ("waitingForMemory", Some(*at_ms), None),
                    ReconnectPhase::WaitingForLaunchQueue { at_ms } => ("waitingForLaunchQueue", Some(*at_ms), None),
                    ReconnectPhase::Launching => ("launching", None, None),
                    ReconnectPhase::Checking { .. } => ("checking", None, None),
                    ReconnectPhase::Stopped(reason) => ("stopped", None, Some(*reason)),
                };
                ReconnectEntryView {
                    user_id: *user_id,
                    phase,
                    attempt: e.attempt,
                    next_attempt_at_ms: next,

                    reason,
                    error: e.error.clone(),
                    drop: e.drop.clone(),
                }
            })
            .collect();
        views.sort_by_key(|v| v.user_id);
        views
    }
}

/// O erro do launch, nos termos da reconexão: ban e sessão expirada param de
/// vez; o resto é uma tentativa que falhou.
pub fn attempt_outcome_for_launch_error(error: &str) -> AttemptOutcome {
    if error == LAUNCH_ALREADY_ACTIVE {
        return AttemptOutcome::Busy;
    }
    // "Skipped: …" é a frase do launch pulado por moderação (moderation.rs).
    if is_moderated_error(error) || error.starts_with("Skipped:") {
        return AttemptOutcome::Stop(ReconnectStopReason::Banned, Some(error.to_string()));
    }
    if is_auth_session_error(error) || error == session_relogin_error() {
        return AttemptOutcome::Stop(ReconnectStopReason::SessionExpired, Some(error.to_string()));
    }
    // 403/429: o Roblox está segurando as entradas. Tentar de novo logo em
    // seguida é o que vira captcha (ideia 59): esfria.
    if is_refusal_error(error) {
        return AttemptOutcome::Refused(error.to_string());
    }
    AttemptOutcome::Failed(error.to_string())
}

/// A conta tem a reconexão ligada? O campo da conta (`AutoReconnect`) manda;
/// sem ele, vale o padrão `General.AutoReconnect`.
pub fn reconnect_enabled(account_field: Option<&str>, global_default: bool) -> bool {
    match account_field.map(str::trim) {
        Some("true") => true,
        Some("false") => false,
        _ => global_default,
    }
}

/// `reconnect_enabled` de agora. Até 05/12/2026 pedia o PRO valendo; hoje vale
/// a escolha gravada, nas duas builds e sem licença.
pub fn reconnect_enabled_now(account_field: Option<&str>, global_default: bool) -> bool {
    reconnect_enabled(account_field, global_default)
}

/// Linha do Console (traduzível, como as do monitor de quedas).
fn reconnect_console_line(notice: &ReconnectNotice) -> (&'static str, LogMsg) {
    match notice {
        ReconnectNotice::Scheduled { attempt, in_ms, .. } if *in_ms < 120_000 => (
            "info",
            log_msg!(
                "Automatic reconnection: attempt {{attempt}} in {{seconds}} s",
                attempt = *attempt,
                seconds = in_ms / 1_000
            ),
        ),
        ReconnectNotice::Scheduled { attempt, in_ms, .. } => (
            "info",
            log_msg!(
                "Automatic reconnection: attempt {{attempt}} in {{minutes}} min",
                attempt = *attempt,
                minutes = (in_ms + 59_999) / 60_000
            ),
        ),
        ReconnectNotice::Refused { wait_ms, .. } => (
            "warn",
            log_msg!(
                "Roblox refused a join: reconnections wait {{minutes}} min before trying again",
                minutes = (wait_ms + 59_999) / 60_000
            ),
        ),

        ReconnectNotice::Offline { .. } => (
            "warn",
            log_msg!("No internet: the reconnection waits for it to come back"),
        ),
        ReconnectNotice::LowMemory { critical: true, .. } => (
            "warn",
            log_msg!("Windows is almost out of memory: the reconnection waits up to 5 minutes for some to free up"),
        ),
        ReconnectNotice::LowMemory { critical: false, .. } => (
            "warn",
            log_msg!("Windows is low on memory: the reconnection waits up to 1 minute for some to free up"),
        ),
        ReconnectNotice::WaitingForLaunchQueue { .. } => (
            "info",
            log_msg!("Another launch is using the launch queue: the reconnection starts as soon as it finishes"),
        ),
        ReconnectNotice::Relaunched { attempt, .. } => (
            "info",
            log_msg!(
                "Reconnecting (attempt {{attempt}}): checking that it stays in the game",
                attempt = *attempt
            ),
        ),
        ReconnectNotice::Reconnected { .. } => ("success", log_msg!("Reconnected: it stayed in the game")),
        ReconnectNotice::BackByItself { .. } => (
            "info",
            log_msg!("Back in the game on its own: reconnection not needed"),
        ),
        ReconnectNotice::GaveUp { attempts, .. } => (
            "error",
            log_msg!("Reconnection gave up after {{attempts}} attempts", attempts = *attempts),
        ),
        ReconnectNotice::Stopped { reason, .. } => (
            "warn",
            match reason {
                ReconnectStopReason::JoinedElsewhere => {
                    log_msg!("No reconnection: the account joined somewhere else")
                }
                ReconnectStopReason::ClosedByUser => log_msg!("No reconnection: the client was closed"),
                ReconnectStopReason::Banned => log_msg!("No reconnection: the account is banned"),
                ReconnectStopReason::Locked => {
                    log_msg!("No reconnection: Roblox wants you to confirm you're human on this account")
                }
                ReconnectStopReason::SessionExpired => {
                    log_msg!("No reconnection: the session expired, sign in to the account again")
                }
                ReconnectStopReason::NoDestination => {
                    log_msg!("No reconnection: it is not known where to go back to")
                }
                ReconnectStopReason::OpenedOutsideApp => {
                    log_msg!("No reconnection: the account is open outside the app")
                }
                ReconnectStopReason::NoAccess => {
                    log_msg!("No reconnection: Roblox won't let this account back in")
                }
            },
        ),
        ReconnectNotice::Cancelled { .. } => ("info", log_msg!("Reconnection cancelled")),
    }
}

/// Por que a tentativa entra pelo jogo e não pelo servidor (uma linha por
/// tentativa em que isso vale).
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn rejoin_by_game_line(reason: RejoinByGame) -> LogMsg {
    match reason {
        RejoinByGame::Teleported => log_msg!(
            "The game moved this account to another place or server after joining, and rejoining that exact server is usually refused, so it rejoins the game instead"
        ),
        RejoinByGame::SettingOff => log_msg!(
            "Rejoining the game instead of the exact server, because the Reconnect to the same server setting is off"
        ),
        RejoinByGame::ServerRefused => log_msg!(
            "The last attempt did not get into that server (it may have been refused), so this one rejoins the game instead"
        ),
    }
}

fn reconnect_notice_user(notice: &ReconnectNotice) -> i64 {
    match notice {
        ReconnectNotice::Scheduled { user_id, .. }
        | ReconnectNotice::Offline { user_id }
        | ReconnectNotice::LowMemory { user_id, .. }
        | ReconnectNotice::WaitingForLaunchQueue { user_id }
        | ReconnectNotice::Relaunched { user_id, .. }
        | ReconnectNotice::Reconnected { user_id }
        | ReconnectNotice::BackByItself { user_id }
        | ReconnectNotice::GaveUp { user_id, .. }
        | ReconnectNotice::Refused { user_id, .. }
        | ReconnectNotice::Stopped { user_id, .. }
        | ReconnectNotice::Cancelled { user_id } => *user_id,
    }
}

/// Onde o app mandou cada conta no último launch (só em memória).
static LAUNCHED_TARGETS: std::sync::LazyLock<std::sync::Mutex<HashMap<i64, LaunchedTarget>>> =
    std::sync::LazyLock::new(|| std::sync::Mutex::new(HashMap::new()));

/// launch.rs chama isto quando o cliente da conta subiu.
pub(crate) fn remember_launch_target(user_id: i64, target: LaunchedTarget) {
    if let Ok(mut targets) = LAUNCHED_TARGETS.lock() {
        targets.insert(user_id, target);
    }
}

fn launched_target_of(user_id: i64) -> Option<LaunchedTarget> {
    LAUNCHED_TARGETS.lock().ok()?.get(&user_id).cloned()
}

/// Há internet até o Roblox? Qualquer resposta HTTP conta (até um 404): só
/// erro de rede é "sem internet".
/// Tetos da sonda de internet (o gêmeo da reserva de TLS usa os mesmos).
const PROBE_CONNECT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);
const PROBE_TOTAL_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(15);

async fn reachable_at(client: &reqwest::Client, url: &str) -> bool {
    api::http_client::send_with_twin(client.head(url), || {
        api::http_client::shared_twin_with(PROBE_CONNECT_TIMEOUT, PROBE_TOTAL_TIMEOUT)
    })
    .await
    .is_ok()
}

/// "Sem internet" só quando **todas** as sondas falharam e nenhum cliente do
/// app está jogando. Antes era uma sonda só, de 8 s: com 18 clientes abertos e
/// o PC sem memória ela estourou o tempo e a reconexão ficou esperando a
/// internet voltar com todo mundo jogando (relato de 05/12/2026). Sem sonda
/// nenhuma (não deu nem para montar o cliente HTTP), nunca segura.
pub(crate) fn internet_seems_up(probes: &[bool], clients_in_game: usize) -> bool {
    probes.is_empty() || probes.iter().any(|ok| *ok) || clients_in_game > 0
}

/// Clientes do app que o log diz estarem num jogo agora (e respondendo).
fn clients_in_game_now() -> usize {
    CLIENT_HEALTH_VIEWS
        .lock()
        .map(|views| {
            views
                .values()
                .filter(|v| v.in_game && !v.not_responding && !v.exited)
                .count()
        })
        .unwrap_or(0)
}

/// Há internet até o Roblox? Duas sondas em paralelo (dois hosts) com prazo
/// folgado; se as duas falharem, mais uma depois de um respiro. Veredito em
/// `internet_seems_up`.
async fn roblox_reachable() -> bool {
    let Ok(client) = api::http_client::builder_with(PROBE_CONNECT_TIMEOUT, PROBE_TOTAL_TIMEOUT)
    .build() else {
        return true;
    };
    let www = format!("{}/", api::endpoints::host("www"));
    let apis = format!("{}/", api::endpoints::host("apis"));
    let (a, b) = tokio::join!(reachable_at(&client, &www), reachable_at(&client, &apis));
    let mut probes = vec![a, b];
    if !internet_seems_up(&probes, 0) {
        tokio::time::sleep(Duration::from_secs(3)).await;
        probes.push(reachable_at(&client, &www).await);
    }
    internet_seems_up(&probes, clients_in_game_now())
}

static RECONNECT_BOOK: std::sync::LazyLock<std::sync::Mutex<ReconnectBook>> =
    std::sync::LazyLock::new(|| std::sync::Mutex::new(ReconnectBook::new()));

fn with_reconnect_book<R>(f: impl FnOnce(&mut ReconnectBook) -> R) -> R {
    let mut book = lock_or_recover(&RECONNECT_BOOK);
    f(&mut book)
}

/// Alguma reconexão em andamento (keep_awake.rs).
pub(crate) fn reconnect_is_active() -> bool {
    with_reconnect_book(|book| book.is_active())
}

/// Último retrato enviado à tela (para só emitir quando muda).
static RECONNECT_LAST_VIEWS: std::sync::LazyLock<std::sync::Mutex<Vec<ReconnectEntryView>>> =
    std::sync::LazyLock::new(|| std::sync::Mutex::new(Vec::new()));

// ── Reconexões pendentes em disco (14/11/2026) ───────────────────────────────
//
// Antes, fechar ou reabrir o MultiAlt (inclusive um crash dele) esquecia as
// reconexões em andamento: a conta que caiu ficava de fora. Agora cada mudança
// grava `RAMReconnect.json` na pasta de dados (temporário + troca, como os
// outros arquivos) e, ao abrir, depois de `RECONNECT_RESUME_DELAY_MS` (para a
// varredura de clientes de fora reconhecer os que ficaram abertos e o monitor
// ler os logs), elas continuam se a opção da conta estiver ligada. Dado PRO:
// sem o PRO valendo nada é lido nem regravado (a build grátis nunca apaga).

/// Nome do arquivo das reconexões pendentes, na pasta de dados.
pub const RECONNECT_STATE_FILE_NAME: &str = "RAMReconnect.json";
pub const RECONNECT_STATE_VERSION: u32 = 1;
/// Espera depois de abrir o app antes de retomar.
pub const RECONNECT_RESUME_DELAY_MS: i64 = 30_000;
/// Arquivo mais velho que isto não é retomado (a pessoa ficou um dia fora).
pub const RECONNECT_RESUME_MAX_AGE_MS: i64 = 24 * 3_600_000;
/// Uma reconexão retomada nunca sai antes disto.
pub const RECONNECT_RESUME_MIN_WAIT_MS: i64 = 10_000;

/// Uma reconexão em andamento, como fica no disco.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedReconnect {
    pub user_id: i64,
    pub attempt: u32,
    #[serde(default)]
    pub next_attempt_at_ms: Option<i64>,
    /// O cliente que o app abriu e caiu: se ele ainda estiver aberto ao reabrir
    /// (reconhecido como "aberto fora do app"), volta a ser do app.
    #[serde(default)]
    pub pid: Option<u32>,
    pub target: ReconnectTarget,
    #[serde(default)]
    pub error: Option<String>,
    pub drop: ClientDrop,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedReconnects {
    pub version: u32,
    pub saved_at_ms: i64,
    #[serde(default)]
    pub entries: Vec<SavedReconnect>,
}

/// Grava as reconexões pendentes (nenhuma: apaga o arquivo). Temporário e
/// troca, para um crash não deixar o arquivo pela metade.
pub fn write_saved_reconnects(path: &std::path::Path, saved: &SavedReconnects) -> std::io::Result<()> {
    if saved.entries.is_empty() {
        return match std::fs::remove_file(path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        };
    }
    let text = serde_json::to_string_pretty(saved).map_err(std::io::Error::other)?;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, text)?;
    data::versions::atomic_replace_io(&tmp, path)
}

/// Lê o arquivo; ilegível ou ausente é "nada a retomar".
pub fn read_saved_reconnects(path: &std::path::Path) -> Option<SavedReconnects> {
    serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()
}

/// Os clientes que o app abriu, caíram e continuam abertos depois de reabrir
/// o app: a varredura os reconheceu como "abertos fora do app", mas são do app
/// (o mesmo PID que ele gravou para a mesma conta). Só esses voltam a ser dele.
pub fn clients_to_reclaim(saved: &SavedReconnects, tracked: &[(i64, u32, bool)]) -> Vec<(i64, u32)> {
    saved
        .entries
        .iter()
        .filter_map(|s| {
            let pid = s.pid?;
            tracked
                .iter()
                .any(|(uid, p, adopted)| *uid == s.user_id && *p == pid && *adopted)
                .then_some((s.user_id, pid))
        })
        .collect()
}

#[derive(Debug, Default)]
struct ReconnectPersistence {
    /// A primeira passada depois de abrir o app.
    first_tick_ms: Option<i64>,
    /// O arquivo já foi lido: daí em diante cada mudança é gravada.
    restored: bool,
    /// O que foi gravado por último (só grava quando muda).
    last_written: Option<String>,
}

static RECONNECT_PERSISTENCE: std::sync::LazyLock<std::sync::Mutex<ReconnectPersistence>> =
    std::sync::LazyLock::new(|| std::sync::Mutex::new(ReconnectPersistence::default()));

fn reconnect_state_path() -> std::path::PathBuf {
    data::settings::get_runtime_data_dir().join(RECONNECT_STATE_FILE_NAME)
}

/// Já pode retomar? Depois da espera.
fn resume_ready(first_tick_ms: i64, now_ms: i64) -> bool {
    now_ms - first_tick_ms >= RECONNECT_RESUME_DELAY_MS
}

/// Grava as reconexões em andamento, se mudaram (só depois de ter lido o arquivo).
fn persist_reconnects() {
    let mut state = lock_or_recover(&RECONNECT_PERSISTENCE);
    if !state.restored {
        return;
    }
    let entries = with_reconnect_book(|book| book.saved_entries());
    let key = serde_json::to_string(&entries).unwrap_or_default();
    if state.last_written.as_deref() == Some(key.as_str()) {
        return;
    }
    let saved = SavedReconnects {
        version: RECONNECT_STATE_VERSION,
        saved_at_ms: chrono::Utc::now().timestamp_millis(),
        entries,
    };
    if write_saved_reconnects(&reconnect_state_path(), &saved).is_ok() {
        state.last_written = Some(key);
    }
}

/// Uma vez, logo depois de abrir o app: devolve à reconexão as contas que
/// estavam reconectando quando ele fechou.
#[cfg(target_os = "windows")]
fn resume_saved_reconnects(app: &tauri::AppHandle, now_ms: i64) {
    let restored = {
        let mut state = lock_or_recover(&RECONNECT_PERSISTENCE);
        if state.restored {
            return;
        }
        let first = *state.first_tick_ms.get_or_insert(now_ms);
        if !resume_ready(first, now_ms) {
            return;
        }
        state.restored = true;
        let Some(saved) = read_saved_reconnects(&reconnect_state_path()) else {
            return;
        };
        let tracker = platform::windows::tracker();
        let tracked: Vec<(i64, u32, bool)> = tracker.get_all().iter().map(|p| (p.user_id, p.pid, p.adopted)).collect();
        for (user_id, pid) in clients_to_reclaim(&saved, &tracked) {
            if let Some(process) = tracker.get_all().into_iter().find(|p| p.user_id == user_id && p.pid == pid) {
                tracker.track_with_version(user_id, pid, process.browser_tracker_id, process.version_id);
            }
        }
        with_reconnect_book(|book| book.restore(&saved, now_ms))
    };
    for user_id in &restored {
        emit_launch_log(
            app,
            *user_id,
            "info",
            "reconnect",
            "MultiAlt was reopened: the automatic reconnection picks up where it was",
        );
    }
    publish_reconnect(app, &[]);
}

fn publish_reconnect(app: &tauri::AppHandle, notices: &[ReconnectNotice]) {
    // Aviso no Discord: reconectou / desistiu (desligado por padrão; só fila).
    webhook_after_reconnect(app, notices);
    // Relatório de quedas do histórico: como cada reconexão terminou, com a
    // tentativa e o último erro (Report a problem).
    let facts: HashMap<i64, ReconnectFacts> = with_reconnect_book(|book| {
        notices
            .iter()
            .map(reconnect_notice_user)
            .map(|user_id| (user_id, book.take_facts(user_id)))
            .collect()
    });
    record_reconnect_history(app, notices, &facts);
    for notice in notices {
        // A conta relançada toca a gravação dela quando ficar o tempo
        // configurado no jogo (commands/recordings.rs).
        if let ReconnectNotice::Relaunched { user_id, .. } = notice {
            arm_recording_after_reconnect(*user_id, chrono::Utc::now().timestamp_millis());
        }
        let (level, line) = reconnect_console_line(notice);
        emit_launch_log(app, reconnect_notice_user(notice), level, "reconnect", line);
    }
    let views = with_reconnect_book(|book| book.views());
    let changed = match RECONNECT_LAST_VIEWS.lock() {
        Ok(mut last) => {
            let changed = *last != views;
            if changed {
                *last = views.clone();
            }
            changed
        }
        Err(_) => true,
    };
    let reconnected: Vec<i64> = notices
        .iter()
        .filter_map(|n| match n {
            ReconnectNotice::Reconnected { user_id } => Some(*user_id),
            _ => None,
        })
        .collect();
    if changed || !reconnected.is_empty() {
        let _ = app.emit(
            "auto-reconnect",
            serde_json::json!({ "entries": views, "reconnected": reconnected }),
        );
    }
    // A reabertura do app continua de onde parou.
    persist_reconnects();
}

#[tauri::command]
fn get_auto_reconnect_status() -> serde_json::Value {
    serde_json::json!({ "entries": with_reconnect_book(|book| book.views()) })
}

/// "Parar": a conta sai da reconexão; nenhum cliente é fechado.
#[tauri::command]
fn stop_auto_reconnect(app: tauri::AppHandle, user_id: i64) -> bool {
    let stopped = with_reconnect_book(|book| book.stop(user_id));
    if stopped {
        emit_launch_log(&app, user_id, "info", "reconnect", "Reconnection stopped by the user");
        let facts = with_reconnect_book(|book| book.take_facts(user_id));
        record_reconnect_stopped_by_user(&app, user_id, facts);
        publish_reconnect(&app, &[]);
    }
    stopped
}

/// "Tentar agora" / "Tentar de novo": a próxima passada (até 2 s) tenta.
#[tauri::command]
fn retry_auto_reconnect(app: tauri::AppHandle, user_id: i64) -> bool {
    let now_ms = chrono::Utc::now().timestamp_millis();
    let ok = with_reconnect_book(|book| book.try_now(user_id, now_ms));
    if ok {
        publish_reconnect(&app, &[]);
    }
    ok
}

/// A conta é gerenciada pelo Auto Rejoin agora?
#[cfg(target_os = "windows")]
fn managed_by_auto_rejoin(status: &BottingStatusPayload, user_id: i64) -> bool {
    status.active && status.user_ids.contains(&user_id)
}

/// O que decide a opção de cada conta, lido uma vez por passada.
#[cfg(target_os = "windows")]
struct ReconnectSettings {
    global_default: bool,
    /// `General.ReconnectSameServer`: volta ao mesmo servidor (padrão) ou ao jogo.
    same_server: bool,
    /// `General.ReconnectDelays`: a lista de esperas da pessoa (vazia = a padrão).
    delays_secs: Vec<i64>,
    /// `General.ReconnectPresenceCheck`: a presença do Roblox como rede de segurança.
    presence_check: bool,
    /// `AutoReconnect` de cada conta, quando a conta tem o campo.
    fields: HashMap<i64, String>,
}

#[cfg(target_os = "windows")]
impl ReconnectSettings {
    fn load(app: &tauri::AppHandle) -> Self {
        let global_default = app.state::<SettingsStore>().get_bool("General", "AutoReconnect");
        // Só o texto "false" desliga: chave ausente ou ilegível fica no padrão.
        let same_server = app
            .state::<SettingsStore>()
            .get("General", "ReconnectSameServer")
            .ok()
            .flatten()
            .map_or(true, |v| v != "false");
        let delays_secs = app
            .state::<SettingsStore>()
            .get("General", "ReconnectDelays")
            .ok()
            .flatten()
            .map(|v| parse_reconnect_delays(&v))
            .unwrap_or_default();
        // Só o texto "false" desliga.
        let presence_check = app
            .state::<SettingsStore>()
            .get("General", "ReconnectPresenceCheck")
            .ok()
            .flatten()
            .map_or(true, |v| v != "false");
        let accounts = app.state::<AccountStore>().get_all().unwrap_or_default();
        // Com os padrões do grupo da conta por baixo (group_defaults.rs).
        let group_defaults = data::accounts::GroupDefaults::load(&app.state::<SettingsStore>());
        let mut fields = HashMap::new();
        for account in accounts {
            if let Some(value) = group_defaults.resolve(&account).get("AutoReconnect") {
                fields.insert(account.user_id, value.clone());
            }
        }
        Self {
            global_default,
            same_server,
            delays_secs,
            presence_check,
            fields,
        }
    }

    fn enabled(&self, user_id: i64) -> bool {
        reconnect_enabled_now(self.fields.get(&user_id).map(String::as_str), self.global_default)
    }

    /// Alguma conta com a opção ligada tem um cliente do app aberto: a
    /// reconexão está de guarda (para manter o PC acordado).
    fn guarding(&self, tracked: &[platform::windows::TrackedProcess]) -> bool {
        tracked.iter().any(|p| !p.adopted && self.enabled(p.user_id))
    }
}

/// A reconexão está de guarda ou em andamento? (keep_awake.rs)
#[cfg(target_os = "windows")]
static RECONNECT_GUARDING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[cfg(target_os = "windows")]
pub(crate) fn reconnect_is_guarding() -> bool {
    RECONNECT_GUARDING.load(std::sync::atomic::Ordering::Relaxed) || reconnect_is_active()
}

/// Uma passada da reconexão, logo depois da do monitor de quedas: as quedas e
/// as voltas que ele avisou, e a conferência de cada conta.
#[cfg(target_os = "windows")]
pub(crate) fn reconnect_after_health_tick(app: &tauri::AppHandle, notices: &[HealthNotice]) {
    // Antes das saídas cedo abaixo: a gravação espera a conta ficar no jogo
    // mesmo depois de a reconexão já ter dado a conta por reconectada.
    recording_after_join_tick(app);
    let now_ms = chrono::Utc::now().timestamp_millis();
    // Antes de ler o tracker: retomar pode devolver ao app o cliente que caiu.
    resume_saved_reconnects(app, now_ms);
    let tracked = platform::windows::tracker().get_all();

    let views: HashMap<i64, ClientHealthView> = CLIENT_HEALTH_VIEWS
        .lock()
        .map(|v| v.clone())
        .unwrap_or_default();
    // O que o monitor não chama de queda, mas deixa a conta fora do jogo.
    let mut troubles = watch_client_troubles(&tracked, &views, now_ms);
    let has_work = with_reconnect_book(|book| !book.entries.is_empty())
        || notices.iter().any(|n| matches!(n, HealthNotice::Dropped { .. }))
        || !troubles.is_empty();
    let any_ours = tracked.iter().any(|p| !p.adopted);
    if !has_work && !any_ours {
        RECONNECT_GUARDING.store(false, std::sync::atomic::Ordering::Relaxed);
        return;
    }
    let settings = ReconnectSettings::load(app);
    RECONNECT_GUARDING.store(settings.guarding(&tracked), std::sync::atomic::Ordering::Relaxed);
    // Reserva rara: só o cliente cujo log não pôde ser lido, sem cookie. O
    // monitor de quedas não tem o log dele, então a queda entra como problema.
    let presence_out = watch_presence(app, &tracked, &views, &settings, now_ms);
    let has_work = has_work || !presence_out.is_empty();
    troubles.extend(presence_out.into_iter().map(|(uid, pid)| (uid, pid, ClientTrouble::PresenceOut)));
    if !has_work {
        return;
    }
    with_reconnect_book(|book| book.set_delays(settings.delays_secs.clone()));
    let botting = current_botting_status();
    let join_signals = client_join_signals();
    let mut out = Vec::new();
    // Quedas que nem entram na reconexão, e por quê (Report a problem).
    let mut not_attempted: Vec<(i64, NotAttempted)> = Vec::new();

    for (user_id, pid, trouble) in troubles {
        let view = views.get(&user_id).filter(|v| v.pid == pid);
        let (drop, pace, error, line) = trouble_drop(trouble, now_ms);
        let target = reconnect_target(
            launched_target_of(user_id).as_ref(),
            view.and_then(|v| v.destination.as_ref()),
            drop.kind,
            settings.same_server,
        )
        // Sem um jogo para onde voltar não há o que retomar (cliente aberto na home).
        .filter(|t| t.place_id > 0);
        let Some(target) = target else {
            // A recusa conta mesmo sem reconexão: as outras esfriam (ideia 59).
            if pace == AttemptPace::Refused {
                with_reconnect_book(|book| book.note_refusal(now_ms));
            }
            continue;
        };
        let input = ReconnectDrop {
            user_id,
            pid: Some(pid),
            adopted: false,
            drop,
            enabled: settings.enabled(user_id),
            auto_rejoin: managed_by_auto_rejoin(&botting, user_id),
            target: Some(target),
            pace,
            error: (!error.is_empty()).then(|| error.to_string()),
            // Entrada que falhou e quebrou carregando: nunca entrou. O travado
            // é `crashed` (já não conta como aberto); o da presença o Roblox já
            // mostrou em jogo.
            never_joined: matches!(trouble, ClientTrouble::JoinFailed { .. } | ClientTrouble::ClosedWhileLoading),
        };
        let (notice, _) = with_reconnect_book(|book| book.on_drop_decided(input, now_ms));
        if let Some(n) = notice {
            emit_launch_log(app, user_id, "warn", "reconnect", line);
            out.push(n);
        }
    }


    for notice in notices {
        match notice {
            HealthNotice::Dropped {
                user_id,
                drop,
                adopted,
            } => {
                let view = views.get(user_id);
                let target = reconnect_target(
                    launched_target_of(*user_id).as_ref(),
                    view.and_then(|v| v.destination.as_ref()),
                    drop.kind,
                    settings.same_server,
                );
                let input = ReconnectDrop {
                    user_id: *user_id,
                    pid: view.map(|v| v.pid),
                    adopted: *adopted,
                    drop: drop.clone(),
                    enabled: settings.enabled(*user_id),
                    auto_rejoin: managed_by_auto_rejoin(&botting, *user_id),
                    target,
                    pace: AttemptPace::Normal,
                    error: None,
                    // Sem o sinal do log, vale "nunca entrou": na dúvida, a
                    // reconexão segue (a pessoa tem o botão Parar).
                    never_joined: !join_signals
                        .get(user_id)
                        .filter(|s| view.is_some_and(|v| v.pid == s.pid))
                        .is_some_and(|s| s.joined),
                };
                let (notice, skipped) = with_reconnect_book(|book| book.on_drop_decided(input, now_ms));
                if let Some(n) = notice {
                    out.push(n);
                }
                if let Some(why) = skipped {
                    not_attempted.push((*user_id, why));
                }
            }
            HealthNotice::Recovered { user_id } => {
                if let Some(n) = with_reconnect_book(|book| book.on_recovered(*user_id)) {
                    out.push(n);
                }
            }
            HealthNotice::NotResponding { .. }
            | HealthNotice::WrongAccount { .. }
            | HealthNotice::ForeignLog { .. }
            | HealthNotice::Challenge { .. } => {}
        }
    }

    let (actions, tick_notices) = with_reconnect_book(|book| {
        book.tick(now_ms, |user_id, watched| {
            let tracked_now = tracked.iter().find(|p| p.user_id == user_id);
            let view = views.get(&user_id);
            let tracked_view = tracked_now.and_then(|p| view.filter(|v| v.pid == p.pid));
            let watched_view = watched.and_then(|pid| view.filter(|v| v.pid == pid));
            let watched_exited = match (watched, watched_view) {
                (None, _) => false,
                (Some(_), Some(v)) => v.exited,
                // Sem retrato: só ainda não visto se for o cliente que o
                // tracker tem agora (acabou de abrir); senão ele já se foi.
                (Some(pid), None) => tracked_now.map(|p| p.pid) != Some(pid),
            };
            ReconnectObservation {
                enabled: settings.enabled(user_id),
                auto_rejoin: managed_by_auto_rejoin(&botting, user_id),
                tracked_pid: tracked_now.map(|p| p.pid),
                tracked_adopted: tracked_now.is_some_and(|p| p.adopted),
                // Janela travada não está jogando, mesmo com o log dizendo que entrou.
                tracked_in_game: tracked_view.is_some_and(|v| v.in_game && !v.not_responding),
                watched_exited,
                watched_closed_by_app: watched.is_some_and(platform::windows::was_terminated_by_app),
                watched_in_game: watched_view.is_some_and(|v| v.in_game && !v.not_responding),
                watched_log_found: watched_view.is_some_and(|v| v.log_found),
                watched_drop: watched_view.and_then(|v| v.drop.clone()),
            }
        })
    });
    out.extend(tick_notices);
    record_not_attempted_history(app, &not_attempted);
    publish_reconnect(app, &out);

    for action in actions {
        let ReconnectAction::Attempt {
            user_id,
            attempt,
            target,
            check_memory,
        } = action;
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            let outcome = run_reconnect_attempt(&app, user_id, attempt, &target, check_memory).await;
            let now_ms = chrono::Utc::now().timestamp_millis();
            let notice = with_reconnect_book(|book| book.attempt_finished(user_id, outcome, now_ms));
            publish_reconnect(&app, &notice.into_iter().collect::<Vec<_>>());
        });
    }
}

/// O vigia de problemas dos clientes (`ClientTroubleWatch`), entre uma passada e outra.
#[cfg(target_os = "windows")]
static CLIENT_TROUBLES: std::sync::LazyLock<std::sync::Mutex<ClientTroubleWatch>> =
    std::sync::LazyLock::new(|| std::sync::Mutex::new(ClientTroubleWatch::default()));

/// Os problemas novos desta passada: o retrato do monitor de quedas, o que o
/// log disse da entrada no jogo e quem o app fechou.
#[cfg(target_os = "windows")]
fn watch_client_troubles(
    tracked: &[platform::windows::TrackedProcess],
    views: &HashMap<i64, ClientHealthView>,
    now_ms: i64,
) -> Vec<(i64, u32, ClientTrouble)> {
    let signals = client_join_signals();
    let clients: Vec<WatchedClient> = views
        .iter()
        .map(|(uid, v)| {
            let process = tracked.iter().find(|p| p.user_id == *uid && p.pid == v.pid);
            let s = signals.get(uid).filter(|s| s.pid == v.pid).copied().unwrap_or_default();
            WatchedClient {
                user_id: *uid,
                pid: v.pid,
                adopted: process.map(|p| p.adopted),
                exited: v.exited,
                log_found: v.log_found,
                in_game: v.in_game,
                not_responding: v.not_responding,
                has_drop: v.drop.is_some(),
                closed_by_app: platform::windows::was_terminated_by_app(v.pid),
                joined: s.joined,
                left: s.left,
                join_failure: s.join_failure,
            }
        })
        .collect();
    let mut watch = lock_or_recover(&CLIENT_TROUBLES);
    watch.observe(&clients, now_ms)
}

#[cfg(target_os = "windows")]
#[derive(Default)]
struct PresencePoll {
    watch: PresenceWatch,
    answers: HashMap<i64, PresenceAnswer>,
    last_poll_ms: i64,
    in_flight: bool,
}

#[cfg(target_os = "windows")]
static PRESENCE_POLL: std::sync::LazyLock<std::sync::Mutex<PresencePoll>> =
    std::sync::LazyLock::new(|| std::sync::Mutex::new(PresencePoll::default()));

/// A passada da reserva da presença: quem vigiar, quem caiu (devolvido para
/// virar problema) e a próxima pergunta.
#[cfg(target_os = "windows")]
fn watch_presence(
    app: &tauri::AppHandle,
    tracked: &[platform::windows::TrackedProcess],
    views: &HashMap<i64, ClientHealthView>,
    settings: &ReconnectSettings,
    now_ms: i64,
) -> Vec<(i64, u32)> {
    let botting = current_botting_status();
    let clients: Vec<PresenceClient> = tracked
        .iter()
        .map(|p| {
            let view = views.get(&p.user_id).filter(|v| v.pid == p.pid);
            PresenceClient {
                user_id: p.user_id,
                pid: p.pid,
                watched: presence_reserve_watched(PresenceReserveInput {
                    check_on: settings.presence_check,
                    adopted: p.adopted,
                    reconnect_on: settings.enabled(p.user_id),
                    auto_rejoin: managed_by_auto_rejoin(&botting, p.user_id),
                    has_view: view.is_some(),
                    log_found: view.is_some_and(|v| v.log_found),
                    exited: view.is_some_and(|v| v.exited),
                    not_responding: view.is_some_and(|v| v.not_responding),
                    has_drop: view.is_some_and(|v| v.drop.is_some()),
                }),
            }
        })
        .collect();
    let (gone, wanted) = {
        let mut poll = lock_or_recover(&PRESENCE_POLL);
        let answers = std::mem::take(&mut poll.answers);
        let gone = poll.watch.observe(&clients, &answers, now_ms);
        poll.answers = answers;
        let wanted = poll.watch.wanted(now_ms);
        let due = !wanted.is_empty() && !poll.in_flight && now_ms - poll.last_poll_ms >= PRESENCE_POLL_MS;
        if due {
            poll.in_flight = true;
            poll.last_poll_ms = now_ms;
        }
        (gone, due.then_some(wanted))
    };
    for (user_id, _) in &gone {
        let line = log_msg!("Roblox says the account is not in a game and the log shows no drop: treating it as a drop");
        emit_launch_log(app, *user_id, "warn", "reconnect", line);
    }
    if let Some(wanted) = wanted {
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            let found = fetch_presence_answers(&app, &wanted).await;
            let at_ms = chrono::Utc::now().timestamp_millis();
            let mut poll = lock_or_recover(&PRESENCE_POLL);
            poll.in_flight = false;
            poll.answers.retain(|uid, _| wanted.contains(uid));
            for (user_id, in_game) in found {
                poll.answers.insert(user_id, PresenceAnswer { in_game, at_ms });
            }
        });
    }
    gone
}

/// Uma rodada da reserva: cada conta é lida com o cookie DELA mesma (o Roblox responde 401 à
/// presença sem cookie) e uma conta por pedido (nenhum pedido junta as contas). Falha é "não sei".
/// "Fora de jogo" de quem a privacidade esconde nunca vira queda: só conta quem
/// o Roblox já mostrou em jogo neste cliente (`PresenceWatch`).
#[cfg(target_os = "windows")]
async fn fetch_presence_answers(app: &tauri::AppHandle, wanted: &[i64]) -> Vec<(i64, bool)> {
    let mut out = Vec::new();
    let store = app.state::<AccountStore>();
    for (i, user_id) in wanted.iter().enumerate() {
        if i > 0 {
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
        let Ok(token) = get_cookie(store.inner(), *user_id) else { continue };
        if token.trim().is_empty() {
            continue;
        }
        if let Ok(list) = api::roblox::get_presence_as(Some(&token), &[*user_id]).await {
            if let Some(presence) = list.iter().find(|p| p.user_id == *user_id) {
                out.push((*user_id, presence.user_presence_type == PRESENCE_IN_GAME));
            }
        }
    }
    out
}

/// Uma tentativa: internet, ban, o cliente velho da própria conta e o launch

/// normal (pela fila, sem renovar a sessão).
#[cfg(target_os = "windows")]
async fn run_reconnect_attempt(
    app: &tauri::AppHandle,
    user_id: i64,
    attempt: u32,
    target: &ReconnectTarget,
    check_memory: bool,
) -> AttemptOutcome {
    // A fila primeiro, só olhando (local, sem rede): com um lote rodando, a
    // tentativa espera ele acabar sem bater no Roblox. Antes a sonda de internet
    // e a leitura de moderação rodavam a cada 5 s durante o lote inteiro.
    if launch_sequence_reserved() {
        return AttemptOutcome::Busy;
    }

    if !roblox_reachable().await {
        return AttemptOutcome::NoInternet;
    }

    // Com o Windows sem memória, abrir mais um derruba os outros. Se o cliente
    // velho da conta ainda está aberto (caixa de erro, travado), fechar ele já
    // devolve memória: não espera.
    let old_client_open = platform::windows::tracker()
        .get_all()
        .iter()
        .any(|p| p.user_id == user_id && client_still_open(client_health_of(p.user_id, p.pid).as_ref()));
    if !old_client_open {
        let tight = windows_memory_tight_now();
        if let Some((free_mb, total_mb)) = tight {
            if check_memory {
                return AttemptOutcome::LowMemory {
                    critical: memory_pressure_of(tight) == MemoryPressure::Critical,
                };
            }
            // Esperou o máximo (ou a pessoa pediu "Try now"): abre, e diz por quê.
            emit_launch_log(
                app,
                user_id,
                "warn",
                "memory",
                log_msg!(
                    "Windows is still low on memory after waiting ({{free}} MB free of {{total}} MB): reconnecting anyway",
                    free = free_mb,
                    total = total_mb
                ),
            );
        }
    }

    // Ban novo costuma vir logo depois de um kick: a 1ª tentativa pergunta de
    // novo ao Roblox (leitura, sem refresh). Falha da consulta não bloqueia.
    if attempt == 1 {
        forget_moderation(user_id);
    }
    let status = match cached_moderation(user_id, std::time::Instant::now()) {
        Some(status) => Some(status),
        None => fetch_moderation(
            app.state::<AccountStore>().inner(),
            Some(app),
            user_id,
            api::http_client::client(),
        )
        .await
        .ok(),
    };
    if let Some(message) = status.and_then(|s| moderation_block_message(&s, chrono::Utc::now())) {
        return AttemptOutcome::Stop(ReconnectStopReason::Banned, Some(message));
    }

    let tracker = platform::windows::tracker();
    if let Some(current) = tracker.get_all().into_iter().find(|p| p.user_id == user_id) {
        // Cliente do site nunca é fechado; o que voltou ao jogo sozinho fica.
        if current.adopted {
            return AttemptOutcome::Stop(ReconnectStopReason::OpenedOutsideApp, None);
        }
        // Travado ("Não respondendo") não voltou: é ele que a tentativa fecha.
        if client_health_of(user_id, current.pid).is_some_and(|v| v.in_game && !v.not_responding) {
            return AttemptOutcome::AlreadyInGame;
        }
    }

    // A fila primeiro: com outro launch rodando, nada é fechado e a tentativa
    // volta logo depois, sem gastar a vez.
    let sequence = match launch_queue_start(app, &[user_id], target.place_id, &target.job_id) {
        Ok(sequence) => sequence,
        Err(_) => return AttemptOutcome::Busy,
    };
    emit_launch_log(
        app,
        user_id,
        "info",
        "reconnect",
        log_msg!("Automatic reconnection: attempt {{attempt}}", attempt = attempt),

    );
    // Entra pelo jogo e não pelo servidor: a pessoa vê por quê.
    if let Some(reason) = target.by_game {
        emit_launch_log(app, user_id, "info", "reconnect", rejoin_by_game_line(reason));
    }

    // O cliente velho é da própria conta e do app (conferido acima): fecha só
    // ele, para o novo não brigar com a sessão caída.
    if let Some(current) = tracker.get_all().into_iter().find(|p| p.user_id == user_id) {
        if current.adopted {
            sequence.finish();
            return AttemptOutcome::Stop(ReconnectStopReason::OpenedOutsideApp, None);
        }
        if !tracker.kill_for_user_graceful_async(user_id, 4500).await {
            let error = RECONNECT_ERROR_OLD_CLIENT_OPEN.to_string();
            sequence.mark(user_id, LaunchQueueState::Failed, Some(error.clone()));
            sequence.finish();
            return AttemptOutcome::Failed(error);
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }

    let result = launch_roblox_windows(
        app.clone(),
        &sequence,
        app.state::<AccountStore>(),
        app.state::<SettingsStore>(),
        app.state::<data::versions::VersionsCatalogStore>(),
        user_id,
        target.place_id,
        target.job_id.clone(),
        target.launch_data.clone(),
        false,
        target.join_vip,
        target.link_code.clone(),
        None,
        // Versão velha: a última resposta da pessoa; a velha só nas primeiras tentativas desta queda.
        OutdatedPrompt::Unattended { can_ask: true, attempt },
        // Item 17: a reconexão nunca pergunta e segue o fluxo de hoje.
        LaunchBuildChoice::default(),
        false,
    )
    .await;
    if let Err(error) = &result {
        sequence.mark(user_id, LaunchQueueState::Failed, Some(error.clone()));
    }
    sequence.finish();
    drop(sequence);
    match result {
        Ok(()) => match tracker.get_all().into_iter().find(|p| p.user_id == user_id) {
            Some(p) if !p.adopted => AttemptOutcome::Launched { pid: p.pid },
            _ => AttemptOutcome::Failed(RECONNECT_ERROR_DID_NOT_START.to_string()),
        },
        Err(error) => locked_or_banned(
            attempt_outcome_for_launch_error(&error),
            &error,
            cached_moderation(user_id, std::time::Instant::now()).as_ref(),
        ),
    }
}

/// O 403 "User is moderated" do ticket vem do ban e da trava de captcha. Com o
/// estado lido do Roblox dizendo `Locked`, a parada da reconexão diz "trava",
/// não "banida".
// A reconexão automática só existe na PRO; os testes rodam nas duas edições.
fn locked_or_banned(outcome: AttemptOutcome, error: &str, known: Option<&ModerationStatus>) -> AttemptOutcome {
    match outcome {
        AttemptOutcome::Stop(ReconnectStopReason::Banned, message)
            if api::auth::is_account_moderated_error(error)
                && known.is_some_and(|status| status.state == ModerationState::Locked) =>
        {
            AttemptOutcome::Stop(ReconnectStopReason::Locked, message)
        }
        other => other,
    }
}

#[cfg(test)]
mod reconnect_locked_stop_tests {
    use super::*;

    fn status(state: ModerationState) -> ModerationStatus {
        ModerationStatus { state, until: None, note: None, punishment: None }
    }

    fn moderated() -> String {
        api::auth::account_moderated_error(
            r#"Failed to get authentication ticket (status 403): {"errors":[{"code":0,"message":"User is moderated"}]}"#,
        )
    }

    #[test]
    fn a_captcha_lock_stops_as_locked_not_banned() {
        let error = moderated();
        let outcome = locked_or_banned(attempt_outcome_for_launch_error(&error), &error, Some(&status(ModerationState::Locked)));
        assert!(matches!(outcome, AttemptOutcome::Stop(ReconnectStopReason::Locked, _)));
    }

    #[test]
    fn a_real_ban_or_an_unknown_state_still_stops_as_banned() {
        let error = moderated();
        for known in [Some(status(ModerationState::Banned)), None] {
            let outcome = locked_or_banned(attempt_outcome_for_launch_error(&error), &error, known.as_ref());
            assert!(matches!(outcome, AttemptOutcome::Stop(ReconnectStopReason::Banned, _)));
        }
        // The pre-launch skip ("Skipped: ...") is a ban, whatever the cache says.
        let skipped = "Skipped: this account is banned.";
        let outcome = locked_or_banned(attempt_outcome_for_launch_error(skipped), skipped, Some(&status(ModerationState::Locked)));
        assert!(matches!(outcome, AttemptOutcome::Stop(ReconnectStopReason::Banned, _)));
    }
}

#[cfg(test)]
mod auto_reconnect_tests {
    use super::*;

    const T0: i64 = 1_791_000_000_000;

    /// O trecho de `source` que começa em `start` e vai até o fim da função.
    fn function_body<'a>(source: &'a str, start: &str) -> &'a str {
        let from = source.find(start).unwrap_or_else(|| panic!("{start} sumiu"));
        let body = &source[from..];
        &body[..body.find("\n}\n").expect("fim da função")]
    }

    /// Conferido em 11/10/2026: o cliente que a reconexão reabre cai na grade
    /// dos monitores marcados na aba Windows (`General.GridMonitors`), como o
    /// launch normal — não há caminho próprio de abrir cliente aqui. Trava a
    /// corrente inteira: tentativa → `launch_roblox_windows` → plano de janela
    /// com a grade automática → `place_in_grid` com os monitores do INI.
    #[test]
    fn a_reconnected_client_lands_in_the_grid_of_the_ticked_monitors() {
        let attempt = function_body(include_str!("reconnect.rs"), "async fn run_reconnect_attempt(");
        assert!(attempt.contains("launch_roblox_windows("), "a reconexão tem de usar o launch normal");

        let launch = function_body(include_str!("launch.rs"), "async fn launch_roblox_windows(");
        assert!(launch.contains("spawn_client_window_enforcement("));
        assert!(launch.contains("auto_arrange_grid: auto_arrange_grid_enabled(&settings)"));

        let shared = include_str!("launch_shared.rs");
        let enforcement = function_body(shared, "pub(crate) fn spawn_client_window_enforcement(");
        assert!(enforcement.contains("grid_layout_settings(&settings)"));
        assert!(enforcement.contains("monitor_indices,"));
        assert!(enforcement.contains("windows::place_in_grid("));
        let layout = function_body(shared, "pub(crate) fn grid_layout_settings(");
        assert!(layout.contains(r#""GridMonitors""#));

        let windowing = include_str!("../platform/windows/windowing.rs");
        let place = function_body(windowing, "pub fn place_in_grid(");
        assert!(place.contains("selected_monitors(&grid_monitor_list(request.style.cover_taskbar), &request.monitor_indices)"));
    }

    fn drop_of(kind: DropKind, reason: Option<DropReason>) -> ClientDrop {
        ClientDrop {
            kind,
            reason,
            code: Some(277),
            message: None,
            since_ms: T0,
        }
    }

    fn lost() -> ClientDrop {
        drop_of(DropKind::Disconnected, Some(DropReason::ConnectionLost))
    }

    fn target() -> ReconnectTarget {
        ReconnectTarget {
            place_id: 1,
            job_id: "job".into(),
            launch_data: String::new(),
            join_vip: false,
            link_code: String::new(),
            private: false,
            by_game: None,
        }
    }

    fn dropped(user_id: i64, pid: u32, drop: ClientDrop) -> ReconnectDrop {
        ReconnectDrop {
            user_id,
            pid: Some(pid),
            adopted: false,
            drop,
            enabled: true,
            auto_rejoin: false,
            target: Some(target()),
            pace: AttemptPace::Normal,
            error: None,
            never_joined: false,
        }
    }

    /// A conta ligada, com o cliente que caiu ainda aberto.
    fn open(pid: u32) -> ReconnectObservation {
        ReconnectObservation {
            enabled: true,
            tracked_pid: Some(pid),
            watched_log_found: true,
            ..Default::default()
        }
    }

    fn phase(book: &ReconnectBook, user_id: i64) -> Option<&'static str> {
        book.views().into_iter().find(|v| v.user_id == user_id).map(|v| v.phase)
    }

    /// Leva a conta até a tentativa em andamento e devolve a ação.
    fn run_to_attempt(book: &mut ReconnectBook, now: i64, pid: u32) -> Vec<ReconnectAction> {
        book.tick(now, |_, _| open(pid)).0
    }

    /// Ideia 55 (14/11/2026): a espera cresce até 15 min e fica nisso, sem teto.
    #[test]
    fn the_backoff_grows_to_fifteen_minutes_and_stays() {
        let secs: Vec<i64> = (1..=10).map(|a| reconnect_backoff_ms(a) / 1_000).collect();
        assert_eq!(secs, vec![10, 30, 60, 120, 300, 600, 900, 900, 900, 900]);
        assert_eq!(reconnect_backoff_ms(u32::MAX), 900_000);
    }

    /// Dono (28/11/2026): a pessoa edita a lista de esperas. Segundos ou com
    /// s/m/h, mínimo 5 s, máximo 24 h, no máximo 20 itens; nada legível = a padrão.
    #[test]
    fn the_retry_list_is_read_from_the_setting_with_limits() {
        assert_eq!(parse_reconnect_delays("5"), vec![5]);
        assert_eq!(parse_reconnect_delays("5, 30s; 2m 1h"), vec![5, 30, 120, 3_600]);
        assert_eq!(parse_reconnect_delays("1, 0, 48h"), vec![5, 5, 86_400]);
        assert_eq!(parse_reconnect_delays("abc, 10x, , 20"), vec![20]);
        assert!(parse_reconnect_delays("").is_empty());
        assert!(parse_reconnect_delays("-5, soon").is_empty());
        assert_eq!(parse_reconnect_delays(&"7,".repeat(50)).len(), RECONNECT_DELAYS_MAX);
        assert_eq!(parse_reconnect_delays("99999999999999999999"), Vec::<i64>::new());
        // O padrão do settings é a mesma lista do código.
        let defaults = include_str!("../data/settings/default_keys.json");
        let line = defaults.lines().find(|l| l.contains("\"ReconnectDelays\"")).expect("ReconnectDelays default");
        let value = line.split('"').nth(3).expect("default value");
        assert_eq!(parse_reconnect_delays(value), RECONNECT_BACKOFF_SECS.to_vec());
    }

    #[test]
    fn a_custom_retry_list_paces_every_attempt_and_its_last_wait_repeats() {
        let mut book = ReconnectBook::new();
        book.set_delays(vec![5]);
        let notice = book.on_drop(dropped(1, 100, lost()), T0);
        assert_eq!(notice, Some(ReconnectNotice::Scheduled { user_id: 1, attempt: 1, in_ms: 5_000 }));
        let mut now = T0;
        for attempt in 1..=5 {
            now += 5_000;
            assert_eq!(run_to_attempt(&mut book, now, 100).len(), 1, "attempt {attempt}");
            let notice = book.attempt_finished(1, AttemptOutcome::Failed("boom".into()), now);
            assert_eq!(
                notice,
                Some(ReconnectNotice::Scheduled { user_id: 1, attempt: attempt + 1, in_ms: 5_000 }),
                "attempt {attempt}"
            );
        }
        assert_eq!(reconnect_backoff_ms_in(&[5, 60], 1), 5_000);
        assert_eq!(reconnect_backoff_ms_in(&[5, 60], 9), 60_000);
        assert_eq!(reconnect_backoff_ms_in(&[], 1), 10_000);
    }

    #[test]
    fn a_drop_waits_10_seconds_then_relaunches_to_the_same_place() {
        let mut book = ReconnectBook::new();
        let notice = book.on_drop(dropped(1, 100, lost()), T0);
        assert_eq!(
            notice,
            Some(ReconnectNotice::Scheduled {
                user_id: 1,
                attempt: 1,
                in_ms: 10_000
            })
        );
        assert_eq!(phase(&book, 1), Some("waiting"));
        assert!(run_to_attempt(&mut book, T0 + 9_999, 100).is_empty());
        let actions = run_to_attempt(&mut book, T0 + 10_000, 100);
        assert_eq!(
            actions,
            vec![ReconnectAction::Attempt {
                user_id: 1,
                attempt: 1,
                target: target(),
                check_memory: true
            }]
        );
        assert_eq!(phase(&book, 1), Some("launching"));
        // Uma tentativa por vez: a passada seguinte não dispara outra.
        assert!(run_to_attempt(&mut book, T0 + 12_000, 100).is_empty());
    }

    /// Report a problem (15/11/2026): a queda que a reconexão nem tenta diz por
    /// quê, e a que ela trouxe de volta guarda as tentativas e o último erro.
    #[test]
    fn each_drop_says_why_reconnect_did_not_start_and_the_end_keeps_the_attempts() {
        let mut book = ReconnectBook::new();
        let off = ReconnectDrop { enabled: false, ..dropped(1, 100, lost()) };
        assert_eq!(book.on_drop_decided(off, T0), (None, Some(NotAttempted::Off)));
        let site = ReconnectDrop { adopted: true, ..dropped(2, 200, lost()) };
        assert_eq!(book.on_drop_decided(site, T0).1, Some(NotAttempted::OutsideApp));
        let rejoin = ReconnectDrop { auto_rejoin: true, ..dropped(3, 300, lost()) };
        assert_eq!(book.on_drop_decided(rejoin, T0).1, Some(NotAttempted::AutoRejoin));

        // Entra na reconexão: nada de "não tentou", nem numa segunda linha da mesma queda.
        let (notice, skipped) = book.on_drop_decided(dropped(4, 400, lost()), T0);
        assert!(notice.is_some());
        assert_eq!(skipped, None);
        assert_eq!(book.on_drop_decided(dropped(4, 400, lost()), T0 + 1), (None, None));

        // 1ª tentativa falha, a 2ª fica no jogo.
        book.tick(T0 + 10_000, |_, _| open(400));
        book.attempt_finished(4, AttemptOutcome::Failed("Launch failed: timeout".into()), T0 + 11_000);
        book.tick(T0 + 41_000, |_, _| open(400));
        book.attempt_finished(4, AttemptOutcome::Launched { pid: 401 }, T0 + 42_000);
        let in_game = ReconnectObservation {
            enabled: true,
            tracked_pid: Some(401),
            tracked_in_game: true,
            watched_in_game: true,
            watched_log_found: true,
            ..Default::default()
        };
        book.tick(T0 + 43_000, |_, _| in_game.clone());
        let (_, notices) = book.tick(T0 + 43_000 + RECONNECT_STABLE_MS, |_, _| in_game.clone());
        assert_eq!(notices, vec![ReconnectNotice::Reconnected { user_id: 4 }]);
        assert_eq!(
            book.take_facts(4),
            ReconnectFacts { attempts: Some(2), error: Some("Launch failed: timeout".into()) }
        );
        assert_eq!(book.take_facts(4), ReconnectFacts::default(), "taken once");
    }

    #[test]
    fn the_option_off_does_nothing() {
        let mut book = ReconnectBook::new();
        let input = ReconnectDrop {
            enabled: false,
            ..dropped(1, 100, lost())
        };
        assert_eq!(book.on_drop(input, T0), None);
        assert!(book.views().is_empty());
    }

    #[test]
    fn a_website_client_is_never_reconnected() {
        let mut book = ReconnectBook::new();
        let input = ReconnectDrop {
            adopted: true,
            ..dropped(1, 100, lost())
        };
        assert_eq!(book.on_drop(input, T0), None);
        assert!(book.views().is_empty());
    }

    #[test]
    fn auto_rejoin_wins() {
        let mut book = ReconnectBook::new();
        let input = ReconnectDrop {
            auto_rejoin: true,
            ..dropped(1, 100, lost())
        };
        assert_eq!(book.on_drop(input, T0), None);

        // Auto Rejoin assumiu no meio da espera: a reconexão sai.
        book.on_drop(dropped(2, 200, lost()), T0);
        let (actions, notices) = book.tick(T0 + 20_000, |_, _| ReconnectObservation {
            auto_rejoin: true,
            ..open(200)
        });
        assert!(actions.is_empty());
        assert_eq!(notices, vec![ReconnectNotice::Cancelled { user_id: 2 }]);
        assert!(book.views().is_empty());
    }

    #[test]
    fn joined_elsewhere_stops_for_good() {
        let mut book = ReconnectBook::new();
        let elsewhere = drop_of(DropKind::Disconnected, Some(DropReason::JoinedElsewhere));
        let notice = book.on_drop(dropped(1, 100, elsewhere.clone()), T0);
        assert_eq!(
            notice,
            Some(ReconnectNotice::Stopped {
                user_id: 1,
                reason: ReconnectStopReason::JoinedElsewhere
            })
        );
        assert!(run_to_attempt(&mut book, T0 + 600_000, 100).is_empty(), "never retries");

        // Chegando depois de outra linha da mesma queda, também para.
        let mut book = ReconnectBook::new();
        book.on_drop(dropped(2, 200, lost()), T0);
        book.on_drop(dropped(2, 200, elsewhere.clone()), T0 + 500);
        assert_eq!(book.views()[0].reason, Some(ReconnectStopReason::JoinedElsewhere));
        assert!(run_to_attempt(&mut book, T0 + 600_000, 200).is_empty());

        // No meio de uma tentativa, também: o resultado dela é ignorado.
        let mut book = ReconnectBook::new();
        book.on_drop(dropped(3, 300, lost()), T0);
        run_to_attempt(&mut book, T0 + 10_000, 300);
        book.on_drop(dropped(3, 301, elsewhere), T0 + 11_000);
        assert_eq!(book.attempt_finished(3, AttemptOutcome::Launched { pid: 301 }, T0 + 12_000), None);
        assert_eq!(book.views()[0].reason, Some(ReconnectStopReason::JoinedElsewhere));
    }

    #[test]
    fn a_drop_of_the_relaunched_client_seen_late_still_counts() {
        // O aviso da queda passou enquanto a tentativa rodava: a passada vê a
        // queda no retrato do monitor.
        let mut book = ReconnectBook::new();
        book.on_drop(dropped(1, 100, lost()), T0);
        run_to_attempt(&mut book, T0 + 10_000, 100);
        book.attempt_finished(1, AttemptOutcome::Launched { pid: 300 }, T0 + 20_000);
        let (_, notices) = book.tick(T0 + 22_000, |_, _| ReconnectObservation {
            watched_drop: Some(lost()),
            ..open(300)
        });
        assert!(matches!(notices[..], [ReconnectNotice::Scheduled { attempt: 2, .. }]));

        run_to_attempt(&mut book, T0 + 60_000, 300);
        book.attempt_finished(1, AttemptOutcome::Launched { pid: 400 }, T0 + 61_000);
        let (_, notices) = book.tick(T0 + 62_000, |_, _| ReconnectObservation {
            watched_drop: Some(drop_of(DropKind::Disconnected, Some(DropReason::JoinedElsewhere))),
            ..open(400)
        });
        assert_eq!(
            notices,
            vec![ReconnectNotice::Stopped {
                user_id: 1,
                reason: ReconnectStopReason::JoinedElsewhere
            }]
        );
    }

    #[test]
    fn closing_the_dropped_client_stops_it() {
        let mut book = ReconnectBook::new();
        book.on_drop(dropped(1, 100, lost()), T0);
        let (actions, notices) = book.tick(T0 + 3_000, |_, _| ReconnectObservation {
            watched_exited: true,
            ..open(100)
        });
        assert!(actions.is_empty());
        assert_eq!(
            notices,
            vec![ReconnectNotice::Stopped {
                user_id: 1,
                reason: ReconnectStopReason::ClosedByUser
            }]
        );
        assert!(run_to_attempt(&mut book, T0 + 600_000, 100).is_empty());
    }

    #[test]
    fn the_app_closing_the_dropped_client_keeps_reconnecting() {
        // O Watcher (Exit If No Connection) fechou o cliente: não foi a pessoa.
        let mut book = ReconnectBook::new();
        book.on_drop(dropped(1, 100, lost()), T0);
        let observe = |_: i64, _: Option<u32>| ReconnectObservation {
            watched_exited: true,
            watched_closed_by_app: true,
            tracked_pid: None,
            ..open(100)
        };
        assert!(book.tick(T0 + 3_000, observe).1.is_empty());
        assert_eq!(book.tick(T0 + 10_000, observe).0.len(), 1);
    }

    #[test]
    fn a_crash_is_reconnected_even_though_the_process_is_gone() {
        let mut book = ReconnectBook::new();
        book.on_drop(dropped(1, 100, drop_of(DropKind::Crashed, None)), T0);
        let actions = book
            .tick(T0 + 10_000, |_, _| ReconnectObservation {
                enabled: true,
                watched_exited: true,
                ..Default::default()
            })
            .0;
        assert_eq!(actions.len(), 1);
    }

    #[test]
    fn coming_back_by_itself_cancels_the_reconnect() {
        let mut book = ReconnectBook::new();
        book.on_drop(dropped(1, 100, lost()), T0);
        assert_eq!(book.on_recovered(1), Some(ReconnectNotice::BackByItself { user_id: 1 }));
        assert!(book.views().is_empty());

        // Também quando a passada vê o cliente da conta em jogo.
        book.on_drop(dropped(2, 200, lost()), T0);
        let (_, notices) = book.tick(T0 + 1_000, |_, _| ReconnectObservation {
            tracked_in_game: true,
            ..open(200)
        });
        assert_eq!(notices, vec![ReconnectNotice::BackByItself { user_id: 2 }]);
    }

    #[test]
    fn turning_the_option_off_cancels_a_pending_reconnect() {
        let mut book = ReconnectBook::new();
        book.on_drop(dropped(1, 100, lost()), T0);
        let (_, notices) = book.tick(T0 + 1_000, |_, _| ReconnectObservation {
            enabled: false,
            ..open(100)
        });
        assert_eq!(notices, vec![ReconnectNotice::Cancelled { user_id: 1 }]);
        assert!(book.views().is_empty());
    }

    #[test]
    fn staying_in_game_for_2_minutes_is_a_success_and_resets() {
        let mut book = ReconnectBook::new();
        book.on_drop(dropped(1, 100, lost()), T0);
        run_to_attempt(&mut book, T0 + 10_000, 100);
        book.attempt_finished(1, AttemptOutcome::Launched { pid: 300 }, T0 + 20_000);
        assert_eq!(phase(&book, 1), Some("checking"));

        let in_game = |_: i64, _: Option<u32>| ReconnectObservation {
            watched_in_game: true,
            tracked_in_game: true,
            ..open(300)
        };
        assert!(book.tick(T0 + 40_000, in_game).1.is_empty());
        assert!(book.tick(T0 + 40_000 + RECONNECT_STABLE_MS - 1, in_game).1.is_empty());
        let (_, notices) = book.tick(T0 + 40_000 + RECONNECT_STABLE_MS, in_game);
        assert_eq!(notices, vec![ReconnectNotice::Reconnected { user_id: 1 }]);
        assert!(book.views().is_empty(), "the attempt count starts over on the next drop");
    }

    #[test]
    fn dropping_again_before_2_minutes_is_the_next_attempt_with_more_wait() {
        let mut book = ReconnectBook::new();
        book.on_drop(dropped(1, 100, lost()), T0);
        run_to_attempt(&mut book, T0 + 10_000, 100);
        book.attempt_finished(1, AttemptOutcome::Launched { pid: 300 }, T0 + 20_000);
        let notice = book.on_drop(dropped(1, 300, lost()), T0 + 60_000);
        assert_eq!(
            notice,
            Some(ReconnectNotice::Scheduled {
                user_id: 1,
                attempt: 2,
                in_ms: 30_000
            })
        );
        let view = &book.views()[0];
        assert_eq!(view.attempt, 2);
        assert_eq!(view.next_attempt_at_ms, Some(T0 + 90_000));
    }

    /// Ideia 55: o comentário "o MultiAlt não relançou as contas" era a
    /// reconexão desistindo depois de 5 tentativas (~8 min). Agora ela segue,
    /// de 15 em 15 min, até a conta voltar ou a pessoa parar.
    #[test]
    fn attempts_that_do_not_stay_never_give_up() {
        let mut book = ReconnectBook::new();
        book.on_drop(dropped(1, 100, lost()), T0);
        let mut now = T0;
        for attempt in 1..=40 {
            now += reconnect_backoff_ms(attempt);
            let actions = run_to_attempt(&mut book, now, 100);
            assert_eq!(actions.len(), 1, "attempt {attempt}");
            let notice = book.attempt_finished(1, AttemptOutcome::Failed("boom".into()), now);
            assert_eq!(
                notice,
                Some(ReconnectNotice::Scheduled {
                    user_id: 1,
                    attempt: attempt + 1,
                    in_ms: reconnect_backoff_ms(attempt + 1)
                }),
                "attempt {attempt}"
            );
        }
        let view = &book.views()[0];
        assert_eq!((view.phase, view.attempt), ("waiting", 41));
        assert_eq!(view.next_attempt_at_ms, Some(now + 900_000), "the next try time is shown");
        assert_eq!(view.error.as_deref(), Some("boom"));
        assert!(book.is_active(), "it keeps the PC awake and keeps going");
    }

    /// Ideia 59: 403/429 do Roblox não é "tente de novo em 10 s". Todas as
    /// reconexões que esperam esfriam, uma por vez, e o esfriamento cresce.
    #[test]
    fn a_refusal_cools_every_waiting_reconnect_down_one_at_a_time() {
        let mut book = ReconnectBook::new();
        book.on_drop(dropped(1, 100, lost()), T0);
        book.on_drop(dropped(2, 200, lost()), T0);
        book.on_drop(dropped(3, 300, lost()), T0);
        // A conta 1 tenta e o Roblox recusa (o erro do launch).
        let actions = book.tick(T0 + 10_000, |uid, _| open(uid as u32 * 100)).0;
        assert_eq!(actions.len(), 3);
        let outcome = attempt_outcome_for_launch_error("Roblox authentication failed (429) while joining");
        assert!(matches!(outcome, AttemptOutcome::Refused(_)));
        let notice = book.attempt_finished(1, outcome, T0 + 11_000);
        assert_eq!(notice, Some(ReconnectNotice::Refused { user_id: 1, wait_ms: 120_000 }));
        // As outras duas terminam a tentativa delas sem sucesso: também esfriam.
        book.attempt_finished(2, AttemptOutcome::Failed("x".into()), T0 + 11_000);
        book.attempt_finished(3, AttemptOutcome::Failed("x".into()), T0 + 11_000);
        let next: Vec<Option<i64>> = book.views().iter().map(|v| v.next_attempt_at_ms).collect();
        let until = T0 + 11_000 + 120_000;
        assert_eq!(
            next,
            vec![
                Some(until),
                Some(until + RECONNECT_REFUSAL_STAGGER_MS),
                Some(until + 2 * RECONNECT_REFUSAL_STAGGER_MS)
            ]
        );
        assert_eq!(
            book.views()[0].error.as_deref(),
            Some("Roblox authentication failed (429) while joining")
        );
        // Nada sai antes da vez de cada uma.
        assert!(book.tick(until - 1, |uid, _| open(uid as u32 * 100)).0.is_empty());
        let first = book.tick(until, |uid, _| open(uid as u32 * 100)).0;
        assert!(matches!(first[..], [ReconnectAction::Attempt { user_id: 1, .. }]));

        // Outra recusa em seguida: o esfriamento cresce (2, 5, 10, 15 min).
        assert_eq!(book.note_refusal(until + 1_000), 300_000);
        assert_eq!(book.note_refusal(until + 2_000), 600_000);
        assert_eq!(book.note_refusal(until + 3_000), 900_000);
        assert_eq!(book.note_refusal(until + 4_000), 900_000);
        // Recusa depois de meia hora sem nenhuma: volta ao começo.
        assert_eq!(book.note_refusal(until + 4_000 + RECONNECT_REFUSAL_RESET_MS), 120_000);
    }

    #[test]
    fn a_refusal_seen_in_another_accounts_log_also_cools_down() {
        // A recusa veio de um cliente que a reconexão não acompanha (um lote,
        // conta com a opção desligada): a reconexão das outras espera igual.
        let mut book = ReconnectBook::new();
        book.on_drop(dropped(1, 100, lost()), T0);
        let refused = ReconnectDrop {
            enabled: false,
            pace: AttemptPace::Refused,
            ..dropped(9, 900, drop_of(DropKind::Disconnected, Some(DropReason::Other)))
        };
        assert_eq!(book.on_drop(refused, T0 + 1_000), None, "account 9 does not reconnect");
        assert_eq!(book.refused_until_ms(), T0 + 1_000 + 120_000);
        assert!(book.tick(T0 + 10_000, |_, _| open(100)).0.is_empty());
        assert_eq!(book.views()[0].next_attempt_at_ms, Some(T0 + 1_000 + 120_000));
    }

    /// O lote de launch também alarga o intervalo depois de uma recusa, mas
    /// nunca segura a fila mais que 3 min por conta.
    #[test]
    fn a_batch_waits_out_a_recent_refusal_up_to_three_minutes() {
        assert_eq!(batch_refusal_wait_ms(0, T0), 0);
        assert_eq!(batch_refusal_wait_ms(T0 - 1, T0), 0);
        assert_eq!(batch_refusal_wait_ms(T0 + 60_000, T0), 60_000);
        assert_eq!(batch_refusal_wait_ms(T0 + 900_000, T0), RECONNECT_BATCH_REFUSAL_WAIT_MAX_MS);
    }

    #[test]
    fn try_now_does_not_wait_for_a_refusal_cooldown() {
        let mut book = ReconnectBook::new();
        book.on_drop(dropped(1, 100, lost()), T0);
        book.note_refusal(T0);
        assert!(book.try_now(1, T0 + 5_000));
        assert_eq!(run_to_attempt(&mut book, T0 + 5_000, 100).len(), 1);
    }

    #[test]
    fn a_join_failure_that_is_not_the_network_waits_at_least_two_minutes() {
        let mut book = ReconnectBook::new();
        let full = ReconnectDrop {
            pace: AttemptPace::Later,
            ..dropped(1, 100, drop_of(DropKind::Disconnected, Some(DropReason::Other)))
        };
        assert_eq!(
            book.on_drop(full, T0),
            Some(ReconnectNotice::Scheduled {
                user_id: 1,
                attempt: 1,
                in_ms: RECONNECT_RETRY_LATER_MS
            })
        );
    }

    #[test]
    fn refusals_are_told_apart_from_other_launch_errors() {
        for error in [
            "HTTP 429 Too Many Requests",
            "Roblox authentication failed (429) while joining",
            "Request failed with status 403",
            "Authentication Failed (Error Code: 403)",
        ] {
            assert!(is_refusal_error(error), "{error}");
        }
        for error in ["PID não detectado", "network timeout", "Request failed with status 500", "4030 items"] {
            assert!(!is_refusal_error(error), "{error}");
        }
    }

    #[test]
    fn no_internet_waits_without_spending_an_attempt() {
        let mut book = ReconnectBook::new();
        book.on_drop(dropped(1, 100, lost()), T0);
        run_to_attempt(&mut book, T0 + 10_000, 100);
        assert_eq!(
            book.attempt_finished(1, AttemptOutcome::NoInternet, T0 + 10_500),
            Some(ReconnectNotice::Offline { user_id: 1 })
        );
        assert_eq!(phase(&book, 1), Some("waitingForInternet"));
        assert!(run_to_attempt(&mut book, T0 + 15_000, 100).is_empty());
        let actions = run_to_attempt(&mut book, T0 + 20_500, 100);
        assert!(matches!(actions[..], [ReconnectAction::Attempt { attempt: 1, .. }]));
    }

    #[test]
    fn a_busy_launch_queue_retries_soon_without_spending_an_attempt() {
        let mut book = ReconnectBook::new();
        book.on_drop(dropped(1, 100, lost()), T0);
        run_to_attempt(&mut book, T0 + 10_000, 100);
        // Desde 05/12/2026 a espera pela fila tem nome e uma linha (`reconnect_queue_wait_tests`).
        assert_eq!(
            book.attempt_finished(1, AttemptOutcome::Busy, T0 + 10_000),
            Some(ReconnectNotice::WaitingForLaunchQueue { user_id: 1 })
        );
        let actions = run_to_attempt(&mut book, T0 + 15_000, 100);
        assert!(matches!(actions[..], [ReconnectAction::Attempt { attempt: 1, .. }]));
    }

    #[test]
    fn a_ban_or_an_expired_session_stops_for_good() {
        for (error, reason) in [
            ("Skipped: this account is banned.", ReconnectStopReason::Banned),
            ("User is moderated", ReconnectStopReason::Banned),
            ("Request failed with status 401", ReconnectStopReason::SessionExpired),
            ("Roblox invalidated this session. Re-login required.", ReconnectStopReason::SessionExpired),
        ] {
            let outcome = attempt_outcome_for_launch_error(error);
            assert_eq!(outcome, AttemptOutcome::Stop(reason, Some(error.to_string())), "{error}");
            let mut book = ReconnectBook::new();
            book.on_drop(dropped(1, 100, lost()), T0);
            run_to_attempt(&mut book, T0 + 10_000, 100);
            book.attempt_finished(1, outcome, T0 + 11_000);
            assert_eq!(book.views()[0].reason, Some(reason));
            assert!(run_to_attempt(&mut book, T0 + 3_600_000, 100).is_empty());
        }
        assert_eq!(attempt_outcome_for_launch_error(LAUNCH_ALREADY_ACTIVE), AttemptOutcome::Busy);
        assert_eq!(
            attempt_outcome_for_launch_error("PID não detectado"),
            AttemptOutcome::Failed("PID não detectado".into())
        );
    }

    #[test]
    fn a_relaunch_that_never_gets_into_the_game_fails_after_2_minutes() {
        let mut book = ReconnectBook::new();
        book.on_drop(dropped(1, 100, lost()), T0);
        run_to_attempt(&mut book, T0 + 10_000, 100);
        book.attempt_finished(1, AttemptOutcome::Launched { pid: 300 }, T0 + 20_000);
        let loading = |_: i64, _: Option<u32>| open(300);
        assert!(book.tick(T0 + 20_000 + RECONNECT_JOIN_TIMEOUT_MS - 1, loading).1.is_empty());
        let (_, notices) = book.tick(T0 + 20_000 + RECONNECT_JOIN_TIMEOUT_MS, loading);
        assert!(matches!(notices[..], [ReconnectNotice::Scheduled { attempt: 2, .. }]));
    }

    #[test]
    fn without_a_log_two_minutes_open_counts_as_reconnected() {
        let mut book = ReconnectBook::new();
        book.on_drop(dropped(1, 100, lost()), T0);
        run_to_attempt(&mut book, T0 + 10_000, 100);
        book.attempt_finished(1, AttemptOutcome::Launched { pid: 300 }, T0 + 20_000);
        let no_log = |_: i64, _: Option<u32>| ReconnectObservation {
            watched_log_found: false,
            ..open(300)
        };
        let (_, notices) = book.tick(T0 + 20_000 + RECONNECT_JOIN_TIMEOUT_MS, no_log);
        assert_eq!(notices, vec![ReconnectNotice::Reconnected { user_id: 1 }]);
    }

    #[test]
    fn closing_the_relaunched_client_stops_it() {
        let mut book = ReconnectBook::new();
        book.on_drop(dropped(1, 100, lost()), T0);
        run_to_attempt(&mut book, T0 + 10_000, 100);
        book.attempt_finished(1, AttemptOutcome::Launched { pid: 300 }, T0 + 20_000);
        book.tick(T0 + 25_000, |_, _| ReconnectObservation {
            watched_in_game: true,
            ..open(300)
        });
        let (_, notices) = book.tick(T0 + 30_000, |_, _| ReconnectObservation {
            watched_exited: true,
            ..open(300)
        });
        assert_eq!(
            notices,
            vec![ReconnectNotice::Stopped {
                user_id: 1,
                reason: ReconnectStopReason::ClosedByUser
            }]
        );
    }

    /// Reabrir com o Windows sem memória derruba os outros clientes: espera,
    /// sem gastar tentativa, mas nunca para sempre (regra nº 1).
    #[test]
    fn low_memory_holds_the_attempt_but_never_forever() {
        let mut book = ReconnectBook::new();
        book.on_drop(dropped(1, 100, lost()), T0);
        let actions = run_to_attempt(&mut book, T0 + 10_000, 100);
        assert!(matches!(actions[..], [ReconnectAction::Attempt { check_memory: true, .. }]));
        assert_eq!(
            book.attempt_finished(1, AttemptOutcome::LowMemory { critical: true }, T0 + 10_500),
            Some(ReconnectNotice::LowMemory { user_id: 1, critical: true })
        );
        assert_eq!(phase(&book, 1), Some("waitingForMemory"));

        run_to_attempt(&mut book, T0 + 20_500, 100);
        // Avisa uma vez só, e a tentativa continua a mesma.
        assert_eq!(book.attempt_finished(1, AttemptOutcome::LowMemory { critical: true }, T0 + 21_000), None);
        assert_eq!(book.views()[0].attempt, 1);

        let later = T0 + 10_500 + RECONNECT_MEMORY_WAIT_MAX_MS;
        let actions = run_to_attempt(&mut book, later, 100);
        assert!(matches!(actions[..], [ReconnectAction::Attempt { check_memory: false, .. }]));
    }

    #[test]
    fn try_now_does_not_wait_for_memory() {
        let mut book = ReconnectBook::new();
        book.on_drop(dropped(1, 100, lost()), T0);
        run_to_attempt(&mut book, T0 + 10_000, 100);
        book.attempt_finished(1, AttemptOutcome::LowMemory { critical: true }, T0 + 10_500);
        assert!(book.try_now(1, T0 + 11_000));
        let actions = run_to_attempt(&mut book, T0 + 11_000, 100);
        assert!(matches!(actions[..], [ReconnectAction::Attempt { check_memory: false, .. }]));
    }

    /// Falta de memória derruba o cliente novo ainda carregando. Isso era lido
    /// como "a pessoa fechou" e a reconexão parava de vez.
    #[test]
    fn a_relaunched_client_that_dies_while_loading_is_another_attempt() {
        let mut book = ReconnectBook::new();
        book.on_drop(dropped(1, 100, lost()), T0);
        run_to_attempt(&mut book, T0 + 10_000, 100);
        book.attempt_finished(1, AttemptOutcome::Launched { pid: 300 }, T0 + 20_000);
        let (_, notices) = book.tick(T0 + 30_000, |_, _| ReconnectObservation {
            watched_exited: true,
            watched_in_game: false,
            ..open(300)
        });
        assert_eq!(
            notices,
            vec![ReconnectNotice::Scheduled {
                user_id: 1,
                attempt: 2,
                in_ms: reconnect_backoff_ms(2)
            }]
        );
    }

    /// Relato do dono (14/11/2026, 05:03): o cliente de uma conta morto no
    /// jogo (taskkill) foi relançado; esse cliente novo, morto 4 s depois,
    /// ainda carregando (sem o log achado), virava "Not reconnecting: the
    /// client was closed" na passada seguinte e a conta não voltava mais.
    #[test]
    fn a_relaunched_client_killed_while_loading_keeps_the_reconnect_going() {
        let mut book = ReconnectBook::new();
        book.on_drop(dropped(1, 100, drop_of(DropKind::Crashed, None)), T0);
        run_to_attempt(&mut book, T0 + 10_000, 100);
        book.attempt_finished(1, AttemptOutcome::Launched { pid: 300 }, T0 + 15_000);
        // Morto carregando: o retrato do monitor ainda o mostra, ou já não o
        // mostra (o tracker o esqueceu). Os dois casos são o mesmo.
        let killed_seen = |_: i64, _: Option<u32>| ReconnectObservation {
            watched_exited: true,
            watched_log_found: false,
            tracked_pid: None,
            ..open(300)
        };
        let (_, notices) = book.tick(T0 + 19_000, killed_seen);
        assert_eq!(
            notices,
            vec![ReconnectNotice::Scheduled {
                user_id: 1,
                attempt: 2,
                in_ms: reconnect_backoff_ms(2)
            }]
        );
        assert_eq!(book.views()[0].error.as_deref(), Some(RECONNECT_ERROR_CLOSED_WHILE_LOADING));
        for at in [T0 + 21_000, T0 + 40_000] {
            let (actions, notices) = book.tick(at, killed_seen);
            assert!(actions.is_empty() && notices.is_empty(), "never stopped as closed by the user: {notices:?}");
        }
        let (actions, _) = book.tick(T0 + 19_000 + reconnect_backoff_ms(2), killed_seen);
        assert!(matches!(actions[..], [ReconnectAction::Attempt { attempt: 2, .. }]));

        // E de novo: cada cliente morto carregando é só mais uma tentativa.
        book.attempt_finished(1, AttemptOutcome::Launched { pid: 400 }, T0 + 60_000);
        let killed_again = |_: i64, _: Option<u32>| ReconnectObservation {
            watched_exited: true,
            tracked_pid: None,
            ..open(400)
        };
        book.tick(T0 + 62_000, killed_again);
        assert!(book.tick(T0 + 64_000, killed_again).1.is_empty());
        let (actions, _) = book.tick(T0 + 62_000 + reconnect_backoff_ms(3), killed_again);
        assert!(matches!(actions[..], [ReconnectAction::Attempt { attempt: 3, .. }]));
    }

    /// Relançado que não entrou em 2 min (preso carregando) e morre na espera
    /// da próxima tentativa: também não é a pessoa fechando.
    #[test]
    fn a_relaunch_stuck_loading_that_dies_while_waiting_is_not_closed_by_the_user() {
        let mut book = ReconnectBook::new();
        book.on_drop(dropped(1, 100, lost()), T0);
        run_to_attempt(&mut book, T0 + 10_000, 100);
        book.attempt_finished(1, AttemptOutcome::Launched { pid: 300 }, T0 + 20_000);
        let timed_out = T0 + 20_000 + RECONNECT_JOIN_TIMEOUT_MS;
        let (_, notices) = book.tick(timed_out, |_, _| open(300));
        assert!(matches!(notices[..], [ReconnectNotice::Scheduled { attempt: 2, .. }]));
        let died = |_: i64, _: Option<u32>| ReconnectObservation {
            watched_exited: true,
            tracked_pid: None,
            ..open(300)
        };
        assert!(book.tick(timed_out + 2_000, died).1.is_empty());
        assert_eq!(book.tick(timed_out + reconnect_backoff_ms(2), died).0.len(), 1);
    }

    /// A entrada do relançado falhou (lida no log, sem ter entrado) e o
    /// cliente fecha em seguida: segue reconectando. O mesmo vale para o
    /// primeiro launch, antes de qualquer reconexão.
    #[test]
    fn a_client_whose_join_failed_and_then_closed_keeps_reconnecting() {
        let join_failed = |pid: u32, never_joined: bool| ReconnectDrop {
            pid: Some(pid),
            pace: AttemptPace::Normal,
            never_joined,
            ..dropped(1, pid, join_failure_drop(Some(279), T0).0)
        };
        let closed = |pid: u32| {
            move |_: i64, _: Option<u32>| ReconnectObservation {
                watched_exited: true,
                tracked_pid: None,
                ..open(pid)
            }
        };

        // Relançado pela reconexão: o aviso chega pelo vigia (`never_joined`)
        // ou pelo monitor sem o sinal do log; a tentativa não tinha entrado.
        for never_joined in [true, false] {
            let mut book = ReconnectBook::new();
            book.on_drop(dropped(1, 100, lost()), T0);
            run_to_attempt(&mut book, T0 + 10_000, 100);
            book.attempt_finished(1, AttemptOutcome::Launched { pid: 300 }, T0 + 15_000);
            let notice = book.on_drop(join_failed(300, never_joined), T0 + 20_000);
            assert!(matches!(notice, Some(ReconnectNotice::Scheduled { attempt: 2, .. })));
            assert!(book.tick(T0 + 22_000, closed(300)).1.is_empty(), "never_joined={never_joined}");
            assert_eq!(book.tick(T0 + 20_000 + reconnect_backoff_ms(2), closed(300)).0.len(), 1);
        }

        // Primeiro launch: a queda vem do vigia, com `never_joined`.
        let mut book = ReconnectBook::new();
        let notice = book.on_drop(join_failed(100, true), T0);
        assert!(matches!(notice, Some(ReconnectNotice::Scheduled { attempt: 1, .. })));
        assert!(book.tick(T0 + 3_000, closed(100)).1.is_empty());
        assert_eq!(book.tick(T0 + 10_000, closed(100)).0.len(), 1);
    }

    #[test]
    fn stop_and_try_now_are_the_users_buttons() {
        let mut book = ReconnectBook::new();
        book.on_drop(dropped(1, 100, lost()), T0);
        assert!(book.try_now(1, T0 + 1_000));
        assert_eq!(run_to_attempt(&mut book, T0 + 1_000, 100).len(), 1, "no 10 s wait");
        // Parar no meio da tentativa: o resultado dela é ignorado.
        assert!(book.stop(1));
        assert_eq!(book.attempt_finished(1, AttemptOutcome::Launched { pid: 3 }, T0 + 2_000), None);
        assert!(book.views().is_empty());
        assert!(!book.stop(1));

        // Depois de parar (o Roblox não deixava voltar), "Tentar de novo"
        // recomeça a contagem.
        book.on_drop(dropped(2, 200, lost()), T0);
        let mut now = T0;
        for attempt in 1..=3 {
            now += reconnect_backoff_ms(attempt);
            run_to_attempt(&mut book, now, 200);
            book.attempt_finished(2, AttemptOutcome::Failed("x".into()), now);
        }
        now += reconnect_backoff_ms(4);
        run_to_attempt(&mut book, now, 200);
        book.attempt_finished(2, AttemptOutcome::Stop(ReconnectStopReason::NoAccess, Some("x".into())), now);
        assert!(book.try_now(2, now));
        let view = &book.views()[0];
        assert_eq!((view.phase, view.attempt, view.error.clone()), ("waiting", 1, None));
    }

    #[test]
    fn a_banned_account_has_no_try_again() {
        let mut book = ReconnectBook::new();
        book.on_drop(dropped(1, 100, lost()), T0);
        run_to_attempt(&mut book, T0 + 10_000, 100);
        book.attempt_finished(
            1,
            AttemptOutcome::Stop(ReconnectStopReason::Banned, None),
            T0 + 11_000,
        );
        assert!(!book.try_now(1, T0 + 12_000));
    }

    #[test]
    fn a_drop_with_no_way_back_stops_for_good() {
        let refused = drop_of(DropKind::Disconnected, Some(DropReason::NoAccess));

        let mut book = ReconnectBook::new();
        let notice = book.on_drop(dropped(1, 100, refused.clone()), T0);
        assert_eq!(
            notice,
            Some(ReconnectNotice::Stopped {
                user_id: 1,
                reason: ReconnectStopReason::NoAccess
            })
        );
        assert!(run_to_attempt(&mut book, T0 + 600_000, 100).is_empty(), "never retries");

        // Chegando depois de outra linha da mesma queda, também para.
        let mut book = ReconnectBook::new();
        book.on_drop(dropped(2, 200, lost()), T0);
        book.on_drop(dropped(2, 200, refused.clone()), T0 + 500);
        assert_eq!(book.views()[0].reason, Some(ReconnectStopReason::NoAccess));

        // O cliente relançado foi recusado: não gasta as outras tentativas.
        let mut book = ReconnectBook::new();
        book.on_drop(dropped(3, 300, lost()), T0);
        run_to_attempt(&mut book, T0 + 10_000, 300);
        book.attempt_finished(3, AttemptOutcome::Launched { pid: 301 }, T0 + 12_000);
        let notice = book.on_drop(dropped(3, 301, refused), T0 + 20_000);
        assert_eq!(
            notice,
            Some(ReconnectNotice::Stopped {
                user_id: 3,
                reason: ReconnectStopReason::NoAccess
            })
        );
    }

    #[test]
    fn a_new_drop_of_a_new_client_starts_over_after_a_final_state() {
        let mut book = ReconnectBook::new();
        book.on_drop(
            dropped(1, 100, drop_of(DropKind::Disconnected, Some(DropReason::JoinedElsewhere))),
            T0,
        );
        // A mesma queda de novo: nada muda.
        assert_eq!(book.on_drop(dropped(1, 100, lost()), T0 + 1_000), None);
        // A pessoa abriu a conta de novo e ela caiu: reconexão nova.
        let notice = book.on_drop(dropped(1, 400, lost()), T0 + 60_000);
        assert!(matches!(notice, Some(ReconnectNotice::Scheduled { attempt: 1, .. })));
    }

    #[test]
    fn active_means_something_still_in_progress() {
        let mut book = ReconnectBook::new();
        assert!(!book.is_active());
        book.on_drop(dropped(1, 100, lost()), T0);
        assert!(book.is_active());
        book.on_drop(
            dropped(1, 100, drop_of(DropKind::Disconnected, Some(DropReason::JoinedElsewhere))),
            T0,
        );
        assert!(!book.is_active(), "a stopped reconnect is only shown");
    }

    #[test]
    fn the_view_carries_what_the_session_page_shows() {
        let mut book = ReconnectBook::new();
        book.on_drop(dropped(1, 100, lost()), T0);
        let json = serde_json::to_value(book.views()).unwrap();
        assert_eq!(json[0]["userId"], 1);
        assert_eq!(json[0]["phase"], "waiting");
        assert_eq!(json[0]["attempt"], 1);
        assert!(json[0].get("maxAttempts").is_none(), "there is no attempt cap any more");
        assert_eq!(json[0]["nextAttemptAtMs"], T0 + 10_000);
        assert_eq!(json[0]["drop"]["code"], 277);
        assert!(json[0]["reason"].is_null());
    }

    #[test]
    fn the_option_follows_the_account_then_the_default() {
        assert!(!reconnect_enabled(None, false));
        assert!(reconnect_enabled(None, true));
        assert!(reconnect_enabled(Some("true"), false));
        assert!(!reconnect_enabled(Some("false"), true));
        assert!(reconnect_enabled(Some(""), true), "empty field follows the default");
    }

    /// Grátis desde 05/12/2026: com ou sem licença (nas duas builds), vale a
    /// escolha gravada, inclusive a da época do PRO.
    #[test]
    fn without_a_license_the_saved_choice_decides() {
        for forced in [Some(false), Some(true), None] {
            crate::license::set_test_pro(forced);
            assert!(reconnect_enabled_now(Some("true"), false));
            assert!(reconnect_enabled_now(None, true), "the saved default");
            assert!(!reconnect_enabled_now(Some("false"), true));
        }
        crate::license::set_test_pro(None);
    }
}

#[cfg(test)]
mod auto_reconnect_target_tests {
    use super::*;

    fn launched(private: bool) -> LaunchedTarget {
        LaunchedTarget {
            place_id: 10,
            job_id: if private { "vip:CODE".into() } else { "job-a".into() },
            launch_data: "data".into(),
            join_vip: false,
            link_code: String::new(),
            private,
        }
    }

    fn seen(place_id: i64, job: Option<&str>) -> JoinedDestination {
        JoinedDestination {
            place_id,
            job_id: job.map(String::from),
            ..JoinedDestination::default()
        }
    }

    const GUID_A: &str = "aaaaaaaa-1111-2222-3333-444444444444";
    const GUID_B: &str = "bbbbbbbb-1111-2222-3333-444444444444";

    /// O que o laço passa com a opção no padrão (mesmo servidor).
    fn target_of(
        launched: Option<&LaunchedTarget>,
        seen: Option<&JoinedDestination>,
        kind: DropKind,
    ) -> Option<ReconnectTarget> {
        reconnect_target(launched, seen, kind, true)
    }

    #[test]
    fn a_public_server_goes_back_to_the_place_and_job_in_the_log() {
        let t = target_of(Some(&launched(false)), Some(&seen(10, Some("job-b"))), DropKind::Disconnected).unwrap();
        assert_eq!((t.place_id, t.job_id.as_str(), t.launch_data.as_str()), (10, "job-b", "data"));
        assert!(!t.join_vip && t.link_code.is_empty());
        assert_eq!(t.by_game, None);
    }

    /// Duas mudanças de 31/10/2026: depois de um teleporte para outro place o
    /// destino é o jogo que o app abriu (sem Job ID, com o launch data dele),
    /// não o servidor onde o jogo largou a conta — entrar direto nele o
    /// Roblox costuma recusar ("you don't have permission").
    #[test]
    fn after_a_teleport_to_another_place_it_rejoins_the_launched_game_without_a_job() {
        let t = target_of(Some(&launched(false)), Some(&seen(20, Some("job-c"))), DropKind::Kicked).unwrap();
        assert_eq!((t.place_id, t.job_id.as_str(), t.launch_data.as_str()), (10, "", "data"));
        assert!(!t.join_vip && !t.private && t.link_code.is_empty());
        assert_eq!(t.by_game, Some(RejoinByGame::Teleported));
        // A queda por servidor fechado tem o mesmo destino (e o mesmo motivo).
        let t = target_of(Some(&launched(false)), Some(&seen(20, Some("job-c"))), DropKind::ServerShutdown).unwrap();
        assert_eq!((t.place_id, t.job_id.as_str()), (10, ""));
        assert_eq!(t.by_game, Some(RejoinByGame::Teleported));
    }

    #[test]
    fn without_a_launch_the_log_place_is_all_there_is_and_the_launch_data_is_empty() {
        let t = target_of(None, Some(&seen(20, Some("job-c"))), DropKind::Disconnected).unwrap();
        assert_eq!((t.place_id, t.job_id.as_str(), t.launch_data.as_str()), (20, "job-c", ""));
        assert_eq!(t.by_game, None);
    }

    /// O log só traz o Job ID e o place (sem marca de servidor reservado): o
    /// único sinal de salto dentro do mesmo place é o app ter pedido um
    /// servidor (GUID) e o log mostrar outro.
    #[test]
    fn a_hop_to_another_server_of_the_same_place_is_seen_when_the_app_asked_for_one() {
        let mut asked = launched(false);
        asked.job_id = GUID_A.into();
        let t = target_of(Some(&asked), Some(&seen(10, Some(GUID_B))), DropKind::Disconnected).unwrap();
        assert_eq!((t.place_id, t.job_id.as_str(), t.launch_data.as_str()), (10, "", "data"));
        assert_eq!(t.by_game, Some(RejoinByGame::Teleported));

        // Mesmo servidor do pedido: volta para ele.
        let t = target_of(Some(&asked), Some(&seen(10, Some(GUID_A))), DropKind::Disconnected).unwrap();
        assert_eq!(t.job_id, GUID_A);
        assert_eq!(t.by_game, None);

        // Sem servidor pedido (o Roblox escolheu): não dá para saber, fica o do log.
        let mut matchmade = launched(false);
        matchmade.job_id = String::new();
        let t = target_of(Some(&matchmade), Some(&seen(10, Some(GUID_B))), DropKind::Disconnected).unwrap();
        assert_eq!(t.job_id, GUID_B);
        assert_eq!(t.by_game, None);

        // Pedido que não é um GUID (texto livre): não se compara.
        let t = target_of(Some(&launched(false)), Some(&seen(10, Some(GUID_B))), DropKind::Disconnected).unwrap();
        assert_eq!(t.job_id, GUID_B);
    }

    #[test]
    fn the_option_off_never_carries_a_job() {
        let off = |launched: Option<&LaunchedTarget>, seen: Option<&JoinedDestination>, kind| {
            reconnect_target(launched, seen, kind, false).unwrap()
        };
        let t = off(Some(&launched(false)), Some(&seen(10, Some("job-b"))), DropKind::Disconnected);
        assert_eq!((t.place_id, t.job_id.as_str(), t.launch_data.as_str()), (10, "", "data"));
        assert_eq!(t.by_game, Some(RejoinByGame::SettingOff));

        // Sem log: o servidor que o app pediu também fica de fora.
        let t = off(Some(&launched(false)), None, DropKind::Crashed);
        assert_eq!((t.place_id, t.job_id.as_str()), (10, ""));
        assert_eq!(t.by_game, Some(RejoinByGame::SettingOff));

        // Só o log, sem launch: o place do log, sem servidor.
        let t = off(None, Some(&seen(20, Some("job-c"))), DropKind::Kicked);
        assert_eq!((t.place_id, t.job_id.as_str()), (20, ""));

        // Nada para dizer quando já não havia servidor a evitar.
        let t = off(Some(&launched(false)), Some(&seen(10, Some("job-b"))), DropKind::ServerShutdown);
        assert_eq!((t.job_id.as_str(), t.by_game), ("", None));
        let mut matchmade = launched(false);
        matchmade.job_id = String::new();
        assert_eq!(off(Some(&matchmade), None, DropKind::Crashed).by_game, None);
    }

    #[test]
    fn a_private_server_uses_the_same_launch_data_and_never_a_made_up_link() {
        let t = target_of(Some(&launched(true)), Some(&seen(20, Some("reserved"))), DropKind::Disconnected).unwrap();
        assert_eq!(t.place_id, 10);
        assert_eq!(t.job_id, "vip:CODE");
        assert_eq!(t.launch_data, "data");
        assert!(t.private);
        assert_eq!(t.by_game, None);
    }

    #[test]
    fn a_private_server_ignores_the_option_and_the_teleport() {
        for same_server in [true, false] {
            let t = reconnect_target(Some(&launched(true)), Some(&seen(20, Some("reserved"))), DropKind::Disconnected, same_server)
                .unwrap();
            assert_eq!((t.place_id, t.job_id.as_str(), t.by_game), (10, "vip:CODE", None));
        }
    }

    #[test]
    fn a_server_that_shut_down_goes_to_any_server_of_the_place() {
        let t = target_of(None, Some(&seen(10, Some("gone"))), DropKind::ServerShutdown).unwrap();
        assert_eq!(t.job_id, "");
        let t = target_of(Some(&launched(false)), None, DropKind::ServerShutdown).unwrap();
        assert_eq!(t.job_id, "");
    }

    #[test]
    fn without_a_log_it_is_what_the_app_launched_and_without_both_nothing() {
        let t = target_of(Some(&launched(false)), None, DropKind::Crashed).unwrap();
        assert_eq!((t.place_id, t.job_id.as_str()), (10, "job-a"));
        assert_eq!(target_of(None, None, DropKind::Crashed), None);
    }

    // ── Servidor recusado: a tentativa seguinte entra pelo jogo ──────────────

    const T0: i64 = 1_791_000_000_000;

    fn drop_lost() -> ClientDrop {
        ClientDrop {
            kind: DropKind::Disconnected,
            reason: Some(DropReason::ConnectionLost),
            code: Some(277),
            message: None,
            since_ms: T0,
        }
    }

    /// A conta ligada, com o cliente `pid` aberto e o log achado.
    fn watching(pid: u32) -> ReconnectObservation {
        ReconnectObservation {
            enabled: true,
            tracked_pid: Some(pid),
            watched_log_found: true,
            ..Default::default()
        }
    }

    fn public_target() -> ReconnectTarget {
        ReconnectTarget {
            place_id: 10,
            job_id: "job-b".into(),
            launch_data: "data".into(),
            join_vip: false,
            link_code: String::new(),
            private: false,
            by_game: None,
        }
    }

    fn drop_input(target: ReconnectTarget) -> ReconnectDrop {
        ReconnectDrop {
            user_id: 1,
            pid: Some(100),
            adopted: false,
            drop: drop_lost(),
            enabled: true,
            auto_rejoin: false,
            target: Some(target),
            pace: AttemptPace::Normal,
            error: None,
            never_joined: false,
        }
    }


    /// Leva a conta até a 1ª tentativa e devolve o destino dela.
    fn first_attempt_target(book: &mut ReconnectBook) -> ReconnectTarget {
        let (actions, _) = book.tick(T0 + 10_000, |_, _| watching(100));
        let ReconnectAction::Attempt { target, .. } = actions.into_iter().next().expect("an attempt");
        target
    }

    #[test]
    fn a_relaunch_that_never_got_in_drops_the_job_for_the_next_attempt() {
        let mut book = ReconnectBook::new();
        book.on_drop(drop_input(public_target()), T0);
        assert_eq!(first_attempt_target(&mut book).job_id, "job-b");
        book.attempt_finished(1, AttemptOutcome::Launched { pid: 200 }, T0 + 11_000);

        // Passam 2 min sem entrar no jogo (com o log achado): tentativa falhou.
        let (_, notices) = book.tick(T0 + 11_000 + RECONNECT_JOIN_TIMEOUT_MS, |_, _| watching(200));
        assert!(matches!(notices[..], [ReconnectNotice::Scheduled { attempt: 2, .. }]));
        let (actions, _) = book.tick(T0 + 11_000 + RECONNECT_JOIN_TIMEOUT_MS + 30_000, |_, _| watching(200));
        let ReconnectAction::Attempt { attempt, target, .. } = actions.into_iter().next().expect("2nd attempt");
        assert_eq!(attempt, 2);
        assert_eq!((target.place_id, target.job_id.as_str(), target.launch_data.as_str()), (10, "", "data"));
        assert_eq!(target.by_game, Some(RejoinByGame::ServerRefused));
    }

    #[test]
    fn a_relaunched_client_that_drops_before_getting_in_also_drops_the_job() {
        let mut book = ReconnectBook::new();
        book.on_drop(drop_input(public_target()), T0);
        first_attempt_target(&mut book);
        book.attempt_finished(1, AttemptOutcome::Launched { pid: 200 }, T0 + 11_000);
        // O cliente novo cai (o erro de permissão do join, por exemplo) sem ter entrado.
        let again = ReconnectDrop {
            pid: Some(200),
            ..drop_input(public_target())
        };
        book.on_drop(again, T0 + 20_000);
        let (actions, _) = book.tick(T0 + 20_000 + 30_000, |_, _| watching(200));
        let ReconnectAction::Attempt { target, .. } = actions.into_iter().next().expect("2nd attempt");
        assert_eq!((target.job_id.as_str(), target.by_game), ("", Some(RejoinByGame::ServerRefused)));
    }

    #[test]
    fn a_relaunch_that_got_in_and_dropped_later_keeps_the_server() {
        let mut book = ReconnectBook::new();
        book.on_drop(drop_input(public_target()), T0);
        first_attempt_target(&mut book);
        book.attempt_finished(1, AttemptOutcome::Launched { pid: 200 }, T0 + 11_000);
        let in_game = |pid| ReconnectObservation {
            watched_in_game: true,
            ..watching(pid)
        };
        book.tick(T0 + 20_000, |_, _| in_game(200));
        let again = ReconnectDrop {
            pid: Some(200),
            ..drop_input(public_target())
        };
        book.on_drop(again, T0 + 40_000);
        let (actions, _) = book.tick(T0 + 40_000 + 30_000, |_, _| watching(200));
        let ReconnectAction::Attempt { target, .. } = actions.into_iter().next().expect("2nd attempt");
        assert_eq!((target.job_id.as_str(), target.by_game), ("job-b", None));
    }

    #[test]
    fn a_launch_that_failed_before_the_client_opened_says_nothing_about_the_server() {
        let mut book = ReconnectBook::new();
        book.on_drop(drop_input(public_target()), T0);
        first_attempt_target(&mut book);
        book.attempt_finished(1, AttemptOutcome::Failed("boom".into()), T0 + 11_000);
        let (actions, _) = book.tick(T0 + 11_000 + 30_000, |_, _| watching(100));
        let ReconnectAction::Attempt { target, .. } = actions.into_iter().next().expect("2nd attempt");
        assert_eq!(target.job_id, "job-b");
    }

    #[test]
    fn a_private_server_keeps_its_target_after_a_failed_attempt() {
        let private = ReconnectTarget {
            job_id: "vip:CODE".into(),
            private: true,
            ..public_target()
        };
        let mut book = ReconnectBook::new();
        book.on_drop(drop_input(private.clone()), T0);
        first_attempt_target(&mut book);
        book.attempt_finished(1, AttemptOutcome::Launched { pid: 200 }, T0 + 11_000);
        book.tick(T0 + 11_000 + RECONNECT_JOIN_TIMEOUT_MS, |_, _| watching(200));
        let (actions, _) = book.tick(T0 + 11_000 + RECONNECT_JOIN_TIMEOUT_MS + 30_000, |_, _| watching(200));
        let ReconnectAction::Attempt { target, .. } = actions.into_iter().next().expect("2nd attempt");
        assert_eq!(target, private);
    }

    #[test]
    fn once_dropped_the_job_never_comes_back_on_later_attempts() {
        let mut book = ReconnectBook::new();
        book.on_drop(drop_input(public_target()), T0);
        first_attempt_target(&mut book);
        let mut now = T0 + 11_000;
        book.attempt_finished(1, AttemptOutcome::Launched { pid: 200 }, now);
        for expected_attempt in 2..=4 {
            now += RECONNECT_JOIN_TIMEOUT_MS;
            book.tick(now, |_, _| watching(200));
            now += 300_000;
            let (actions, _) = book.tick(now, |_, _| watching(200));
            let ReconnectAction::Attempt { attempt, target, .. } = actions.into_iter().next().expect("attempt");
            assert_eq!((attempt, target.job_id.as_str()), (expected_attempt, ""));
            book.attempt_finished(1, AttemptOutcome::Launched { pid: 200 }, now);
        }
    }

    #[test]
    fn every_choice_has_its_own_console_sentence() {
        let lines: Vec<String> = [RejoinByGame::Teleported, RejoinByGame::SettingOff, RejoinByGame::ServerRefused]
            .into_iter()
            .map(|reason| rejoin_by_game_line(reason).render())
            .collect();
        assert!(lines.iter().all(|l| l.contains("game")), "{lines:?}");
        assert_eq!(lines.iter().collect::<std::collections::HashSet<_>>().len(), 3, "{lines:?}");
    }

    #[tokio::test]
    async fn any_http_answer_counts_as_internet() {
        let server = crate::api::endpoints::test_support::mock_server().await;
        let client = reqwest::Client::new();
        // Nada montado: o mock responde 404, e mesmo assim há internet.
        assert!(reachable_at(&client, &format!("{}/reconnect-probe/", server.uri())).await);
        // Porta fechada: erro de rede.
        assert!(!reachable_at(&client, "http://127.0.0.1:9/").await);
    }
}

#[cfg(test)]
mod reconnect_join_failure_tests {
    use super::*;

    const T0: i64 = 1_791_000_000_000;

    /// Ideia 54: o código da entrada que falhou decide o que fazer, pelo mesmo
    /// agrupamento do relatório de quedas (`category_for_code`).
    #[test]
    fn each_join_failure_code_has_its_action() {
        use JoinFailureAction::*;
        let cases: [(Option<u32>, JoinFailureAction); 14] = [
            (None, RetrySoon),
            (Some(279), RetrySoon),
            (Some(277), RetrySoon),
            (Some(517), RetryLater),
            (Some(518), RetryLater),
            (Some(529), RetryLater),
            (Some(773), RetryLater),
            (Some(403), Refused),
            (Some(429), Refused),
            (Some(525), Refused),
            (Some(524), Stop(ReconnectStopReason::NoAccess)),
            (Some(600), Stop(ReconnectStopReason::NoAccess)),
            (Some(268), Stop(ReconnectStopReason::NoAccess)),
            (Some(273), Stop(ReconnectStopReason::JoinedElsewhere)),
        ];
        for (code, action) in cases {
            assert_eq!(join_failure_action(code), action, "{code:?}");
        }
    }

    fn failing(user_id: i64, pid: u32, code: Option<u32>, since_ms: i64) -> WatchedClient {
        WatchedClient {
            user_id,
            pid,
            adopted: Some(false),
            log_found: true,
            join_failure: Some(JoinFailure { code, since_ms }),
            ..Default::default()
        }
    }

    #[test]
    fn a_join_failure_is_reported_once_after_a_short_grace() {
        let mut watch = ClientTroubleWatch::default();
        let c = failing(1, 100, Some(518), T0);
        assert!(watch.observe(&[c.clone()], T0 + 1_000).is_empty(), "the client may retry by itself");
        assert_eq!(
            watch.observe(&[c.clone()], T0 + RECONNECT_JOIN_FAILURE_GRACE_MS),
            vec![(1, 100, ClientTrouble::JoinFailed { code: Some(518) })]
        );
        assert!(watch.observe(&[c], T0 + 60_000).is_empty(), "once per client");
        // Cliente novo da mesma conta: vale de novo.
        assert_eq!(watch.observe(&[failing(1, 101, None, T0)], T0 + 70_000).len(), 1);
    }

    #[test]
    fn only_the_apps_own_clients_that_never_got_in() {
        let mut watch = ClientTroubleWatch::default();
        let later = T0 + 60_000;
        let site = WatchedClient {
            adopted: Some(true),
            ..failing(1, 100, Some(518), T0)
        };
        let joined = WatchedClient {
            joined: true,
            ..failing(2, 200, Some(518), T0)
        };
        let dropped = WatchedClient {
            has_drop: true,
            ..failing(3, 300, Some(518), T0)
        };
        assert!(watch.observe(&[site, joined, dropped], later).is_empty());
        // Cliente que já saiu do tracker: vale o que o vigia lembra dele (do site).
        let gone = WatchedClient {
            adopted: None,
            ..failing(1, 100, Some(518), T0)
        };
        assert!(watch.observe(&[gone], later).is_empty());
    }

    fn checking_book(job: &str) -> ReconnectBook {
        let mut book = ReconnectBook::new();
        let target = ReconnectTarget {
            place_id: 10,
            job_id: job.into(),
            launch_data: String::new(),
            join_vip: false,
            link_code: String::new(),
            private: false,
            by_game: None,
        };
        let first = ReconnectDrop {
            user_id: 1,
            pid: Some(100),
            adopted: false,
            drop: join_failure_drop(Some(277), T0).0,
            enabled: true,
            auto_rejoin: false,
            target: Some(target),
            pace: AttemptPace::Normal,
            error: None,
            never_joined: false,
        };
        book.on_drop(first, T0);
        let observe = |_: i64, _: Option<u32>| ReconnectObservation {
            enabled: true,
            tracked_pid: Some(100),
            watched_log_found: true,
            ..Default::default()
        };
        assert_eq!(book.tick(T0 + 10_000, observe).0.len(), 1);
        book.attempt_finished(1, AttemptOutcome::Launched { pid: 200 }, T0 + 12_000);
        book
    }

    fn failed_join(code: Option<u32>, at: i64) -> ReconnectDrop {
        let (drop, pace, error, _) = trouble_drop(ClientTrouble::JoinFailed { code }, at);
        ReconnectDrop {
            user_id: 1,
            pid: Some(200),
            adopted: false,
            drop,
            enabled: true,
            auto_rejoin: false,
            target: None,
            pace,
            error: Some(error.to_string()),
            never_joined: true,
        }
    }

    /// Antes, a tentativa só falhava depois de 2 min sem entrar no jogo.
    #[test]
    fn a_relaunch_whose_log_says_the_join_failed_is_the_next_attempt_at_once() {
        let mut book = checking_book("job-a");
        let notice = book.on_drop(failed_join(Some(279), T0 + 20_000), T0 + 20_000);
        assert_eq!(
            notice,
            Some(ReconnectNotice::Scheduled {
                user_id: 1,
                attempt: 2,
                in_ms: reconnect_backoff_ms(2)
            })
        );
        let view = &book.views()[0];
        assert_eq!(view.error.as_deref(), Some(RECONNECT_ERROR_JOIN_FAILED));
        // Não entrou: a próxima vai pelo jogo, não pelo servidor.
        let (actions, _) = book.tick(T0 + 20_000 + reconnect_backoff_ms(2), |_, _| ReconnectObservation {
            enabled: true,
            tracked_pid: Some(200),
            watched_log_found: true,
            ..Default::default()
        });
        let ReconnectAction::Attempt { target, .. } = actions.into_iter().next().expect("2nd attempt");
        assert_eq!(target.job_id, "");
    }

    #[test]
    fn a_full_game_waits_longer_and_a_refusal_cools_everything_down() {
        let mut book = checking_book("job-a");
        let notice = book.on_drop(failed_join(Some(518), T0 + 20_000), T0 + 20_000);
        assert_eq!(
            notice,
            Some(ReconnectNotice::Scheduled {
                user_id: 1,
                attempt: 2,
                in_ms: RECONNECT_RETRY_LATER_MS
            })
        );

        let mut book = checking_book("job-a");
        let notice = book.on_drop(failed_join(Some(403), T0 + 20_000), T0 + 20_000);
        assert_eq!(notice, Some(ReconnectNotice::Refused { user_id: 1, wait_ms: 120_000 }));
        assert_eq!(book.views()[0].next_attempt_at_ms, Some(T0 + 20_000 + 120_000));
        assert_eq!(book.views()[0].error.as_deref(), Some(RECONNECT_ERROR_REFUSED));
    }

    #[test]
    fn a_join_the_game_refuses_for_good_stops() {
        let mut book = checking_book("job-a");
        let notice = book.on_drop(failed_join(Some(524), T0 + 20_000), T0 + 20_000);
        assert_eq!(
            notice,
            Some(ReconnectNotice::Stopped {
                user_id: 1,
                reason: ReconnectStopReason::NoAccess
            })
        );
    }

    #[test]
    fn every_join_failure_line_is_a_console_sentence() {
        for code in [None, Some(279), Some(403)] {
            let (_, _, _, line) = trouble_drop(ClientTrouble::JoinFailed { code }, T0);
            assert!(line.render().starts_with("Joining the game failed"), "{code:?}");
        }
    }
}

#[cfg(test)]
mod reconnect_client_trouble_tests {
    use super::*;

    const T0: i64 = 1_791_000_000_000;

    fn ours(user_id: i64, pid: u32) -> WatchedClient {
        WatchedClient {
            user_id,
            pid,
            adopted: Some(false),
            log_found: true,
            ..Default::default()
        }
    }

    /// Cliente travado nunca virava queda: a conta ficava "em jogo" para
    /// sempre, com a janela parada (relato do dono, 14/11/2026).
    #[test]
    fn a_client_frozen_for_five_minutes_counts_as_dropped() {
        let mut watch = ClientTroubleWatch::default();
        let frozen = WatchedClient {
            in_game: true,
            joined: true,
            not_responding: true,
            ..ours(1, 100)
        };
        assert!(watch.observe(&[frozen.clone()], T0).is_empty());
        assert!(watch.observe(&[frozen.clone()], T0 + RECONNECT_HUNG_DROP_MS - 1).is_empty());
        assert_eq!(
            watch.observe(&[frozen.clone()], T0 + RECONNECT_HUNG_DROP_MS),
            vec![(1, 100, ClientTrouble::Hung)]
        );
        assert!(watch.observe(&[frozen], T0 + 2 * RECONNECT_HUNG_DROP_MS).is_empty(), "once");
    }

    #[test]
    fn a_window_that_answers_again_starts_the_count_over() {
        let mut watch = ClientTroubleWatch::default();
        let frozen = WatchedClient {
            not_responding: true,
            ..ours(1, 100)
        };
        watch.observe(&[frozen.clone()], T0);
        watch.observe(&[ours(1, 100)], T0 + 60_000);
        watch.observe(&[frozen.clone()], T0 + 120_000);
        assert!(watch.observe(&[frozen.clone()], T0 + RECONNECT_HUNG_DROP_MS + 1_000).is_empty());
        assert_eq!(watch.observe(&[frozen], T0 + 120_000 + RECONNECT_HUNG_DROP_MS).len(), 1);
    }

    #[test]
    fn a_frozen_website_client_is_never_touched() {
        let mut watch = ClientTroubleWatch::default();
        let site = WatchedClient {
            adopted: Some(true),
            not_responding: true,
            ..ours(1, 100)
        };
        watch.observe(&[site.clone()], T0);
        assert!(watch.observe(&[site], T0 + 10 * RECONNECT_HUNG_DROP_MS).is_empty());
    }

    /// O processo morria carregando o jogo e nada acontecia: o monitor só
    /// chama de queda o cliente que já tinha entrado.
    #[test]
    fn a_client_that_dies_while_loading_counts_as_dropped() {
        let mut watch = ClientTroubleWatch::default();
        watch.observe(&[ours(1, 100)], T0);
        let dead = WatchedClient {
            exited: true,
            adopted: None,
            ..ours(1, 100)
        };
        assert_eq!(watch.observe(&[dead], T0 + 2_000), vec![(1, 100, ClientTrouble::ClosedWhileLoading)]);
    }

    /// Primeiro launch com a reconexão ligada: o cliente morto nos primeiros
    /// segundos, antes de o log ser achado, ficava sem reconexão.
    #[test]
    fn a_client_that_dies_young_before_its_log_is_found_counts_as_dropped() {
        let mut watch = ClientTroubleWatch::default();
        let loading = WatchedClient {
            log_found: false,
            ..ours(1, 100)
        };
        watch.observe(&[loading.clone()], T0);
        let dead = WatchedClient {
            exited: true,
            adopted: None,
            ..loading
        };
        assert_eq!(watch.observe(&[dead.clone()], T0 + 4_000), vec![(1, 100, ClientTrouble::ClosedWhileLoading)]);
        // Morto antes de o vigia o ver vivo: também.
        let mut watch = ClientTroubleWatch::default();
        assert_eq!(watch.observe(&[dead], T0), vec![(1, 100, ClientTrouble::ClosedWhileLoading)]);
    }

    /// Sem log, um cliente aberto há 2 min pode muito bem estar no jogo (a
    /// reconexão o conta como reconectado): fechar depois disso não é queda.
    #[test]
    fn a_client_without_a_log_that_lived_two_minutes_is_not_a_crash() {
        let mut watch = ClientTroubleWatch::default();
        let no_log = WatchedClient {
            log_found: false,
            ..ours(1, 100)
        };
        watch.observe(&[no_log.clone()], T0);
        let dead = WatchedClient { exited: true, ..no_log };
        assert!(watch.observe(&[dead], T0 + RECONNECT_JOIN_TIMEOUT_MS).is_empty());
    }

    #[test]
    fn closing_by_the_app_leaving_or_joining_is_not_a_crash() {
        let cases = [
            WatchedClient {
                closed_by_app: true,
                ..ours(1, 100)
            },
            WatchedClient { left: true, ..ours(2, 200) },
            WatchedClient { joined: true, ..ours(4, 400) },
            WatchedClient {
                has_drop: true,
                ..ours(5, 500)
            },
            WatchedClient {
                adopted: Some(true),
                ..ours(6, 600)
            },
        ];
        let mut watch = ClientTroubleWatch::default();
        let dead: Vec<WatchedClient> = cases.into_iter().map(|c| WatchedClient { exited: true, ..c }).collect();
        assert!(watch.observe(&dead, T0).is_empty());
    }

    #[test]
    fn each_trouble_has_its_error_and_console_sentence() {
        let (drop, pace, error, line) = trouble_drop(ClientTrouble::Hung, T0);
        assert_eq!((drop.kind, pace, error), (DropKind::Crashed, AttemptPace::Normal, RECONNECT_ERROR_NOT_RESPONDING));
        assert!(line.render().contains("stopped responding"));
        let (drop, _, error, line) = trouble_drop(ClientTrouble::ClosedWhileLoading, T0);
        assert_eq!((drop.kind, error), (DropKind::Crashed, RECONNECT_ERROR_CLOSED_WHILE_LOADING));
        assert!(line.render().contains("while loading"));
    }

    /// O travado vira reconexão: a tentativa sai mesmo com o log dizendo "em
    /// jogo" (o laço não conta janela travada como em jogo), e o Roblox matar
    /// o cliente travado no meio da espera não é "a pessoa fechou".
    #[test]
    fn a_frozen_client_is_reconnected_even_if_roblox_kills_it_meanwhile() {
        let mut book = ReconnectBook::new();
        let (drop, pace, error, _) = trouble_drop(ClientTrouble::Hung, T0);
        let input = ReconnectDrop {
            user_id: 1,
            pid: Some(100),
            adopted: false,
            drop,
            enabled: true,
            auto_rejoin: false,
            target: Some(ReconnectTarget {
                place_id: 10,
                job_id: String::new(),
                launch_data: String::new(),
                join_vip: false,
                link_code: String::new(),
                private: false,
                by_game: None,
            }),
            pace,
            error: Some(error.to_string()),
            never_joined: false,
        };
        assert!(matches!(book.on_drop(input, T0), Some(ReconnectNotice::Scheduled { attempt: 1, .. })));
        let killed = |_: i64, _: Option<u32>| ReconnectObservation {
            enabled: true,
            watched_exited: true,
            ..Default::default()
        };
        assert!(book.tick(T0 + 5_000, killed).1.is_empty(), "not stopped as closed by the user");
        assert_eq!(book.tick(T0 + 10_000, killed).0.len(), 1);
        assert_eq!(book.views()[0].error.as_deref(), Some(RECONNECT_ERROR_NOT_RESPONDING));
    }
}

#[cfg(test)]
mod reconnect_resume_tests {
    use super::*;

    const T0: i64 = 1_791_000_000_000;

    fn target() -> ReconnectTarget {
        ReconnectTarget {
            place_id: 10,
            job_id: "vip:CODE".into(),
            launch_data: "data".into(),
            join_vip: true,
            link_code: "link".into(),
            private: true,
            by_game: Some(RejoinByGame::ServerRefused),
        }
    }

    fn drop_input(user_id: i64, pid: u32, kind: DropKind, reason: Option<DropReason>) -> ReconnectDrop {
        ReconnectDrop {
            user_id,
            pid: Some(pid),
            adopted: false,
            drop: ClientDrop {
                kind,
                reason,
                code: Some(277),
                message: Some("Lost connection".into()),
                since_ms: T0,
            },
            enabled: true,
            auto_rejoin: false,
            target: Some(target()),
            pace: AttemptPace::Normal,
            error: None,
            never_joined: false,
        }
    }

    /// Duas contas reconectando e uma parada (só aparece na tela).
    fn book_with_work() -> ReconnectBook {
        let mut book = ReconnectBook::new();
        book.on_drop(drop_input(1, 100, DropKind::Disconnected, Some(DropReason::ConnectionLost)), T0);
        book.on_drop(drop_input(2, 200, DropKind::Crashed, None), T0);
        book.on_drop(drop_input(3, 300, DropKind::Disconnected, Some(DropReason::JoinedElsewhere)), T0);
        // A conta 2 já está na 3ª tentativa.
        for at in [T0 + 10_000, T0 + 40_000] {
            book.tick(at, |_, _| ReconnectObservation {
                enabled: true,
                ..Default::default()
            });
            book.attempt_finished(2, AttemptOutcome::Failed("boom".into()), at);
        }
        book
    }

    /// Reabrir o app (ou ele cair) esquecia as reconexões em andamento.
    #[test]
    fn the_reconnects_in_progress_survive_a_restart() {
        let book = book_with_work();
        let saved = SavedReconnects {
            version: RECONNECT_STATE_VERSION,
            saved_at_ms: T0 + 50_000,
            entries: book.saved_entries(),
        };
        assert_eq!(saved.entries.iter().map(|s| s.user_id).collect::<Vec<_>>(), vec![1, 2], "stopped ones stay out");
        let text = serde_json::to_string(&saved).unwrap();
        let read: SavedReconnects = serde_json::from_str(&text).unwrap();
        assert_eq!(read, saved);

        let now = T0 + 5 * 60_000;
        let mut fresh = ReconnectBook::new();
        assert_eq!(fresh.restore(&read, now), vec![1, 2]);
        let views = fresh.views();
        assert_eq!(views[1].attempt, 3, "it keeps counting");
        assert_eq!(views[1].error.as_deref(), Some("boom"));
        assert!(views.iter().all(|v| v.phase == "waiting"));
        assert!(views.iter().all(|v| v.next_attempt_at_ms == Some(now + RECONNECT_RESUME_MIN_WAIT_MS)));

        // O destino volta inteiro, inclusive o do servidor privado.
        let (actions, _) = fresh.tick(now + RECONNECT_RESUME_MIN_WAIT_MS, |_, _| ReconnectObservation {
            enabled: true,
            watched_exited: true,
            ..Default::default()
        });
        assert_eq!(actions.len(), 2, "the dropped clients are gone: it relaunches, no 'closed by the user'");
        let ReconnectAction::Attempt { target: t, .. } = &actions[0];
        assert_eq!(t, &target());
    }

    #[test]
    fn a_next_try_later_than_the_restart_keeps_its_time() {
        let mut book = ReconnectBook::new();
        let mut saved = SavedReconnects {
            version: RECONNECT_STATE_VERSION,
            saved_at_ms: T0,
            entries: book_with_work().saved_entries(),
        };
        saved.entries[0].next_attempt_at_ms = Some(T0 + 600_000);
        book.restore(&saved, T0 + 1_000);
        assert_eq!(book.views()[0].next_attempt_at_ms, Some(T0 + 600_000));
    }

    #[test]
    fn an_old_or_unknown_file_is_not_resumed() {
        let entries = book_with_work().saved_entries();
        let old = SavedReconnects {
            version: RECONNECT_STATE_VERSION,
            saved_at_ms: T0,
            entries: entries.clone(),
        };
        assert!(ReconnectBook::new().restore(&old, T0 + RECONNECT_RESUME_MAX_AGE_MS + 1).is_empty());
        let other = SavedReconnects {
            version: 99,
            saved_at_ms: T0,
            entries,
        };
        assert!(ReconnectBook::new().restore(&other, T0 + 1_000).is_empty());
    }

    #[test]
    fn an_account_already_reconnecting_is_not_doubled() {
        let saved = SavedReconnects {
            version: RECONNECT_STATE_VERSION,
            saved_at_ms: T0,
            entries: book_with_work().saved_entries(),
        };
        let mut book = ReconnectBook::new();
        book.on_drop(drop_input(1, 900, DropKind::Disconnected, Some(DropReason::ConnectionLost)), T0 + 1_000);
        assert_eq!(book.restore(&saved, T0 + 2_000), vec![2]);
    }

    /// Só o cliente que o próprio app abriu (o mesmo PID, a mesma conta) volta
    /// a ser do app; cliente do site continua intocável.
    #[test]
    fn only_the_apps_own_dropped_client_is_taken_back() {
        let saved = SavedReconnects {
            version: RECONNECT_STATE_VERSION,
            saved_at_ms: T0,
            entries: book_with_work().saved_entries(),
        };
        let tracked = [(1, 100, true), (2, 777, true), (5, 200, true)];
        assert_eq!(clients_to_reclaim(&saved, &tracked), vec![(1, 100)]);
        // Já do app (não adotado): nada a fazer.
        assert!(clients_to_reclaim(&saved, &[(1, 100, false)]).is_empty());
    }

    #[test]
    fn the_file_is_written_whole_and_removed_when_nothing_is_pending() {
        let dir = std::env::temp_dir().join(format!("ram-reconnect-{}-{}", std::process::id(), T0));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(RECONNECT_STATE_FILE_NAME);
        let saved = SavedReconnects {
            version: RECONNECT_STATE_VERSION,
            saved_at_ms: T0,
            entries: book_with_work().saved_entries(),
        };
        write_saved_reconnects(&path, &saved).unwrap();
        assert_eq!(read_saved_reconnects(&path), Some(saved.clone()));
        assert!(!path.with_extension("json.tmp").exists());
        // Ilegível: nada a retomar (e nada quebra).
        std::fs::write(&path, "{ not json").unwrap();
        assert_eq!(read_saved_reconnects(&path), None);
        let empty = SavedReconnects {
            entries: Vec::new(),
            ..saved
        };
        write_saved_reconnects(&path, &empty).unwrap();
        assert!(!path.exists());
        write_saved_reconnects(&path, &empty).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Sem licença também (grátis desde 05/12/2026): o `RAMReconnect.json`
    /// gravado na época do PRO é retomado depois da espera.
    #[test]
    fn it_resumes_only_after_the_start_delay() {
        crate::license::set_test_pro(Some(false));
        assert!(!resume_ready(T0, T0 + RECONNECT_RESUME_DELAY_MS - 1));
        assert!(resume_ready(T0, T0 + RECONNECT_RESUME_DELAY_MS));
        assert!(resume_ready(T0, T0 + 10 * RECONNECT_RESUME_DELAY_MS));
        crate::license::set_test_pro(None);
    }

}

/// A reconexão é grátis nas duas builds desde 05/12/2026 (decisão do dono):
/// o laço inteiro compila sem a feature `pro` e nenhum passo pede licença.
#[cfg(test)]
mod reconnect_free_unlock_tests {
    use super::*;

    const T0: i64 = 1_791_000_000_000;

    fn production() -> String {
        // CRLF: a CI (runner Windows) faz checkout assim.
        let source = include_str!("reconnect.rs").replace("\r\n", "\n");
        source.split("\n#[cfg(test)]\nmod auto_reconnect_tests {").next().unwrap().to_string()
    }

    /// Sem licença, uma queda de conta com a opção ligada entra na reconexão
    /// (agenda a tentativa), e a desligada diz "desligada", não "sem PRO".
    #[test]
    fn a_drop_is_scheduled_without_a_license() {
        crate::license::set_test_pro(Some(false));
        let drop = |user_id: i64, enabled: bool| ReconnectDrop {
            user_id,
            pid: Some(4242),
            adopted: false,
            drop: ClientDrop {
                kind: DropKind::Disconnected,
                reason: Some(DropReason::Other),
                code: Some(277),
                message: None,
                since_ms: T0,
            },
            enabled,
            auto_rejoin: false,
            target: Some(ReconnectTarget {
                place_id: 920_587_237,
                job_id: "8b1f7c0e-3a52-4d0b-9f6e-1c2d3e4f5a6b".into(),
                launch_data: String::new(),
                join_vip: false,
                link_code: String::new(),
                private: false,
                by_game: None,
            }),
            pace: AttemptPace::Normal,
            error: None,
            never_joined: false,
        };
        let mut book = ReconnectBook::new();
        let enabled = reconnect_enabled_now(Some("true"), false);
        let (notice, skipped) = book.on_drop_decided(drop(7, enabled), T0);
        assert!(notice.is_some(), "an enabled drop is scheduled without a license");
        assert_eq!(skipped, None);
        let (notice, skipped) = book.on_drop_decided(drop(8, false), T0);
        assert_eq!((notice, skipped), (None, Some(NotAttempted::Off)));
        crate::license::set_test_pro(None);
    }

    /// Pelo fonte: nada do laço depende da feature `pro` nem da licença.
    #[test]
    fn the_reconnect_loop_compiles_into_both_builds() {
        let production = production();
        assert!(!production.contains("feature = \"pro\""));
        assert!(!production.contains(concat!("is_pro", "_active")));
        assert!(!production.contains(concat!("require", "_pro")));
        for item in [
            "pub(crate) fn reconnect_after_health_tick(",
            "async fn run_reconnect_attempt(",
            "fn resume_saved_reconnects(",
            "fn persist_reconnects(",
            "fn stop_auto_reconnect(app: tauri::AppHandle, user_id: i64)",
            "fn retry_auto_reconnect(app: tauri::AppHandle, user_id: i64)",
        ] {
            assert_eq!(production.matches(item).count(), 1, "{item}");
        }
    }
}

#[cfg(test)]
mod reconnect_presence_tests {
    use super::*;

    const T0: i64 = 1_791_000_000_000;
    const POLL: i64 = PRESENCE_POLL_MS;

    /// 21/12/2026: a presença virou reserva rara (no mínimo 5 min entre
    /// perguntas; era 90 s, e 30 s antes de 20/12) e a resposta vale por mais
    /// que um intervalo, senão nenhuma contaria. A queda vem do log e do processo.
    #[test]
    fn the_presence_poll_is_rare_and_an_answer_outlives_one_interval() {
        assert!(PRESENCE_POLL_MS >= 300_000, "{PRESENCE_POLL_MS}");
        assert!(PRESENCE_ANSWER_MAX_AGE_MS >= PRESENCE_POLL_MS + 30_000, "{PRESENCE_ANSWER_MAX_AGE_MS}");
    }

    fn reserve() -> PresenceReserveInput {
        PresenceReserveInput {
            check_on: true,
            adopted: false,
            reconnect_on: true,
            auto_rejoin: false,
            has_view: true,
            log_found: false,
            exited: false,
            not_responding: false,
            has_drop: false,
        }
    }

    /// 21/12/2026 (dono: "perguntar o mínimo ao Roblox"): o log e o processo
    /// decidem a queda. A presença só vigia o cliente cujo log NÃO pôde ser lido
    /// — com o log lido, o Roblox nunca é perguntado.
    /// O Roblox responde 401 à presença sem cookie (conferido em 21/12/2026): a reserva lê a
    /// presença de cada conta com o cookie DELA mesma (uma por pedido, nenhuma junta as contas).
    #[test]
    fn the_presence_reserve_reads_each_account_with_its_own_cookie() {
        let source = include_str!("reconnect.rs");
        let production = source.split("\n#[cfg(test)]\nmod ").next().unwrap();
        let start = production.find("async fn fetch_presence_answers(").unwrap();
        let body = &production[start..production[start..].find("\n}\n").unwrap() + start];
        assert!(!body.contains("get_presence_as(None"), "anonymous presence answers 401");
        assert!(body.contains("get_presence_as(Some("));
        assert!(body.contains("get_cookie("));
    }

    #[test]
    fn the_presence_reserve_watches_only_clients_whose_log_cannot_be_read() {
        assert!(presence_reserve_watched(reserve()));
        let never = [
            PresenceReserveInput { log_found: true, ..reserve() },
            PresenceReserveInput { check_on: false, ..reserve() },
            PresenceReserveInput { adopted: true, ..reserve() },
            PresenceReserveInput { reconnect_on: false, ..reserve() },
            PresenceReserveInput { auto_rejoin: true, ..reserve() },
            // Sem retrato do monitor ainda não se sabe se o log foi achado.
            PresenceReserveInput { has_view: false, ..reserve() },
            PresenceReserveInput { exited: true, ..reserve() },
            PresenceReserveInput { not_responding: true, ..reserve() },
            PresenceReserveInput { has_drop: true, ..reserve() },
        ];
        for (i, input) in never.into_iter().enumerate() {
            assert!(!presence_reserve_watched(input), "case {i}");
        }
    }

    /// O cliente sem log que o Roblox deu como fora de jogo vira queda pelo
    /// caminho dos problemas (o monitor de quedas não tem o log para marcá-la).
    #[test]
    fn a_client_roblox_says_left_the_game_is_a_drop_with_no_error_text() {
        let (drop, pace, error, line) = trouble_drop(ClientTrouble::PresenceOut, T0);
        assert_eq!((drop.kind, drop.reason, pace, error), (DropKind::Disconnected, Some(DropReason::Other), AttemptPace::Normal, ""));
        assert!(line.render().contains("not in a game"));
    }

    fn watched(user_id: i64, pid: u32) -> PresenceClient {
        PresenceClient {
            user_id,
            pid,
            watched: true,
        }
    }

    fn says(answers: &[(i64, bool)], at_ms: i64) -> HashMap<i64, PresenceAnswer> {
        answers
            .iter()
            .map(|(uid, in_game)| (*uid, PresenceAnswer { in_game: *in_game, at_ms }))
            .collect()
    }

    /// Vigiado desde T0 e já visto em jogo pelo Roblox; devolve a hora depois
    /// dos 3 min e da resposta "em jogo" (o intervalo passou de 3 min em 21/12).
    fn settled(watch: &mut PresenceWatch, clients: &[PresenceClient]) -> i64 {
        assert!(watch.observe(clients, &HashMap::new(), T0).is_empty());
        let all: Vec<(i64, bool)> = clients.iter().map(|c| (c.user_id, true)).collect();
        assert!(watch.observe(clients, &says(&all, T0 + POLL), T0 + POLL).is_empty());
        (T0 + PRESENCE_MIN_IN_GAME_MS).max(T0 + POLL + 1)
    }

    #[test]
    fn three_answers_in_a_row_out_of_the_game_are_a_drop_once() {
        let mut watch = PresenceWatch::default();
        let clients = [watched(1, 100)];
        let t = settled(&mut watch, &clients);
        assert!(watch.observe(&clients, &says(&[(1, false)], t), t).is_empty());
        assert!(watch.observe(&clients, &says(&[(1, false)], t + POLL), t + POLL).is_empty());
        assert_eq!(watch.observe(&clients, &says(&[(1, false)], t + 2 * POLL), t + 2 * POLL), vec![(1, 100)]);
        assert!(watch.observe(&clients, &says(&[(1, false)], t + 3 * POLL), t + 3 * POLL).is_empty(), "one notice");
        assert!(watch.wanted(t + 3 * POLL).is_empty(), "already reported: not asked again");
    }

    /// Conta com a presença escondida: o Roblox nunca a mostra em jogo, e ela
    /// nunca cai por isto.
    #[test]
    fn an_account_roblox_never_showed_in_game_is_never_dropped() {
        let mut watch = PresenceWatch::default();
        let clients = [watched(1, 100)];
        for round in 0..20 {
            let at = T0 + round * POLL;
            assert!(watch.observe(&clients, &says(&[(1, false)], at), at).is_empty(), "round {round}");
        }
        assert_eq!(watch.wanted(T0 + 20 * POLL), vec![1]);
    }

    #[test]
    fn an_answer_in_game_starts_the_count_over() {
        let mut watch = PresenceWatch::default();
        let clients = [watched(1, 100)];
        let t = settled(&mut watch, &clients);
        watch.observe(&clients, &says(&[(1, false)], t), t);
        watch.observe(&clients, &says(&[(1, false)], t + POLL), t + POLL);
        watch.observe(&clients, &says(&[(1, true)], t + 2 * POLL), t + 2 * POLL);
        assert!(watch.observe(&clients, &says(&[(1, false)], t + 3 * POLL), t + 3 * POLL).is_empty());
        assert!(watch.observe(&clients, &says(&[(1, false)], t + 4 * POLL), t + 4 * POLL).is_empty());
        assert_eq!(watch.observe(&clients, &says(&[(1, false)], t + 5 * POLL), t + 5 * POLL), vec![(1, 100)]);
    }

    /// Erro e 429 não trazem resposta; resposta repetida ou velha não conta.
    #[test]
    fn no_answer_a_repeated_one_or_a_stale_one_count_for_nothing() {
        let mut watch = PresenceWatch::default();
        let clients = [watched(1, 100)];
        let t = settled(&mut watch, &clients);
        let first = says(&[(1, false)], t);
        for pass in 0..10 {
            // A mesma resposta lida em várias passadas de 2 s: um aviso só.
            assert!(watch.observe(&clients, &first, t + pass * 2_000).is_empty());
        }
        assert!(watch.observe(&clients, &HashMap::new(), t + POLL).is_empty(), "the request failed");
        let stale = says(&[(1, false)], t + POLL);
        let late = t + POLL + PRESENCE_ANSWER_MAX_AGE_MS + 1;
        assert!(watch.observe(&clients, &stale, late).is_empty(), "too old to trust");
        assert!(watch.observe(&clients, &says(&[(1, false)], late + POLL), late + POLL).is_empty(), "second");
        assert_eq!(watch.observe(&clients, &says(&[(1, false)], late + 2 * POLL), late + 2 * POLL), vec![(1, 100)]);
    }

    #[test]
    fn the_first_three_minutes_in_the_game_do_not_count() {
        let mut watch = PresenceWatch::default();
        let clients = [watched(1, 100)];
        watch.observe(&clients, &HashMap::new(), T0);
        watch.observe(&clients, &says(&[(1, true)], T0 + 20_000), T0 + 20_000);
        // Respostas "fora" bem espaçadas, todas antes dos 3 minutos no jogo.
        for at in [T0 + 60_000, T0 + 100_000, T0 + 140_000, T0 + 170_000] {
            assert!(at - T0 < PRESENCE_MIN_IN_GAME_MS);
            assert!(watch.observe(&clients, &says(&[(1, false)], at), at).is_empty(), "at +{}s", (at - T0) / 1000);
        }
    }

    /// A presença do Roblox fora do ar responde "offline" para todo mundo:
    /// todas as contas fora de uma vez não derrubam ninguém.
    #[test]
    fn every_account_out_at_once_is_roblox_not_the_accounts() {
        let mut watch = PresenceWatch::default();
        let clients = [watched(1, 100), watched(2, 200), watched(3, 300)];
        let t = settled(&mut watch, &clients);
        for round in 0..6 {
            let at = t + round * POLL;
            let all_out = says(&[(1, false), (2, false), (3, false)], at);
            assert!(watch.observe(&clients, &all_out, at).is_empty(), "round {round}");
        }
        // Duas de três fora, uma em jogo: as duas caem.
        let later = t + 10 * POLL;
        for round in 0..2 {
            let at = later + round * POLL;
            assert!(watch.observe(&clients, &says(&[(1, false), (2, false), (3, true)], at), at).is_empty());
        }
        let at = later + 2 * POLL;
        assert_eq!(
            watch.observe(&clients, &says(&[(1, false), (2, false), (3, true)], at), at),
            vec![(1, 100), (2, 200)]
        );
    }

    #[test]
    fn a_new_client_or_one_that_stopped_being_watched_starts_over() {
        let mut watch = PresenceWatch::default();
        let clients = [watched(1, 100)];
        let t = settled(&mut watch, &clients);
        watch.observe(&clients, &says(&[(1, false)], t), t);
        watch.observe(&clients, &says(&[(1, false)], t + POLL), t + POLL);
        // O cliente caiu pelo log (deixa de ser vigiado) e outro abriu.
        let paused = [PresenceClient { watched: false, ..watched(1, 100) }];
        assert!(watch.observe(&paused, &says(&[(1, false)], t + 2 * POLL), t + 2 * POLL).is_empty());
        assert!(watch.wanted(t + 2 * POLL).is_empty());
        let reopened = [watched(1, 101)];
        for round in 3..12 {
            let at = t + round * POLL;
            assert!(watch.observe(&reopened, &says(&[(1, false)], at), at).is_empty(), "not seen in game yet");
        }
        // Conta que sumiu do tracker é esquecida.
        watch.observe(&[], &HashMap::new(), t + 20 * POLL);
        assert!(watch.wanted(t + 20 * POLL).is_empty());
    }

    /// Cliente recém-aberto ainda não teve o log achado pelo monitor: os
    /// primeiros 3 min vigiado não perguntam nada (o log costuma aparecer em
    /// segundos, e aí ele sai da reserva sem o Roblox ter sido perguntado).
    #[test]
    fn a_client_watched_for_less_than_three_minutes_is_not_asked() {
        let mut watch = PresenceWatch::default();
        let clients = [watched(1, 100)];
        watch.observe(&clients, &HashMap::new(), T0);
        assert!(watch.wanted(T0).is_empty());
        assert!(watch.wanted(T0 + PRESENCE_MIN_IN_GAME_MS - 1).is_empty());
        // O log apareceu antes dos 3 min: sai da reserva e nunca é perguntado.
        let log_found = [PresenceClient { watched: false, ..watched(1, 100) }];
        watch.observe(&log_found, &HashMap::new(), T0 + 10_000);
        assert!(watch.wanted(T0 + 10 * POLL).is_empty());
        // Sem log por 3 min: entra na próxima rodada.
        watch.observe(&clients, &HashMap::new(), T0 + 20_000);
        assert_eq!(watch.wanted(T0 + 20_000 + PRESENCE_MIN_IN_GAME_MS), vec![1]);
    }
}

/// Relato de 05/12/2026 (24 contas em 3 VIPs): a fila de presets segurou a
/// fila de launch por ~45 min e cada conta que caiu ficou em "attempt 1 in
/// 10 s" sem mais nada no Console, com a tela dizendo "Reconnecting". A
/// tentativa voltava `Busy` a cada 5 s em silêncio, e cada volta ainda batia
/// no Roblox (internet + moderação): uma dessas sondas estourou o tempo com o
/// PC carregado e virou "No internet" com 18 clientes jogando.
#[cfg(test)]
mod reconnect_queue_wait_tests {
    use super::*;

    const T0: i64 = 1_791_000_000_000;

    fn lost() -> ClientDrop {
        ClientDrop {
            kind: DropKind::Disconnected,
            reason: Some(DropReason::ConnectionLost),
            code: Some(256),
            message: None,
            since_ms: T0,
        }
    }

    fn dropped(user_id: i64, pid: u32) -> ReconnectDrop {
        ReconnectDrop {
            user_id,
            pid: Some(pid),
            adopted: false,
            drop: lost(),
            enabled: true,
            auto_rejoin: false,
            target: Some(ReconnectTarget {
                place_id: 1,
                job_id: "vip:abc".into(),
                launch_data: String::new(),
                join_vip: true,
                link_code: String::new(),
                private: true,
                by_game: None,
            }),
            pace: AttemptPace::Normal,
            error: None,
            never_joined: false,
        }
    }

    fn open(_: i64, pid: Option<u32>) -> ReconnectObservation {
        ReconnectObservation {
            enabled: true,
            tracked_pid: pid,
            watched_log_found: true,
            ..Default::default()
        }
    }

    fn phase(book: &ReconnectBook, user_id: i64) -> Option<&'static str> {
        book.views().into_iter().find(|v| v.user_id == user_id).map(|v| v.phase)
    }

    fn attempted(actions: &[ReconnectAction]) -> Vec<i64> {
        actions
            .iter()
            .map(|a| match a {
                ReconnectAction::Attempt { user_id, .. } => *user_id,
            })
            .collect()
    }

    /// O trecho de `source` que começa em `start` e vai até o fim da função.
    fn function_body<'a>(source: &'a str, start: &str) -> &'a str {
        let from = source.find(start).unwrap_or_else(|| panic!("{start} sumiu"));
        let body = &source[from..];
        &body[..body.find("\n}\n").expect("fim da função")]
    }

    #[test]
    fn a_busy_launch_queue_is_a_waiting_reason_said_once_on_screen_and_in_the_console() {
        let mut book = ReconnectBook::new();
        book.on_drop(dropped(1, 100), T0);
        book.tick(T0 + 10_000, open);
        assert_eq!(
            book.attempt_finished(1, AttemptOutcome::Busy, T0 + 10_000),
            Some(ReconnectNotice::WaitingForLaunchQueue { user_id: 1 })
        );
        assert_eq!(phase(&book, 1), Some("waitingForLaunchQueue"));
        // A linha do Console (nas duas builds desde 05/12/2026).
        {
            let (level, line) = reconnect_console_line(&ReconnectNotice::WaitingForLaunchQueue { user_id: 1 });
            assert_eq!(level, "info");
            assert!(line.render().contains("launch queue"), "{}", line.render());
        }

        // Continua conferindo, sem repetir a linha e sem gastar tentativa.
        let mut now = T0 + 10_000;
        for step in 1..=20 {
            now += RECONNECT_QUEUE_STAGGER_MS;
            let actions = book.tick(now, open).0;
            assert_eq!(attempted(&actions), vec![1], "poll {step}");
            assert_eq!(book.attempt_finished(1, AttemptOutcome::Busy, now), None, "poll {step}");
        }
        assert_eq!(book.views()[0].attempt, 1);

        // A fila soltou: a tentativa sai e a espera acaba.
        now += RECONNECT_QUEUE_STAGGER_MS;
        book.tick(now, open);
        assert!(matches!(
            book.attempt_finished(1, AttemptOutcome::Launched { pid: 300 }, now + 5_000),
            Some(ReconnectNotice::Relaunched { attempt: 1, .. })
        ));
        assert_eq!(phase(&book, 1), Some("checking"));

        // Uma nova espera pela fila, depois de uma tentativa que falhou, avisa de novo.
        let mut again = ReconnectBook::new();
        again.on_drop(dropped(1, 100), T0);
        again.tick(T0 + 10_000, open);
        again.attempt_finished(1, AttemptOutcome::Busy, T0 + 10_000);
        let due = again.views()[0].next_attempt_at_ms.unwrap();
        again.tick(due, open);
        again.attempt_finished(1, AttemptOutcome::Failed("x".into()), due);
        let due = again.views()[0].next_attempt_at_ms.unwrap();
        assert_eq!(attempted(&again.tick(due, open).0), vec![1]);
        assert_eq!(
            again.attempt_finished(1, AttemptOutcome::Busy, due),
            Some(ReconnectNotice::WaitingForLaunchQueue { user_id: 1 })
        );
    }

    /// O relatório do usuário (Report a problem de 05/12/2026), quedas #2-#9:
    /// oito contas caem entre 17:40:15 e 17:53:43 com um lote de presets
    /// segurando a fila até ~17:56, e todas terminaram "Stopped by the person
    /// after 1 attempt" (ele desistiu de esperar). Replay com os horários do
    /// relatório: cada uma diz na hora que espera a fila, nenhuma gasta
    /// tentativa, e quando a fila solta todas reabrem, uma por vez.
    #[test]
    fn the_reported_evening_replays_waiting_with_a_reason_then_all_reconnect() {
        let at = |h: i64, m: i64, sec: i64| T0 + ((h * 60 + m) * 60 + sec) * 1_000;
        let drops = [
            (9, at(17, 40, 15)),
            (8, at(17, 41, 18)),
            (7, at(17, 45, 36)),
            (6, at(17, 45, 42)),
            (5, at(17, 47, 20)),
            (4, at(17, 50, 10)),
            (3, at(17, 50, 15)),
            (2, at(17, 53, 43)),
        ];
        let queue_free_at = at(17, 56, 5);
        let mut book = ReconnectBook::new();
        let mut waiting_said: Vec<i64> = Vec::new();
        let mut relaunched: Vec<(i64, i64)> = Vec::new();
        let mut now = drops[0].1;
        while now < queue_free_at + 15 * 60_000 && relaunched.len() < drops.len() {
            for (id, when) in drops {
                if when == now {
                    book.on_drop(dropped(id, 100 + id as u32), now);
                }
            }
            for id in attempted(&book.tick(now, open).0) {
                let outcome = if now < queue_free_at {
                    AttemptOutcome::Busy
                } else {
                    AttemptOutcome::Launched { pid: 900 + id as u32 }
                };
                match book.attempt_finished(id, outcome, now) {
                    Some(ReconnectNotice::WaitingForLaunchQueue { user_id }) => waiting_said.push(user_id),
                    Some(ReconnectNotice::Relaunched { user_id, attempt }) => {
                        assert_eq!(attempt, 1, "no attempt spent while the queue was busy");
                        relaunched.push((user_id, now));
                    }
                    Some(other) => panic!("unexpected {other:?}"),
                    None => {}
                }
            }
            if now < queue_free_at {
                for (id, when) in drops {
                    if when + 10_000 < now {
                        assert_eq!(phase(&book, id), Some("waitingForLaunchQueue"), "account {id} says why it waits");
                    }
                }
            }
            now += 1_000;
        }
        waiting_said.sort_unstable();
        assert_eq!(waiting_said, vec![2, 3, 4, 5, 6, 7, 8, 9], "one line each, said once");
        assert_eq!(relaunched.len(), 8, "{relaunched:?}");
        for pair in relaunched.windows(2) {
            assert!(pair[1].1 - pair[0].1 >= RECONNECT_QUEUE_STAGGER_MS);
        }
        assert!(relaunched.last().unwrap().1 - queue_free_at <= 8 * RECONNECT_QUEUE_STAGGER_MS);
    }

    /// Quando a fila solta, as contas que esperavam não pedem o ticket todas
    /// juntas (é o que vira 429/captcha): uma por vez, com intervalo.
    #[test]
    fn accounts_waiting_for_the_queue_leave_it_one_at_a_time() {
        let mut book = ReconnectBook::new();
        for id in 1..=3 {
            book.on_drop(dropped(id, 100 + id as u32), T0);
        }
        let first = book.tick(T0 + 10_000, open).0;
        assert_eq!(attempted(&first), vec![1, 2, 3], "the first try is not held back");
        for id in 1..=3 {
            book.attempt_finished(id, AttemptOutcome::Busy, T0 + 10_000);
        }
        let mut now = T0 + 10_000;
        let mut launched = Vec::new();
        while launched.len() < 3 && now < T0 + 600_000 {
            now += 1_000;
            for id in attempted(&book.tick(now, open).0) {
                launched.push((id, now));
                // A fila está livre agora: cada tentativa abre.
                book.attempt_finished(id, AttemptOutcome::Launched { pid: 900 + id as u32 }, now);
            }
        }
        assert_eq!(launched.len(), 3, "{launched:?}");
        for pair in launched.windows(2) {
            assert!(pair[1].1 - pair[0].1 >= RECONNECT_QUEUE_STAGGER_MS, "spaced out: {launched:?}");
        }
    }

    #[test]
    fn while_waiting_for_the_queue_the_account_is_still_watched() {
        // Voltou sozinha ao jogo.
        let mut book = ReconnectBook::new();
        book.on_drop(dropped(1, 100), T0);
        book.tick(T0 + 10_000, open);
        book.attempt_finished(1, AttemptOutcome::Busy, T0 + 10_000);
        assert_eq!(book.on_recovered(1), Some(ReconnectNotice::BackByItself { user_id: 1 }));

        // A pessoa fechou o cliente que caiu.
        let mut book = ReconnectBook::new();
        book.on_drop(dropped(1, 100), T0);
        book.tick(T0 + 10_000, open);
        book.attempt_finished(1, AttemptOutcome::Busy, T0 + 10_000);
        let (_, notices) = book.tick(T0 + 12_000, |_, _| ReconnectObservation {
            watched_exited: true,
            ..open(1, Some(100))
        });
        assert_eq!(
            notices,
            vec![ReconnectNotice::Stopped { user_id: 1, reason: ReconnectStopReason::ClosedByUser }]
        );

        // Vai para o disco, e "Try now" não fura a fila (outra sequência não roda junto).
        let mut book = ReconnectBook::new();
        book.on_drop(dropped(1, 100), T0);
        book.tick(T0 + 10_000, open);
        book.attempt_finished(1, AttemptOutcome::Busy, T0 + 10_000);
        assert_eq!(book.saved_entries().len(), 1);
        assert!(!book.try_now(1, T0 + 11_000));
        assert!(book.is_active());
    }

    /// A tentativa olha a fila (local, sem rede) antes de qualquer pedido ao
    /// Roblox: com a fila ocupada, nada de sonda de internet nem moderação.
    #[test]
    fn the_attempt_checks_the_launch_queue_before_any_request_to_roblox() {
        let attempt = function_body(include_str!("reconnect.rs"), "async fn run_reconnect_attempt(");
        let peek = attempt.find("launch_sequence_reserved()").expect("peek at the queue");
        let probe = attempt.find("roblox_reachable(").expect("internet probe");
        let moderation = attempt.find("fetch_moderation(").expect("moderation read");
        assert!(peek < probe && peek < moderation);
    }

    /// Uma sonda que estourou o tempo não é "sem internet": só quando todas
    /// falham e nenhum cliente do app está jogando.
    #[test]
    fn no_internet_needs_every_probe_to_fail_and_no_client_playing() {
        assert!(internet_seems_up(&[true], 0));
        assert!(internet_seems_up(&[false, true], 0), "one timeout among answers");
        assert!(internet_seems_up(&[false, false, false], 18), "clients are playing");
        assert!(!internet_seems_up(&[false, false, false], 0));
        assert!(internet_seems_up(&[], 0), "nothing probed: never park");
    }

    /// Relato de 06/12/2026: com ~2,1 GB livres (apertada, não crítica) a
    /// reconexão esperou os 5 min inteiros e entrou bem depois. Apertada
    /// espera até 1 min; crítica (abaixo de 1 GB) até 5 min.
    #[test]
    fn tight_memory_waits_a_minute_and_critical_memory_waits_five() {
        let mut book = ReconnectBook::new();
        book.on_drop(dropped(1, 100), T0);
        book.tick(T0 + 10_000, open);
        assert_eq!(
            book.attempt_finished(1, AttemptOutcome::LowMemory { critical: false }, T0 + 10_000),
            Some(ReconnectNotice::LowMemory { user_id: 1, critical: false })
        );
        let check = |actions: Vec<ReconnectAction>| match actions.as_slice() {
            [ReconnectAction::Attempt { check_memory, .. }] => *check_memory,
            other => panic!("{other:?}"),
        };
        let due = T0 + 10_000 + RECONNECT_MEMORY_RETRY_MS;
        assert!(check(book.tick(due, open).0), "still waiting");
        // Passa a crítica: avisa de novo e o teto vai a 5 min.
        assert_eq!(
            book.attempt_finished(1, AttemptOutcome::LowMemory { critical: true }, due),
            Some(ReconnectNotice::LowMemory { user_id: 1, critical: true })
        );
        let after_a_minute = T0 + 10_000 + RECONNECT_MEMORY_WAIT_TIGHT_MAX_MS + RECONNECT_MEMORY_RETRY_MS;
        assert!(check(book.tick(after_a_minute, open).0), "critical keeps waiting past a minute");
        book.attempt_finished(1, AttemptOutcome::LowMemory { critical: false }, after_a_minute);
        let cap = T0 + 10_000 + RECONNECT_MEMORY_WAIT_MAX_MS;
        assert!(!check(book.tick(cap, open).0), "never more than 5 minutes");

        // Só apertada: abre depois de 1 min.
        let mut book = ReconnectBook::new();
        book.on_drop(dropped(1, 100), T0);
        book.tick(T0 + 10_000, open);
        book.attempt_finished(1, AttemptOutcome::LowMemory { critical: false }, T0 + 10_000);
        let minute = T0 + 10_000 + RECONNECT_MEMORY_WAIT_TIGHT_MAX_MS;
        assert!(!check(book.tick(minute, open).0));
    }

    /// Esperou o máximo pela memória e abre mesmo assim: a pessoa vê por quê.
    #[test]
    fn opening_after_the_memory_wait_cap_says_so() {
        let attempt = function_body(include_str!("reconnect.rs"), "async fn run_reconnect_attempt(");
        assert!(attempt.contains("still low on memory after"));
    }
}
