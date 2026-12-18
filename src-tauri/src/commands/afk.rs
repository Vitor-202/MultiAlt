// AFK mode — manda uma tecla, de tempo em tempo, para a janela de cada conta
// que o usuário colocou no modo. Ver docs/features/afk-mode.md.
//
// Não é detecção de interação: a API do Windows para isso responde pela sessão
// inteira do usuário, nunca por uma janela, então "só envia se aquela conta
// estiver parada" não é uma pergunta que este app possa responder. O que existe
// aqui é envio periódico, e só. (O nome dessa API está na lista de proibições do
// `afk_input_safety_tests`, no fim deste arquivo.)
//
// Duas regras mandam no desenho:
//
// 1. `SendInput` entrega na janela em **primeiro plano**. Para acertar o cliente
//    de uma conta, o ciclo traz aquela janela para frente, manda a tecla, passa
//    para a conta seguinte e só no fim devolve o foco para onde estava. O foco
//    fica fora da janela do usuário o ciclo inteiro — ~0,44 s por conta —, e a
//    tela diz isso com esses números.
// 2. O módulo só **envia** entrada. Ler teclado do usuário é proibido — a trava
//    é o `afk_input_safety_tests`, no fim deste arquivo.

/// Teclas-**base** que o Modo AFK sabe mandar: `(nome, virtual key, estendida)`.
/// Desde 20/11/2026 a tela não oferece mais uma lista: a pessoa clica no campo e
/// aperta a tecla (ou uma combinação com Ctrl, Shift e Alt), e a tela só grava o
/// que este vocabulário consegue enviar. O backend continua recusando qualquer
/// nome fora dele — é o `None` de `afk_key_taps` que impede tecla desconhecida de
/// chegar ao `SendInput`.
///
/// Letras, números, F1–F13 e o teclado numérico entram por `afk_base_keys`; aqui
/// ficam as com nome próprio. As de navegação e as setas são estendidas (sem a
/// marca, o scan code seria o do teclado numérico). Esc **nunca**: é o "cancelar"
/// da captura e o menu do Roblox (Esc + L sai do jogo). Teclas de pontuação
/// (`;`, `[`, `/`...) também ficam fora: o virtual key delas muda com o layout do
/// teclado, e o jogo receberia outra tecla.
const AFK_NAMED_KEYS: &[(&str, u16, bool)] = &[
    ("Enter", 0x0D, false),
    ("Tab", 0x09, false),
    ("Backspace", 0x08, false),
    ("Delete", 0x2E, true),
    ("Insert", 0x2D, true),
    ("Home", 0x24, true),
    ("End", 0x23, true),
    ("PageUp", 0x21, true),
    ("PageDown", 0x22, true),
    ("Up", 0x26, true),
    ("Down", 0x28, true),
    ("Left", 0x25, true),
    ("Right", 0x27, true),
];

/// Modificadores, na ordem em que o nome canônico os escreve e em que descem no
/// envio: Ctrl, Shift, Alt (os do lado esquerdo). Sozinhos também são tecla-base
/// (Shift e Ctrl; o Alt sozinho abre o menu da janela e é recusado). A tecla do
/// Windows não existe aqui: abriria o menu Iniciar por cima do jogo.
const AFK_MODIFIERS: &[(&str, u16)] = &[("Ctrl", 0xA2), ("Shift", 0xA0), ("Alt", 0xA4)];

/// Pares de setas que **se anulam** (ideia 24, 15/10/2026): a primeira tecla é
/// tocada e logo depois a segunda, do mesmo tamanho — conta como atividade, e o
/// personagem termina onde começou. `(virtual key, estendida)` de cada toque:
/// as setas são teclas estendidas, como nas Gravações. A tela os oferece como
/// atalhos ao lado do campo, e valor gravado pela lista antiga continua valendo.
///
/// - `Right+Left`: no controle padrão do Roblox, ← e → giram a câmera — um
///   fio para a direita e o mesmo de volta; o personagem não anda.
/// - `Up+Down`: ↑ e ↓ andam — um passo curto para frente e o mesmo para trás
///   (pode sobrar um fio de diferença com a inércia do personagem).
const AFK_KEY_PAIRS: &[(&str, [(u16, bool); 2])] = &[
    ("Right+Left", [(0x27, true), (0x25, true)]),
    ("Up+Down", [(0x26, true), (0x28, true)]),
];

/// Um toque do Modo AFK: os modificadores descem nesta ordem, a tecla desce,
/// espera, sobe, e os modificadores sobem na ordem inversa.
#[derive(Debug, Clone, PartialEq, Eq)]
struct AfkTap {
    modifiers: Vec<u16>,
    vk: u16,
    extended: bool,
}

impl AfkTap {
    fn plain(vk: u16, extended: bool) -> Self {
        Self { modifiers: Vec::new(), vk, extended }
    }
}

/// Por que uma tecla não pode ser a do Modo AFK. O código vai para a tela (que
/// recusa a tecla capturada com a frase traduzida) e para os casos
/// compartilhados `afkKeyCases.json`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AfkKeyRefusal {
    /// Nenhuma tecla.
    Empty,
    /// Fora do vocabulário, ou combinação malformada.
    Unsupported,
    /// Alt+F4 (com qualquer outro modificador): fecha o cliente.
    ClosesClient,
    /// O Windows fica com ela antes do jogo: Alt+Tab, Alt+Espaço,
    /// Ctrl+Alt+Delete, Alt sozinho e F10 sozinho (menu da janela).
    Reserved,
    /// Só modificadores juntos (Ctrl+Shift...): sem tecla principal.
    ModifiersOnly,
}

impl AfkKeyRefusal {
    #[cfg_attr(not(test), allow(dead_code))]
    fn as_str(self) -> &'static str {
        match self {
            Self::Empty => "empty",
            Self::Unsupported => "unsupported",
            Self::ClosesClient => "closesClient",
            Self::Reserved => "reserved",
            Self::ModifiersOnly => "modifiersOnly",
        }
    }
}

/// O vocabulário inteiro, na ordem que `get_afk_keys` entrega: Espaço, letras,
/// números, as de nome próprio, F1–F13, teclado numérico e os modificadores.
fn afk_base_keys() -> Vec<(String, u16, bool)> {
    let mut keys = vec![("Space".to_string(), 0x20u16, false)];
    keys.extend((b'A'..=b'Z').map(|c| ((c as char).to_string(), u16::from(c), false)));
    keys.extend((b'0'..=b'9').map(|c| ((c as char).to_string(), u16::from(c), false)));
    keys.extend(AFK_NAMED_KEYS.iter().map(|(name, vk, ext)| (name.to_string(), *vk, *ext)));
    // F13 (0x7C, item 12 da referência): o Windows a conhece, teclado comum não tem e
    // o Roblox não usa — conta como atividade sem mexer no personagem.
    keys.extend((1..=13u16).map(|n| (format!("F{n}"), 0x6F + n, false)));
    keys.extend((0..=9u16).map(|n| (format!("Numpad{n}"), 0x60 + n, false)));
    keys.extend(AFK_MODIFIERS.iter().map(|(name, vk)| (name.to_string(), *vk, false)));
    keys
}

/// Os nomes do vocabulário, na ordem de `afk_base_keys`.
fn afk_key_names() -> Vec<String> {
    afk_base_keys().into_iter().map(|(name, _, _)| name).collect()
}

/// Nome canônico e `(virtual key, estendida)` de uma tecla-base, sem diferença
/// de caixa e sem aparar nada (" Space" não é tecla nenhuma).
fn afk_base_key(name: &str) -> Option<(String, u16, bool)> {
    afk_base_keys().into_iter().find(|(listed, _, _)| afk_key_matches(listed, name))
}

/// Índice do modificador em `AFK_MODIFIERS` (`Control` é outro nome do Ctrl).
fn afk_modifier_index(name: &str) -> Option<usize> {
    let name = if name.eq_ignore_ascii_case("Control") { "Ctrl" } else { name };
    AFK_MODIFIERS.iter().position(|(listed, _)| afk_key_matches(listed, name))
}

/// Confere uma tecla gravada (`"Space"`, `"Ctrl+Shift+E"`, `"Right+Left"`) e
/// devolve o nome canônico e os toques, ou o motivo da recusa. A tela roda as
/// mesmas regras (`checkAfkKey`), travadas pelos casos de `afkKeyCases.json`.
fn afk_key_check(key: &str) -> Result<(String, Vec<AfkTap>), AfkKeyRefusal> {
    if key.is_empty() {
        return Err(AfkKeyRefusal::Empty);
    }
    if let Some((name, taps)) = AFK_KEY_PAIRS.iter().find(|entry| afk_key_matches(entry.0, key)) {
        let taps = taps.iter().map(|(vk, ext)| AfkTap::plain(*vk, *ext)).collect();
        return Ok((name.to_string(), taps));
    }
    let parts: Vec<&str> = key.split('+').collect();
    let (base, modifier_names) = parts.split_last().ok_or(AfkKeyRefusal::Unsupported)?;
    let mut held = [false; 3];
    for name in modifier_names {
        let index = afk_modifier_index(name).ok_or(AfkKeyRefusal::Unsupported)?;
        if held[index] {
            return Err(AfkKeyRefusal::Unsupported);
        }
        held[index] = true;
    }
    let (base, vk, extended) = afk_base_key(base).ok_or(AfkKeyRefusal::Unsupported)?;
    let (ctrl, alt) = (held[0], held[2]);
    let any_modifier = held.iter().any(|on| *on);
    if afk_modifier_index(&base).is_some() {
        if any_modifier {
            return Err(AfkKeyRefusal::ModifiersOnly);
        }
        if base == "Alt" {
            return Err(AfkKeyRefusal::Reserved);
        }
    }
    if alt && base == "F4" {
        return Err(AfkKeyRefusal::ClosesClient);
    }
    let reserved = (alt && (base == "Tab" || base == "Space"))
        || (ctrl && alt && base == "Delete")
        || (base == "F10" && !any_modifier);
    if reserved {
        return Err(AfkKeyRefusal::Reserved);
    }
    let on: Vec<&(&str, u16)> = AFK_MODIFIERS.iter().zip(held).filter(|(_, on)| *on).map(|(m, _)| m).collect();
    let modifiers: Vec<u16> = on.iter().map(|(_, vk)| *vk).collect();
    let mut canonical: Vec<&str> = on.iter().map(|(name, _)| *name).collect();
    canonical.push(&base);
    Ok((canonical.join("+"), vec![AfkTap { modifiers, vk, extended }]))
}

/// Os toques que uma tecla gravada manda, em ordem: um para tecla ou
/// combinação, dois para um par de setas. `None` para qualquer coisa que
/// `afk_key_check` recuse: é este `None` que impede tecla de fora de chegar ao
/// `SendInput`.
fn afk_key_taps(key: &str) -> Option<Vec<AfkTap>> {
    afk_key_check(key).ok().map(|(_, taps)| taps)
}

/// Virtual key de uma tecla-**base** do vocabulário. `None` para qualquer outro
/// nome (combinações e pares passam por `afk_key_taps`).
#[cfg_attr(not(test), allow(dead_code))]
fn afk_virtual_key(key: &str) -> Option<u16> {
    afk_base_key(key).map(|(_, vk, _)| vk)
}

/// O nome pedido é esta tecla? Sem diferença de caixa e sem aparar nada:
/// " Space" não é tecla nenhuma.
fn afk_key_matches(listed: &str, asked: &str) -> bool {
    listed.eq_ignore_ascii_case(asked)
}

/// Intervalo entre envios da mesma conta, em segundos (a tela manda minutos e
/// segundos somados). O teto de 2 h é o mesmo da tela (120 min); o piso de 5 s
/// evita sessão que rouba o foco sem parar.
fn clamp_afk_interval_seconds(seconds: i64) -> u64 {
    seconds.clamp(5, 7_200) as u64
}

/// O intervalo em milissegundos, que é a unidade do relógio das contas.
fn afk_interval_ms(interval_seconds: u64) -> i64 {
    (interval_seconds as i64).saturating_mul(1_000)
}

/// O que o AFK mode manda para cada conta.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AfkMode {
    /// Toca a tecla (ou combinação) que a pessoa gravou no campo.
    Key,
    /// Clique esquerdo num ponto relativo da janela da conta. Existe para quem
    /// quer o personagem **parado**: quase toda tecla mexe nele.
    Click,
}

impl AfkMode {
    /// Qualquer valor desconhecido vira `Key`: é o modo que já existia. Na
    /// build grátis o `recording` guardado também cai aqui (o valor continua
    /// salvo, e volta a valer na PRO).
    fn parse(raw: &str) -> AfkMode {
        let raw = raw.trim();
        if raw.eq_ignore_ascii_case("click") {
            return AfkMode::Click;
        }
        AfkMode::Key
    }

    fn as_str(self) -> &'static str {
        match self {
            AfkMode::Key => "key",
            AfkMode::Click => "click",
        }
    }
}

/// Ponto do clique em porcentagem da área interna da janela (0–100 nos dois
/// eixos). Relativo de propósito: cai no mesmo lugar com a janela pequena,
/// grande ou maximizada, e nenhuma janela precisa ser redimensionada.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct AfkPoint {
    x_pct: f64,
    y_pct: f64,
}

const AFK_DEFAULT_POINT: AfkPoint = AfkPoint {
    x_pct: 50.0,
    y_pct: 50.0,
};

/// Porcentagem travada em 0–100; valor que não é número vira o meio.
fn clamp_afk_percent(value: f64) -> f64 {
    if value.is_finite() {
        value.clamp(0.0, 100.0)
    } else {
        50.0
    }
}

impl AfkPoint {
    fn clamped(x: f64, y: f64) -> Self {
        Self {
            x_pct: clamp_afk_percent(x),
            y_pct: clamp_afk_percent(y),
        }
    }
}

/// Área interna (cliente) de uma janela, em coordenadas de tela.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct AfkClientRect {
    left: i32,
    top: i32,
    width: i32,
    height: i32,
}

/// Pixel de tela do ponto, **sempre dentro** da área interna: 0% é a primeira
/// coluna/linha e 100% a última, nunca a borda de fora.
fn afk_point_to_pixel(rect: AfkClientRect, point: AfkPoint) -> Option<(i32, i32)> {
    if rect.width <= 0 || rect.height <= 0 {
        return None;
    }
    let p = AfkPoint::clamped(point.x_pct, point.y_pct);
    let dx = ((p.x_pct / 100.0) * f64::from(rect.width - 1)).round() as i32;
    let dy = ((p.y_pct / 100.0) * f64::from(rect.height - 1)).round() as i32;
    Some((rect.left + dx, rect.top + dy))
}

/// O inverso, para o Marcar. `None` quando o cursor não está dentro da área
/// interna (em cima da borda, da barra de título ou fora da janela).
fn afk_pixel_to_point(rect: AfkClientRect, x: i32, y: i32) -> Option<AfkPoint> {
    if rect.width <= 0 || rect.height <= 0 {
        return None;
    }
    let (dx, dy) = (x - rect.left, y - rect.top);
    if dx < 0 || dy < 0 || dx >= rect.width || dy >= rect.height {
        return None;
    }
    let span_x = f64::from((rect.width - 1).max(1));
    let span_y = f64::from((rect.height - 1).max(1));
    // Duas casas: o bastante para a ida e volta cair no mesmo pixel até em 4K.
    let round2 = |v: f64| (v * 100.0).round() / 100.0;
    Some(AfkPoint::clamped(
        round2(f64::from(dx) / span_x * 100.0),
        round2(f64::from(dy) / span_y * 100.0),
    ))
}

/// Ponto próprio da conta, dos campos `AfkClickX`/`AfkClickY`. Só vale com os
/// dois números: um sem o outro cai no padrão.
fn afk_point_from_fields(fields: &HashMap<String, String>) -> Option<AfkPoint> {
    let x = fields.get("AfkClickX")?.trim().parse::<f64>().ok()?;
    let y = fields.get("AfkClickY")?.trim().parse::<f64>().ok()?;
    if !x.is_finite() || !y.is_finite() {
        return None;
    }
    Some(AfkPoint::clamped(x, y))
}

/// O ponto de cada alvo: o próprio, se a conta tiver, senão o padrão.
fn afk_points_for_targets(
    targets: &[i64],
    default: AfkPoint,
    overrides: &HashMap<i64, AfkPoint>,
) -> HashMap<i64, AfkPoint> {
    targets
        .iter()
        .map(|uid| (*uid, overrides.get(uid).copied().unwrap_or(default)))
        .collect()
}

/// Resultado do Marcar: de que conta é a janela e onde, em porcentagem.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct AfkCapturedPoint {
    user_id: i64,
    x_pct: f64,
    y_pct: f64,
}

/// O Marcar a partir das partes, para o teste não precisar de janela. `tracked`
/// é `(conta, PID)` dos clientes abertos por este app. O erro é um **código**; a
/// tela escreve a frase.
fn afk_capture_from_parts(
    cursor: (i32, i32),
    window_pid: Option<u32>,
    tracked: &[(i64, u32)],
    rect: Option<AfkClientRect>,
) -> Result<AfkCapturedPoint, String> {
    let pid = window_pid.ok_or("noWindow")?;
    let user_id = tracked
        .iter()
        .find(|(_, p)| *p == pid)
        .map(|(uid, _)| *uid)
        .ok_or("notAnAccountWindow")?;
    let rect = rect.ok_or("outsideGameArea")?;
    let point = afk_pixel_to_point(rect, cursor.0, cursor.1).ok_or("outsideGameArea")?;
    Ok(AfkCapturedPoint {
        user_id,
        x_pct: point.x_pct,
        y_pct: point.y_pct,
    })
}

/// Um passo da receita do clique. `MoveTo` é posição de tela absoluta, `Nudge`
/// é movimento relativo em pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AfkMouseStep {
    MoveTo(i32, i32),
    Nudge(i32, i32),
    Wait(u64),
    Press,
    Release,
}

/// Como terminou um `MoveTo` da receita do clique.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AfkMoveOutcome {
    /// O movimento saiu como entrada (o jogo o lê pela entrada crua).
    Injected,
    /// O Windows recusou o movimento injetado e o cursor foi posto no ponto
    /// pelo módulo de entrada: o botão desce no lugar certo do mesmo jeito.
    Placed,
    /// Nem um nem outro: o clique para.
    Refused,
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
impl AfkMoveOutcome {
    /// O cursor chegou ao ponto (por entrada ou posto lá)?
    fn reached_the_point(self) -> bool {
        !matches!(self, AfkMoveOutcome::Refused)
    }
}

/// O `MoveTo` vale para a receita? No clique, chegar ao ponto basta (o botão
/// é entrada de verdade). Na de só mover (resgate do ponto coberto), o cursor
/// posto no ponto não chega ao jogo e nenhum botão desce: só o injetado conta,
/// senão o resgate se dava por feito sem nada ter chegado no jogo.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn afk_move_counts(outcome: AfkMoveOutcome, move_only: bool) -> bool {
    if move_only {
        outcome == AfkMoveOutcome::Injected
    } else {
        outcome.reached_the_point()
    }
}

/// Um `MoveTo`: primeiro o movimento injetado; recusado, o cursor é posto no
/// ponto. Medido em 04/12/2026 num PC com driver de proteção de jogos (Riot Vanguard):
/// o Windows recusava todo movimento de mouse injetado (absoluto e relativo,
/// `ERROR_INVALID_PARAMETER`) e aceitava botão e tecla; com o cursor posto no
/// ponto o clique saiu em 4 de 4 visitas. Puro (os dois passos vêm de fora).
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn afk_move_to_point(inject: impl FnOnce() -> bool, place: impl FnOnce() -> bool) -> AfkMoveOutcome {
    if inject() {
        AfkMoveOutcome::Injected
    } else if place() {
        AfkMoveOutcome::Placed
    } else {
        AfkMoveOutcome::Refused
    }
}

/// A entrada que faz deste processo o da última entrada (o Windows só aceita
/// o `SetForegroundWindow` de quem a gerou): o movimento de zero pixel e, se
/// ele for recusado (o mesmo PC acima), a soltura de uma tecla que nenhum
/// teclado tem (F24), que não aperta nada em lugar nenhum. Puro.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn afk_focus_nudge(mouse: impl FnOnce() -> bool, key_release: impl FnOnce() -> bool) -> bool {
    mouse() || key_release()
}

/// Tamanho do tremor, em pixels.
const AFK_CLICK_JITTER_PX: i32 = 2;
/// Espera depois de chegar ao ponto, para o jogo assentar o mouse lá.
const AFK_CLICK_SETTLE_MS: u64 = 500;
/// Espera entre o clique de foco e o clique de verdade.
const AFK_CLICK_FOCUS_SETTLE_MS: u64 = 200;
/// Pausa de ~1 quadro entre a posição final e o botão descer.
const AFK_CLICK_FINAL_PAUSE_MS: u64 = 12;

#[cfg(test)]
/// A receita do clique no ponto `point` da área interna `rect`.
///
/// O Roblox lê o mouse pelo caminho de entrada crua do sistema: pôr o cursor no
/// lugar sem gerar movimento não chega ao jogo, e um clique parado cai onde o
/// jogo acha que o mouse estava. A receita é a que funcionou no bot de Robeats
/// do dono:
///
/// 1. chega ao ponto por movimento de entrada, com um micro-desvio de 1 px e
///    volta, e espera o jogo assentar;
/// 2. treme ±2 px em movimento relativo e reafirma a posição exata;
/// 3. clica — e esse primeiro clique pode só focar o jogo;
/// 4. espera, treme de novo e dá o clique de verdade.
///
/// Todo desvio vai para **dentro** da janela, inclusive nas bordas. `None` para
/// janela sem área.
fn afk_click_plan(rect: AfkClientRect, point: AfkPoint, hold_ms: u64) -> Option<Vec<AfkMouseStep>> {
    afk_click_plan_with(rect, point, hold_ms, true)
}

/// A receita, com o clique de foco opcional. O AFK sempre o dá (a janela acabou
/// de vir para frente); numa Gravação só o primeiro clique o dá — os seguintes
/// já acham o jogo focado, e um clique a mais apertaria o botão do jogo duas
/// vezes.
fn afk_click_plan_with(
    rect: AfkClientRect,
    point: AfkPoint,
    hold_ms: u64,
    focus_click: bool,
) -> Option<Vec<AfkMouseStep>> {
    use AfkMouseStep::*;
    let (x, y) = afk_point_to_pixel(rect, point)?;
    // Desvio para o lado de dentro: na última coluna, para a esquerda.
    let inward = |at: i32, start: i32, len: i32, step: i32| {
        if at + step <= start + len - 1 {
            step
        } else {
            -step
        }
    };
    let micro = inward(x, rect.left, rect.width, 1);
    let jitter = inward(x, rect.left, rect.width, AFK_CLICK_JITTER_PX);
    // Janela de 1 px de largura não tem para onde tremer.
    let (micro, jitter) = if rect.width < 3 { (0, 0) } else { (micro, jitter) };

    let click = |steps: &mut Vec<AfkMouseStep>, settle: bool| {
        steps.extend([MoveTo(x, y), MoveTo(x + micro, y), MoveTo(x, y)]);
        if settle {
            steps.push(Wait(AFK_CLICK_SETTLE_MS));
        }
        steps.extend([
            Nudge(jitter, 0),
            Nudge(-jitter, 0),
            MoveTo(x, y),
            Wait(AFK_CLICK_FINAL_PAUSE_MS),
            Press,
            Wait(hold_ms),
            Release,
        ]);
    };

    let mut steps = Vec::new();
    click(&mut steps, true);
    if focus_click {
        steps.push(Wait(AFK_CLICK_FOCUS_SETTLE_MS));
        click(&mut steps, false);
    }
    Some(steps)
}

/// A receita do clique **sem botão**: chega ao ponto e treme do mesmo jeito
/// (o Roblox lê esse movimento pela entrada crua e conta como atividade), mas
/// nada desce. É o resgate do ponto coberto do AFK (`afk_rescue_covered_click`):
/// um clique num lugar que a pessoa não escolheu podia cair no "Buy" de um
/// prompt de compra, que o Roblox abre no meio da tela. `None` para janela sem
/// área.
fn afk_move_plan(rect: AfkClientRect, point: AfkPoint) -> Option<Vec<AfkMouseStep>> {
    let steps = afk_click_plan_with(rect, point, 0, false)?;
    Some(
        steps
            .into_iter()
            .filter(|step| !matches!(step, AfkMouseStep::Press | AfkMouseStep::Release))
            .collect(),
    )
}

/// Pixel de tela na escala do envio absoluto (0..65535 sobre a área de trabalho
/// virtual, todos os monitores). Fora da área é travado.
fn afk_absolute_input(x: i32, y: i32, desktop: AfkClientRect) -> (i32, i32) {
    let scale = |at: i32, start: i32, len: i32| {
        let span = f64::from((len - 1).max(1));
        ((f64::from(at - start) * 65535.0 / span).round() as i32).clamp(0, 65535)
    };
    (scale(x, desktop.left, desktop.width), scale(y, desktop.top, desktop.height))
}

/// O que o ciclo faz em cada conta. No clique o ponto já vem resolvido por
/// conta (o próprio ou o padrão), então o corpo bloqueante não lê store nenhum.
#[derive(Debug, Clone)]
enum AfkCycleAction {
    Key(String),
    /// O ponto de cada conta e a tecla do resgate quando o ponto está coberto
    /// (`afk_click_fallback_key`: só a que a pessoa escolheu).
    Click {
        points: HashMap<i64, AfkPoint>,
        fallback_key: Option<String>,
    },
}

/// Por que um start não pode acontecer. No modo tecla, sem tecla escolhida o
/// modo **não liga**: inventar uma tecla padrão seria mexer no personagem sem o
/// usuário pedir. O modo clique não usa tecla.
fn validate_afk_start(mode: AfkMode, key: &str, user_ids: &[i64]) -> Result<(), String> {
    // O modo gravação também não usa tecla: quem toca é a gravação de cada conta.
    if mode == AfkMode::Key && afk_key_taps(key).is_none() {
        return Err("Choose one of the AFK mode keys before starting".into());
    }
    if user_ids.is_empty() {
        return Err("Put at least one account in AFK mode before starting".into());
    }
    Ok(())
}

/// Por que uma conta não recebeu a tecla. O código vai para a tela, que escreve
/// a frase traduzida — a mensagem em inglês fica para log e para caso novo.
#[derive(Debug, Clone, PartialEq, Eq)]
#[allow(dead_code)]
enum AfkSendError {
    /// A conta não tem janela de cliente de pé.
    NoWindow,
    /// O Windows recusou trazer a janela para o primeiro plano. **Nada foi
    /// enviado**: a tecla cairia na janela que o usuário está usando.
    FocusDenied,
    /// O `SendInput` foi recusado (ou o "solta a tecla" não passou).
    KeyRefused,
    /// O clique foi recusado (ou o "solta o botão" não passou).
    ClickRefused,
    /// Outra janela (outro programa, um overlay) estava por cima do ponto do
    /// clique: o botão **não** desceu — cairia nela.
    PointCovered,
    /// Modo gravação: a conta não tem gravação (nem a própria, nem a de todas).
    /// A janela nem vem para frente.
    NoRecording,
    /// Modo gravação: outra janela veio para frente no meio da gravação, e o
    /// resto dela **não** foi tocado (cairia na janela do usuário).
    FocusLost,
    /// Modo gravação: parada no meio da gravação.
    Stopped,
    /// Falha inesperada do ciclo.
    Internal(String),
}

impl AfkSendError {
    fn code(&self) -> &'static str {
        match self {
            AfkSendError::NoWindow => "noWindow",
            AfkSendError::FocusDenied => "focusDenied",
            AfkSendError::KeyRefused => "keyRefused",
            AfkSendError::ClickRefused => "clickRefused",
            AfkSendError::PointCovered => "pointCovered",
            AfkSendError::NoRecording => "noRecording",
            AfkSendError::FocusLost => "focusLost",
            AfkSendError::Stopped => "stopped",
            AfkSendError::Internal(_) => "internal",
        }
    }

    /// A visita pode passar se tentada de novo daqui a pouco? Foco negado ou
    /// perdido e entrada recusada, sim (o usuário mexia em outra janela). Sem
    /// janela, sem gravação ou parada, não: não há o que tentar.
    fn is_retryable(&self) -> bool {
        !matches!(self, AfkSendError::NoWindow | AfkSendError::NoRecording | AfkSendError::Stopped)
    }

    fn message(&self) -> String {
        match self {
            AfkSendError::NoWindow => "No Roblox window for this account".into(),
            AfkSendError::FocusDenied => {
                "Windows did not bring this account's Roblox window to the front, so nothing was sent"
                    .into()
            }
            AfkSendError::KeyRefused => "Windows refused the synthetic key".into(),
            AfkSendError::ClickRefused => "Windows refused the synthetic click".into(),
            AfkSendError::PointCovered => "Another window covers the click point, so nothing was clicked".into(),
            AfkSendError::NoRecording => "This account has no recording to play".into(),
            AfkSendError::FocusLost => {
                "Another window came to the front, so the rest of the recording was not played".into()
            }
            AfkSendError::Stopped => "Stopped in the middle of the recording".into(),
            AfkSendError::Internal(message) => message.clone(),
        }
    }

    #[cfg_attr(not(target_os = "windows"), allow(dead_code))]
    /// A mesma frase de `message()` para o Console, traduzível (a de falha
    /// inesperada é texto de fora e vai como veio).
    /// `afk_send_error_log_tests` confere que as duas não se separam.
    fn log_msg(&self) -> LogMsg {
        match self {
            AfkSendError::NoWindow => log_msg!("No Roblox window for this account"),
            AfkSendError::FocusDenied => log_msg!(
                "Windows did not bring this account's Roblox window to the front, so nothing was sent"
            ),
            AfkSendError::KeyRefused => log_msg!("Windows refused the synthetic key"),
            AfkSendError::ClickRefused => log_msg!("Windows refused the synthetic click"),
            AfkSendError::PointCovered => log_msg!("Another window covers the click point, so nothing was clicked"),
            AfkSendError::NoRecording => log_msg!("This account has no recording to play"),
            AfkSendError::FocusLost => {
                log_msg!("Another window came to the front, so the rest of the recording was not played")
            }
            AfkSendError::Stopped => log_msg!("Stopped in the middle of the recording"),
            AfkSendError::Internal(message) => LogMsg::raw(message.clone()),
        }
    }
}

#[cfg(test)]
mod afk_send_error_log_tests {
    use super::*;

    #[test]
    fn the_console_sentence_is_the_message_in_english() {
        for error in [
            AfkSendError::NoWindow,
            AfkSendError::FocusDenied,
            AfkSendError::KeyRefused,
            AfkSendError::ClickRefused,
            AfkSendError::PointCovered,
            AfkSendError::NoRecording,
            AfkSendError::FocusLost,
            AfkSendError::Stopped,
            AfkSendError::Internal("boom".into()),
        ] {
            assert_eq!(error.log_msg().render(), error.message(), "{error:?}");
        }
    }
}

/// Estado de uma conta que **está** no AFK mode.
#[derive(Debug, Clone)]
struct AfkAccountRuntime {
    user_id: i64,
    /// Último envio (ou a entrada no modo, enquanto não houve envio). É daqui
    /// que sai o "está na hora desta conta?".
    last_send_at_ms: i64,
    sends: u64,
    last_error: Option<AfkSendError>,
    /// Quanto esta conta espera **além** do intervalo mínimo da espera atual
    /// (opção Aleatório: o sorteio fica entre o mínimo e o máximo). `0` com o
    /// intervalo fixo.
    jitter_ms: i64,
    /// Teto do sorteio acima do mínimo, em ms (`0` = intervalo fixo).
    spread_ms: i64,
    /// Último envio que **passou** (ou a entrada no modo). É daqui que sai a
    /// guarda do kick de 20 min (`next_due_ms`).
    last_success_at_ms: i64,
    /// Visitas seguidas que falharam por um motivo que pode passar na próxima
    /// (`AfkSendError::is_retryable`). Zera com um envio que passou ou com uma
    /// visita que não tem o que tentar de novo (sem janela, sem gravação).
    failures: u32,
}

impl AfkAccountRuntime {
    /// Conta entrando no modo agora: o relógio dela começa aqui, então o
    /// primeiro envio só sai depois de um intervalo inteiro.
    fn joined(user_id: i64, at_ms: i64) -> Self {
        Self {
            user_id,
            last_send_at_ms: at_ms,
            sends: 0,
            last_error: None,
            jitter_ms: 0,
            spread_ms: 0,
            last_success_at_ms: at_ms,
            failures: 0,
        }
    }

    /// Como `joined`, com o intervalo aleatório: já sorteia a primeira espera.
    fn joined_with_spread(user_id: i64, at_ms: i64, spread_ms: i64) -> Self {
        let mut entry = Self::joined(user_id, at_ms);
        entry.spread_ms = spread_ms.max(0);
        entry.roll_jitter();
        entry
    }

    /// Sorteia a espera extra da próxima rodada (a cada envio uma nova).
    fn roll_jitter(&mut self) {
        self.jitter_ms = random_timing::Span::new(0, Some(self.spread_ms.max(0) as u64)).pick() as i64;
    }

    /// O intervalo desta conta agora: o mínimo mais o sorteio.
    fn interval_ms(&self, base_interval_ms: i64) -> i64 {
        base_interval_ms.saturating_add(self.jitter_ms)
    }

    /// Quando esta conta vence de novo. Todo mundo que pergunta "quando é o
    /// próximo envio?" (o laço, a tela cheia, o bipe, a contagem da tela) passa
    /// por aqui.
    ///
    /// - Visita que passou (ou sem o que tentar de novo): o fim dela mais o
    ///   intervalo, como sempre.
    /// - Visita recusada (foco negado, janela que saiu da frente, entrada
    ///   recusada, ponto coberto): tenta de novo em `AFK_RETRY_DELAY_MS`, até
    ///   `AFK_QUICK_RETRIES` vezes seguidas — o intervalo inteiro depois de uma
    ///   recusa levava a conta para perto do kick.
    /// - Esgotadas as rápidas, mais uma tentativa em `AFK_KICK_GUARD_MS` depois
    ///   do último envio bom, se isso vier antes do intervalo normal. Depois
    ///   dela, o intervalo normal: nada de martelar.
    ///
    /// Nunca mais tarde que o intervalo normal. A guarda só vale para conta que
    /// está falhando: quem escolheu um intervalo longo e está recebendo continua
    /// com o intervalo dele.
    fn next_due_ms(&self, base_interval_ms: i64) -> i64 {
        let normal = afk_next_send_at_ms(self.last_send_at_ms, self.interval_ms(base_interval_ms));
        if self.failures == 0 {
            return normal;
        }
        let soonest = self.last_send_at_ms.saturating_add(AFK_RETRY_DELAY_MS);
        if self.failures <= AFK_QUICK_RETRIES {
            return normal.min(soonest);
        }
        let guard = self.last_success_at_ms.saturating_add(AFK_KICK_GUARD_MS);
        if guard > self.last_send_at_ms {
            normal.min(guard.max(soonest))
        } else {
            normal
        }
    }

    /// Anota o resultado de uma visita que terminou em `at_ms`.
    fn record_visit(&mut self, error: Option<AfkSendError>, at_ms: i64) {
        self.last_send_at_ms = at_ms;
        self.roll_jitter();
        match &error {
            None => {
                self.sends += 1;
                self.last_success_at_ms = at_ms;
                self.failures = 0;
            }
            Some(error) if error.is_retryable() => self.failures = self.failures.saturating_add(1),
            Some(_) => self.failures = 0,
        }
        self.last_error = error;
    }
}

/// O botão do clique pode descer no ponto? Só se a janela de topo embaixo dele
/// (`root_window_at`) é a janela do alvo. Com outra por cima — outro programa,
/// um overlay "sempre no topo" — o clique cairia nela. Handles em número; `0`
/// nunca é o alvo. (A janela escondida do `Afk.HideWindows` fica com alfa 1 no
/// clique justamente para o teste de acerto do Windows ainda achá-la:
/// `afk_hidden_alpha`.)
fn afk_press_lands_on_target(window_at_point: isize, target_root: isize) -> bool {
    target_root != 0 && window_at_point == target_root
}

/// As linhas do Console de um ciclo: uma por conta cuja visita falhou por um
/// motivo que vai ser tentado de novo, com quando. Sem janela, sem gravação ou
/// parada ficam só no status da tela (não há nova tentativa rápida a contar).
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn afk_failure_log_lines(
    outcome: &[(i64, Option<AfkSendError>)],
    accounts: &HashMap<i64, AfkAccountRuntime>,
    interval_ms: i64,
    now_ms: i64,
) -> Vec<(i64, LogMsg)> {
    outcome
        .iter()
        .filter_map(|(user_id, error)| {
            let error = error.as_ref().filter(|e| e.is_retryable())?;
            let entry = accounts.get(user_id)?;
            let seconds = ((entry.next_due_ms(interval_ms) - now_ms).max(0) + 999) / 1_000;
            Some((
                *user_id,
                log_msg!(
                    "AFK send failed: {{reason}}. Next try in {{seconds}} s",
                    reason = error.log_msg(),
                    seconds = seconds
                ),
            ))
        })
        .collect()
}

/// A tecla do resgate do modo clique: a tecla do AFK que a pessoa escolheu
/// (`Afk.Key`), só se o vocabulário a aceita. Sem tecla escolhida, nenhuma —
/// inventar uma mexeria no personagem sem a pessoa pedir (`validate_afk_start`).
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn afk_click_fallback_key(key: &str) -> Option<String> {
    afk_key_taps(key).map(|_| key.to_string())
}

/// Os pontos por onde o mouse passa (sem clicar, `afk_move_plan`) quando o
/// ponto escolhido está coberto: poucos e no meio do jogo, longe da faixa de
/// cima (menu e chat do Roblox) e da de baixo (hotbar). O ponto coberto (ou um
/// quase igual) não entra.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn afk_fallback_points(primary: AfkPoint) -> Vec<AfkPoint> {
    const SPOTS: [(f64, f64); 4] = [(50.0, 50.0), (30.0, 50.0), (70.0, 50.0), (50.0, 65.0)];
    const MAX_SPOTS: usize = 3;
    SPOTS
        .iter()
        .map(|&(x, y)| AfkPoint::clamped(x, y))
        .filter(|spot| (spot.x_pct - primary.x_pct).abs() > 2.0 || (spot.y_pct - primary.y_pct).abs() > 2.0)
        .take(MAX_SPOTS)
        .collect()
}

/// Como terminou uma visita do modo clique cujo ponto estava coberto.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
#[derive(Debug, Clone, PartialEq)]
enum AfkCoverRescue {
    /// A tecla do AFK saiu no lugar do clique.
    Key(String),
    /// O mouse passou por outro ponto livre do jogo, **sem clicar**.
    Moved(AfkPoint),
    /// A janela cobriu o ponto **depois** do primeiro clique, que já desceu no
    /// jogo: nada mais é enviado (seria entrada em dobro).
    FirstClickLanded,
    /// Nem tecla nem outro ponto: a visita fica recusada (`pointCovered`).
    Nothing,
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
impl AfkCoverRescue {
    /// O resultado da visita: só `Nothing` é recusa (e tenta de novo em 30 s).
    fn send_error(&self) -> Option<AfkSendError> {
        match self {
            AfkCoverRescue::Nothing => Some(AfkSendError::PointCovered),
            _ => None,
        }
    }

    /// O aviso do Console: qual janela cobre o ponto, o que foi feito e que
    /// vale mudar o ponto de lugar.
    fn console_line(&self, window: LogMsg) -> LogMsg {
        match self {
            AfkCoverRescue::Key(key) => log_msg!(
                "The click point is covered by {{window}}, so the AFK key {{key}} was sent instead. Move the click point to a spot no window covers",
                window = window,
                key = key.clone()
            ),
            AfkCoverRescue::Moved(spot) => log_msg!(
                "The click point is covered by {{window}}, so the mouse was moved inside the game ({{x}}%, {{y}}%) without clicking. Move the click point to a spot no window covers",
                window = window,
                x = spot.x_pct.round() as i64,
                y = spot.y_pct.round() as i64
            ),
            AfkCoverRescue::FirstClickLanded => log_msg!(
                "{{window}} covered the click point after the first click, so the second click was not sent. Move the click point to a spot no window covers",
                window = window
            ),
            AfkCoverRescue::Nothing => log_msg!(
                "The click point is covered by {{window}} and no other spot of the game was free, so nothing was sent. Move the click point to a spot no window covers",
                window = window
            ),
        }
    }
}

/// O nome da janela que cobre o ponto, para o Console: o **programa** dono dela
/// (o título de um navegador ou de um chat pode mostrar texto pessoal, então não
/// entra). Janela do próprio MultiAlt (o overlay, por exemplo) é dita assim.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn afk_cover_window_name(exe: Option<String>, is_own_app: bool) -> LogMsg {
    if is_own_app {
        return log_msg!("a MultiAlt window (such as the overlay)");
    }
    match exe.map(|name| name.trim().to_string()).filter(|name| !name.is_empty()) {
        Some(name) => LogMsg::raw(name),
        None => log_msg!("an unknown window"),
    }
}

/// O resgate da visita com o ponto coberto, nesta ordem:
/// 1. o primeiro clique da receita já desceu no jogo → nada mais;
/// 2. a tecla do AFK, se a pessoa escolheu uma (`deliver_key` confere que a janela
///    do alvo ainda está na frente antes de mandar);
/// 3. o mouse **se move** (sem clicar, `afk_move_plan`) sobre outro ponto do
///    jogo (`afk_fallback_points`), só se nenhuma janela o cobre (`spot_is_free`).
///
/// Nunca clica fora do ponto que a pessoa escolheu: nem na janela que cobre,
/// nem através dela, nem em outro lugar do jogo (o "Buy" de um prompt de compra
/// do Roblox abre no meio da tela).
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn afk_rescue_covered_click(
    fallback_key: Option<&str>,
    first_click_landed: bool,
    primary: AfkPoint,
    mut deliver_key: impl FnMut(&str) -> bool,
    mut spot_is_free: impl FnMut(AfkPoint) -> bool,
    mut move_pointer: impl FnMut(AfkPoint) -> bool,
) -> AfkCoverRescue {
    if first_click_landed {
        return AfkCoverRescue::FirstClickLanded;
    }
    if let Some(key) = fallback_key {
        if deliver_key(key) {
            return AfkCoverRescue::Key(key.to_string());
        }
    }
    for spot in afk_fallback_points(primary) {
        if spot_is_free(spot) && move_pointer(spot) {
            return AfkCoverRescue::Moved(spot);
        }
    }
    AfkCoverRescue::Nothing
}

/// Espera até tentar de novo uma conta cuja visita foi recusada.
const AFK_RETRY_DELAY_MS: i64 = 30_000;
/// Quantas tentativas rápidas seguidas, no máximo, antes de voltar ao
/// intervalo (o foco recusado de novo e de novo não pode virar um ciclo a
/// cada 30 s).
const AFK_QUICK_RETRIES: u32 = 3;
/// O Roblox derruba quem fica 20 min sem entrada. A guarda tenta a conta que
/// está falhando 14 min depois do último envio bom: sobra a espera máxima da
/// tela cheia (`AFK_FULLSCREEN_MAX_WAIT_MS`, 5 min) e 1 min de folga.
const AFK_KICK_GUARD_MS: i64 = 14 * 60_000;

/// Está na hora desta conta? Só o tempo decorrido desde o último envio decide.
/// Relógio do sistema andando para trás dá diferença negativa — e aí não é hora.
/// (Só os testes: o laço pergunta por `AfkAccountRuntime::next_due_ms`, que
/// também sabe das tentativas de novo depois de uma recusa.)
#[cfg(test)]
fn afk_is_due(last_send_at_ms: i64, interval_ms: i64, now_ms: i64) -> bool {
    interval_ms > 0 && now_ms.saturating_sub(last_send_at_ms) >= interval_ms
}

fn afk_next_send_at_ms(last_send_at_ms: i64, interval_ms: i64) -> i64 {
    last_send_at_ms.saturating_add(interval_ms)
}

// ── toque inicial (item 16 da referência) ─────────────────────────────────────────
//
// Com intervalo longo, o primeiro envio só saía um intervalo inteiro depois de
// ligar — e quem liga o modo não sabe se funcionou. Acima de 10 min, todas as
// contas levam um toque ~30 s depois de ligar, e daí o ciclo normal conta dele.
// Os 30 s são "sem uso da janela do MultiAlt": a tela avisa cada uso
// (`afk_note_app_activity`, só eventos do DOM daquela janela) e o toque adia.
// Nada aqui lê teclado ou mouse do sistema (`afk_input_safety_tests`).

/// Intervalo, em segundos, acima do qual há toque inicial (estritamente maior).
const AFK_INITIAL_PRESS_MIN_INTERVAL_SECS: u64 = 600;
/// Quanto tempo sem uso da janela do MultiAlt antes do toque inicial.
const AFK_INITIAL_PRESS_QUIET_MS: i64 = 30_000;

/// Quando sai o toque inicial de uma sessão que liga agora, ou `None`.
fn afk_initial_press_at(interval_seconds: u64, started_at_ms: i64) -> Option<i64> {
    (interval_seconds > AFK_INITIAL_PRESS_MIN_INTERVAL_SECS)
        .then(|| started_at_ms.saturating_add(AFK_INITIAL_PRESS_QUIET_MS))
}

/// O toque inicial está na hora?
fn afk_initial_press_due(initial_at: Option<i64>, now_ms: i64) -> bool {
    initial_at.is_some_and(|at| now_ms >= at)
}

/// A pessoa usou a janela do MultiAlt: o toque inicial vai para `agora + 30 s`.
/// Se isso passar do primeiro envio normal (`started_at + intervalo`), ele sai
/// de cena (`None`) e o ciclo normal assume. Sem toque pendente, nada muda.
fn afk_postpone_initial_press(
    initial_at: Option<i64>,
    now_ms: i64,
    started_at_ms: i64,
    interval_ms: i64,
) -> Option<i64> {
    initial_at?;
    let next = now_ms.saturating_add(AFK_INITIAL_PRESS_QUIET_MS);
    (next < started_at_ms.saturating_add(interval_ms)).then_some(next)
}

/// Quem o ciclo visita agora: com o toque inicial na hora, **todas** as contas
/// da sessão (em ordem de user id, a mesma do ciclo normal); senão, as
/// vencidas. O `bool` diz se é o toque inicial.
fn afk_cycle_targets(
    accounts: &HashMap<i64, AfkAccountRuntime>,
    interval_ms: i64,
    now_ms: i64,
    initial_at: Option<i64>,
) -> (Vec<i64>, bool) {
    if afk_initial_press_due(initial_at, now_ms) && !accounts.is_empty() {
        let mut all: Vec<i64> = accounts.keys().copied().collect();
        all.sort_unstable();
        return (all, true);
    }
    (afk_due_targets(accounts, interval_ms, now_ms), false)
}

/// As contas que o ciclo deve visitar agora, em ordem estável de user id.
///
/// O mapa é o da sessão: conta que **não** está no AFK mode não tem entrada
/// nele e portanto nunca vira alvo, por mais tempo que passe.
fn afk_due_targets(
    accounts: &HashMap<i64, AfkAccountRuntime>,
    interval_ms: i64,
    now_ms: i64,
) -> Vec<i64> {
    let mut due: Vec<i64> = accounts
        .values()
        .filter(|entry| interval_ms > 0 && entry.next_due_ms(interval_ms) <= now_ms)
        .map(|entry| entry.user_id)
        .collect();
    due.sort_unstable();
    due
}

/// Remarca o relógio de quem o ciclo visitou com `finished_at_ms`, o **fim** do
/// ciclo: a espera até o próximo envio conta de quando o ciclo acabou ("10
/// segundos depois que um ciclo acabar"), então o intervalo efetivo de uma conta
/// é o intervalo mais a duração do ciclo.
///
/// Só quem o ciclo visitou é remarcado: uma parada no meio deixa o resto vencido,
/// como estava. Ciclo que falhou inteiro remarca todos os alvos com o erro.
fn afk_record_cycle(
    accounts: &mut HashMap<i64, AfkAccountRuntime>,
    targets: &[i64],
    result: &Result<Vec<(i64, Option<AfkSendError>)>, String>,
    finished_at_ms: i64,
) {
    match result {
        Ok(outcome) => {
            for (user_id, error) in outcome {
                if let Some(entry) = accounts.get_mut(user_id) {
                    entry.record_visit(error.clone(), finished_at_ms);
                }
            }
        }
        Err(error) => {
            for user_id in targets {
                if let Some(entry) = accounts.get_mut(user_id) {
                    entry.record_visit(Some(AfkSendError::Internal(error.clone())), finished_at_ms);
                }
            }
        }
    }
}

/// O que o ciclo faz com o próximo alvo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AfkCycleStep {
    /// Sessão parando: o ciclo em andamento é abandonado onde está, sem enviar
    /// o que faltava.
    Abort,
    /// A conta não tem janela de Roblox de pé: pula sem enviar nada e sem mexer
    /// em janela de ninguém.
    Skip,
    Send,
}

fn afk_cycle_step(stopping: bool, window_alive: bool) -> AfkCycleStep {
    if stopping {
        AfkCycleStep::Abort
    } else if !window_alive {
        AfkCycleStep::Skip
    } else {
        AfkCycleStep::Send
    }
}

/// A janela do alvo chegou de fato ao primeiro plano?
///
/// `SendInput` entrega na janela em **primeiro plano**, e o Windows recusa
/// `SetForegroundWindow` de processo que não está em primeiro plano nem recebeu o
/// último evento de entrada — que é o caso normal do AFK mode, com o app em
/// segundo plano. Sem esta conferência a tecla ia, **todo ciclo**, para a janela
/// em que o usuário está digitando, e o ciclo se declarava bem-sucedido.
///
/// `foreground` e `target` são handles de janela em forma de número; `0` é
/// "nenhuma janela", e alvo nulo nunca está pronto.
fn afk_window_is_ready(focus_requested: bool, foreground: isize, target: isize) -> bool {
    focus_requested && target != 0 && foreground == target
}

/// Entre os dois toques de um par de setas, antes do segundo, ainda dá para
/// enviar? Não, se o usuário mandou parar ou clicou em outra janela (o foco
/// saiu da do alvo) durante o respiro do par — o segundo toque cairia fora.
/// `foreground`/`target` são handles em número; `0` nunca é o alvo.
fn afk_can_send_next_tap(stopping: bool, foreground: isize, target: isize) -> bool {
    !stopping && target != 0 && foreground == target
}

/// Como a janela de uma conta volta ao lugar depois do ciclo (ideia 44).
///
/// Trazer para frente tira a janela de onde estava: desminimiza (o
/// `focus_window` faz `SW_RESTORE` em janela minimizada — e só nela: maximizada
/// continua maximizada) e põe por cima de tudo a que estava atrás de outras
/// janelas. Quem trabalha com os clientes minimizados, ou cobertos, não pediu
/// para vê-los na tela.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AfkPutBack {
    /// Estava minimizada: volta à barra de tarefas sem ativar ninguém.
    Minimize,
    /// Estava aberta atrás da janela `0`: volta para debaixo dela.
    Below(isize),
    /// Estava no topo (ou não há referência): fica onde o ciclo deixou.
    Leave,
}

/// O que fazer com a janela `target`, a partir do que ela era **antes** do
/// ciclo: minimizada ou não, e a janela logo acima dela (`0` = nenhuma, ou uma
/// "sempre no topo"; ver `window_above`).
fn afk_put_back_plan(was_minimized: bool, above: isize, target: isize) -> AfkPutBack {
    if was_minimized {
        AfkPutBack::Minimize
    } else if above != 0 && above != target {
        AfkPutBack::Below(above)
    } else {
        AfkPutBack::Leave
    }
}

/// Em que ordem devolver as janelas. Uma janela que volta para debaixo de
/// **outra janela do ciclo** espera essa outra voltar primeiro — senão ela é
/// posta debaixo de uma janela que ainda vai mudar de lugar, e a pilha não fica
/// como era. As minimizadas vão por último (saem da pilha visível de qualquer
/// jeito); quem fica onde está não entra na lista.
fn afk_put_back_order(plans: &[(isize, AfkPutBack)]) -> Vec<usize> {
    let mut order = Vec::with_capacity(plans.len());
    let mut done = vec![false; plans.len()];
    let restacks: Vec<usize> = (0..plans.len())
        .filter(|&i| matches!(plans[i].1, AfkPutBack::Below(_)))
        .collect();
    loop {
        let mut progressed = false;
        for &i in &restacks {
            if done[i] {
                continue;
            }
            let AfkPutBack::Below(above) = plans[i].1 else {
                continue;
            };
            let waits_for_another = restacks
                .iter()
                .any(|&j| j != i && !done[j] && plans[j].0 == above);
            if !waits_for_another {
                done[i] = true;
                order.push(i);
                progressed = true;
            }
        }
        if !progressed {
            break;
        }
    }
    // Ciclo impossível numa pilha de verdade; se vier, ninguém fica de fora.
    order.extend(restacks.iter().copied().filter(|&i| !done[i]));
    order.extend((0..plans.len()).filter(|&i| plans[i].1 == AfkPutBack::Minimize));
    order
}

/// As contas de um envio manual: **interseção** com quem está no AFK mode, na
/// ordem que o usuário pediu.
///
/// Sem isso o botão "enviar agora" puxava para frente e teclava cliente de conta
/// que nunca entrou no modo — o único ponto que contrariava a regra de não mexer
/// em cliente de conta fora do modo.
fn afk_manual_targets(requested: &[i64], accounts: &HashMap<i64, AfkAccountRuntime>) -> Vec<i64> {
    requested
        .iter()
        .copied()
        .filter(|user_id| accounts.contains_key(user_id))
        .collect()
}

/// Devolver o foco é coisa de ciclo que terminou: quem está parando não mexe em
/// foco nenhum, e ciclo que não roubou o foco não tem o que devolver.
fn afk_should_restore_focus(stopping: bool, focus_taken: bool) -> bool {
    !stopping && focus_taken
}

/// Uma janela do ciclo deve voltar ao lugar (minimizar / pôr embaixo)? Não, se
/// ela ainda é a da **frente** e o foco **não** voltou de verdade para a janela
/// do usuário (parada no meio, ou o give-back recusado): pô-la embaixo com
/// `SWP_NOACTIVATE` a deixaria ativa mas escondida sob a janela do usuário — e
/// a tecla que o usuário digitar cairia no jogo; minimizá-la faria o Windows
/// ativar outra (o piscar). As **outras** janelas do ciclo (não são a da
/// frente) voltam normalmente. Com o foco devolvido (give-back `Restored` ou
/// `UserMovedOn`), a da frente é a do usuário, não uma do ciclo, e todas voltam.
fn afk_should_put_back(is_foreground: bool, focus_returned: bool) -> bool {
    focus_returned || !is_foreground
}

// ── tela cheia na frente (ideia 25) ─────────────────────────────────────────
//
// Com um vídeo ou outro jogo em tela cheia na frente, trazer a janela do Roblox
// tiraria a pessoa do que ela está vendo. O ciclo espera (confere de novo a cada
// tique) até a tela cheia sair — ou até o teto, para a conta não cair por
// inatividade. Só geometria de janela: qual está na frente, se ela cobre o
// monitor dela inteiro e de que processo ela é. Nada de entrada é lido.

/// Quanto o ciclo espera, no máximo, depois da hora de uma conta. O Roblox
/// derruba quem fica parado 20 min; com o intervalo padrão de 10 min, 5 min de
/// espera ainda deixam folga.
const AFK_FULLSCREEN_MAX_WAIT_MS: i64 = 5 * 60_000;

/// `Afk.HideWindows`: ligada por padrão (o ciclo dá o foco às janelas do
/// Roblox sem elas aparecerem na tela — `platform/windows/hidden_focus.rs`);
/// só `"false"` desliga. Vale em todo modo desde 26/10/2026: no clique e na
/// gravação a janela fica na frente, invisível, só durante o envio
/// (`afk_hidden_alpha`, `afk_tuck_before_action`).
fn afk_hide_windows(raw: &str) -> bool {
    raw.trim() != "false"
}

/// A transparência da janela escondida. Tecla: 0. Clique e gravação: 1 de
/// 255 — com 0 o teste de acerto do Windows pula a janela e o clique cai na de
/// baixo (medido com `WindowFromPoint`, 26/10/2026); com 1 ela recebe o clique
/// e continua invisível a olho nu.
fn afk_hidden_alpha(action_is_key: bool) -> u8 {
    if action_is_key {
        0
    } else {
        1
    }
}

/// A janela volta para a profundidade de antes logo depois de ganhar o foco
/// (tecla: vai para quem tem o foco) ou só depois do envio (clique e gravação:
/// o clique cai na janela que estiver por cima do ponto).
fn afk_tuck_before_action(action_is_key: bool) -> bool {
    action_is_key
}

/// Quanto antes do ciclo o bipe de aviso toca (`Afk.BeepBeforeCycle`).
const AFK_WARNING_LEAD_MS: i64 = 3_000;
/// Aviso mais velho que isto não vale mais: o ciclo ficou segurado (tela cheia
/// na frente) e avisa de novo antes de enviar.
const AFK_WARNING_STALE_MS: i64 = 30_000;

/// `Afk.BeepBeforeCycle`: desligada por padrão; só `"true"` liga.
fn afk_beep_before_cycle_enabled(raw: &str) -> bool {
    raw.trim() == "true"
}

/// O bipe de aviso a cada tique do laço: `(avisar agora, pode enviar)`.
/// `next_due_ms`: quando vence a próxima conta; `warned_at_ms`: quando o aviso
/// deste ciclo tocou. O ciclo só sai `AFK_WARNING_LEAD_MS` depois do aviso —
/// com o tique de 1 s o aviso pode tocar com menos de 3 s pela frente, e o
/// ciclo espera o resto.
fn afk_warning_step(enabled: bool, next_due_ms: Option<i64>, now_ms: i64, warned_at_ms: Option<i64>) -> (bool, bool) {
    if !enabled {
        return (false, true);
    }
    let Some(due) = next_due_ms else {
        return (false, true);
    };
    match warned_at_ms.filter(|at| now_ms.saturating_sub(*at) <= AFK_WARNING_STALE_MS) {
        Some(at) => (false, now_ms.saturating_sub(at) >= AFK_WARNING_LEAD_MS),
        None if now_ms >= due.saturating_sub(AFK_WARNING_LEAD_MS) => (true, false),
        None => (false, true),
    }
}

/// `Afk.WaitForFullscreen`: ligada por padrão (protege quem está vendo algo em
/// tela cheia); só `"false"` desliga.
fn afk_wait_for_fullscreen_enabled(raw: &str) -> bool {
    raw.trim() != "false"
}

/// A janela da frente segura o ciclo? Só se cobre o monitor inteiro (a tela
/// cheia de um vídeo ou de outro jogo) e não é de um cliente que o app abriu,
/// da área de trabalho (que também cobre o monitor) nem do próprio MultiAlt.
/// Cliente aberto pelo site **segura**: é a pessoa jogando.
fn afk_foreground_blocks(
    foreground_pid: Option<u32>,
    covers_monitor: bool,
    app_client_pids: &HashSet<u32>,
    shell_pids: &HashSet<u32>,
    own_pid: u32,
) -> bool {
    let Some(pid) = foreground_pid else {
        return false;
    };
    covers_monitor && pid != own_pid && !app_client_pids.contains(&pid) && !shell_pids.contains(&pid)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AfkGate {
    Send,
    Wait,
}

/// Envia agora ou espera a tela cheia sair? `due_since_ms`: desde quando a
/// conta mais atrasada do ciclo está na hora.
fn afk_fullscreen_gate(
    enabled: bool,
    fullscreen_in_front: bool,
    due_since_ms: i64,
    now_ms: i64,
    max_wait_ms: i64,
) -> AfkGate {
    if !enabled || !fullscreen_in_front {
        return AfkGate::Send;
    }
    if now_ms.saturating_sub(due_since_ms) >= max_wait_ms {
        AfkGate::Send
    } else {
        AfkGate::Wait
    }
}

/// Desde quando o alvo mais atrasado está na hora (último envio + intervalo).
fn afk_due_since(
    accounts: &HashMap<i64, AfkAccountRuntime>,
    targets: &[i64],
    interval_ms: i64,
    now_ms: i64,
) -> i64 {
    targets
        .iter()
        .filter_map(|uid| accounts.get(uid))
        .map(|entry| entry.next_due_ms(interval_ms))
        .min()
        .unwrap_or(now_ms)
}

/// A janela da frente agora segura o ciclo? Primeiro o barato (cobre o
/// monitor?); só então a lista de processos.
#[cfg(target_os = "windows")]
fn afk_fullscreen_in_front() -> bool {
    use platform::windows;
    let foreground = windows::get_foreground_hwnd();
    if foreground.is_null() {
        return false;
    }
    let covers = windows::window_mode_of(foreground) == Some(windows::WindowMode::Fullscreen);
    if !covers {
        return false;
    }
    let app_clients: HashSet<u32> = windows::tracker()
        .get_all()
        .into_iter()
        .filter(|process| !process.adopted)
        .map(|process| process.pid)
        .collect();
    let shell: HashSet<u32> = windows::get_shell_pids().into_iter().collect();
    afk_foreground_blocks(
        windows::window_pid(foreground),
        covers,
        &app_clients,
        &shell,
        std::process::id(),
    )
}

#[derive(Clone, Debug, serde::Serialize)] #[serde(rename_all = "camelCase")]
struct AfkAccountStatus {
    user_id: i64,
    last_send_at_ms: i64,
    next_send_at_ms: i64,
    sends: u64,
    last_error: Option<String>,
    /// `noWindow`, `focusDenied`, `keyRefused`, `clickRefused`, `noRecording`,
    /// `focusLost`, `stopped` ou `internal` — a tela escolhe a frase traduzida
    /// por aqui, em vez de casar texto em inglês.
    last_error_code: Option<String>,
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct AfkStatusPayload {
    active: bool,
    started_at_ms: Option<i64>,
    /// Segundos entre dois envios da mesma conta, contados do fim do ciclo.
    interval_seconds: u64,
    /// Teto da faixa da opção Aleatório (`0` = intervalo fixo).
    interval_max_seconds: u64,
    key: String,
    /// `key` ou `click`.
    mode: String,
    /// Ponto padrão do modo clique, em porcentagem.
    click_x: f64,
    click_y: f64,
    accounts: Vec<AfkAccountStatus>,
    /// O ciclo está na hora mas espera: há uma janela em tela cheia na frente
    /// (`afk_fullscreen_gate`).
    waiting_fullscreen: bool,
    /// Quando sai o toque inicial (item 16), em ms, ou `None`: a tela mostra a
    /// contagem e só escuta o uso da janela enquanto há um pendente.
    initial_press_at: Option<i64>,
}

impl Default for AfkStatusPayload {
    /// Sem sessão: o que a tela mostra antes de ligar.
    fn default() -> Self {
        afk_status_from_parts(None, 0, "", AfkMode::Key, AFK_DEFAULT_POINT, &HashMap::new())
    }
}

/// Tempo que a janela fica em frente antes da tecla sair: sem essa folga o
/// `SendInput` chega antes de o Roblox virar a janela em foco e a tecla cai na
/// janela anterior.
#[cfg(target_os = "windows")]
const AFK_FOCUS_SETTLE_MS: u64 = 150;
/// Quanto a tecla fica pressionada. Toque curto: o objetivo é o jogo registrar
/// entrada, não andar com o personagem.
#[cfg(target_os = "windows")]
const AFK_KEY_HOLD_MS: u64 = 40;
/// Respiro entre duas contas do mesmo ciclo.
///
/// Folga + tecla + respiro dão ~0,44 s por conta, e o foco só volta para a
/// janela do usuário no fim do ciclo: é o "cerca de meio segundo cada" e o "uns
/// 4 segundos com 10 contas" do `AfkDialog`
/// (`a_cycle_keeps_the_focus_about_half_a_second_per_account`).
#[cfg(target_os = "windows")]
const AFK_BETWEEN_WINDOWS_MS: u64 = 250;
/// De quanto em quanto tempo o laço olha o relógio das contas.
#[cfg(target_os = "windows")]
const AFK_TICK_MS: i64 = 1_000;

#[cfg(target_os = "windows")]
#[derive(Debug, Clone)]
struct AfkConfig {
    /// Segundos entre dois envios da mesma conta (`clamp_afk_interval_seconds`).
    /// Com a opção Aleatório, é o **mínimo** da faixa.
    interval_seconds: u64,
    /// Teto da faixa da opção Aleatório, em segundos (`0` = intervalo fixo).
    interval_max_seconds: u64,
    key: String,
    mode: AfkMode,
    /// Ponto de quem não tem ponto próprio (modo clique).
    default_point: AfkPoint,
}

impl AfkConfig {
    /// Quanto o sorteio pode somar ao mínimo, em ms (`0` = intervalo fixo).
    fn spread_ms(&self) -> i64 {
        afk_spread_ms(self.interval_seconds, self.interval_max_seconds)
    }
}

/// O teto do sorteio acima do mínimo, em ms. Máximo que não passa do mínimo é
/// intervalo fixo.
fn afk_spread_ms(interval_seconds: u64, interval_max_seconds: u64) -> i64 {
    let span = random_timing::Span::new(interval_seconds, Some(interval_max_seconds));
    afk_interval_ms(span.max - span.min)
}

/// O teto da faixa a partir das chaves `Afk.IntervalRandom`,
/// `Afk.IntervalMaxMinutes` e `Afk.IntervalMaxSeconds` do INI, já travado nos
/// mesmos limites do mínimo. `0` = intervalo fixo (opção desligada).
fn afk_interval_max_seconds_from_settings(random_on: bool, max_minutes: &str, max_seconds: &str) -> u64 {
    if !random_on {
        return 0;
    }
    let minutes = max_minutes.trim().parse::<i64>().unwrap_or(0).clamp(0, 120);
    let seconds = max_seconds.trim().parse::<i64>().unwrap_or(0).clamp(0, 59);
    match minutes * 60 + seconds {
        0 => 0,
        total => clamp_afk_interval_seconds(total),
    }
}

/// Uma sessão do Modo AFK. Tudo o que o laço e os comandos dividem fica atrás
/// de `Arc`, então a cópia que `AFK_MANAGER` entrega é a mesma sessão.
#[cfg(target_os = "windows")]
#[derive(Clone)]
struct AfkSession {
    id: u64,
    started_at_ms: i64,
    /// Pedido de parada: o laço e o ciclo em andamento olham este sinal.
    stop_flag: Arc<AtomicBool>,
    /// O laço já saiu de verdade (não só recebeu o pedido).
    stopped: Arc<AtomicBool>,
    /// Avisa quem espera a saída do laço (`stop_afk_session`).
    stopped_notify: std::sync::Arc<tokio::sync::Notify>,
    config: Arc<Mutex<AfkConfig>>,
    accounts: Arc<Mutex<HashMap<i64, AfkAccountRuntime>>>,
    /// Hora de enviar, mas uma janela em tela cheia está na frente.
    waiting_fullscreen: Arc<AtomicBool>,
    /// Toque inicial pendente (item 16): quando sai, em ms; `None` sem ele.
    initial_press_at_ms: Arc<Mutex<Option<i64>>>,
    /// Quando tocou o bipe de aviso do próximo ciclo (`AFK_NO_WARNING`: não
    /// tocou). É a janela de aviso em que chacoalhar o mouse ainda para tudo
    /// (`afk_shake_phase`, commands/shake_stop.rs).
    warned_at_ms: Arc<std::sync::atomic::AtomicI64>,
}

/// Guarda a sessão do Modo AFK (no máximo uma) e a tarefa do laço dela.
#[cfg(target_os = "windows")]
struct AfkManager {
    current: Mutex<Option<AfkSession>>,
    loop_task: Mutex<Option<tauri::async_runtime::JoinHandle<()>>>,
    ids: AtomicU64,
}

#[cfg(target_os = "windows")]
impl AfkManager {
    fn new() -> Self {
        AfkManager {
            current: Mutex::new(None),
            loop_task: Mutex::new(None),
            ids: AtomicU64::new(1),
        }
    }

    /// Ids a partir de 1, sempre crescendo.
    pub(crate) fn next_session_id(&self) -> u64 {
        self.ids.fetch_add(1, Ordering::SeqCst)
    }

    /// Uma cópia da sessão atual; trava envenenada conta como "sem sessão".
    pub(crate) fn get_session(&self) -> Option<AfkSession> {
        match self.current.lock() {
            Ok(slot) => slot.clone(),
            Err(_) => None,
        }
    }

    fn replace_session(&self, next: Option<AfkSession>) {
        let mut slot = self.current.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        *slot = next;
    }

    /// Guarda a tarefa do laço novo; a do anterior, se ainda existir, é abortada.
    fn set_task(&self, task: tauri::async_runtime::JoinHandle<()>) {
        let earlier = {
            let mut slot = self.loop_task.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            slot.replace(task)
        };
        if let Some(earlier) = earlier {
            earlier.abort();
        }
    }

    /// Solta a sessão guardada só se ela ainda for a `id` (outra pode ter
    /// tomado o lugar enquanto o laço terminava).
    fn release_if_current(&self, id: u64) {
        let ours = self.get_session().is_some_and(|guarded| guarded.id == id);
        if ours {
            self.replace_session(None);
        }
    }

    /// Aborta a tarefa do laço e esquece a sessão, nessa ordem.
    fn abort_and_forget(&self) {
        self.abort_task();
        self.replace_session(None);
    }

    fn abort_task(&self) {
        let running = self
            .loop_task
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        if let Some(task) = running {
            task.abort();
        }
    }
}

#[cfg(target_os = "windows")]
static AFK_MANAGER: LazyLock<AfkManager> = LazyLock::new(AfkManager::new);

/// Um ciclo por vez. O laço da sessão e o "enviar agora" do usuário disputam as
/// mesmas janelas e o mesmo foco: dois ciclos ao mesmo tempo mandariam tecla
/// para a janela que o outro acabou de trazer para frente.
#[cfg(target_os = "windows")]
static AFK_CYCLE_LOCK: LazyLock<tokio::sync::Mutex<()>> =
    LazyLock::new(|| tokio::sync::Mutex::new(()));

/// O mesmo "um ciclo por vez", mas do lado bloqueante: `abort` numa task de
/// `spawn_blocking` não para a closure que já começou, então o lock assíncrono
/// sozinho não impede dois corpos de ciclo se sobreporem.
#[cfg(target_os = "windows")]
static AFK_CYCLE_SEQ: LazyLock<Mutex<()>> = LazyLock::new(|| Mutex::new(()));

/// Sessão nova. Cada conta entra com o relógio marcando `started_at_ms`, e é o
/// que faz a tela **já saber** quando é o primeiro envio (`started_at` +
/// intervalo) antes de qualquer tecla sair: sem isso, quem liga o modo passa o
/// intervalo inteiro olhando um "--" sem saber se funcionou.
#[cfg(target_os = "windows")]
fn new_afk_session(
    id: u64,
    started_at_ms: i64,
    config: AfkConfig,
    user_ids: &[i64],
) -> AfkSession {
    let spread_ms = config.spread_ms();
    // As duas entradas (página e overlay) passam por aqui, via `start_afk_mode`.
    let initial_press_at = afk_initial_press_at(config.interval_seconds, started_at_ms);
    let accounts: HashMap<i64, AfkAccountRuntime> = user_ids
        .iter()
        .map(|uid| (*uid, AfkAccountRuntime::joined_with_spread(*uid, started_at_ms, spread_ms)))
        .collect();
    AfkSession {
        id,
        stop_flag: Arc::new(AtomicBool::new(false)),
        stopped: Arc::new(AtomicBool::new(false)),
        stopped_notify: Arc::new(tokio::sync::Notify::new()),
        started_at_ms,
        config: Arc::new(Mutex::new(config)),
        accounts: Arc::new(Mutex::new(accounts)),
        waiting_fullscreen: Arc::new(AtomicBool::new(false)),
        initial_press_at_ms: Arc::new(Mutex::new(initial_press_at)),
        warned_at_ms: Arc::new(std::sync::atomic::AtomicI64::new(AFK_NO_WARNING)),
    }
}

/// O status que a tela recebe, montado a partir das partes — separado de
/// `afk_status_from` para o teste poder montar um sem sessão viva.
fn afk_status_from_parts(
    started_at_ms: Option<i64>,
    interval_seconds: u64,
    key: &str,
    mode: AfkMode,
    default_point: AfkPoint,
    accounts: &HashMap<i64, AfkAccountRuntime>,
) -> AfkStatusPayload {
    let interval_ms = afk_interval_ms(interval_seconds);
    let mut rows: Vec<AfkAccountStatus> = accounts
        .values()
        .map(|entry| AfkAccountStatus {
            user_id: entry.user_id,
            last_send_at_ms: entry.last_send_at_ms,
            next_send_at_ms: entry.next_due_ms(interval_ms),
            sends: entry.sends,
            last_error: entry.last_error.as_ref().map(|e| e.message()),
            last_error_code: entry.last_error.as_ref().map(|e| e.code().to_string()),
        })
        .collect();
    rows.sort_by_key(|a| a.user_id);

    AfkStatusPayload {
        active: started_at_ms.is_some(),
        started_at_ms,
        interval_seconds,
        interval_max_seconds: 0,
        key: key.to_string(),
        mode: mode.as_str().to_string(),
        click_x: default_point.x_pct,
        click_y: default_point.y_pct,
        accounts: rows,
        waiting_fullscreen: false,
        initial_press_at: None,
    }
}

/// O status de uma sessão viva: as partes de `afk_status_from_parts`, mais o
/// teto do sorteio e a espera por tela cheia, que só a sessão sabe.
#[cfg(target_os = "windows")]
fn afk_status_from(session: &AfkSession) -> AfkStatusPayload {
    let Ok(config) = session.config.lock().map(|guard| guard.clone()) else {
        return AfkStatusPayload::default();
    };
    let accounts = session
        .accounts
        .lock()
        .map(|guard| guard.clone())
        .unwrap_or_default();
    let mut status = afk_status_from_parts(
        Some(session.started_at_ms),
        config.interval_seconds,
        &config.key,
        config.mode,
        config.default_point,
        &accounts,
    );
    status.interval_max_seconds = config.interval_max_seconds;
    status.waiting_fullscreen = session.waiting_fullscreen.load(Ordering::Relaxed);
    status.initial_press_at = session.initial_press_at_ms.lock().map(|at| *at).unwrap_or(None);
    afk_rows_with_initial_press(&mut status.accounts, status.initial_press_at);
    status
}

/// Com o toque inicial pendente, a próxima visita de cada conta é ele (0:30
/// depois de ligar), não o primeiro ciclo normal (dono, 07/12/2026: o cartão e
/// o "Next" das estatísticas mostravam 14:59 enquanto o toque saía em 0:30).
/// Depois do toque (`None`), vale o `next_due_ms` de cada conta.
fn afk_rows_with_initial_press(rows: &mut [AfkAccountStatus], initial_press_at: Option<i64>) {
    let Some(at) = initial_press_at else {
        return;
    };
    for row in rows {
        row.next_send_at_ms = row.next_send_at_ms.min(at);
    }
}

/// O status de agora: o da sessão ligada, ou o "desligado".
#[cfg(target_os = "windows")]
pub(crate) fn current_afk_status() -> AfkStatusPayload {
    AFK_MANAGER
        .get_session()
        .map(|session| afk_status_from(&session))
        .unwrap_or_default()
}

/// Fora do Windows não há sessão: sempre o status "desligado".
#[cfg(not(target_os = "windows"))]
pub(crate) fn current_afk_status() -> AfkStatusPayload {
    AfkStatusPayload::default()
}

/// Manda o status para a tela (e para a overlay, que ouve o mesmo evento).
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn emit_afk_status(handle: &tauri::AppHandle) {
    let _delivered = handle.emit("afk-status", current_afk_status());
}

/// Uma linha de aviso no Console por conta cuja visita falhou e vai ser
/// tentada de novo (`afk_failure_log_lines`).
#[cfg(target_os = "windows")]
fn log_afk_failures(
    app: &tauri::AppHandle,
    outcome: &[(i64, Option<AfkSendError>)],
    accounts: &HashMap<i64, AfkAccountRuntime>,
    interval_ms: i64,
    now_ms: i64,
) {
    for (user_id, line) in afk_failure_log_lines(outcome, accounts, interval_ms, now_ms) {
        emit_launch_log(app, user_id, "warn", "afk", line);
    }
}

/// Os avisos do ciclo no Console, um por linha, da conta de cada um.
#[cfg(target_os = "windows")]
fn log_afk_notes(app: &tauri::AppHandle, notes: &[(i64, LogMsg)]) {
    for (user_id, line) in notes {
        emit_launch_log(app, *user_id, "warn", "afk", line.clone());
    }
}

/// Ciclo concluído, com quantas contas receberam a tecla. É o gancho do aviso
/// sonoro opcional da tela: o usuário está usando o PC e o piscar do foco fica
/// sem explicação se nada avisa que foi o app.
#[cfg(target_os = "windows")]
fn emit_afk_cycle(app: &tauri::AppHandle, sent: u32) {
    let _ = app.emit("afk-cycle", serde_json::json!({ "sent": sent }));
}

/// O resultado de um ciclo, conta a conta: `None` = recebeu, ou o motivo.
#[cfg(target_os = "windows")]
type AfkCycleOutcome = Vec<(i64, Option<AfkSendError>)>;

/// Um ciclo, bloqueante (roda em `spawn_blocking`): traz a janela de cada conta
/// para a frente, manda a tecla, o clique ou a gravação e devolve o foco a quem
/// o tinha. Também é o ciclo das gravações avulsas (commands/recordings.rs).
#[cfg(target_os = "windows")]
// Só as Gravações (PRO) chamam: o ciclo do AFK usa `run_afk_cycle_noted`.
#[allow(dead_code)]
pub(crate) fn run_afk_cycle_blocking(
    action: &AfkCycleAction,
    targets: &[i64],
    stop_flag: &AtomicBool,
    hide_windows: bool,
) -> Result<AfkCycleOutcome, String> {
    run_afk_cycle_noted(action, targets, stop_flag, hide_windows).map(|(outcome, _)| outcome)
}

/// Avisos de um ciclo para o Console, por conta, além do resultado (hoje: o
/// ponto do clique coberto, `AfkCoverRescue::console_line`).
#[cfg(target_os = "windows")]
type AfkCycleNotes = Vec<(i64, LogMsg)>;

/// O ciclo de `run_afk_cycle_blocking`, devolvendo também os avisos do Console.
#[cfg(target_os = "windows")]
fn run_afk_cycle_noted(
    action: &AfkCycleAction,
    targets: &[i64],
    stop_flag: &AtomicBool,
    hide_windows: bool,
) -> Result<(AfkCycleOutcome, AfkCycleNotes), String> {
    use platform::windows;

    // Um corpo de ciclo por vez, mesmo depois de a task assíncrona ser abortada.
    let _one_body = AFK_CYCLE_SEQ.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    // Enquanto o ciclo troca de janela e envia, chacoalhar o mouse para a sessão.
    let _shake_armed = afk_cycle_running();
    // A janela que o usuário usava: é para ela que o foco volta no fim.
    let previous_foreground = platform::windows::get_foreground_hwnd();

    // A janela de cada conta vem de um PID rastreado e ainda vivo. O PID de um
    // cliente que fechou pode ter sido reaproveitado pelo Windows para
    // outro programa qualquer: só vale PID que ainda é um Roblox.
    let alive: HashSet<u32> = windows::get_roblox_pids().into_iter().collect();
    let tracker = windows::tracker();

    let window_of = |user_id: i64| {
        tracker
            .get_pid(user_id)
            .filter(|pid| alive.contains(pid))
            .and_then(windows::find_main_window)
            .filter(|hwnd| windows::window_exists(*hwnd))
    };
    // Onde cada janela estava **antes** de o ciclo mexer em qualquer uma
    // (ideia 44): minimizada ou não, e qual janela estava logo acima. Lido de
    // todas antes da primeira vir para frente — depois disso a pilha já mudou.
    let before: HashMap<isize, (bool, isize)> = targets
        .iter()
        .filter_map(|&user_id| window_of(user_id))
        .map(|hwnd| {
            let minimized = windows::window_is_minimized(hwnd);
            let above = if minimized { 0 } else { windows::window_above(hwnd) as isize };
            (hwnd as isize, (minimized, above))
        })
        .collect();

    let mut focus_taken = false;
    // Janelas que o ciclo trouxe para frente: se no fim a da frente não é
    // nenhuma delas, foi o usuário que escolheu outra (issue #23).
    let mut cycle_windows = Vec::new();
    // Como cada janela que o ciclo trouxe volta ao lugar, no fim.
    let mut put_back: Vec<(isize, AfkPutBack)> = Vec::new();
    let mut outcome: Vec<(i64, Option<AfkSendError>)> = Vec::new();
    let mut notes: AfkCycleNotes = Vec::new();
    // Janelas que o ciclo deixou transparentes: voltam a aparecer só depois
    // de devolvidas ao lugar (minimizadas ou atrás), no fim.
    let mut hidden: Vec<windows::HiddenWindow> = Vec::new();
    let action_is_key = matches!(action, AfkCycleAction::Key(_));

    for &user_id in targets {
        let hwnd = window_of(user_id);

        match afk_cycle_step(stop_flag.load(Ordering::Relaxed), hwnd.is_some()) {
            AfkCycleStep::Abort => break,
            AfkCycleStep::Skip => {
                outcome.push((user_id, Some(AfkSendError::NoWindow)));
            }
            AfkCycleStep::Send => {
                let hwnd = match hwnd {
                    Some(hwnd) => hwnd,
                    None => continue,
                };
                // Quem trabalha com os clientes minimizados (ou cobertos) não
                // pediu para vê-los: a janela volta ao lugar no fim do ciclo.
                let (was_minimized, above) = before
                    .get(&(hwnd as isize))
                    .copied()
                    .unwrap_or_else(|| (windows::window_is_minimized(hwnd), 0));
                let plan = afk_put_back_plan(was_minimized, above, hwnd as isize);
                if !put_back.iter().any(|(h, _)| *h == hwnd as isize) {
                    put_back.push((hwnd as isize, plan));
                }
                // Recusado (o usuário mexeu em outra janela), tenta de novo
                // depois de um movimento de mouse de zero pixel — ver
                // `bring_forward_for_cycle`.
                // Foco sem aparecer (Afk.HideWindows): a janela que não estava à
                // vista fica transparente enquanto tem o foco.
                if windows::should_hide_during_focus(
                    hide_windows,
                    was_minimized,
                    !was_minimized && windows::window_partly_visible(hwnd),
                ) {
                    if let Some(saved) = windows::make_window_invisible(hwnd, afk_hidden_alpha(action_is_key)) {
                        hidden.push(saved);
                    }
                }
                let requested = windows::bring_forward_for_cycle(hwnd);
                if requested && hide_windows && afk_tuck_before_action(action_is_key) {
                    // Volta na hora para a profundidade de antes; o foco fica.
                    windows::tuck_window_after_focus(
                        hwnd,
                        was_minimized,
                        above as windows_sys::Win32::Foundation::HWND,
                    );
                }
                focus_taken = true;
                cycle_windows.push(hwnd);
                std::thread::sleep(std::time::Duration::from_millis(AFK_FOCUS_SETTLE_MS));

                let ready = afk_window_is_ready(
                    requested,
                    windows::get_foreground_hwnd() as isize,
                    hwnd as isize,
                );

                let result = if !ready {
                    // O Windows não deixou a janela vir para frente. Tecla ou
                    // clique aqui cairiam na janela do usuário.
                    Some(AfkSendError::FocusDenied)
                } else {
                    match action {
                        AfkCycleAction::Key(key) => windows::tap_afk_key(key, AFK_KEY_HOLD_MS, || {
                            // Antes do segundo toque de um par de setas: a
                            // janela do alvo ainda está na frente e ninguém
                            // mandou parar?
                            afk_can_send_next_tap(
                                stop_flag.load(Ordering::Relaxed),
                                windows::get_foreground_hwnd() as isize,
                                hwnd as isize,
                            )
                        })
                        .err()
                        .map(|_| AfkSendError::KeyRefused),
                        AfkCycleAction::Click { points, fallback_key } => {
                            let point = points.get(&user_id).copied().unwrap_or(AFK_DEFAULT_POINT);
                            match windows::click_afk_point(hwnd, point, AFK_KEY_HOLD_MS) {
                                Ok(()) => None,
                                Err(windows::ClickFailure::Refused(_)) => Some(AfkSendError::ClickRefused),
                                Err(windows::ClickFailure::Covered { by, pressed }) => {
                                    // Outra janela cobre o ponto: a tecla do AFK,
                                    // ou o mouse se move (sem clicar) sobre outro
                                    // ponto livre do jogo (`afk_rescue_covered_click`).
                                    let rescue = afk_rescue_covered_click(
                                        fallback_key.as_deref(),
                                        pressed,
                                        point,
                                        |key| {
                                            let in_front = || {
                                                afk_can_send_next_tap(
                                                    stop_flag.load(Ordering::Relaxed),
                                                    windows::get_foreground_hwnd() as isize,
                                                    hwnd as isize,
                                                )
                                            };
                                            in_front() && windows::tap_afk_key(key, AFK_KEY_HOLD_MS, in_front).is_ok()
                                        },
                                        |spot| windows::afk_point_is_free(hwnd, spot),
                                        |spot| windows::move_afk_pointer(hwnd, spot).is_ok(),
                                    );
                                    let cover_pid = windows::window_pid(by as windows_sys::Win32::Foundation::HWND);
                                    let name = afk_cover_window_name(
                                        cover_pid.and_then(windows::exe_name_of),
                                        cover_pid == Some(std::process::id()),
                                    );
                                    notes.push((user_id, rescue.console_line(name)));
                                    rescue.send_error()
                                }
                            }
                        }
                    }
                };

                // Clique e gravação: só agora volta para trás (o clique precisava
                // dela por cima do ponto). O foco continua com ela até o fim.
                if requested && hide_windows && !afk_tuck_before_action(action_is_key) {
                    windows::tuck_window_after_focus(
                        hwnd,
                        was_minimized,
                        above as windows_sys::Win32::Foundation::HWND,
                    );
                }
                outcome.push((user_id, result));
                std::thread::sleep(std::time::Duration::from_millis(AFK_BETWEEN_WINDOWS_MS));
            }
        }
    }

    let give_back = if afk_should_restore_focus(stop_flag.load(Ordering::Relaxed), focus_taken)
        && windows::window_exists(previous_foreground)
    {
        // Só o primeiro plano volta: a janela do usuário não é restaurada nem
        // desmaximizada (o `focus_window` restauraria uma janela minimizada).
        // A volta é conferida na tela e repetida se o Windows recusar — o que
        // acontece com o usuário mexendo em outra janela durante o ciclo.
        let back = windows::give_focus_back_after_cycle(previous_foreground, &cycle_windows);
        if back == windows::GiveBack::Denied {
            eprintln!("[afk] o Windows recusou devolver o foco à janela anterior");
        }
        Some(back)
    } else {
        None
    };

    // O foco voltou de verdade para a janela do usuário? Só então a da frente
    // não é mais uma janela do Roblox que o ciclo trouxe.
    let focus_returned = matches!(
        give_back,
        Some(windows::GiveBack::Restored | windows::GiveBack::UserMovedOn)
    );
    // Só depois de o foco voltar: minimizar a janela do Roblox enquanto ela é a
    // da frente fazia o Windows ativar a próxima da pilha (o piscar entre
    // janelas), e pô-la embaixo com `SWP_NOACTIVATE` a deixaria ativa mas
    // escondida. A da frente, quando o foco **não** voltou (parada, ou give-back
    // recusado), fica como está; as outras voltam ao lugar. Nada aqui ativa
    // janela.
    let foreground_now = windows::get_foreground_hwnd() as isize;
    for index in afk_put_back_order(&put_back) {
        let (hwnd, plan) = put_back[index];
        if !afk_should_put_back(hwnd == foreground_now, focus_returned) {
            continue;
        }
        match plan {
            AfkPutBack::Minimize => {
                windows::minimize_window_quietly(hwnd as windows_sys::Win32::Foundation::HWND);
            }
            AfkPutBack::Below(above) => {
                windows::put_window_below(
                    hwnd as windows_sys::Win32::Foundation::HWND,
                    above as windows_sys::Win32::Foundation::HWND,
                );
            }
            AfkPutBack::Leave => {}
        }
    }
    // Já de volta ao lugar: agora podem aparecer de novo.
    for saved in hidden {
        windows::restore_window_visibility(saved);
    }

    Ok((outcome, notes))
}

/// A ação do ciclo. O ponto próprio de cada conta é lido **agora**, dos campos
/// dela: mudar o ponto de uma conta vale no ciclo seguinte, sem religar o modo.
#[cfg(target_os = "windows")]
fn afk_cycle_action(app: &tauri::AppHandle, config: &AfkConfig, targets: &[i64]) -> AfkCycleAction {
    match config.mode {
        AfkMode::Key => AfkCycleAction::Key(config.key.clone()),
        AfkMode::Click => {
            let overrides: HashMap<i64, AfkPoint> = app
                .state::<AccountStore>()
                .get_all()
                .unwrap_or_default()
                .into_iter()
                .filter(|account| targets.contains(&account.user_id))
                .filter_map(|account| {
                    afk_point_from_fields(&account.fields).map(|point| (account.user_id, point))
                })
                .collect();
            AfkCycleAction::Click {
                points: afk_points_for_targets(targets, config.default_point, &overrides),
                fallback_key: afk_click_fallback_key(&config.key),
            }
        }
    }
}

#[cfg(target_os = "windows")]
async fn run_afk_session(app: AppHandle, session: AfkSession) {
    // Quando saiu o último aviso de "ciclo em 3 s" (um por ciclo).
    let mut warned_at: Option<i64> = None;
    loop {
        if session.stop_flag.load(Ordering::Relaxed) {
            break;
        }
        // Parada de emergência por chacoalhar (`Afk.ShakeToStop`): o vigia
        // liga com a sessão e a cada tique — ligar a opção no meio vale.
        ensure_shake_watch(&app);

        let Ok(config) = session.config.lock().map(|c| c.clone()) else {
            break;
        };
        let interval_ms = afk_interval_ms(config.interval_seconds);
        let initial_at = session.initial_press_at_ms.lock().map(|at| *at).unwrap_or(None);
        let Ok((targets, initial_press)) = session
            .accounts
            .lock()
            .map(|map| afk_cycle_targets(&map, interval_ms, now_ms(), initial_at))
        else {
            break;
        };

        // Tela cheia de outro programa na frente: espera em vez de roubar o
        // foco (ideia 25). Confere de novo a cada tique, até o teto.
        let gate = if targets.is_empty() {
            AfkGate::Send
        } else {
            let enabled = afk_wait_for_fullscreen_enabled(
                &app.state::<SettingsStore>().get_string("Afk", "WaitForFullscreen"),
            );
            let in_front = enabled
                && tokio::task::spawn_blocking(afk_fullscreen_in_front)
                    .await
                    .unwrap_or(false);
            let now = now_ms();
            let due_since = match (initial_press, initial_at) {
                (true, Some(at)) => at,
                _ => session
                    .accounts
                    .lock()
                    .map(|map| afk_due_since(&map, &targets, interval_ms, now))
                    .unwrap_or(now),
            };
            afk_fullscreen_gate(enabled, in_front, due_since, now, AFK_FULLSCREEN_MAX_WAIT_MS)
        };
        // Bipe de aviso 3 s antes (a tela toca o som no `afk-cycle-soon`).
        let warning_enabled = afk_beep_before_cycle_enabled(
            &app.state::<SettingsStore>().get_string("Afk", "BeepBeforeCycle"),
        );
        let next_due = session.accounts.lock().ok().and_then(|map| {
            map.values()
                .map(|entry| entry.next_due_ms(interval_ms))
                .chain(initial_at)
                .min()
        });
        let now = now_ms();
        let (warn_now, may_send) = afk_warning_step(warning_enabled, next_due, now, warned_at);
        if warn_now && gate == AfkGate::Send {
            warned_at = Some(now);
            // Abre a janela de aviso da parada de emergência: daqui até o ciclo
            // acabar, chacoalhar o mouse para (antes disso, não).
            session.warned_at_ms.store(now, Ordering::SeqCst);
            ensure_shake_watch(&app);
            let _ = app.emit("afk-cycle-soon", serde_json::json!({ "inMs": AFK_WARNING_LEAD_MS }));
        }
        let waiting = gate == AfkGate::Wait;
        if session.waiting_fullscreen.swap(waiting, Ordering::Relaxed) != waiting {
            if waiting {
                emit_session_log(
                    &app,
                    "info",
                    "afk",
                    "AFK mode is waiting: a full-screen window is in front",
                );
            }
            emit_afk_status(&app);
        }

        if !targets.is_empty() && !waiting && may_send {
            warned_at = None;
            session.warned_at_ms.store(AFK_NO_WARNING, Ordering::SeqCst);
            let result = {
                // Um ciclo por vez, também contra o "enviar agora" da tela.
                let _turn = AFK_CYCLE_LOCK.lock().await;
                let action = afk_cycle_action(&app, &config, &targets);
                let hide = afk_hide_windows(&app.state::<SettingsStore>().get_string("Afk", "HideWindows"));
                let stop = session.stop_flag.clone();
                let visit = targets.clone();
                tokio::task::spawn_blocking(move || run_afk_cycle_noted(&action, &visit, &stop, hide))
                    .await
                    .unwrap_or_else(|join| Err(format!("AFK cycle failed: {join}")))
            };
            // Os avisos do ciclo (ponto do clique coberto) vão para o Console.
            let result = result.map(|(outcome, notes)| {
                log_afk_notes(&app, &notes);
                outcome
            });
            // Lido **depois** do ciclo: a espera até o próximo envio conta do fim
            // do ciclo, que foi o pedido do dono ("10 segundos depois que um
            // ciclo acabar"). O intervalo efetivo de cada conta fica sendo o
            // intervalo mais a duração do ciclo (~0,44 s por conta visitada), e
            // isso é de propósito: com intervalo curto, marcar no começo
            // deixaria quase nenhuma folga entre um ciclo longo e o seguinte.
            let finished_at = now_ms();
            let sent = match &result {
                Ok(outcome) => outcome.iter().filter(|(_, error)| error.is_none()).count() as u32,
                Err(_) => 0,
            };

            if let Ok(mut map) = session.accounts.lock() {
                afk_record_cycle(&mut map, &targets, &result, finished_at);
                if let Ok(outcome) = &result {
                    log_afk_failures(&app, outcome, &map, interval_ms, finished_at);
                }
            }
            // O toque inicial saiu: o relógio de cada conta já marca o fim desta
            // visita (`afk_record_cycle`), e o ciclo normal conta daqui.
            if initial_press {
                if let Ok(mut at) = session.initial_press_at_ms.lock() {
                    *at = None;
                }
            }
            emit_afk_status(&app);
            if sent > 0 {
                emit_afk_cycle(&app, sent);
            }
        }

        tokio::time::sleep(Duration::from_millis(AFK_TICK_MS as u64)).await;
    }

    // O laço acabou: quem guardava esta sessão deixa de guardar, e quem
    // espera a saída (`stop_afk_session`) é avisado.
    AFK_MANAGER.release_if_current(session.id);
    session.stopped.store(true, Ordering::SeqCst);
    session.stopped_notify.notify_one();
    let _delivered = app.emit("afk-stopped", ());
    emit_afk_status(&app);
}

/// Para a sessão e a tarefa do laço. O laço tem até 2 s para ver o pedido e
/// sair sozinho (no meio de um ciclo, é o tempo de devolver o foco e as
/// janelas); depois disso a tarefa é abortada e a sessão sai de todo jeito.
#[cfg(target_os = "windows")]
async fn stop_afk_session() {
    let Some(session) = AFK_MANAGER.get_session() else {
        // sem sessão: só a tarefa, se ainda houver uma
        return AFK_MANAGER.abort_task();
    };
    session.stop_flag.store(true, Ordering::SeqCst);
    if !session.stopped.load(Ordering::SeqCst) {
        let wait_exit = session.stopped_notify.notified();
        let _ = tokio::time::timeout(Duration::from_secs(2), wait_exit).await;
    }
    AFK_MANAGER.abort_and_forget();
}

#[cfg(target_os = "windows")]
#[tauri::command]
async fn start_afk_mode(
    app: tauri::AppHandle,
    user_ids: Vec<i64>,
    interval_seconds: i64,
    key: String,
    mode: String,
    click_x: f64,
    click_y: f64,
) -> Result<AfkStatusPayload, String>
{
    let user_ids = dedupe_preserving_order(user_ids);
    // O modo gravação é PRO: na grátis o pedido volta com o código que abre o upgrade.
    if mode.trim().eq_ignore_ascii_case("recording") {
        return Err(crate::license::pro_required_error(crate::license::ProFeature::Recordings));
    }
    let mode = AfkMode::parse(&mode);
    validate_afk_start(mode, &key, &user_ids)?;

    stop_afk_session().await;

    // Opção Aleatório: o INI guarda o teto da faixa; o `interval_seconds` que a
    // tela manda é o mínimo.
    let interval_max_seconds = {
        let settings = app.state::<SettingsStore>();
        afk_interval_max_seconds_from_settings(
            settings.get_bool("Afk", "IntervalRandom"),
            &settings.get_string("Afk", "IntervalMaxMinutes"),
            &settings.get_string("Afk", "IntervalMaxSeconds"),
        )
    };
    let session = new_afk_session(
        AFK_MANAGER.next_session_id(),
        now_ms(),
        AfkConfig {
            interval_seconds: clamp_afk_interval_seconds(interval_seconds),
            interval_max_seconds,
            key,
            mode,
            default_point: AfkPoint::clamped(click_x, click_y),
        },
        &user_ids,
    );

    let live = Some(session.clone());
    AFK_MANAGER.replace_session(live);
    let loop_task = tauri::async_runtime::spawn(run_afk_session(app.clone(), session));
    AFK_MANAGER.set_task(loop_task);

    let snapshot = current_afk_status();
    emit_afk_status(&app);
    Ok(snapshot)
}

#[cfg(target_os = "windows")]
#[tauri::command]
async fn stop_afk_mode(app: AppHandle) -> Result<(), String> {
    stop_afk_session().await;
    emit_afk_status(&app);
    Ok(())
}

/// A pessoa usou a janela do MultiAlt (clique, tecla ou rolagem, vistos pela
/// tela no DOM — `useAfkQuietReporter`): o toque inicial pendente adia 30 s.
/// Não lê entrada nenhuma: só recebe o aviso. Grátis.
#[cfg(target_os = "windows")]
#[tauri::command]
fn afk_note_app_activity(app: AppHandle) {
    let Some(session) = AFK_MANAGER.get_session() else {
        return;
    };
    let interval_ms = session
        .config
        .lock()
        .map(|c| afk_interval_ms(c.interval_seconds))
        .unwrap_or(0);
    let changed = {
        let Ok(mut at) = session.initial_press_at_ms.lock() else {
            return;
        };
        let next = afk_postpone_initial_press(*at, now_ms(), session.started_at_ms, interval_ms);
        let changed = next != *at;
        *at = next;
        changed
    };
    if changed {
        emit_afk_status(&app);
    }
}

#[cfg(not(target_os = "windows"))]
#[tauri::command]
fn afk_note_app_activity() {}

/// Liga e desliga contas de uma sessão em andamento. Conta que sai para de
/// receber tecla; o cliente dela **não** é tocado. Lista vazia para a sessão.
#[cfg(target_os = "windows")]
#[tauri::command]
async fn set_afk_accounts(
    app: tauri::AppHandle,
    user_ids: Vec<i64>,
) -> Result<AfkStatusPayload, String>
{
    let user_ids = dedupe_preserving_order(user_ids);
    let Some(session) = AFK_MANAGER.get_session() else {
        return Err("AFK mode is not running".into());
    };

    if user_ids.is_empty() {
        stop_afk_session().await;
        let snapshot = current_afk_status();
        emit_afk_status(&app);
        return Ok(snapshot);
    }

    let now = now_ms();
    let spread_ms = session.config.lock().map(|c| c.spread_ms()).unwrap_or(0);
    if let Ok(mut map) = session.accounts.lock() {
        map.retain(|user_id, _| user_ids.contains(user_id));
        for uid in &user_ids {
            map.entry(*uid)
                .or_insert_with(|| AfkAccountRuntime::joined_with_spread(*uid, now, spread_ms));
        }
    }

    let snapshot = current_afk_status();
    emit_afk_status(&app);
    Ok(snapshot)
}

/// Um ciclo agora, nas contas que o usuário escolheu na tela. Existe para ele
/// conferir que o envio funciona sem esperar o intervalo — e é uma ação dele,
/// explícita, não do agendador.
///
/// Com sessão em andamento, o relógio das contas visitadas é remarcado: senão o
/// envio manual seria seguido de outro logo depois.
#[cfg(target_os = "windows")]
#[tauri::command]
async fn afk_trigger_now(app: tauri::AppHandle, user_ids: Vec<i64>) -> Result<u32, String> {
    let requested = dedupe_preserving_order(user_ids);

    // Envio manual só alcança conta que **está** no modo: fora dele, nem trazer
    // a janela para frente é permitido.
    let Some(session) = AFK_MANAGER.get_session() else {
        return Err("Start AFK mode before sending the key by hand".into());
    };
    let user_ids = session
        .accounts
        .lock()
        .map(|map| afk_manual_targets(&requested, &map))
        .unwrap_or_default();
    if user_ids.is_empty() {
        return Err("None of those accounts is in AFK mode".into());
    }
    // Tecla ou clique: o da sessão ligada, não um que a tela mande agora.
    let config = session
        .config
        .lock()
        .map(|c| c.clone())
        .map_err(|_| "AFK mode is not running".to_string())?;
    validate_afk_start(config.mode, &config.key, &user_ids)?;

    let action = afk_cycle_action(&app, &config, &user_ids);
    let hide = afk_hide_windows(&app.state::<SettingsStore>().get_string("Afk", "HideWindows"));
    let stop = session.stop_flag.clone();
    let visit = user_ids.clone();
    let outcome = {
        // O mesmo "um ciclo por vez" do laço da sessão.
        let _turn = AFK_CYCLE_LOCK.lock().await;
        tokio::task::spawn_blocking(move || run_afk_cycle_noted(&action, &visit, &stop, hide))
            .await
            .map_err(|e| format!("AFK cycle failed: {}", e))??
    };
    let (outcome, notes) = outcome;
    log_afk_notes(&app, &notes);

    let sent = outcome.iter().filter(|(_, error)| error.is_none()).count() as u32;
    // Como no laço: o relógio marca o fim do ciclo.
    let finished_at = now_ms();
    let interval_ms = afk_interval_ms(config.interval_seconds);
    if let Ok(mut map) = session.accounts.lock() {
        afk_record_cycle(&mut map, &user_ids, &Ok(outcome.clone()), finished_at);
        log_afk_failures(&app, &outcome, &map, interval_ms, finished_at);
    }
    emit_afk_status(&app);

    if sent > 0 {
        emit_afk_cycle(&app, sent);
    }
    Ok(sent)
}

#[cfg(not(target_os = "windows"))]
#[tauri::command]
async fn afk_trigger_now(_user_ids: Vec<i64>) -> Result<u32, String> {
    Err("AFK mode is only available on Windows".into())
}

#[cfg(not(target_os = "windows"))]
#[tauri::command]
async fn start_afk_mode(
    _user_ids: Vec<i64>,
    _interval_seconds: i64,
    _key: String,
    _mode: String,
    _click_x: f64,
    _click_y: f64,
) -> Result<AfkStatusPayload, String>
{
    Err("AFK mode is only available on Windows".into())
}

#[cfg(not(target_os = "windows"))]
#[tauri::command]
async fn stop_afk_mode(_app: AppHandle) -> Result<(), String> {
    Ok(())
}

#[cfg(not(target_os = "windows"))]
#[tauri::command]
async fn set_afk_accounts(_user_ids: Vec<i64>) -> Result<AfkStatusPayload, String> {
    Err("AFK mode is only available on Windows".into())
}

/// O Marcar: abre o seletor de ponto (`commands/afk_point_picker.rs`), espera
/// o **próximo clique** e diz de que conta é a janela embaixo dele e onde, em
/// porcentagem. Só vale cliente aberto por este app e que ainda é um Roblox —
/// PID reaproveitado pelo Windows não conta. O clique cai na janela do seletor
/// (evento da página), nunca num gancho global. Esc, botão direito ou 30 s:
/// erro `cancelled`, que a tela não mostra.
#[cfg(target_os = "windows")]
#[tauri::command]
async fn afk_capture_point(app: tauri::AppHandle) -> Result<AfkCapturedPoint, String> {
    let point = afk_pick_screen_point(&app).await?;
    afk_capture_at(point)
}

/// De que conta é a janela no ponto de tela (pixels físicos) e onde, em
/// porcentagem da área interna dela.
#[cfg(target_os = "windows")]
fn afk_capture_at(point: (i32, i32)) -> Result<AfkCapturedPoint, String> {
    use platform::windows;
    let hwnd = windows::root_window_at(point.0, point.1);
    let alive: HashSet<u32> = windows::get_roblox_pids().into_iter().collect();
    let tracked: Vec<(i64, u32)> = windows::tracker()
        .get_all()
        .into_iter()
        .filter(|process| alive.contains(&process.pid))
        .map(|process| (process.user_id, process.pid))
        .collect();
    afk_capture_from_parts(
        point,
        windows::window_pid(hwnd),
        &tracked,
        windows::client_rect_on_screen(hwnd),
    )
}

#[cfg(not(target_os = "windows"))]
#[tauri::command]
async fn afk_capture_point() -> Result<AfkCapturedPoint, String> {
    Err("AFK mode is only available on Windows".into())
}

#[tauri::command]
fn get_afk_mode_status() -> Result<AfkStatusPayload, String>
{
    Ok(current_afk_status())
}

/// O vocabulário de teclas-base que o backend sabe mandar, para o campo de
/// captura da tela recusar na hora a tecla que não daria em nada — em vez de
/// manter uma segunda lista no frontend, que sairia do lugar.
#[tauri::command]
fn get_afk_keys() -> Result<Vec<String>, String> {
    Ok(afk_key_names())
}

#[cfg(test)]
mod afk_warning_tests {
    use super::*;

    // Bipe de aviso 3 s antes do ciclo (`Afk.BeepBeforeCycle`, pedido do dono em
    // 26/10/2026): dá tempo de soltar o mouse e o teclado antes de o foco sair.

    const DUE: i64 = 100_000;

    #[test]
    fn off_it_never_warns_nor_holds_the_cycle() {
        assert_eq!(afk_warning_step(false, Some(DUE), DUE, None), (false, true));
    }

    #[test]
    fn it_warns_three_seconds_before_the_cycle() {
        assert_eq!(afk_warning_step(true, Some(DUE), DUE - 5_000, None), (false, true));
        assert_eq!(afk_warning_step(true, Some(DUE), DUE - AFK_WARNING_LEAD_MS, None), (true, false));
    }

    #[test]
    fn the_cycle_waits_until_three_seconds_after_the_warning() {
        // O tique de 1 s pode avisar com menos de 3 s pela frente: o ciclo espera.
        let warned = DUE - 2_000;
        assert_eq!(afk_warning_step(true, Some(DUE), DUE, Some(warned)), (false, false));
        assert_eq!(afk_warning_step(true, Some(DUE), warned + AFK_WARNING_LEAD_MS, Some(warned)), (false, true));
    }

    #[test]
    fn a_cycle_that_was_due_before_the_warning_is_warned_first() {
        // Ligar a opção com a conta já na hora (ou voltar da espera da tela cheia).
        assert_eq!(afk_warning_step(true, Some(DUE), DUE + 60_000, None), (true, false));
    }

    #[test]
    fn an_old_warning_does_not_count_for_a_late_cycle() {
        // A tela cheia segurou o ciclo por minutos: avisa de novo antes de enviar.
        let warned = DUE - 3_000;
        assert_eq!(afk_warning_step(true, Some(DUE), warned + AFK_WARNING_STALE_MS + 1, Some(warned)), (true, false));
    }

    #[test]
    fn no_account_means_nothing_to_warn() {
        assert_eq!(afk_warning_step(true, None, DUE, None), (false, true));
    }

    #[test]
    fn the_warning_setting_is_off_unless_turned_on() {
        assert!(!afk_beep_before_cycle_enabled(""));
        assert!(!afk_beep_before_cycle_enabled("false"));
        assert!(afk_beep_before_cycle_enabled("true"));
    }
}

#[cfg(test)]
mod afk_command_tests {
    use super::*;

    // ── tecla capturada: vocabulário, combinações e recusas ─────────────────

    /// Os casos que a tela também roda (`afkKeyCapture.test.ts`): Rust e tela
    /// têm de aceitar e recusar exatamente as mesmas teclas.
    fn afk_key_cases() -> serde_json::Value {
        serde_json::from_str(include_str!(
            "../../../src/components/afk-mode/clicks/afkKeyCases.json"
        ))
        .expect("afkKeyCases.json é JSON válido")
    }

    #[test]
    fn the_base_keys_are_exactly_the_ones_the_screen_knows() {
        let cases = afk_key_cases();
        let listed: Vec<String> = cases["baseKeys"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap().to_string())
            .collect();
        assert_eq!(afk_key_names(), listed);
        assert_eq!(get_afk_keys().unwrap(), listed);
    }

    #[test]
    fn every_base_key_alone_maps_to_one_tap() {
        for name in afk_key_names() {
            let refused_alone = name == "Alt" || name == "F10";
            let taps = afk_key_taps(&name);
            assert_eq!(taps.is_some(), !refused_alone, "{name}");
            if let Some(taps) = taps {
                assert_eq!(taps.len(), 1, "{name}");
                assert!(taps[0].modifiers.is_empty(), "{name}");
            }
        }
    }

    #[test]
    fn the_shared_cases_are_accepted_with_the_canonical_name() {
        let cases = afk_key_cases();
        for (asked, canonical) in cases["accepted"].as_object().unwrap() {
            let checked = afk_key_check(asked);
            assert_eq!(
                checked.as_ref().map(|(name, _)| name.as_str()).map_err(|r| r.as_str()),
                Ok(canonical.as_str().unwrap()),
                "{asked:?}"
            );
        }
    }

    #[test]
    fn the_shared_cases_are_refused_with_the_same_reason_as_the_screen() {
        let cases = afk_key_cases();
        for (asked, reason) in cases["refused"].as_object().unwrap() {
            assert_eq!(
                afk_key_check(asked).map(|(name, _)| name).map_err(|r| r.as_str()),
                Err(reason.as_str().unwrap()),
                "{asked:?}"
            );
            assert_eq!(afk_key_taps(asked), None, "{asked:?} não pode chegar ao SendInput");
        }
    }

    #[test]
    fn a_combination_holds_the_modifiers_in_order_around_the_key() {
        // Ctrl (esquerdo) e Shift (esquerdo) descem antes do E e sobem depois.
        assert_eq!(
            afk_key_taps("Ctrl+Shift+E"),
            Some(vec![AfkTap { modifiers: vec![0xA2, 0xA0], vk: 0x45, extended: false }])
        );
        // A ordem gravada não muda a ordem do envio: sempre Ctrl, Shift, Alt.
        assert_eq!(afk_key_taps("Alt+Shift+Ctrl+Z"), afk_key_taps("Ctrl+Shift+Alt+Z"));
        assert_eq!(
            afk_key_taps("Alt+Enter"),
            Some(vec![AfkTap { modifiers: vec![0xA4], vk: 0x0D, extended: false }])
        );
    }

    #[test]
    fn a_modifier_alone_is_its_own_tap() {
        assert_eq!(afk_key_taps("Shift"), Some(vec![AfkTap::plain(0xA0, false)]));
        assert_eq!(afk_key_taps("Ctrl"), Some(vec![AfkTap::plain(0xA2, false)]));
    }

    #[test]
    fn navigation_keys_and_arrows_are_extended() {
        for name in ["Up", "Down", "Left", "Right", "Delete", "Insert", "Home", "End", "PageUp", "PageDown"] {
            let taps = afk_key_taps(name).unwrap_or_else(|| panic!("{name}"));
            assert!(taps[0].extended, "{name} é tecla estendida");
        }
        for name in ["Space", "Enter", "Numpad5", "F5", "A", "0"] {
            assert!(!afk_key_taps(name).unwrap()[0].extended, "{name}");
        }
    }

    #[test]
    fn the_keys_carry_the_windows_virtual_key_codes() {
        assert_eq!(afk_virtual_key("Space"), Some(0x20));
        assert_eq!(afk_virtual_key("W"), Some(0x57));
        assert_eq!(afk_virtual_key("1"), Some(0x31));
        assert_eq!(afk_virtual_key("0"), Some(0x30));
        assert_eq!(afk_virtual_key("Enter"), Some(0x0D));
        assert_eq!(afk_virtual_key("Tab"), Some(0x09));
        assert_eq!(afk_virtual_key("F1"), Some(0x70));
        assert_eq!(afk_virtual_key("F12"), Some(0x7B));
        assert_eq!(afk_virtual_key("Numpad0"), Some(0x60));
        assert_eq!(afk_virtual_key("Numpad9"), Some(0x69));
        assert_eq!(afk_virtual_key("PageDown"), Some(0x22));
        assert_eq!(afk_virtual_key("space"), afk_virtual_key("Space"));
        // Esc é o "cancelar" da captura e o menu do Roblox: nunca é tecla do modo.
        assert_eq!(afk_virtual_key("Escape"), None);
    }

    /// F13 (item 12 da referência): tecla que existe para o Windows mas que nenhum
    /// teclado comum tem, e o Roblox não usa — conta como atividade sem mexer
    /// no personagem.
    #[test]
    fn f13_is_a_base_key_with_vk_0x7c() {
        assert_eq!(afk_virtual_key("F13"), Some(0x7C));
        assert_eq!(afk_key_taps("F13"), Some(vec![AfkTap::plain(0x7C, false)]));
        assert!(validate_afk_start(AfkMode::Key, "F13", &[1]).is_ok());
        assert_eq!(afk_virtual_key("F14"), None);
    }

    /// Alt+F4 fecha o cliente — e o Modo AFK nunca fecha cliente, com qualquer
    /// modificador a mais.
    #[test]
    fn alt_f4_is_refused_with_any_other_modifier() {
        for asked in ["Alt+F4", "Ctrl+Alt+F4", "Shift+Alt+F4", "Ctrl+Shift+Alt+F4", "alt+f4"] {
            assert_eq!(afk_key_check(asked).map(|_| ()), Err(AfkKeyRefusal::ClosesClient), "{asked}");
        }
    }

    // ── pares de setas que se anulam (ideia 24) ─────────────────────────────

    /// → e depois ←: a câmera gira um fio e volta. Setas são teclas estendidas.
    /// Valor gravado pela lista antiga: continua funcionando sem migração.
    #[test]
    fn right_then_left_is_two_extended_taps_that_cancel_out() {
        assert_eq!(
            afk_key_taps("Right+Left"),
            Some(vec![AfkTap::plain(0x27, true), AfkTap::plain(0x25, true)])
        );
        assert_eq!(
            afk_key_taps("Up+Down"),
            Some(vec![AfkTap::plain(0x26, true), AfkTap::plain(0x28, true)])
        );
        assert_eq!(afk_key_taps("right+left"), afk_key_taps("Right+Left"));
    }

    #[test]
    fn every_pair_is_an_arrow_and_its_opposite() {
        const LEFT: u16 = 0x25;
        const UP: u16 = 0x26;
        const RIGHT: u16 = 0x27;
        const DOWN: u16 = 0x28;
        let opposite = |vk: u16| match vk {
            LEFT => Some(RIGHT),
            RIGHT => Some(LEFT),
            UP => Some(DOWN),
            DOWN => Some(UP),
            _ => None,
        };
        for (name, [(first, first_ext), (second, second_ext)]) in AFK_KEY_PAIRS {
            assert_eq!(opposite(*first), Some(*second), "{name} não se anula");
            assert!(*first_ext && *second_ext, "{name}: setas são estendidas");
        }
    }

    /// Tudo o que a lista antiga gravava no INI continua valendo, com os
    /// mesmos toques de antes.
    #[test]
    fn every_value_of_the_old_list_still_sends_the_same_taps() {
        let old = [
            ("Space", 0x20u16),
            ("W", 0x57),
            ("A", 0x41),
            ("S", 0x53),
            ("D", 0x44),
            ("E", 0x45),
            ("F", 0x46),
            ("R", 0x52),
            ("Q", 0x51),
            ("1", 0x31),
            ("2", 0x32),
            ("3", 0x33),
            ("4", 0x34),
            ("5", 0x35),
        ];
        for (name, vk) in old {
            assert_eq!(afk_key_taps(name), Some(vec![AfkTap::plain(vk, false)]), "{name}");
            assert_eq!(afk_key_taps(&name.to_lowercase()), Some(vec![AfkTap::plain(vk, false)]), "{name}");
        }
        assert!(afk_key_taps("Right+Left").is_some() && afk_key_taps("Up+Down").is_some());
    }

    #[test]
    fn an_arrow_pair_and_a_lone_arrow_start_the_key_mode() {
        assert!(validate_afk_start(AfkMode::Key, "Right+Left", &[1]).is_ok());
        assert!(validate_afk_start(AfkMode::Key, "Up+Down", &[1]).is_ok());
        // Seta sozinha agora é escolha da pessoa (a câmera gira um fio por ciclo).
        assert!(validate_afk_start(AfkMode::Key, "Right", &[1]).is_ok());
        assert!(validate_afk_start(AfkMode::Key, "Left+Right", &[1]).is_err());
    }

    // ── recusa de start ────────────────────────────────────────────────────

    #[test]
    fn afk_mode_does_not_start_without_a_key() {
        // Não existe tecla padrão: uma tecla escolhida pelo app mexeria no
        // personagem sem o usuário ter pedido.
        let err = validate_afk_start(AfkMode::Key, "", &[11]).expect_err("sem tecla não liga");
        assert!(err.to_lowercase().contains("key"), "{err}");
    }

    #[test]
    fn afk_mode_does_not_start_with_a_key_it_cannot_send() {
        assert!(validate_afk_start(AfkMode::Key, "Escape", &[11]).is_err());
        assert!(validate_afk_start(AfkMode::Key, "Alt+F4", &[11]).is_err());
        assert!(validate_afk_start(AfkMode::Key, "Semicolon", &[11]).is_err());
    }

    #[test]
    fn afk_mode_does_not_start_without_an_account() {
        let err = validate_afk_start(AfkMode::Key, "Space", &[]).expect_err("sem conta não liga");
        assert!(err.to_lowercase().contains("account"), "{err}");
    }

    #[test]
    fn afk_mode_starts_with_a_listed_key_and_one_account() {
        assert!(validate_afk_start(AfkMode::Key, "Space", &[11]).is_ok());
        assert!(validate_afk_start(AfkMode::Key, "e", &[11, 22]).is_ok());
        assert!(validate_afk_start(AfkMode::Key, "Ctrl+Shift+E", &[11]).is_ok());
    }

    // ── intervalo ──────────────────────────────────────────────────────────

    #[test]
    fn clamp_afk_interval_seconds_keeps_5_seconds_to_2_hours() {
        assert_eq!(clamp_afk_interval_seconds(600), 600);
        assert_eq!(clamp_afk_interval_seconds(10), 10);
        assert_eq!(clamp_afk_interval_seconds(5), 5);
        assert_eq!(clamp_afk_interval_seconds(7_200), 7_200);
        // Abaixo de 5 s o ciclo rouba o foco quase sem parar.
        assert_eq!(clamp_afk_interval_seconds(4), 5);
        assert_eq!(clamp_afk_interval_seconds(0), 5);
        assert_eq!(clamp_afk_interval_seconds(-30), 5);
        assert_eq!(clamp_afk_interval_seconds(i64::MIN), 5);
        // O teto é o de antes: 120 minutos.
        assert_eq!(clamp_afk_interval_seconds(7_201), 7_200);
        assert_eq!(clamp_afk_interval_seconds(i64::MAX), 7_200);
    }

    #[test]
    fn the_interval_in_seconds_becomes_milliseconds_for_the_scheduler() {
        assert_eq!(afk_interval_ms(10), 10_000);
        assert_eq!(afk_interval_ms(600), 600_000);
        assert_eq!(afk_interval_ms(0), 0);
    }

    // ── a espera conta do fim do ciclo ──────────────────────────────────────

    /// O dono pediu "10 segundos depois que um ciclo acabar": o relógio de cada
    /// conta visitada é marcado com o fim do ciclo, não com o começo. Marcado
    /// no começo, um ciclo de 4 s com intervalo de 10 s deixava só 6 s de folga.
    #[test]
    fn the_wait_counts_from_the_end_of_the_cycle() {
        let interval = afk_interval_ms(10);
        let mut accounts = session_with(&[(11, 0), (22, 0)]);
        let cycle_end = 10_000 + 4_400;

        afk_record_cycle(
            &mut accounts,
            &[11, 22],
            &Ok(vec![(11, None), (22, Some(AfkSendError::FocusDenied))]),
            cycle_end,
        );

        for user_id in [11, 22] {
            let entry = &accounts[&user_id];
            assert_eq!(entry.last_send_at_ms, cycle_end, "conta {user_id}");
            assert_eq!(afk_next_send_at_ms(entry.last_send_at_ms, interval), cycle_end + 10_000);
            assert!(!afk_is_due(entry.last_send_at_ms, interval, cycle_end + 9_999));
            assert!(afk_is_due(entry.last_send_at_ms, interval, cycle_end + 10_000));
        }
        assert_eq!(accounts[&11].sends, 1);
        assert!(accounts[&11].last_error.is_none());
        assert_eq!(accounts[&22].sends, 0, "foco negado não conta como envio");
        assert_eq!(accounts[&22].last_error, Some(AfkSendError::FocusDenied));
    }

    #[test]
    fn a_cycle_stopped_halfway_leaves_the_accounts_it_did_not_visit_due() {
        let mut accounts = session_with(&[(11, 0), (22, 0)]);
        // A parada interrompeu o ciclo depois da 11: a 22 não foi visitada.
        afk_record_cycle(&mut accounts, &[11, 22], &Ok(vec![(11, None)]), 5_000);

        assert_eq!(accounts[&11].last_send_at_ms, 5_000);
        assert_eq!(accounts[&22].last_send_at_ms, 0);
        assert_eq!(accounts[&22].sends, 0);
    }

    #[test]
    fn a_cycle_that_failed_marks_every_target_with_the_end_and_the_error() {
        let mut accounts = session_with(&[(11, 0), (22, 0), (33, 0)]);
        afk_record_cycle(&mut accounts, &[11, 22], &Err("boom".into()), 7_000);

        for user_id in [11, 22] {
            assert_eq!(accounts[&user_id].last_send_at_ms, 7_000);
            assert_eq!(
                accounts[&user_id].last_error,
                Some(AfkSendError::Internal("boom".into()))
            );
            assert_eq!(accounts[&user_id].sends, 0);
        }
        // Quem não era alvo não é tocado.
        assert_eq!(accounts[&33].last_send_at_ms, 0);
        assert!(accounts[&33].last_error.is_none());
    }

    /// O laço lê o relógio **depois** do ciclo bloqueante e é com ele que marca
    /// as contas. Ler antes (como era) fazia a espera contar do começo.
    #[cfg(target_os = "windows")]
    #[test]
    fn the_session_loop_marks_the_clock_after_the_cycle_returns() {
        let source = std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/commands/afk.rs"),
        )
        .expect("commands/afk.rs tem de existir");
        let body = super::afk_input_safety_tests::production_only(&source);
        let start = body
            .find("async fn run_afk_session")
            .expect("run_afk_session existe");
        let session_loop = &body[start..];
        let cycle = session_loop
            .find("run_afk_cycle_noted(&action")
            .expect("o laço roda o ciclo");
        let finished = session_loop
            .find("let finished_at = now_ms();")
            .expect("o laço lê o fim do ciclo");
        let record = session_loop
            .find("afk_record_cycle(")
            .expect("o laço marca as contas pelo afk_record_cycle");
        assert!(cycle < finished, "o fim do ciclo é lido depois de o ciclo voltar");
        assert!(finished < record, "e é com ele que as contas são marcadas");
    }

    // ── agendador ──────────────────────────────────────────────────────────

    const MINUTE_MS: i64 = 60_000;

    #[test]
    fn an_account_is_due_only_after_a_whole_interval() {
        let last = 1_000_000;
        let interval = 10 * MINUTE_MS;
        assert!(!afk_is_due(last, interval, last));
        assert!(!afk_is_due(last, interval, last + interval - 1));
        assert!(afk_is_due(last, interval, last + interval));
        assert!(afk_is_due(last, interval, last + interval * 3));
    }

    #[test]
    fn an_account_that_just_entered_afk_mode_waits_its_first_interval() {
        // O relógio da conta começa quando ela entra no modo: ligar o AFK mode
        // não pode mexer no personagem no mesmo segundo.
        let joined = 5_000_000;
        let runtime = AfkAccountRuntime::joined(11, joined);
        assert_eq!(runtime.last_send_at_ms, joined);
        assert!(!afk_is_due(
            runtime.last_send_at_ms,
            10 * MINUTE_MS,
            joined + 1
        ));
    }

    #[test]
    fn a_clock_that_went_backwards_does_not_trigger_a_send() {
        // Relógio do sistema andando para trás dá `now` menor que o último
        // envio: isso não é hora de enviar, é hora de esperar.
        let last = 9_000_000;
        assert!(!afk_is_due(last, 10 * MINUTE_MS, last - 60_000));
    }

    #[test]
    fn the_next_send_is_one_interval_after_the_last_one() {
        assert_eq!(afk_next_send_at_ms(1_000, 60_000), 61_000);
        assert_eq!(afk_next_send_at_ms(i64::MAX, 60_000), i64::MAX);
    }

    fn session_with(entries: &[(i64, i64)]) -> HashMap<i64, AfkAccountRuntime> {
        let mut map = HashMap::new();
        for (user_id, last) in entries {
            map.insert(*user_id, AfkAccountRuntime::joined(*user_id, *last));
        }
        map
    }

    #[test]
    fn only_the_accounts_whose_interval_expired_are_targets() {
        let now = 10 * MINUTE_MS;
        let interval = 5 * MINUTE_MS;
        let accounts = session_with(&[
            (11, now - interval),     // venceu agora
            (22, now - interval - 1), // venceu há 1 ms
            (33, now - interval + 1), // falta 1 ms
        ]);

        assert_eq!(afk_due_targets(&accounts, interval, now), vec![11, 22]);
    }

    #[test]
    fn an_account_outside_afk_mode_is_never_a_target() {
        let now = 10 * MINUTE_MS;
        let interval = MINUTE_MS;
        // 99 nunca entrou no modo: nem vencida ela aparece.
        let accounts = session_with(&[(11, 0)]);
        let targets = afk_due_targets(&accounts, interval, now);
        assert_eq!(targets, vec![11]);
        assert!(!targets.contains(&99));

        assert!(
            afk_due_targets(&HashMap::new(), interval, now).is_empty(),
            "sessão sem conta não tem alvo"
        );
    }

    #[test]
    fn the_target_order_is_stable_by_account() {
        let now = 10 * MINUTE_MS;
        let interval = MINUTE_MS;
        let accounts = session_with(&[(33, 0), (11, 0), (22, 0)]);
        assert_eq!(afk_due_targets(&accounts, interval, now), vec![11, 22, 33]);
    }

    // ── parar interrompe o ciclo em andamento ──────────────────────────────

    #[test]
    fn a_stopping_session_aborts_the_cycle_instead_of_sending() {
        assert_eq!(afk_cycle_step(true, true), AfkCycleStep::Abort);
        assert_eq!(afk_cycle_step(true, false), AfkCycleStep::Abort);
    }

    #[test]
    fn a_target_whose_window_is_gone_is_skipped_not_sent() {
        assert_eq!(afk_cycle_step(false, false), AfkCycleStep::Skip);
    }

    #[test]
    fn a_live_window_of_an_afk_account_gets_the_key() {
        assert_eq!(afk_cycle_step(false, true), AfkCycleStep::Send);
    }

    #[test]
    fn a_stopping_session_does_not_restore_the_focus() {
        assert!(!afk_should_restore_focus(true, true));
        assert!(!afk_should_restore_focus(true, false));
    }

    #[test]
    fn the_focus_only_goes_back_when_the_cycle_took_it() {
        assert!(afk_should_restore_focus(false, true));
        assert!(
            !afk_should_restore_focus(false, false),
            "ciclo que não roubou foco não mexe na janela de ninguém"
        );
    }

    #[test]
    fn the_front_window_is_left_alone_when_the_focus_did_not_return() {
        // Parada no meio (ou give-back recusado): a janela do Roblox continua
        // na frente. Pô-la embaixo (SWP_NOACTIVATE) a deixaria ativa mas
        // escondida sob a do usuário — a tecla cairia no jogo; minimizá-la faria
        // o Windows ativar outra. Fica como está.
        assert!(!afk_should_put_back(true, false));
        // As outras janelas do ciclo (não são a da frente) voltam ao lugar.
        assert!(afk_should_put_back(false, false));
        // Com o foco devolvido, a da frente é a do usuário e tudo volta.
        assert!(afk_should_put_back(true, true));
        assert!(afk_should_put_back(false, true));
    }

    // ── status ─────────────────────────────────────────────────────────────

    #[test]
    fn get_afk_mode_status_reports_no_session_by_default() {
        let status = get_afk_mode_status().unwrap();
        assert!(!status.active);
        assert!(status.accounts.is_empty());
        assert!(status.key.is_empty());
    }

    // ── o alvo precisa estar em primeiro plano antes de a tecla sair ────────

    /// O `SendInput` entrega na janela em primeiro plano, e o Windows **recusa**
    /// `SetForegroundWindow` de processo que está em segundo plano — que é o
    /// caso normal do AFK mode. Sem conferir, a tecla ia para a janela em que o
    /// usuário está digitando, e o ciclo dizia que deu tudo certo.
    #[test]
    fn a_window_that_did_not_reach_the_foreground_is_not_ready() {
        // Pedido recusado pelo Windows: nada de tecla.
        assert!(!afk_window_is_ready(false, 10, 10));
        // Pedido aceito, mas quem está na frente é outra janela (a do usuário).
        assert!(!afk_window_is_ready(true, 99, 10));
        // Sem janela em primeiro plano nenhuma.
        assert!(!afk_window_is_ready(true, 0, 10));
    }

    #[test]
    fn a_window_in_the_foreground_is_ready_for_the_key() {
        assert!(afk_window_is_ready(true, 10, 10));
    }

    #[test]
    fn a_null_target_is_never_ready() {
        // Alvo nulo casaria com "nenhuma janela em primeiro plano" e a tecla
        // sairia para o vazio — ou para quem estivesse lá.
        assert!(!afk_window_is_ready(true, 0, 0));
    }

    // ── janela minimizada volta a ser minimizada ────────────────────────────

    #[test]
    fn a_window_the_user_had_minimized_goes_back_to_minimized() {
        assert_eq!(afk_put_back_plan(true, 0, 10), AfkPutBack::Minimize);
        // Minimizada não tem "janela acima" que valha: volta para a barra.
        assert_eq!(afk_put_back_plan(true, 7, 10), AfkPutBack::Minimize);
    }

    // ── a janela volta ao lugar (ideia 44) ──────────────────────────────────

    #[test]
    fn a_covered_window_goes_back_under_the_window_that_covered_it() {
        assert_eq!(afk_put_back_plan(false, 7, 10), AfkPutBack::Below(7));
    }

    #[test]
    fn a_window_that_was_on_top_is_left_where_it_is() {
        assert_eq!(afk_put_back_plan(false, 0, 10), AfkPutBack::Leave);
        // Referência que é a própria janela não é referência.
        assert_eq!(afk_put_back_plan(false, 10, 10), AfkPutBack::Leave);
    }

    /// Pilha antes: U (usuário) > A > B > C. O ciclo traz A, B e C; depois o
    /// foco volta a U. Para a pilha ficar como era, A volta para debaixo de U
    /// **antes** de B ir para debaixo de A, e B antes de C.
    #[test]
    fn windows_go_back_top_down_when_one_was_under_another_of_the_cycle() {
        const U: isize = 1;
        const A: isize = 2;
        const B: isize = 3;
        const C: isize = 4;
        let plans = [
            (C, AfkPutBack::Below(B)),
            (B, AfkPutBack::Below(A)),
            (A, AfkPutBack::Below(U)),
        ];
        let order: Vec<isize> = afk_put_back_order(&plans).into_iter().map(|i| plans[i].0).collect();
        assert_eq!(order, vec![A, B, C]);
    }

    #[test]
    fn minimized_windows_go_back_last_and_untouched_windows_are_left_out() {
        let plans = [
            (5, AfkPutBack::Minimize),
            (6, AfkPutBack::Leave),
            (7, AfkPutBack::Below(1)),
        ];
        assert_eq!(afk_put_back_order(&plans), vec![2, 0]);
        assert_eq!(afk_put_back_order(&[]), Vec::<usize>::new());
    }

    #[test]
    fn a_loop_in_the_references_still_puts_every_window_back() {
        // Impossível numa pilha de verdade; nenhuma janela pode ficar de fora.
        let plans = [(1, AfkPutBack::Below(2)), (2, AfkPutBack::Below(1))];
        let mut order = afk_put_back_order(&plans);
        order.sort_unstable();
        assert_eq!(order, vec![0, 1]);
    }

    /// `SW_MINIMIZE` (o `minimize_window`) na janela da frente ativa a próxima
    /// da pilha: o ciclo devolve as janelas **depois** de devolver o foco, e
    /// pelo caminho que não ativa ninguém.
    #[test]
    fn the_cycle_puts_windows_back_after_the_focus_and_without_activating() {
        let source = std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/commands/afk.rs"),
        )
        .expect("commands/afk.rs tem de existir");
        let body = super::afk_input_safety_tests::production_only(&source);
        let cycle = &body[body.find("fn run_afk_cycle_blocking(").expect("o ciclo sumiu")..];
        // Até a função seguinte: fechar chave dentro de um texto confundiria a
        // contagem de chaves do `production_only`.
        let cycle = &cycle[..cycle.find("fn afk_cycle_action(").expect("fim do ciclo")];
        assert!(!cycle.contains("windows::minimize_window("), "minimize_window ativa outra janela");
        let give_back = cycle
            .find("windows::give_focus_back_after_cycle(")
            .expect("o ciclo devolve o foco");
        let minimize = cycle.find("windows::minimize_window_quietly(").expect("re-minimiza");
        let restack = cycle.find("windows::put_window_below(").expect("devolve a profundidade");
        assert!(give_back < minimize && give_back < restack, "as janelas voltam depois do foco");
        // A pilha é lida antes de a primeira janela vir para frente.
        let snapshot = cycle.find("windows::window_above(").expect("lê a janela acima");
        let bring = cycle.find("windows::bring_forward_for_cycle(").expect("traz a janela");
        assert!(snapshot < bring);
    }

    // ── foco sem aparecer (Afk.HideWindows, 24/10/2026) ────────────────────

    #[test]
    fn hiding_the_windows_is_on_by_default_in_every_mode() {
        assert!(afk_hide_windows(""));
        assert!(afk_hide_windows("true"));
        assert!(!afk_hide_windows("false"));
    }

    /// Pedido do dono (26/10/2026): no modo clique as janelas ainda vinham para
    /// a frente. Com transparência 0 o Windows não entrega o clique à janela
    /// (o teste de acerto a pula — medido com `WindowFromPoint`), e com 1 de
    /// 255 entrega e continua invisível a olho nu.
    #[test]
    fn a_window_that_gets_a_click_is_hidden_at_one_not_zero() {
        assert_eq!(afk_hidden_alpha(true), 0);
        assert_eq!(afk_hidden_alpha(false), 1);
    }

    /// Tecla: volta para trás logo depois do foco (a tecla vai para quem tem o
    /// foco). Clique e gravação: só depois do envio, senão o clique cairia na
    /// janela que estiver por cima naquele ponto.
    #[test]
    fn a_clicked_window_goes_back_behind_only_after_the_click() {
        assert!(afk_tuck_before_action(true));
        assert!(!afk_tuck_before_action(false));
    }

    /// A ordem que deixa a janela invisível do começo ao fim: transparente
    /// antes de vir, de volta para trás logo depois, e visível de novo só
    /// depois de devolvida ao lugar.
    #[test]
    fn a_hidden_window_stays_invisible_until_it_is_back_in_place() {
        let source = std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/commands/afk.rs"),
        )
        .expect("commands/afk.rs tem de existir");
        let body = super::afk_input_safety_tests::production_only(&source);
        let cycle = &body[body.find("fn run_afk_cycle_blocking(").expect("o ciclo sumiu")..];
        let cycle = &cycle[..cycle.find("fn afk_cycle_action(").expect("fim do ciclo")];
        let invisible = cycle.find("windows::make_window_invisible(").expect("esconde");
        let bring = cycle.find("windows::bring_forward_for_cycle(").expect("traz a janela");
        let tuck = cycle.find("windows::tuck_window_after_focus(").expect("volta para trás");
        // Clique e gravação: para trás depois do envio, ainda antes de reaparecer.
        let tuck_after = cycle.rfind("windows::tuck_window_after_focus(").expect("volta para trás depois do clique");
        let click = cycle.find("windows::click_afk_point(").expect("clica");
        assert!(click < tuck_after, "o clique sai com a janela ainda na frente");
        let minimize = cycle.find("windows::minimize_window_quietly(").expect("re-minimiza");
        let visible = cycle.find("windows::restore_window_visibility(").expect("reaparece");
        assert!(invisible < bring && bring < tuck, "transparente antes de vir, para trás logo depois");
        assert!(minimize < visible, "só reaparece depois de voltar ao lugar");
    }

    // ── quanto tempo o foco fica fora ───────────────────────────────────────

    /// O `AfkDialog` diz "cerca de meio segundo cada" e "uns 4 segundos com 10
    /// contas", porque o foco só volta no fim do ciclo. Mexeu nas constantes,
    /// mexe no texto da tela junto — foi o texto ficar para trás do backend que
    /// o checkup achou.
    #[cfg(target_os = "windows")]
    #[test]
    fn a_cycle_keeps_the_focus_about_half_a_second_per_account() {
        let per_account_ms = AFK_FOCUS_SETTLE_MS + AFK_KEY_HOLD_MS + AFK_BETWEEN_WINDOWS_MS;
        assert!(
            (400..=500).contains(&per_account_ms),
            "{per_account_ms} ms por conta: atualize o texto do foco no AfkDialog"
        );
        let ten_accounts_ms = per_account_ms * 10;
        assert!(
            (4_000..5_000).contains(&ten_accounts_ms),
            "{ten_accounts_ms} ms com 10 contas: atualize o texto do foco no AfkDialog"
        );
    }

    // ── devolver o foco não mexe na janela do usuário ───────────────────────

    /// No fim do ciclo o foco volta para a janela que o usuário estava usando.
    /// Pelo `focus_window` isso passava por `SW_RESTORE` e tirava do maximizado
    /// a janela dele a cada ciclo — até quando o foco tinha sido negado e nada
    /// foi enviado. O caminho de volta é o `give_focus_back`, que não mexe no
    /// estado da janela (a decisão está coberta em `win_focus_tests`).
    #[test]
    fn the_cycle_gives_the_focus_back_without_touching_the_window_state() {
        let source = std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/commands/afk.rs"),
        )
        .expect("commands/afk.rs tem de existir");
        let body = super::afk_input_safety_tests::production_only(&source);
        assert!(
            body.contains("windows::give_focus_back_after_cycle(previous_foreground"),
            "o ciclo tem de devolver o foco pelo give_focus_back_after_cycle"
        );
        assert!(
            !body.contains("focus_window(previous_foreground)"),
            "focus_window restaura a janela: não serve para devolver o foco"
        );
    }

    // ── envio manual ───────────────────────────────────────────────────────

    #[test]
    fn a_manual_send_only_reaches_accounts_that_are_in_afk_mode() {
        let accounts = session_with(&[(11, 0), (22, 0)]);
        // 99 não está no modo: o envio manual não pode tocar na janela dela.
        assert_eq!(afk_manual_targets(&[99], &accounts), Vec::<i64>::new());
        assert_eq!(afk_manual_targets(&[22, 99, 11], &accounts), vec![22, 11]);
        assert_eq!(afk_manual_targets(&[], &accounts), Vec::<i64>::new());
    }

    #[test]
    fn a_manual_send_keeps_the_order_the_user_asked_for() {
        let accounts = session_with(&[(11, 0), (22, 0), (33, 0)]);
        assert_eq!(afk_manual_targets(&[33, 11], &accounts), vec![33, 11]);
    }

    // ── erro por conta, com código que a tela entende ───────────────────────

    #[test]
    fn every_send_error_carries_a_code_and_a_message() {
        for error in [
            AfkSendError::NoWindow,
            AfkSendError::FocusDenied,
            AfkSendError::KeyRefused,
            AfkSendError::Internal("boom".into()),
        ] {
            assert!(!error.code().is_empty());
            assert!(!error.message().is_empty());
        }
        assert_eq!(AfkSendError::FocusDenied.code(), "focusDenied");
        assert_eq!(AfkSendError::NoWindow.code(), "noWindow");
        assert_eq!(AfkSendError::KeyRefused.code(), "keyRefused");
        assert_eq!(AfkSendError::Internal("boom".into()).message(), "boom");
    }

    #[test]
    fn the_status_tells_the_screen_which_error_it_was() {
        let mut runtime = AfkAccountRuntime::joined(11, 0);
        runtime.last_error = Some(AfkSendError::FocusDenied);
        let mut accounts = HashMap::new();
        accounts.insert(11, runtime);

        let status = afk_status_from_parts(Some(1), 600, "Space", AfkMode::Key, AFK_DEFAULT_POINT, &accounts);
        let json = serde_json::to_value(&status).unwrap();
        assert_eq!(json["accounts"][0]["lastErrorCode"], "focusDenied");
        assert!(json["accounts"][0]["lastError"].is_string());
    }

    // ── tela cheia na frente (ideia 25) ────────────────────────────────────

    fn pids(list: &[u32]) -> HashSet<u32> {
        list.iter().copied().collect()
    }

    #[test]
    fn a_fullscreen_window_of_another_program_holds_the_cycle() {
        // Um vídeo ou outro jogo em tela cheia: PID que não é cliente do app,
        // nem a área de trabalho, nem o próprio MultiAlt.
        assert!(afk_foreground_blocks(Some(30), true, &pids(&[10]), &pids(&[20]), 99));
    }

    #[test]
    fn a_window_that_does_not_cover_its_monitor_never_holds() {
        assert!(!afk_foreground_blocks(Some(30), false, &pids(&[10]), &pids(&[20]), 99));
    }

    #[test]
    fn the_apps_own_clients_the_desktop_and_multialt_never_hold() {
        let clients = pids(&[10]);
        let shell = pids(&[20]);
        assert!(!afk_foreground_blocks(Some(10), true, &clients, &shell, 99), "a client the app opened");
        assert!(!afk_foreground_blocks(Some(20), true, &clients, &shell, 99), "the desktop covers the monitor too");
        assert!(!afk_foreground_blocks(Some(99), true, &clients, &shell, 99), "MultiAlt itself");
        assert!(!afk_foreground_blocks(None, true, &clients, &shell, 99), "no window in front");
    }

    #[test]
    fn the_cycle_waits_for_the_fullscreen_window_up_to_the_cap() {
        let due = 1_000;
        let cap = AFK_FULLSCREEN_MAX_WAIT_MS;
        assert_eq!(afk_fullscreen_gate(true, true, due, due + 60_000, cap), AfkGate::Wait);
        assert_eq!(afk_fullscreen_gate(true, true, due, due + cap - 1, cap), AfkGate::Wait);
        // Passou do teto: a conta não pode cair por inatividade esperando.
        assert_eq!(afk_fullscreen_gate(true, true, due, due + cap, cap), AfkGate::Send);
        // Sem tela cheia, ou com a opção desligada, segue como sempre.
        assert_eq!(afk_fullscreen_gate(true, false, due, due + 60_000, cap), AfkGate::Send);
        assert_eq!(afk_fullscreen_gate(false, true, due, due + 60_000, cap), AfkGate::Send);
    }

    #[test]
    fn the_wait_counts_from_the_account_that_has_been_due_the_longest() {
        let accounts = session_with(&[(11, 5_000), (22, 1_000), (33, 9_000)]);
        assert_eq!(afk_due_since(&accounts, &[11, 22], 10_000, 99_999), 11_000);
        // Sem alvo conhecido, conta de agora.
        assert_eq!(afk_due_since(&accounts, &[44], 10_000, 99_999), 99_999);
    }

    #[test]
    fn waiting_for_a_fullscreen_window_is_on_unless_turned_off() {
        assert!(afk_wait_for_fullscreen_enabled(""));
        assert!(afk_wait_for_fullscreen_enabled("true"));
        assert!(!afk_wait_for_fullscreen_enabled("false"));
    }

    #[test]
    fn the_status_tells_the_screen_it_is_waiting_for_a_fullscreen_window() {
        let mut status = AfkStatusPayload::default();
        assert_eq!(serde_json::to_value(&status).unwrap()["waitingFullscreen"], false);
        status.waiting_fullscreen = true;
        assert_eq!(serde_json::to_value(&status).unwrap()["waitingFullscreen"], true);
    }

    /// Defeito que o upstream teve e que aqui não pode nascer: o prazo do
    /// primeiro envio só aparecia **depois** do primeiro ciclo, e quem ligava o
    /// modo passava o intervalo inteiro olhando um "--", sem saber se pegou.
    #[cfg(target_os = "windows")]
    #[test]
    fn the_first_deadline_is_known_the_moment_the_session_starts() {
        let started_at = 1_000;
        let session = new_afk_session(
            7,
            started_at,
            AfkConfig {
                interval_seconds: 90,
                interval_max_seconds: 0,
                key: "Space".into(),
                mode: AfkMode::Key,
                default_point: AFK_DEFAULT_POINT,
            },
            &[11, 22],
        );

        let status = afk_status_from(&session);
        assert!(status.active);
        assert_eq!(status.started_at_ms, Some(started_at));
        assert_eq!(status.interval_seconds, 90);
        assert_eq!(status.accounts.len(), 2);
        for account in &status.accounts {
            assert_eq!(
                account.next_send_at_ms,
                started_at + 90_000,
                "a tela tem de saber o primeiro prazo antes de qualquer envio"
            );
            assert_eq!(account.last_send_at_ms, started_at);
            assert_eq!(account.sends, 0);
            assert!(account.last_error.is_none());
        }
    }

    #[test]
    fn get_afk_keys_offers_the_closed_list_and_nothing_else() {
        assert_eq!(get_afk_keys().unwrap(), afk_key_names());
    }

    #[test]
    fn the_status_payload_reaches_the_frontend_in_camel_case() {
        let status = AfkStatusPayload {
            active: true,
            started_at_ms: Some(7),
            interval_seconds: 610,
            interval_max_seconds: 900,
            key: "Space".into(),
            mode: "click".into(),
            click_x: 25.0,
            click_y: 75.0,
            accounts: vec![AfkAccountStatus {
                user_id: 11,
                last_send_at_ms: 1,
                next_send_at_ms: 2,
                sends: 3,
                last_error: None,
                last_error_code: None,
            }],
            waiting_fullscreen: false,
            initial_press_at: None,
        };
        let json = serde_json::to_value(&status).unwrap();
        assert_eq!(json["active"], true);
        assert_eq!(json["startedAtMs"], 7);
        assert_eq!(json["intervalSeconds"], 610);
        assert_eq!(json["intervalMaxSeconds"], 900);
        assert!(json.get("intervalMinutes").is_none(), "o campo antigo saiu");
        assert_eq!(json["key"], "Space");
        assert_eq!(json["accounts"][0]["userId"], 11);
        assert_eq!(json["accounts"][0]["nextSendAtMs"], 2);
        assert_eq!(json["accounts"][0]["sends"], 3);
        assert_eq!(json["mode"], "click");
        assert_eq!(json["clickX"], 25.0);
        assert_eq!(json["clickY"], 75.0);
    }

    // ── modo clique: ponto relativo da janela ──────────────────────────────

    const RECT: AfkClientRect = AfkClientRect {
        left: 100,
        top: 200,
        width: 801,
        height: 601,
    };

    #[test]
    fn a_percentage_becomes_the_same_relative_pixel_in_any_window_size() {
        assert_eq!(
            afk_point_to_pixel(RECT, AfkPoint::clamped(50.0, 50.0)),
            Some((500, 500))
        );
        let small = AfkClientRect {
            left: 0,
            top: 0,
            width: 401,
            height: 301,
        };
        assert_eq!(
            afk_point_to_pixel(small, AfkPoint::clamped(50.0, 50.0)),
            Some((200, 150))
        );
    }

    #[test]
    fn the_click_never_leaves_the_game_area() {
        // 0% e 100% são a primeira e a última coluna/linha **de dentro**.
        assert_eq!(
            afk_point_to_pixel(RECT, AfkPoint::clamped(0.0, 0.0)),
            Some((100, 200))
        );
        assert_eq!(
            afk_point_to_pixel(RECT, AfkPoint::clamped(100.0, 100.0)),
            Some((900, 800))
        );
        // Fora de 0–100 é travado, não extrapolado.
        assert_eq!(
            afk_point_to_pixel(
                RECT,
                AfkPoint {
                    x_pct: 150.0,
                    y_pct: -5.0
                }
            ),
            Some((900, 200))
        );
        assert_eq!(clamp_afk_percent(f64::NAN), 50.0);
        assert_eq!(clamp_afk_percent(f64::INFINITY), 50.0);
        let empty = AfkClientRect {
            left: 0,
            top: 0,
            width: 0,
            height: 10,
        };
        assert_eq!(afk_point_to_pixel(empty, AFK_DEFAULT_POINT), None);
    }

    #[test]
    fn marking_turns_the_cursor_into_a_percentage_of_the_window() {
        assert_eq!(
            afk_pixel_to_point(RECT, 500, 500),
            Some(AfkPoint {
                x_pct: 50.0,
                y_pct: 50.0
            })
        );
        assert_eq!(
            afk_pixel_to_point(RECT, 900, 800),
            Some(AfkPoint {
                x_pct: 100.0,
                y_pct: 100.0
            })
        );
        // Na borda de fora (ou fora da janela) não há ponto.
        assert_eq!(afk_pixel_to_point(RECT, 99, 500), None);
        assert_eq!(afk_pixel_to_point(RECT, 901, 500), None);
        assert_eq!(afk_pixel_to_point(RECT, 500, 801), None);
        // Ida e volta cai no mesmo lugar.
        let point = afk_pixel_to_point(RECT, 519, 631).unwrap();
        assert_eq!(afk_point_to_pixel(RECT, point), Some((519, 631)));
    }

    fn fields(pairs: &[(&str, &str)]) -> HashMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    #[test]
    fn an_account_point_needs_both_numbers() {
        assert_eq!(
            afk_point_from_fields(&fields(&[("AfkClickX", "52.5"), ("AfkClickY", "71")])),
            Some(AfkPoint {
                x_pct: 52.5,
                y_pct: 71.0
            })
        );
        assert_eq!(afk_point_from_fields(&fields(&[("AfkClickX", "52.5")])), None);
        assert_eq!(
            afk_point_from_fields(&fields(&[("AfkClickX", "abc"), ("AfkClickY", "1")])),
            None
        );
        assert_eq!(
            afk_point_from_fields(&fields(&[("AfkClickX", "NaN"), ("AfkClickY", "1")])),
            None
        );
        assert_eq!(
            afk_point_from_fields(&fields(&[("AfkClickX", "150"), ("AfkClickY", "10")])),
            Some(AfkPoint {
                x_pct: 100.0,
                y_pct: 10.0
            })
        );
    }

    #[test]
    fn an_account_without_its_own_point_uses_the_default() {
        let own = AfkPoint::clamped(10.0, 20.0);
        let default = AfkPoint::clamped(50.0, 60.0);
        let overrides: HashMap<i64, AfkPoint> = [(1, own)].into_iter().collect();
        let points = afk_points_for_targets(&[1, 2], default, &overrides);
        assert_eq!(points[&1], own);
        assert_eq!(points[&2], default);
    }

    #[test]
    fn the_click_mode_starts_without_a_key() {
        assert!(validate_afk_start(AfkMode::Click, "", &[1]).is_ok());
        assert!(validate_afk_start(AfkMode::Key, "", &[1]).is_err());
        assert!(validate_afk_start(AfkMode::Click, "", &[]).is_err());
    }

    #[test]
    fn an_unknown_mode_falls_back_to_the_key() {
        assert_eq!(AfkMode::parse("click"), AfkMode::Click);
        assert_eq!(AfkMode::parse(" CLICK "), AfkMode::Click);
        assert_eq!(AfkMode::parse("key"), AfkMode::Key);
        assert_eq!(AfkMode::parse("banana"), AfkMode::Key);
        assert_eq!(AfkMode::Click.as_str(), "click");
        assert_eq!(AfkMode::Key.as_str(), "key");
    }

    #[test]
    fn a_refused_click_has_its_own_code() {
        assert_eq!(AfkSendError::ClickRefused.code(), "clickRefused");
        assert!(!AfkSendError::ClickRefused.message().is_empty());
    }

    #[test]
    fn marking_on_an_account_window_returns_that_account_and_the_percentage() {
        let got =
            afk_capture_from_parts((500, 500), Some(42), &[(7, 41), (9, 42)], Some(RECT)).unwrap();
        assert_eq!((got.user_id, got.x_pct, got.y_pct), (9, 50.0, 50.0));
    }

    #[test]
    fn marking_refuses_what_is_not_an_account_window() {
        assert_eq!(
            afk_capture_from_parts((5, 5), None, &[], None).unwrap_err(),
            "noWindow"
        );
        assert_eq!(
            afk_capture_from_parts((500, 500), Some(99), &[(7, 41)], Some(RECT)).unwrap_err(),
            "notAnAccountWindow"
        );
        assert_eq!(
            afk_capture_from_parts((10, 10), Some(41), &[(7, 41)], Some(RECT)).unwrap_err(),
            "outsideGameArea"
        );
        assert_eq!(
            afk_capture_from_parts((500, 500), Some(41), &[(7, 41)], None).unwrap_err(),
            "outsideGameArea"
        );
    }

    #[test]
    fn the_captured_point_reaches_the_frontend_in_camel_case() {
        let got =
            afk_capture_from_parts((500, 500), Some(41), &[(7, 41)], Some(RECT)).unwrap();
        let json = serde_json::to_value(&got).unwrap();
        assert_eq!(json["userId"], 7);
        assert_eq!(json["xPct"], 50.0);
        assert_eq!(json["yPct"], 50.0);
    }

    // ---- a receita do clique ----------------------------------------------
    //
    // O primeiro modo clique posicionava o cursor e clicava parado, e no Roblox
    // de verdade nada acontecia: o jogo lê o mouse por *raw input*, então para
    // ele o mouse nem tinha chegado lá. A receita abaixo é a que funcionou no
    // bot de Robeats do dono: mover pelo caminho de entrada, tremer, e clicar
    // duas vezes (a primeira pode só focar o jogo).

    fn plan(point: AfkPoint) -> Vec<AfkMouseStep> {
        afk_click_plan(RECT, point, 40).expect("janela com área tem receita")
    }

    #[test]
    fn the_click_moves_the_mouse_through_the_input_path_before_pressing() {
        let steps = plan(AfkPoint::clamped(50.0, 50.0));
        let first_press = steps.iter().position(|s| *s == AfkMouseStep::Press).unwrap();
        assert!(
            steps[..first_press].contains(&AfkMouseStep::MoveTo(500, 500)),
            "o botão não pode descer antes de o jogo ver o mouse no ponto: {steps:?}"
        );
        // O passo imediatamente antes do clique é a posição exata, e não um tremor.
        let before: Vec<_> = steps[..first_press]
            .iter()
            .filter(|s| !matches!(s, AfkMouseStep::Wait(_)))
            .collect();
        assert_eq!(**before.last().unwrap(), AfkMouseStep::MoveTo(500, 500));
    }

    #[test]
    fn the_click_shakes_the_mouse_and_comes_back_to_the_point() {
        let steps = plan(AfkPoint::clamped(50.0, 50.0));
        let nudges: Vec<(i32, i32)> = steps
            .iter()
            .filter_map(|s| match s {
                AfkMouseStep::Nudge(dx, dy) => Some((*dx, *dy)),
                _ => None,
            })
            .collect();
        assert!(!nudges.is_empty(), "sem tremor o Roblox não acorda: {steps:?}");
        let (sx, sy) = nudges.iter().fold((0, 0), |(a, b), (dx, dy)| (a + dx, b + dy));
        assert_eq!((sx, sy), (0, 0), "o tremor tem de voltar ao ponto");
        // Toda posição absoluta cai dentro da área do jogo, inclusive o micro-desvio.
        for step in &steps {
            if let AfkMouseStep::MoveTo(x, y) = step {
                assert!(afk_pixel_to_point(RECT, *x, *y).is_some(), "{step:?} saiu da janela");
            }
        }
    }

    #[test]
    fn the_micro_shake_stays_inside_at_the_edges() {
        for point in [AfkPoint::clamped(100.0, 100.0), AfkPoint::clamped(0.0, 0.0)] {
            let steps = plan(point);
            let mut x = 0;
            let mut y = 0;
            for step in &steps {
                match step {
                    AfkMouseStep::MoveTo(nx, ny) => (x, y) = (*nx, *ny),
                    AfkMouseStep::Nudge(dx, dy) => (x, y) = (x + dx, y + dy),
                    _ => continue,
                }
                assert!(afk_pixel_to_point(RECT, x, y).is_some(), "({x}, {y}) saiu da janela");
            }
        }
    }

    #[test]
    fn the_click_is_a_focus_click_then_the_real_one() {
        let steps = plan(AfkPoint::clamped(30.0, 70.0));
        let presses = steps.iter().filter(|s| **s == AfkMouseStep::Press).count();
        let releases = steps.iter().filter(|s| **s == AfkMouseStep::Release).count();
        assert_eq!((presses, releases), (2, 2), "{steps:?}");
        // Todo botão que desce sobe, e na ordem.
        let mut down = false;
        for step in &steps {
            match step {
                AfkMouseStep::Press => {
                    assert!(!down);
                    down = true;
                }
                AfkMouseStep::Release => {
                    assert!(down);
                    down = false;
                }
                AfkMouseStep::MoveTo(..) | AfkMouseStep::Nudge(..) => {
                    assert!(!down, "mexer com o botão pressionado é arrastar")
                }
                AfkMouseStep::Wait(_) => {}
            }
        }
        assert!(!down);
    }

    #[test]
    fn a_window_without_area_has_no_click_plan() {
        let empty = AfkClientRect { left: 0, top: 0, width: 0, height: 10 };
        assert_eq!(afk_click_plan(empty, AFK_DEFAULT_POINT, 40), None);
    }

    /// `SendInput` absoluto fala em 0..65535 sobre a área de trabalho virtual
    /// (todos os monitores), não em pixels.
    #[test]
    fn a_screen_pixel_becomes_the_absolute_input_scale() {
        let desktop = AfkClientRect { left: -1920, top: 0, width: 3840, height: 1080 };
        assert_eq!(afk_absolute_input(-1920, 0, desktop), (0, 0));
        assert_eq!(afk_absolute_input(1919, 1079, desktop), (65535, 65535));
        assert_eq!(afk_absolute_input(0, 540, desktop), (32776, 32798));
        // Fora da área é travado, não estoura.
        assert_eq!(afk_absolute_input(5000, -10, desktop), (65535, 0));
    }

    /// O texto da tela diz quanto tempo o foco fica fora por conta no modo
    /// clique. Mexeu nas esperas, mexe no texto.
    #[cfg(target_os = "windows")]
    #[test]
    fn a_click_cycle_keeps_the_focus_about_a_second_per_account() {
        let waits: u64 = plan(AFK_DEFAULT_POINT)
            .iter()
            .filter_map(|s| match s {
                AfkMouseStep::Wait(ms) => Some(*ms),
                _ => None,
            })
            .sum();
        let per_account_ms = AFK_FOCUS_SETTLE_MS + waits + AFK_BETWEEN_WINDOWS_MS;
        assert!(
            (1_100..=1_300).contains(&per_account_ms),
            "{per_account_ms} ms por conta no modo clique: atualize o texto do AfkDialog"
        );
    }
}

#[cfg(test)]
mod afk_initial_press_tests {
    use super::*;

    const START: i64 = 1_000_000;

    fn accounts(ids: &[i64], at: i64) -> HashMap<i64, AfkAccountRuntime> {
        ids.iter().map(|&id| (id, AfkAccountRuntime::joined(id, at))).collect()
    }

    #[test]
    fn long_interval_schedules_an_initial_press_after_30s() {
        assert_eq!(afk_initial_press_at(15 * 60, START), Some(START + 30_000));
        assert!(!afk_initial_press_due(afk_initial_press_at(15 * 60, START), START + 29_999));
        assert!(afk_initial_press_due(afk_initial_press_at(15 * 60, START), START + 30_000));
        // Na hora, todas as contas vão juntas, em ordem de user id.
        let map = accounts(&[33, 11, 22], START);
        let interval = afk_interval_ms(15 * 60);
        assert_eq!(afk_cycle_targets(&map, interval, START + 30_000, Some(START + 30_000)), (vec![11, 22, 33], true));
        // Antes da hora, ninguém (o normal só vence em 15 min).
        assert_eq!(afk_cycle_targets(&map, interval, START + 10_000, Some(START + 30_000)), (vec![], false));
    }

    #[test]
    fn ten_minutes_exactly_has_no_initial_press() {
        assert_eq!(afk_initial_press_at(600, START), None);
        assert_eq!(afk_initial_press_at(599, START), None);
        assert_eq!(afk_initial_press_at(20, START), None);
        assert_eq!(afk_initial_press_at(601, START), Some(START + 30_000));
    }

    #[test]
    fn activity_postpones_by_30s() {
        let interval = afk_interval_ms(15 * 60);
        let pending = Some(START + 30_000);
        assert_eq!(afk_postpone_initial_press(pending, START + 20_000, START, interval), Some(START + 50_000));
        // Sem toque pendente, uso da janela não inventa um.
        assert_eq!(afk_postpone_initial_press(None, START + 20_000, START, interval), None);
    }

    #[test]
    fn postponing_past_the_first_interval_drops_it() {
        let interval = afk_interval_ms(15 * 60);
        // A pessoa usou o app até 14 min 40 s depois de ligar: +30 s passa dos 15 min.
        let late = START + interval - 20_000;
        assert_eq!(afk_postpone_initial_press(Some(START + 30_000), late, START, interval), None);
        // Um pouco antes ainda adia.
        let early = START + interval - 31_000;
        assert_eq!(afk_postpone_initial_press(Some(START + 30_000), early, START, interval), Some(early + 30_000));
    }

    #[test]
    fn after_the_initial_press_the_normal_cycle_counts_from_it() {
        let interval = afk_interval_ms(15 * 60);
        let mut map = accounts(&[11, 22], START);
        let (targets, initial) = afk_cycle_targets(&map, interval, START + 30_000, Some(START + 30_000));
        assert!(initial);
        let finished = START + 31_000;
        let outcome: Vec<(i64, Option<AfkSendError>)> = targets.iter().map(|&id| (id, None)).collect();
        afk_record_cycle(&mut map, &targets, &Ok(outcome), finished);
        for entry in map.values() {
            assert_eq!(entry.last_send_at_ms, finished);
            assert_eq!(entry.sends, 1);
            assert_eq!(entry.next_due_ms(interval), finished + interval);
        }
        // Com o toque inicial já fora (`None`), só o ciclo normal manda.
        assert_eq!(afk_cycle_targets(&map, interval, finished + interval - 1, None), (vec![], false));
        assert_eq!(afk_cycle_targets(&map, interval, finished + interval, None), (vec![11, 22], false));
    }

    /// O overlay (PRO, `commands/overlay.rs`: fica fora da árvore aberta, por
    /// isso não é lido aqui) liga o modo pelo mesmo `start_afk_mode` da página,
    /// e é ele que cria a sessão (`new_afk_session`), onde o toque inicial é
    /// marcado: as duas entradas ganham o toque.
    #[test]
    fn overlay_start_also_schedules_the_initial_press() {
        let afk = include_str!("afk.rs");
        let start = &afk[afk.find("async fn start_afk_mode(").expect("start")..];
        let start = &start[..start.find("\n\u{7d}\n").expect("fim")];
        assert!(start.contains("new_afk_session("), "start_afk_mode cria a sessão por new_afk_session");
        let new_session = &afk[afk.find("fn new_afk_session(").expect("new")..];
        let new_session = &new_session[..new_session.find("\n\u{7d}\n").expect("fim")];
        assert!(new_session.contains("afk_initial_press_at(config.interval_seconds, started_at_ms)"));
    }

    /// O aviso de uso é só um aviso: o comando não lê entrada nenhuma (a
    /// mesma lista proibida do `afk_input_safety_tests`, sem exceção nova).
    #[test]
    fn the_activity_note_reads_no_input() {
        let afk = include_str!("afk.rs");
        let body = &afk[afk.find("fn afk_note_app_activity(app").expect("command")..];
        let body = &body[..body.find("\n\u{7d}\n").expect("fim")];
        for api in super::afk_input_safety_tests::READS_INPUT.iter().chain(["GetLastInputInfo", "GetCursorPos"].iter()) {
            assert!(!body.contains(api), "afk_note_app_activity cita {api}");
        }
    }

    /// Dono, 07/12/2026: com 15 min, o cabeçalho dizia "First press … in 0:30"
    /// e os cartões "next 14:59". A próxima visita de cada conta é o toque
    /// inicial enquanto ele está pendente, e o intervalo depois dele.
    #[test]
    fn each_account_shows_the_initial_press_as_its_next_visit_then_the_interval() {
        let interval_seconds = 15 * 60;
        let interval = afk_interval_ms(interval_seconds);
        let initial_at = afk_initial_press_at(interval_seconds, START);
        let mut map = accounts(&[11, 22], START);
        let status_with = |map: &HashMap<i64, AfkAccountRuntime>, initial: Option<i64>| {
            let mut status = afk_status_from_parts(Some(START), interval_seconds, "w", AfkMode::parse("key"), AFK_DEFAULT_POINT, map);
            afk_rows_with_initial_press(&mut status.accounts, initial);
            status
        };

        // Primeiro ciclo: 0:30 depois de ligar, em todas as contas.
        let first = status_with(&map, initial_at);
        assert_eq!(first.accounts.len(), 2);
        for row in &first.accounts {
            assert_eq!(row.next_send_at_ms, START + 30_000, "conta {}", row.user_id);
        }

        // O toque saiu: daí em diante, o intervalo contado do fim dele.
        let (targets, initial) = afk_cycle_targets(&map, interval, START + 30_000, initial_at);
        assert!(initial);
        let finished = START + 31_000;
        let outcome: Vec<(i64, Option<AfkSendError>)> = targets.iter().map(|&id| (id, None)).collect();
        afk_record_cycle(&mut map, &targets, &Ok(outcome), finished);
        let next = status_with(&map, None);
        for row in &next.accounts {
            assert_eq!(row.next_send_at_ms, finished + interval, "conta {}", row.user_id);
        }

        // Toque adiado pelo uso da janela: o cartão acompanha o novo horário.
        let postponed = afk_postpone_initial_press(initial_at, START + 20_000, START, interval);
        let fresh = accounts(&[11], START);
        assert_eq!(status_with(&fresh, postponed).accounts[0].next_send_at_ms, START + 50_000);
    }

    #[test]
    fn the_status_carries_the_pending_press_in_camel_case() {
        let mut status = AfkStatusPayload::default();
        assert_eq!(serde_json::to_value(&status).unwrap()["initialPressAt"], serde_json::Value::Null);
        status.initial_press_at = Some(42);
        assert_eq!(serde_json::to_value(&status).unwrap()["initialPressAt"], 42);
    }
}

#[cfg(test)]
mod afk_input_safety_tests {
    // A trava de segurança do AFK mode: ele **só envia** entrada, e só tecla da
    // lista fechada. Este módulo varre o código de verdade em vez de confiar em
    // revisão:
    //
    // 1. caminha por `src-tauri/src` inteiro (arquivo novo entra na varredura
    //    sozinho, e é essa a diferença em relação a listar dois caminhos à mão);
    // 2. considera "arquivo do AFK mode" todo arquivo cujo caminho cita `afk`,
    //    **todo arquivo que envia entrada** (cita `SendInput`) — logo um
    //    `platform/windows/input2.rs` novo cai na rede — e **todo fragmento do
    //    mesmo módulo** que um deles. `include!()` não cria módulo: os
    //    `platform/windows/*.rs` são um módulo só, `windows`, e os
    //    `commands/*.rs` são pedaços da raiz do crate. Fragmento irmão se chama
    //    sem caminho nenhum, então não há fronteira a vigiar entre eles;
    // 3. tira os módulos de teste contando chaves, não cortando no primeiro
    //    `#[cfg(test)]`: código de produção escrito **depois** de um módulo de
    //    teste continua sendo varrido (`the_scan_sees_code_after_the_test_modules`);
    // 4. reprova API de leitura de entrada (gancho global, estado de tecla,
    //    entrada crua, tradução de tecla para caractere, nome de tecla, hook de
    //    evento de UI, `AttachThreadInput` — o truque que alguém acrescentaria
    //    para "consertar" o `SetForegroundWindow` recusado — e
    //    `GetLastInputInfo`, que é a "detecção de interação" que esta
    //    funcionalidade recusa porque responde pela sessão inteira do Windows);
    // 5. reprova injeção fora das portas: `mouse_event`, `keybd_event` e
    //    `KEYEVENTF_UNICODE` mandariam entrada sem citar API proibida nenhuma. A
    //    porta do clique (`INPUT_MOUSE`, `SetCursorPos`, `MOUSEEVENTF_*`) só pode
    //    aparecer no módulo de entrada, atrás de `click_afk_point`;
    // 6. reprova **alcance indireto**: os arquivos do AFK mode não podem citar o
    //    nome de nenhum módulo do backend que leia entrada (hoje o
    //    `webview_recovery`, que importa `GetAsyncKeyState` legitimamente). O
    //    nome é o do **módulo**, não o do fragmento: um `windowing.rs` que
    //    lesse entrada faria do `windows` inteiro um leitor, e é `windows::` que
    //    o `commands/afk.rs` escreve;
    // 7. confere que só o módulo de entrada chama `SendInput`/`send_key[_flags]`/
    //    `send_mouse`, para o caminho único até o `SendInput` continuar
    //    único amanhã.
    use std::collections::{HashMap, HashSet};
    use std::path::{Path, PathBuf};

    /// Ler entrada: proibido em todo arquivo do AFK mode, sem exceção — inclusive
    /// o módulo de entrada. Ler botão do mouse é `GetAsyncKeyState` também.
    pub(super) const READS_INPUT: &[&str] = &[
        // gancho global de teclado / de eventos de UI
        "SetWindowsHookEx",
        "SetWinEventHook",
        // estado de tecla
        "GetAsyncKeyState",
        "GetKeyState",
        "GetKeyboardState",
        // entrada crua
        "GetRawInputData",
        "GetRawInputBuffer",
        "RegisterRawInputDevices",
        // tecla -> caractere / nome de tecla
        "ToUnicodeEx",
        "ToUnicode",
        "ToAsciiEx",
        "ToAscii",
        "GetKeyNameText",
        // fila de entrada de outra thread e estado da UI dela
        "AttachThreadInput",
        "GetGUIThreadInfo",
        // "detecção de interação": responde pela sessão inteira, não por janela
        "GetLastInputInfo",
    ];

    /// Injetar sem passar pelas portas (`tap_afk_key`, `click_afk_point`):
    /// proibido em todo arquivo do AFK mode.
    const INJECTS_OUTSIDE_THE_DOORS: &[&str] = &["keybd_event", "mouse_event", "KEYEVENTF_UNICODE"];

    /// A porta do clique: só o módulo de entrada pode citar. `GetCursorPos` fica
    /// de fora de propósito — é posição do ponteiro, não botão nem tecla.
    const CLICK_DOOR_ONLY: &[&str] = &["INPUT_MOUSE", "SetCursorPos", "MOUSEEVENTF_"];

    const INPUT_MODULE: &str = "platform/windows/input.rs";

    /// `(arquivo, API)` de toda citação da porta do clique fora do módulo de
    /// entrada.
    fn click_door_violations(files: &[(String, String)]) -> Vec<(String, &'static str)> {
        let mut out = Vec::new();
        for (path, body) in files {
            if path == INPUT_MODULE {
                continue;
            }
            for api in CLICK_DOOR_ONLY {
                if body.contains(api) {
                    out.push((path.clone(), *api));
                }
            }
        }
        out
    }

    fn backend_src() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("src")
    }

    /// Todo `.rs` de `src-tauri/src`, com o conteúdo.
    fn backend_files() -> Vec<(String, String)> {
        fn walk(dir: &Path, out: &mut Vec<(String, String)>) {
            let entries = match std::fs::read_dir(dir) {
                Ok(entries) => entries,
                Err(e) => panic!("não consegui ler {}: {e}", dir.display()),
            };
            for item in entries.filter_map(|entry| entry.ok()) {
                let path = item.path();
                if path.is_dir() {
                    walk(&path, out);
                } else if path.extension().map(|e| e == "rs").unwrap_or(false) {
                    let text = std::fs::read_to_string(&path)
                        .unwrap_or_else(|e| panic!("não consegui ler {}: {e}", path.display()));
                    let relative = path
                        .strip_prefix(backend_src())
                        .unwrap_or(&path)
                        .to_string_lossy()
                        .replace('\\', "/");
                    out.push((relative, text));
                }
            }
        }
        let mut out = Vec::new();
        walk(&backend_src(), &mut out);
        out.sort();
        out
    }

    /// O arquivo sem os módulos `#[cfg(test)]`, casando chaves — e não cortando
    /// no primeiro atributo, que deixaria de fora tudo que vem depois dele.
    pub(super) fn production_only(source: &str) -> String {
        let mut out = String::new();
        let mut rest = source;
        while let Some(at) = rest.find("#[cfg(test)]") {
            out.push_str(&rest[..at]);
            let tail = &rest[at..];
            let Some(open) = tail.find('{') else {
                // Atributo sem bloco: nada a remover daqui para frente.
                rest = "";
                break;
            };
            let bytes = tail.as_bytes();
            let mut depth = 0i32;
            let mut end = tail.len();
            for (i, byte) in bytes.iter().enumerate().skip(open) {
                if quoted_brace(bytes, i) {
                    // Chave entre aspas (`'{'`, `b'}'`, `"{"`) não abre nem
                    // fecha bloco — e este próprio arquivo tem várias.
                    continue;
                }
                if *byte == b'{' {
                    depth += 1;
                } else if *byte == b'}' {
                    depth -= 1;
                    if depth == 0 {
                        end = i + 1;
                        break;
                    }
                }
            }
            rest = &tail[end..];
        }
        out.push_str(rest);
        out
    }

    /// A chave nesta posição está entre aspas (literal de caractere ou de texto)?
    fn quoted_brace(bytes: &[u8], at: usize) -> bool {
        if bytes[at] != b'{' && bytes[at] != b'}' {
            return false;
        }
        let before = at.checked_sub(1).map(|i| bytes[i]);
        let after = bytes.get(at + 1).copied();
        const QUOTE: u8 = b'\'';
        const DQUOTE: u8 = b'"';
        matches!(
            (before, after),
            (Some(QUOTE), Some(QUOTE)) | (Some(DQUOTE), Some(DQUOTE))
        )
    }

    /// `(caminho, corpo de produção)` de todo o backend.
    fn backend_production() -> Vec<(String, String)> {
        backend_files()
            .into_iter()
            .map(|(path, text)| (path, production_only(&text)))
            .collect()
    }

    /// Os arquivos que este puxa por `include!("...")`, resolvidos a partir da
    /// pasta dele — que é como o compilador resolve.
    fn included_paths(path: &str, body: &str) -> Vec<String> {
        const OPEN: &str = "include!(\"";
        let dir = path.rfind('/').map(|at| &path[..at]).unwrap_or("");
        let mut out = Vec::new();
        let mut rest = body;
        while let Some(at) = rest.find(OPEN) {
            let after = &rest[at + OPEN.len()..];
            let Some(end) = after.find('"') else {
                break;
            };
            let mut parts: Vec<&str> = dir.split('/').filter(|part| !part.is_empty()).collect();
            for part in after[..end].split('/') {
                match part {
                    "" | "." => {}
                    ".." => {
                        parts.pop();
                    }
                    other => parts.push(other),
                }
            }
            out.push(parts.join("/"));
            rest = &after[end..];
        }
        out
    }

    /// O arquivo que **é** o módulo de cada caminho. Fragmento `include!()` sobe
    /// até quem o inclui (e assim por diante); arquivo que ninguém inclui é o
    /// próprio módulo.
    fn module_roots(files: &[(String, String)]) -> HashMap<String, String> {
        let mut includer: HashMap<String, String> = HashMap::new();
        for (path, body) in files {
            for included in included_paths(path, body) {
                includer.insert(included, path.clone());
            }
        }
        files
            .iter()
            .map(|(path, _)| {
                let mut root = path.clone();
                // `include!` circular não compila; o teto só impede a varredura
                // de girar para sempre se alguém tentar.
                for _ in 0..32 {
                    match includer.get(&root) {
                        Some(up) => root = up.clone(),
                        None => break,
                    }
                }
                (path.clone(), root)
            })
            .collect()
    }

    /// O nome pelo qual o resto do crate chega ao módulo: o do arquivo raiz
    /// (`platform/windows.rs` → `windows`), ou o da pasta, se o raiz é `mod.rs`.
    fn module_name(root: &str) -> String {
        let path = Path::new(root);
        let stem = path
            .file_stem()
            .map(|stem| stem.to_string_lossy().to_string())
            .unwrap_or_default();
        if stem != "mod" {
            return stem;
        }
        path.parent()
            .and_then(|dir| dir.file_name())
            .map(|dir| dir.to_string_lossy().to_string())
            .unwrap_or_default()
    }

    /// Módulos (fora do AFK mode) que leem entrada de propósito — hoje a
    /// recuperação da webview, que usa `GetAsyncKeyState` legitimamente. Um
    /// fragmento que lê entrada entra com o nome do módulo que o inclui.
    fn input_reader_modules(files: &[(String, String)], afk_paths: &[String]) -> Vec<String> {
        let roots = module_roots(files);
        let mut out: Vec<String> = files
            .iter()
            .filter(|(path, _)| !afk_paths.contains(path))
            .filter(|(_, body)| READS_INPUT.iter().any(|api| body.contains(api)))
            .map(|(path, _)| module_name(roots.get(path).unwrap_or(path)))
            // A raiz do crate não se alcança por nome: `lib::` não existe.
            .filter(|name| !matches!(name.as_str(), "" | "lib" | "main"))
            .collect();
        out.sort();
        out.dedup();
        out
    }

    /// As formas de **chegar** a um módulo pelo nome. Menção solta num
    /// comentário não conta; caminho de chamada conta.
    fn module_needles(stem: &str) -> Vec<String> {
        vec![
            format!("::{stem}"),
            format!("{stem}::"),
            format!("use {stem}"),
            format!("mod {stem}"),
        ]
    }

    /// Arquivo do AFK mode: o caminho cita `afk`, ou o arquivo envia entrada.
    fn is_afk_file(path: &str, body: &str) -> bool {
        path.to_ascii_lowercase().contains("afk") || body.contains("SendInput")
    }

    /// `(caminho, corpo de produção)` dos arquivos que **são** do AFK mode — é
    /// deles que sai a chamada para outro módulo.
    fn afk_seed_files() -> Vec<(String, String)> {
        backend_production()
            .into_iter()
            .filter(|(path, body)| is_afk_file(path, body))
            .collect()
    }

    /// `(caminho, corpo de produção)` de todo fragmento de módulo que tem código
    /// do AFK mode: os arquivos do AFK mode e os irmãos `include!()` deles, que
    /// se alcançam sem caminho nenhum.
    fn afk_files() -> Vec<(String, String)> {
        let files = backend_production();
        let roots = module_roots(&files);
        let afk_modules: HashSet<String> = files
            .iter()
            .filter(|(path, body)| is_afk_file(path, body))
            .filter_map(|(path, _)| roots.get(path).cloned())
            .collect();
        files
            .into_iter()
            .filter(|(path, _)| {
                roots
                    .get(path)
                    .map(|root| afk_modules.contains(root))
                    .unwrap_or(false)
            })
            .collect()
    }

    #[test]
    fn no_afk_file_reads_input_or_sends_outside_the_closed_list() {
        let files = afk_files();
        assert!(
            files.len() >= 2,
            "a varredura tem de achar pelo menos commands/afk.rs e o módulo de envio, achei {:?}",
            files.iter().map(|(p, _)| p).collect::<Vec<_>>()
        );
        for (path, body) in &files {
            for api in READS_INPUT.iter().chain(INJECTS_OUTSIDE_THE_DOORS) {
                assert!(
                    !body.contains(api),
                    "{path} usa {api}: o AFK mode só pode enviar tecla da lista fechada, nunca ler entrada. \
                     Fragmento include!() do mesmo módulo que um arquivo do AFK mode conta como AFK mode \
                     (se chama sem caminho); leitura de entrada de outra funcionalidade vai para um módulo \
                     próprio, como o webview_recovery"
                );
            }
        }
    }

    #[test]
    fn no_afk_file_reaches_a_module_that_reads_input() {
        let afk = afk_seed_files();
        let paths: Vec<String> = afk.iter().map(|(path, _)| path.clone()).collect();
        let readers = input_reader_modules(&backend_production(), &paths);

        for (path, body) in &afk {
            for reader in &readers {
                for needle in module_needles(reader) {
                    assert!(
                        !body.contains(&needle),
                        "{path} cita {needle} — o módulo {reader} lê entrada, e o AFK mode não pode chegar lá nem indiretamente"
                    );
                }
            }
        }
    }

    /// A derivação acima só protege se ela **reconhece** um módulo leitor. Este
    /// teste alimenta a mesma função com um caso fabricado: assim ela continua
    /// valendo mesmo quando a árvore não tem (ainda) nenhum arquivo leitor.
    #[test]
    fn the_indirect_reach_check_recognizes_a_reader_module() {
        let files = vec![
            (
                "webview_recovery.rs".to_string(),
                "use windows_sys::...::GetAsyncKeyState;".to_string(),
            ),
            ("commands/afk.rs".to_string(), "nada demais".to_string()),
            ("api/auth.rs".to_string(), "nada demais".to_string()),
        ];
        let readers = input_reader_modules(&files, &["commands/afk.rs".to_string()]);
        assert_eq!(readers, vec!["webview_recovery".to_string()]);

        let needles = module_needles("webview_recovery");
        assert!(needles.iter().any(|n| n == "::webview_recovery"));
        assert!(
            needles
                .iter()
                .any(|n| "let _ = crate::webview_recovery::show();".contains(n)),
            "uma chamada indireta real tem de casar com alguma agulha"
        );
    }

    /// `include!()` não cria módulo. `platform/windows/*.rs` são pedaços de **um**
    /// módulo só, `windows` — e é por esse nome que `commands/afk.rs` chama
    /// (`windows::focus_window`). Um fragmento que lê entrada faz do módulo
    /// inteiro um leitor; tratado como módulo próprio (`windowing`), ele passava
    /// com a suíte verde, porque ninguém escreve `windowing::`.
    #[test]
    fn a_fragment_that_reads_input_makes_the_module_that_includes_it_a_reader() {
        let files = vec![
            ("lib.rs".to_string(), "include!(\"commands/afk.rs\");".to_string()),
            (
                "platform/windows.rs".to_string(),
                "include!(\"windows/windowing.rs\");\ninclude!(\"windows/input.rs\");".to_string(),
            ),
            (
                "platform/windows/windowing.rs".to_string(),
                "unsafe { AttachThreadInput(a, b, 1) };".to_string(),
            ),
            ("platform/windows/input.rs".to_string(), "SendInput(1, &i, n)".to_string()),
            (
                "commands/afk.rs".to_string(),
                "use platform::windows;\nwindows::focus_window(h);".to_string(),
            ),
        ];
        let afk = vec![
            "commands/afk.rs".to_string(),
            "platform/windows/input.rs".to_string(),
        ];

        let readers = input_reader_modules(&files, &afk);
        assert_eq!(
            readers,
            vec!["windows".to_string()],
            "o fragmento é o módulo windows, não um módulo windowing"
        );
        let afk_body = &files[4].1;
        assert!(
            module_needles("windows")
                .iter()
                .any(|needle| afk_body.contains(needle.as_str())),
            "a chamada windows::focus_window tem de casar com alguma agulha"
        );
    }

    /// Na árvore de verdade: fragmento irmão de arquivo do AFK mode se alcança
    /// **sem caminho nenhum** — `input.rs` chama o que está em `windowing.rs` só
    /// pelo nome da função, e `commands/afk.rs` chama o que está em qualquer
    /// `commands/*.rs` do mesmo jeito. Por isso o módulo inteiro entra na
    /// varredura, e não só o arquivo que cita `afk` ou `SendInput`.
    #[test]
    fn every_fragment_of_a_module_with_afk_code_is_scanned() {
        let scanned: Vec<String> = afk_files().into_iter().map(|(path, _)| path).collect();
        for fragment in [
            "platform/windows.rs",
            "platform/windows/windowing.rs",
            "platform/windows/input.rs",
            "platform/windows/tracker.rs",
            "lib.rs",
            "commands/afk.rs",
            "commands/watcher.rs",
        ] {
            assert!(
                scanned.iter().any(|path| path == fragment),
                "{fragment} ficou fora da varredura do AFK mode: {scanned:?}"
            );
        }
        // Módulo de verdade, com fronteira própria, continua fora: é para ele
        // que vale a checagem de alcance indireto.
        assert!(!scanned.iter().any(|path| path == "webview_recovery.rs"));
    }

    #[test]
    fn only_the_input_module_sends_input() {
        let senders: Vec<String> = backend_files()
            .into_iter()
            .map(|(path, text)| (path, production_only(&text)))
            .filter(|(_, body)| {
                body.contains("SendInput(")
                    || body.contains("send_key(")
                    || body.contains("send_key_flags(")
                    || body.contains("send_mouse(")
            })
            .map(|(path, _)| path)
            .collect();
        assert_eq!(
            senders,
            vec!["platform/windows/input.rs".to_string()],
            "o caminho até o SendInput tem de continuar sendo um só"
        );
    }

    /// A porta do clique (`INPUT_MOUSE`, `SetCursorPos`, `MOUSEEVENTF_*`) só existe
    /// no módulo de entrada. Caso fabricado, para a checagem valer mesmo que a
    /// árvore mude.
    #[test]
    fn the_click_door_is_only_open_in_the_input_module() {
        let files = vec![
            (
                INPUT_MODULE.to_string(),
                "INPUT_MOUSE SetCursorPos MOUSEEVENTF_LEFTDOWN".to_string(),
            ),
            ("commands/afk.rs".to_string(), "let x = INPUT_MOUSE;".to_string()),
            (
                "platform/windows/windowing.rs".to_string(),
                "SetCursorPos(1, 2)".to_string(),
            ),
        ];
        assert_eq!(
            click_door_violations(&files),
            vec![
                ("commands/afk.rs".to_string(), "INPUT_MOUSE"),
                ("platform/windows/windowing.rs".to_string(), "SetCursorPos"),
            ]
        );
    }

    #[test]
    fn no_afk_file_opens_the_click_door_outside_the_input_module() {
        let violations = click_door_violations(&afk_files());
        assert!(
            violations.is_empty(),
            "injeção de mouse fora de {INPUT_MODULE}: {violations:?} — o clique tem uma porta só, click_afk_point"
        );
    }

    #[test]
    fn reading_the_mouse_buttons_is_still_forbidden() {
        // Ler botão é `GetAsyncKeyState(VK_LBUTTON)`: continua na lista de leitura,
        // que vale para todo arquivo, inclusive o módulo de entrada.
        assert!(READS_INPUT.contains(&"GetAsyncKeyState"));
        assert!(INJECTS_OUTSIDE_THE_DOORS.contains(&"mouse_event"));
        assert!(INJECTS_OUTSIDE_THE_DOORS.contains(&"keybd_event"));
        assert!(!READS_INPUT.contains(&"INPUT_MOUSE"));
        assert!(CLICK_DOOR_ONLY.contains(&"INPUT_MOUSE"));
    }

    #[test]
    fn the_scan_sees_code_after_the_test_modules() {
        // `AFK_SCAN_TAIL_MARKER` mora no fim de commands/afk.rs, **depois** dos
        // módulos de teste: corte ingênuo no primeiro `#[cfg(test)]` deixaria
        // esse trecho de produção fora da varredura sem ninguém notar.
        let afk = backend_files()
            .into_iter()
            .find(|(path, _)| path == "commands/afk.rs")
            .map(|(_, text)| text)
            .expect("commands/afk.rs tem de existir");
        let body = production_only(&afk);

        assert!(body.contains("fn afk_virtual_key"), "produção do começo sumiu");
        assert!(
            body.contains("AFK_SCAN_TAIL_MARKER"),
            "a varredura não enxerga o código depois dos módulos de teste"
        );
        assert!(
            !body.contains("mod afk_command_tests"),
            "os módulos de teste continuam no texto varrido"
        );
        assert!(
            body.len() > 1_000,
            "li quase nada de commands/afk.rs ({} bytes)",
            body.len()
        );
    }

    #[test]
    fn the_scan_really_walks_the_backend() {
        let files = backend_files();
        assert!(
            files.len() > 40,
            "a caminhada achou {} arquivos, o backend tem muito mais",
            files.len()
        );
        assert!(files.iter().any(|(path, _)| path == "commands/afk.rs"));
        assert!(files
            .iter()
            .any(|(path, _)| path == "platform/windows/input.rs"));
    }
}

/// Marcador de fim de arquivo. Mora **depois** dos módulos de teste de propósito:
/// é ele que prova, em `the_scan_sees_code_after_the_test_modules`, que a
/// varredura de segurança enxerga código de produção escrito abaixo dos testes.
#[allow(dead_code)]
const AFK_SCAN_TAIL_MARKER: &str = "afk-scan-tail";

#[cfg(test)]
mod afk_recording_mode_edition_tests {
    use super::*;

    /// Um `recording` guardado vale na PRO e cai em tecla na grátis; nos dois
    /// casos o valor guardado não é apagado (quem decide é só o parse).
    #[test]
    fn a_stored_recording_mode_parses_per_edition() {
        assert_eq!(AfkMode::parse(" Recording "), AfkMode::Key);
        assert_eq!(AfkMode::parse("click"), AfkMode::Click);
    }
}

// Opção Aleatório do intervalo do AFK mode (docs/features/random-timing.md).
#[cfg(test)]
mod afk_random_tests {
    use super::*;

    const MIN: i64 = 60_000;

    #[test]
    fn the_ini_without_the_random_keys_keeps_the_fixed_interval() {
        // INI antigo: nenhuma das três chaves existe.
        assert_eq!(afk_interval_max_seconds_from_settings(false, "", ""), 0);
        // Chave de máximo sozinha, sem o interruptor, não faz nada.
        assert_eq!(afk_interval_max_seconds_from_settings(false, "30", "0"), 0);
    }

    #[test]
    fn the_max_is_minutes_plus_seconds_inside_the_same_limits_as_the_minimum() {
        assert_eq!(afk_interval_max_seconds_from_settings(true, "20", "30"), 1_230);
        assert_eq!(afk_interval_max_seconds_from_settings(true, "", "45"), 45);
        assert_eq!(afk_interval_max_seconds_from_settings(true, "999", "99"), 7_200);
        // Menos de 5 s sobe para o piso; vazio ou lixo é "sem máximo".
        assert_eq!(afk_interval_max_seconds_from_settings(true, "0", "2"), 5);
        assert_eq!(afk_interval_max_seconds_from_settings(true, "", ""), 0);
        assert_eq!(afk_interval_max_seconds_from_settings(true, "abc", "-3"), 0);
    }

    #[test]
    fn a_max_not_above_the_minimum_is_a_fixed_interval() {
        assert_eq!(afk_spread_ms(600, 0), 0);
        assert_eq!(afk_spread_ms(600, 600), 0);
        assert_eq!(afk_spread_ms(600, 300), 0);
        assert_eq!(afk_spread_ms(600, 900), 300_000);
    }

    #[test]
    fn a_fixed_account_never_gets_extra_wait() {
        let mut entry = AfkAccountRuntime::joined(11, 0);
        for _ in 0..50 {
            entry.roll_jitter();
            assert_eq!(entry.jitter_ms, 0);
            assert_eq!(entry.interval_ms(10 * MIN), 10 * MIN);
        }
    }

    #[test]
    fn a_random_account_waits_between_the_minimum_and_the_maximum() {
        let mut seen = std::collections::BTreeSet::new();
        for _ in 0..300 {
            let mut entry = AfkAccountRuntime::joined_with_spread(11, 0, 5 * MIN);
            let wait = entry.interval_ms(10 * MIN);
            assert!((10 * MIN..=15 * MIN).contains(&wait), "{wait}");
            seen.insert(wait);
            entry.roll_jitter();
        }
        assert!(seen.len() > 10, "the wait never varied");
    }

    #[test]
    fn the_due_check_and_the_status_use_the_wait_of_each_account() {
        let mut map = HashMap::new();
        let mut early = AfkAccountRuntime::joined(11, 0);
        early.jitter_ms = 0;
        let mut late = AfkAccountRuntime::joined(22, 0);
        late.jitter_ms = 4 * MIN;
        map.insert(11, early);
        map.insert(22, late);

        // Na marca dos 10 min só a conta sem sorteio está na hora.
        assert_eq!(afk_due_targets(&map, 10 * MIN, 10 * MIN), vec![11]);
        // A outra só dos 14 min.
        assert_eq!(afk_due_targets(&map, 10 * MIN, 14 * MIN), vec![11, 22]);
        assert_eq!(afk_due_since(&map, &[22], 10 * MIN, 99_999_999), 14 * MIN);

        let status = afk_status_from_parts(Some(1), 600, "Space", AfkMode::Key, AFK_DEFAULT_POINT, &map);
        let next: HashMap<i64, i64> = status.accounts.iter().map(|a| (a.user_id, a.next_send_at_ms)).collect();
        assert_eq!(next[&11], 10 * MIN);
        assert_eq!(next[&22], 14 * MIN);
    }

    #[test]
    fn every_send_draws_a_new_wait() {
        let mut map = HashMap::new();
        map.insert(11, AfkAccountRuntime::joined_with_spread(11, 0, 1_000 * MIN));
        let mut waits = std::collections::BTreeSet::new();
        for round in 1..=30 {
            afk_record_cycle(&mut map, &[11], &Ok(vec![(11, None)]), round * 1_000);
            let entry = &map[&11];
            assert_eq!(entry.last_send_at_ms, round * 1_000);
            assert!((0..=1_000 * MIN).contains(&entry.jitter_ms));
            waits.insert(entry.jitter_ms);
        }
        assert!(waits.len() > 5, "the wait was the same every round");
    }

    #[test]
    fn a_failed_cycle_also_draws_a_new_wait() {
        let mut map = HashMap::new();
        map.insert(11, AfkAccountRuntime::joined_with_spread(11, 0, 1_000 * MIN));
        let mut waits = std::collections::BTreeSet::new();
        for round in 1..=30 {
            afk_record_cycle(&mut map, &[11], &Err("boom".into()), round * 1_000);
            waits.insert(map[&11].jitter_ms);
        }
        assert!(waits.len() > 5);
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn a_session_with_a_range_gives_every_account_a_wait_inside_it() {
        let session = new_afk_session(
            9,
            1_000,
            AfkConfig {
                interval_seconds: 600,
                interval_max_seconds: 900,
                key: "Space".into(),
                mode: AfkMode::Key,
                default_point: AFK_DEFAULT_POINT,
            },
            &[11, 22, 33],
        );
        let status = afk_status_from(&session);
        assert_eq!(status.interval_seconds, 600);
        assert_eq!(status.interval_max_seconds, 900);
        for account in &status.accounts {
            let wait = account.next_send_at_ms - 1_000;
            assert!((600_000..=900_000).contains(&wait), "{wait}");
        }
    }
}

/// Visita recusada não custa o intervalo inteiro (achado 4.1 da repassada de
/// 05/12/2026): com o padrão de 10 min, duas recusas seguidas passavam dos 20
/// min em que o Roblox derruba a conta parada.
#[cfg(test)]
mod afk_retry_tests {
    use super::*;

    const MIN: i64 = 60_000;
    /// O Roblox derruba quem fica 20 min sem entrada.
    const KICK: i64 = 20 * MIN;
    /// Quanto o ciclo pode esperar uma tela cheia sair (`AFK_FULLSCREEN_MAX_WAIT_MS`).
    const FULLSCREEN_WAIT: i64 = 5 * MIN;

    fn joined(user_id: i64, at: i64) -> HashMap<i64, AfkAccountRuntime> {
        let mut map = HashMap::new();
        map.insert(user_id, AfkAccountRuntime::joined(user_id, at));
        map
    }

    fn visit(map: &mut HashMap<i64, AfkAccountRuntime>, error: Option<AfkSendError>, at: i64) {
        afk_record_cycle(map, &[11], &Ok(vec![(11, error)]), at);
    }

    fn next_due(map: &HashMap<i64, AfkAccountRuntime>, interval: i64) -> i64 {
        let status = afk_status_from_parts(Some(0), (interval / 1_000) as u64, "Space", AfkMode::Key, AFK_DEFAULT_POINT, map);
        status.accounts[0].next_send_at_ms
    }

    #[test]
    fn a_refused_visit_is_tried_again_after_a_short_delay() {
        let interval = 10 * MIN;
        let mut map = joined(11, 0);
        let failed_at = 10 * MIN + 400;
        visit(&mut map, Some(AfkSendError::FocusDenied), failed_at);

        let due = next_due(&map, interval);
        assert!(
            (failed_at + 20_000..=failed_at + 60_000).contains(&due),
            "retry should come 20–60 s after the refusal, came at +{} ms",
            due - failed_at
        );
        assert!(afk_due_targets(&map, interval, failed_at + 19_999).is_empty());
        assert_eq!(afk_due_targets(&map, interval, due), vec![11]);
        // A tela cheia e o bipe olham o mesmo prazo.
        assert_eq!(afk_due_since(&map, &[11], interval, due), due);
        // O relógio da visita (o "último envio" da tela) continua o fim dela.
        assert_eq!(map[&11].last_send_at_ms, failed_at);
        assert_eq!(map[&11].sends, 0);
    }

    #[test]
    fn every_failure_that_could_pass_next_time_is_retried() {
        for error in [
            AfkSendError::FocusDenied,
            AfkSendError::FocusLost,
            AfkSendError::KeyRefused,
            AfkSendError::ClickRefused,
            AfkSendError::Internal("boom".into()),
        ] {
            let mut map = joined(11, 0);
            visit(&mut map, Some(error.clone()), 10 * MIN);
            assert!(next_due(&map, 10 * MIN) <= 10 * MIN + 60_000, "{error:?}");
        }
        // O ciclo que falhou inteiro também.
        let mut map = joined(11, 0);
        afk_record_cycle(&mut map, &[11], &Err("boom".into()), 10 * MIN);
        assert!(next_due(&map, 10 * MIN) <= 10 * MIN + 60_000);
    }

    #[test]
    fn an_account_without_a_client_or_a_recording_keeps_the_full_interval() {
        // Sem cliente não há o que tentar de novo (e não há kick): o laço não
        // gira em cima de uma conta sem janela.
        for error in [AfkSendError::NoWindow, AfkSendError::NoRecording, AfkSendError::Stopped] {
            let mut map = joined(11, 0);
            visit(&mut map, Some(error.clone()), 10 * MIN);
            assert_eq!(next_due(&map, 10 * MIN), 20 * MIN, "{error:?}");
        }
    }

    #[test]
    fn the_quick_retries_are_capped() {
        let interval = 10 * MIN;
        let mut map = joined(11, 0);
        let mut at = 10 * MIN;
        let mut quick = 0;
        // Recusa atrás de recusa, cada uma na hora em que a conta venceu.
        for _ in 0..12 {
            visit(&mut map, Some(AfkSendError::FocusDenied), at);
            let due = next_due(&map, interval);
            if due - at <= 60_000 {
                quick += 1;
            }
            at = due;
        }
        assert!((1..=5).contains(&quick), "{quick} quick retries in a row");
    }

    #[test]
    fn near_the_kick_the_account_does_not_wait_the_full_interval() {
        // Último envio bom em 0. Daí em diante só recusas: a conta tem de ser
        // tentada de novo antes do kick, com folga para a espera da tela cheia.
        let interval = 10 * MIN;
        let mut map = joined(11, 0);
        visit(&mut map, None, 0);
        let mut at = interval;
        let mut attempts = vec![];
        while at < KICK {
            visit(&mut map, Some(AfkSendError::FocusDenied), at);
            attempts.push(at);
            at = next_due(&map, interval);
        }
        let last_before_kick = *attempts.last().unwrap();
        assert!(
            last_before_kick + FULLSCREEN_WAIT < KICK,
            "the last try before the kick was at {} min: too late to absorb a full-screen wait ({attempts:?})",
            last_before_kick as f64 / MIN as f64
        );
        assert!(
            attempts.iter().any(|t| (12 * MIN..KICK - FULLSCREEN_WAIT).contains(t)),
            "no try between the quick retries and the kick ({attempts:?})"
        );
        // E não fica martelando: poucas tentativas até o kick.
        assert!(attempts.len() <= 6, "{attempts:?}");
    }

    #[test]
    fn a_success_clears_the_retries() {
        let interval = 10 * MIN;
        let mut map = joined(11, 0);
        visit(&mut map, Some(AfkSendError::FocusDenied), 10 * MIN);
        let retry = next_due(&map, interval);
        visit(&mut map, None, retry);
        assert_eq!(next_due(&map, interval), retry + interval);
        assert_eq!(map[&11].sends, 1);
        // A próxima recusa ganha as tentativas rápidas de novo.
        let mut at = retry + interval;
        for _ in 0..8 {
            visit(&mut map, Some(AfkSendError::FocusDenied), at);
            at = next_due(&map, interval);
        }
        visit(&mut map, None, at);
        visit(&mut map, Some(AfkSendError::FocusDenied), at + interval);
        assert!(next_due(&map, interval) <= at + interval + 60_000);
    }

    #[test]
    fn a_long_interval_the_user_chose_is_kept_while_sends_go_through() {
        // Quem escolheu 30 min (jogo sem kick) continua com 30 min.
        let interval = 30 * MIN;
        let mut map = joined(11, 0);
        visit(&mut map, None, interval);
        assert_eq!(next_due(&map, interval), 2 * interval);
    }

    #[test]
    fn a_retry_never_comes_after_the_normal_interval() {
        // Intervalo de 10 s: a tentativa normal já vem antes da rápida.
        let interval = 10_000;
        let mut map = joined(11, 0);
        visit(&mut map, Some(AfkSendError::FocusDenied), 50_000);
        assert_eq!(next_due(&map, interval), 60_000);
    }
}

/// Clique com outra janela por cima do ponto (achado 4.2 da repassada de
/// 05/12/2026): o clique descia em quem estivesse ali — outro programa, o
/// overlay —, e a visita contava como feita. Agora a janela de topo no ponto é
/// conferida antes de cada vez que o botão desce.
#[cfg(test)]
mod afk_click_cover_tests {
    use super::*;

    fn input_rs() -> String {
        std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/platform/windows/input.rs"),
        )
        .expect("input.rs")
    }

    /// O corpo de `click_point_with_plan`, até a próxima função.
    fn click_executor() -> String {
        let src = input_rs();
        let start = src.find("fn click_point_with_plan(").expect("o executor do clique");
        let rest = &src[start..];
        let end = rest[1..].find("
fn ").or_else(|| rest[1..].find("
#[cfg(test)]")).map_or(rest.len(), |i| i + 1);
        rest[..end].to_string()
    }

    #[test]
    fn the_click_executor_checks_the_window_under_the_point_before_pressing() {
        let body = click_executor();
        assert!(body.contains("root_window_at("), "the executor never asks which window is under the point");
        assert!(body.contains("afk_press_lands_on_target("), "the executor never checks the window under the point");
        // Dentro do braço do Press, antes do botão descer (cada um dos cliques).
        let press_arm = body.find("AfkMouseStep::Press =>").expect("press arm");
        let down = body[press_arm..].find("down_flag").expect("button down") + press_arm;
        let in_press = body[press_arm..down].contains("covered_by(") || body[press_arm..down].contains("afk_press_lands_on_target(");
        assert!(in_press, "every press must check the point first");
    }

    #[test]
    fn a_covered_point_is_its_own_error_and_is_retried() {
        let error = AfkSendError::PointCovered;
        assert_eq!(error.code(), "pointCovered");
        assert_eq!(error.message(), "Another window covers the click point, so nothing was clicked");
        assert!(error.is_retryable());
    }

    #[test]
    fn the_press_lands_only_on_the_target_window() {
        assert!(afk_press_lands_on_target(0x100, 0x100));
        assert!(!afk_press_lands_on_target(0x200, 0x100), "another window on top");
        assert!(!afk_press_lands_on_target(0, 0x100), "nothing under the point");
        assert!(!afk_press_lands_on_target(0, 0), "no target");
    }

    #[test]
    fn a_failed_visit_leaves_a_console_line_with_the_next_try() {
        let mut map = HashMap::new();
        map.insert(11, AfkAccountRuntime::joined(11, 0));
        map.insert(22, AfkAccountRuntime::joined(22, 0));
        let outcome = vec![(11, Some(AfkSendError::PointCovered)), (22, None)];
        afk_record_cycle(&mut map, &[11, 22], &Ok(outcome.clone()), 600_000);
        let lines = afk_failure_log_lines(&outcome, &map, 600_000, 600_000);
        assert_eq!(lines.len(), 1, "only the failed account gets a line");
        assert_eq!(lines[0].0, 11);
        assert_eq!(
            lines[0].1.render(),
            "AFK send failed: Another window covers the click point, so nothing was clicked. Next try in 30 s"
        );
        // Sem janela não tem nova tentativa rápida: a tela já diz, o Console não repete.
        let quiet = vec![(22, Some(AfkSendError::NoWindow))];
        assert!(afk_failure_log_lines(&quiet, &map, 600_000, 600_000).is_empty());
    }
}

/// Ponto do clique coberto em **toda** visita (auditoria de 04/12/2026): uma
/// janela "sempre no topo" de verdade em cima do ponto fazia cada visita ser
/// recusada, e a conta levava o kick de 20 min. Agora a visita tenta a tecla
/// do AFK (só a que a pessoa escolheu), depois move o mouse (sem clicar) sobre
/// outro ponto livre do jogo, e só então fica recusada — e o Console diz qual janela cobre o ponto.
#[cfg(test)]
mod afk_cover_rescue_tests {
    use super::*;

    fn p(x: f64, y: f64) -> AfkPoint {
        AfkPoint::clamped(x, y)
    }

    #[test]
    fn the_fallback_key_is_only_a_key_the_person_picked() {
        assert_eq!(afk_click_fallback_key("Space"), Some("Space".to_string()));
        assert_eq!(afk_click_fallback_key(""), None, "no key picked: never invent one");
        assert_eq!(afk_click_fallback_key("Alt+F4"), None, "a refused key is never sent");
        assert_eq!(afk_click_fallback_key("NotAKey"), None);
    }

    #[test]
    fn the_other_spots_are_few_central_and_never_the_covered_one() {
        let spots = afk_fallback_points(p(50.0, 50.0));
        assert!(!spots.is_empty() && spots.len() <= 3, "a small set: {spots:?}");
        for spot in &spots {
            assert!(
                (spot.x_pct - 50.0).abs() > 2.0 || (spot.y_pct - 50.0).abs() > 2.0,
                "the covered point itself is not retried: {spot:?}"
            );
            // Longe da faixa de cima (menu e chat do Roblox) e da de baixo (hotbar).
            assert!(spot.y_pct >= 30.0 && spot.y_pct <= 70.0, "{spot:?}");
            assert!(spot.x_pct >= 20.0 && spot.x_pct <= 80.0, "{spot:?}");
        }
        // Ponto longe do meio: o meio é a primeira alternativa.
        let spots = afk_fallback_points(p(90.0, 10.0));
        assert_eq!(spots.first().copied(), Some(p(50.0, 50.0)));
    }

    #[test]
    fn a_covered_point_sends_the_key_when_the_window_is_still_in_front() {
        let mut clicks = Vec::new();
        let rescue = afk_rescue_covered_click(
            Some("Space"),
            false,
            p(50.0, 50.0),
            |key| {
                assert_eq!(key, "Space");
                true
            },
            |_| true,
            |spot| {
                clicks.push(spot);
                true
            },
        );
        assert_eq!(rescue, AfkCoverRescue::Key("Space".into()));
        assert!(clicks.is_empty(), "with the key delivered, nothing else is clicked");
    }

    #[test]
    fn without_a_key_the_mouse_moves_over_another_free_spot() {
        let primary = p(50.0, 50.0);
        let spots = afk_fallback_points(primary);
        let mut checked = Vec::new();
        let rescue = afk_rescue_covered_click(
            None,
            false,
            primary,
            |_| panic!("no key to send"),
            |spot| {
                checked.push(spot);
                // Só a segunda alternativa está livre.
                checked.len() == 2
            },
            |_| true,
        );
        assert_eq!(rescue, AfkCoverRescue::Moved(spots[1]));
    }

    #[test]
    fn a_refused_key_falls_back_to_another_spot() {
        let primary = p(40.0, 40.0);
        let rescue = afk_rescue_covered_click(Some("W"), false, primary, |_| false, |_| true, |_| true);
        assert_eq!(rescue, AfkCoverRescue::Moved(afk_fallback_points(primary)[0]));
    }

    #[test]
    fn a_covered_spot_is_never_clicked_and_with_none_free_the_visit_stays_refused() {
        let mut clicks = 0;
        let rescue = afk_rescue_covered_click(
            Some("W"),
            false,
            p(50.0, 50.0),
            |_| false,
            |_| false,
            |_| {
                clicks += 1;
                true
            },
        );
        assert_eq!(rescue, AfkCoverRescue::Nothing);
        assert_eq!(clicks, 0, "a covered spot is never clicked");
    }

    #[test]
    fn a_click_that_already_landed_gets_no_second_input() {
        let rescue = afk_rescue_covered_click(
            Some("W"),
            true,
            p(50.0, 50.0),
            |_| panic!("the first click already landed: no key on top"),
            |_| panic!("no other spot either"),
            |_| panic!("no other click"),
        );
        assert_eq!(rescue, AfkCoverRescue::FirstClickLanded);
    }

    #[test]
    fn a_rescued_visit_counts_as_a_send_and_resets_the_retries() {
        assert_eq!(AfkCoverRescue::Key("W".into()).send_error(), None);
        assert_eq!(AfkCoverRescue::Moved(p(50.0, 50.0)).send_error(), None);
        assert_eq!(AfkCoverRescue::FirstClickLanded.send_error(), None);
        assert_eq!(AfkCoverRescue::Nothing.send_error(), Some(AfkSendError::PointCovered));

        let mut map = HashMap::new();
        map.insert(11, AfkAccountRuntime::joined(11, 0));
        map.get_mut(&11).unwrap().failures = 2;
        let outcome = vec![(11, AfkCoverRescue::Key("W".into()).send_error())];
        afk_record_cycle(&mut map, &[11], &Ok(outcome.clone()), 600_000);
        assert_eq!(map[&11].sends, 1);
        assert_eq!(map[&11].failures, 0);
        // Visita que passou não ganha a linha de falha...
        assert!(afk_failure_log_lines(&outcome, &map, 600_000, 600_000).is_empty());
    }

    #[test]
    fn the_console_line_names_the_covering_window_and_says_to_move_the_point() {
        let name = afk_cover_window_name(Some("Discord.exe".into()), false);
        // ... mas a do ponto coberto, sim: uma por visita.
        let line = AfkCoverRescue::Key("W".into()).console_line(name.clone());
        assert_eq!(
            line.render(),
            "The click point is covered by Discord.exe, so the AFK key W was sent instead. Move the click point to a spot no window covers"
        );
        let line = AfkCoverRescue::Moved(p(50.0, 50.0)).console_line(name.clone());
        assert_eq!(
            line.render(),
            "The click point is covered by Discord.exe, so the mouse was moved inside the game (50%, 50%) without clicking. Move the click point to a spot no window covers"
        );
        let line = AfkCoverRescue::FirstClickLanded.console_line(name.clone());
        assert_eq!(
            line.render(),
            "Discord.exe covered the click point after the first click, so the second click was not sent. Move the click point to a spot no window covers"
        );
        let line = AfkCoverRescue::Nothing.console_line(name);
        assert_eq!(
            line.render(),
            "The click point is covered by Discord.exe and no other spot of the game was free, so nothing was sent. Move the click point to a spot no window covers"
        );
    }

    #[test]
    fn the_covering_window_is_named_by_its_program_never_its_title() {
        assert_eq!(afk_cover_window_name(Some("Discord.exe".into()), false).render(), "Discord.exe");
        assert_eq!(
            afk_cover_window_name(Some("roblox-account-manager.exe".into()), true).render(),
            "a MultiAlt window (such as the overlay)"
        );
        assert_eq!(afk_cover_window_name(None, false).render(), "an unknown window");
        assert_eq!(afk_cover_window_name(Some("  ".into()), false).render(), "an unknown window");
    }

    /// O resgate nunca clica num lugar que a pessoa não escolheu (auditoria e
    /// coordenação, 04/12/2026): o prompt de compra do Roblox (Robux, game pass,
    /// dev product) abre no meio da tela com o "Buy" perto do centro, e um clique
    /// ali podia abrir a loja e, no ciclo seguinte, confirmar a compra. A
    /// alternativa só **move** o mouse dentro do jogo — o mesmo movimento por
    /// entrada crua da receita do clique, que o Roblox lê —, sem botão.
    #[test]
    fn the_rescue_move_never_presses_a_button() {
        let rect = AfkClientRect { left: 100, top: 100, width: 800, height: 600 };
        let spot = p(50.0, 50.0);
        let plan = afk_move_plan(rect, spot).expect("a window with an area gets a plan");
        assert!(
            !plan.iter().any(|step| matches!(step, AfkMouseStep::Press | AfkMouseStep::Release)),
            "the rescue only moves the mouse: {plan:?}"
        );
        let (x, y) = afk_point_to_pixel(rect, spot).expect("pixel");
        assert!(plan.contains(&AfkMouseStep::MoveTo(x, y)), "it moves over the free spot: {plan:?}");
        assert!(
            plan.iter().any(|step| matches!(*step, AfkMouseStep::Nudge(dx, _) if dx != 0)),
            "with the same small wiggle the click recipe uses: {plan:?}"
        );
        let empty = AfkClientRect { left: 0, top: 0, width: 0, height: 0 };
        assert_eq!(afk_move_plan(empty, spot), None, "a window with no area gets no plan");
    }

    /// No ciclo, o resgate do ponto coberto chama o movimento, nunca o clique, e
    /// o movimento do módulo de entrada usa a receita sem botão.
    #[test]
    fn the_cycle_rescue_moves_the_mouse_and_never_clicks() {
        let source = std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/commands/afk.rs"),
        )
        .expect("commands/afk.rs");
        let body = super::afk_input_safety_tests::production_only(&source);
        let rescue = &body[body.find("let rescue = afk_rescue_covered_click(").expect("the rescue call")..];
        let rescue = &rescue[..rescue.find("rescue.console_line(").expect("end of the rescue")];
        assert!(!rescue.contains("click_afk_point("), "the rescue never clicks");
        assert!(rescue.contains("windows::move_afk_pointer("), "the rescue moves the mouse");

        let input = std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/platform/windows/input.rs"),
        )
        .expect("input.rs");
        let mover = &input[input.find("pub fn move_afk_pointer(").expect("the move door")..];
        let mover = &mover[..mover.find("\n}\n").expect("end of move_afk_pointer")];
        assert!(mover.contains("MousePlan::MoveOnly"), "the move door runs the plan with no button");
        assert!(
            input.contains("MousePlan::MoveOnly => crate::afk_move_plan("),
            "the move-only plan is the one with no button (afk_move_plan)"
        );
    }

    /// O resgate fica no braço do clique do ciclo do AFK, não no executor: as
    /// Gravações e o `click` do Python continuam parando no ponto coberto.
    #[test]
    fn the_rescue_lives_in_the_afk_cycle_not_in_the_shared_click_executor() {
        let source = std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/commands/afk.rs"),
        )
        .expect("commands/afk.rs");
        let body = super::afk_input_safety_tests::production_only(&source);
        let cycle = &body[body.find("fn run_afk_cycle_noted(").expect("o ciclo com notas")..];
        let cycle = &cycle[..cycle.find("fn afk_cycle_action(").expect("fim do ciclo")];
        assert!(cycle.contains("afk_rescue_covered_click("), "the AFK click arm rescues a covered point");
        let input = std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/platform/windows/input.rs"),
        )
        .expect("input.rs");
        assert!(!input.contains("afk_rescue_covered_click("), "the shared executor never rescues");
    }
}

/// 04/12/2026: num PC com driver de proteção de jogos carregado (Riot Vanguard), o
/// Windows recusava **todo** movimento de mouse injetado (absoluto e relativo,
/// `ERROR_INVALID_PARAMETER`), mas aceitava botão e tecla. A receita parava no
/// primeiro `MoveTo` e o AFK nunca clicava ("Windows refused the synthetic
/// click"), nem na build antiga. Medido com a build de diagnóstico: com o
/// cursor posto no ponto o botão desce e sobe, 4 envios de 4.
#[cfg(test)]
mod afk_blocked_moves_tests {
    use super::*;

    #[test]
    fn an_injected_move_that_works_is_used() {
        let mut placed = false;
        assert_eq!(afk_move_to_point(|| true, || { placed = true; true }), AfkMoveOutcome::Injected);
        assert!(!placed, "the cursor is only placed when the injected move is refused");
    }

    #[test]
    fn a_refused_injected_move_places_the_cursor_and_the_click_goes_on() {
        assert_eq!(afk_move_to_point(|| false, || true), AfkMoveOutcome::Placed);
        assert!(AfkMoveOutcome::Placed.reached_the_point());
        assert!(AfkMoveOutcome::Injected.reached_the_point());
    }

    #[test]
    fn only_when_both_fail_the_move_is_refused() {
        assert_eq!(afk_move_to_point(|| false, || false), AfkMoveOutcome::Refused);
        assert!(!AfkMoveOutcome::Refused.reached_the_point());
    }

    /// Auditoria de 05/12/2026: no resgate do ponto coberto (só mover, sem
    /// botão), o cursor posto no ponto não é entrada que o jogo leia e nenhum
    /// botão desce: contar como "movido" dizia no Console que o mouse mexeu no
    /// jogo sem nada ter chegado nele. Só o movimento injetado conta ali.
    #[test]
    fn moving_only_needs_a_real_injected_move() {
        assert!(afk_move_counts(AfkMoveOutcome::Injected, true));
        assert!(!afk_move_counts(AfkMoveOutcome::Placed, true), "placed cursor is not a move the game sees");
        assert!(!afk_move_counts(AfkMoveOutcome::Refused, true));
        assert!(afk_move_counts(AfkMoveOutcome::Placed, false), "a click still goes on: the button is real input");
        assert!(afk_move_counts(AfkMoveOutcome::Injected, false));
        assert!(!afk_move_counts(AfkMoveOutcome::Refused, false));
        let src = input_rs();
        assert!(
            src.contains("crate::afk_move_counts(moved, matches!(plan, MousePlan::MoveOnly))"),
            "the executor decides with afk_move_counts"
        );
    }

    #[test]
    fn the_focus_nudge_falls_back_to_a_key_release_when_the_mouse_is_blocked() {
        let mut key = false;
        assert!(afk_focus_nudge(|| true, || { key = true; true }));
        assert!(!key, "the zero-pixel move is tried first");
        assert!(afk_focus_nudge(|| false, || true));
        assert!(!afk_focus_nudge(|| false, || false));
    }

    fn input_rs() -> String {
        std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/platform/windows/input.rs"))
            .expect("input.rs")
    }

    /// O executor: `MoveTo` passa por `afk_move_to_point` (cai para o
    /// cursor posto no ponto), e o tremor (`Nudge`) recusado não para o clique.
    #[test]
    fn the_click_executor_survives_blocked_mouse_moves() {
        let input = input_rs();
        let exec = &input[input.find("fn click_point_with_plan(").expect("executor")..];
        let exec = &exec[..exec.find("\n}\n").expect("end of executor")];
        let move_arm = &exec[exec.find("crate::AfkMouseStep::MoveTo(").expect("MoveTo arm")..];
        let move_arm = &move_arm[..move_arm.find("crate::AfkMouseStep::Nudge(").expect("Nudge arm")];
        assert!(move_arm.contains("crate::afk_move_to_point("), "MoveTo falls back to placing the cursor");
        assert!(move_arm.contains("place_cursor("), "the fallback places the cursor");
        let nudge_arm = &exec[exec.find("crate::AfkMouseStep::Nudge(").expect("Nudge arm")..];
        let nudge_arm = &nudge_arm[..nudge_arm.find("crate::AfkMouseStep::Wait(").expect("Wait arm")];
        assert!(!nudge_arm.contains("return Err("), "a refused jitter never stops the click");
    }

    #[test]
    fn the_focus_back_nudge_has_the_key_fallback() {
        let input = input_rs();
        let nudge = &input[input.find("pub fn nudge_for_focus_back(").expect("nudge")..];
        let nudge = &nudge[..nudge.find("\n}\n").expect("end of nudge")];
        assert!(nudge.contains("crate::afk_focus_nudge("), "the focus nudge falls back to a key release");
    }
}

// Contrato do lote B06 (docs/gpl-rewrite/specs/B06-autorejoin-watcher-afk.md, §12).
#[cfg(test)]
#[path = "__contract__/b06_afk_contract_tests.rs"]
mod b06_afk_contract_tests;
