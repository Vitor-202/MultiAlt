// Entrada sintética para a janela de um cliente Roblox (AFK mode).
//
// Por que `SendInput` e não `PostMessage`/`SendMessage`: o cliente do Roblox lê
// teclado pelo caminho de entrada do sistema, e mensagem postada na fila da
// janela não move o personagem. O preço do `SendInput` é o foco — ele entrega a
// tecla na janela que está em **primeiro plano**, então quem envia precisa
// trazer a janela do Roblox para frente, **confirmar que ela chegou lá** e
// devolver o foco depois (o ciclo mora em `commands/afk.rs`).
//
// Este módulo só **envia**, e por portas estreitas:
// - `tap_afk_key` recebe **nome** de tecla (combinação ou par de setas) e o
//   resolve pelo vocabulário do AFK (`afk_key_check`; `send_key_flags` é
//   privado): não existe chamador com virtual key cru;
// - `click_afk_point` recebe janela + **porcentagem** e clica com o botão
//   esquerdo dentro da área interna dela (`send_mouse` é privado): não existe
//   chamador com coordenada de tela crua. O cursor volta para onde estava;
// - as Gravações (docs/features/recordings.md) usam as mesmas duas formas:
//   `press_recording_key` recebe **nome** de tecla da lista fechada das
//   gravações (`RECORDING_KEYS`) e `click_recording_point` é o clique do AFK,
//   com o clique de foco opcional;
// - a automação Python usa `press_python_key`: a lista das gravações mais o
//   `Escape` (`PYTHON_ONLY_KEYS`), que as gravações e o AFK continuam recusando.
// Ler teclado ou botão do usuário é proibido aqui; a posição do cursor é lida só
// para devolvê-lo, para o Marcar e para a parada de emergência por chacoalhar
// (`commands/shake_stop.rs`), que também sabe, por `app_cursor_move`, quando
// quem move o cursor é o próprio app. A trava é o `afk_input_safety_tests` (em
// `commands/afk.rs`), que varre este arquivo e só aqui aceita injeção de mouse.

use windows_sys::Win32::Graphics::Gdi::ClientToScreen;
// O envio em si e a tradução de tecla.
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{MapVirtualKeyW, SendInput, INPUT, INPUT_0};
// Evento de teclado.
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, MAPVK_VK_TO_VSC};
// Evento de mouse (a porta do clique).
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{INPUT_MOUSE, MOUSEINPUT, MOUSEEVENTF_MOVE, MOUSEEVENTF_ABSOLUTE};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEEVENTF_VIRTUALDESK};
// Botão direito: só o auto clicker (commands/auto_clicker.rs) o pede.
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetClientRect, GetCursorPos, GetSystemMetrics, IsWindow, SetCursorPos, SM_CXVIRTUALSCREEN,
    SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN,
};

/// Quantas vezes o "solta a tecla" é tentado. Tecla que fica logicamente
/// pressionada no cliente faz o personagem **andar** — exatamente o que o AFK
/// mode existe para evitar.
const KEY_UP_ATTEMPTS: u32 = 3;
/// Respiro entre duas tentativas de soltar a tecla.
const KEY_UP_RETRY_MS: u64 = 15;

/// Um toque do AFK mode pronto para o `SendInput`: os modificadores
/// `(virtual key, scan code)`, na ordem em que descem, e a tecla.
#[derive(Debug, Clone, PartialEq, Eq)]
struct ScannedTap {
    modifiers: Vec<(u16, u16)>,
    vk: u16,
    scan: u16,
    extended: bool,
}

/// Os toques de uma tecla gravada do AFK mode — um para tecla ou combinação,
/// dois para um par de setas (`AFK_KEY_PAIRS`) —, ou `None` para qualquer nome
/// que `afk_key_check` recuse.
///
/// O vocabulário fica no raiz do crate (`commands/afk.rs`) porque a tela também
/// o consulta; aqui só se acrescenta o scan code, que depende do layout de
/// teclado ativo. `MapVirtualKeyW` **traduz** um código de tecla pelo layout:
/// não lê tecla pressionada nem estado de teclado.
fn afk_taps_with_scan(key: &str) -> Option<Vec<ScannedTap>> {
    let taps = crate::afk_key_taps(key)?;
    Some(
        taps.into_iter()
            .map(|tap| ScannedTap {
                modifiers: tap.modifiers.iter().map(|vk| (*vk, scan_code_for(*vk))).collect(),
                vk: tap.vk,
                scan: scan_code_for(tap.vk),
                extended: tap.extended,
            })
            .collect(),
    )
}

/// Solta uma tecla, tentando até `KEY_UP_ATTEMPTS` vezes: tecla (ou
/// modificador) que fica logicamente pressionada no cliente faz o personagem
/// andar, ou transforma toda tecla seguinte num atalho.
fn release_key(vk: u16, scan: u16, extended: bool) -> bool {
    for attempt in 0..KEY_UP_ATTEMPTS {
        if send_key_flags(vk, scan, true, extended) {
            return true;
        }
        if attempt + 1 < KEY_UP_ATTEMPTS {
            std::thread::sleep(std::time::Duration::from_millis(KEY_UP_RETRY_MS));
        }
    }
    false
}

/// Scan code de um virtual key pelo layout de teclado ativo (só tradução).
fn scan_code_for(vk: u16) -> u16 {
    // SAFETY: `MapVirtualKeyW` só traduz números; não lê estado nenhum.
    let mapped = unsafe { MapVirtualKeyW(u32::from(vk), MAPVK_VK_TO_VSC) };
    mapped as u16
}

/// Manda um único evento pronto; `true` quando o Windows o aceitou.
fn send_single_input(event: &INPUT) -> bool {
    const EVENT_SIZE: i32 = std::mem::size_of::<INPUT>() as i32;
    // SAFETY: um evento só, válido durante a chamada.
    let accepted = unsafe { SendInput(1, event, EVENT_SIZE) };
    accepted == 1
}

/// A janela ainda existe? O cliente pode ter fechado entre um ciclo e o
/// seguinte, e aí não há para onde mandar tecla.
pub fn window_exists(window: HWND) -> bool {
    // ponteiro nulo nem chega ao Windows
    !window.is_null() && unsafe { IsWindow(window) } != 0
}

/// Um evento de tecla para a janela em primeiro plano: `up = false` pressiona,
/// `up = true` solta; `extended` marca tecla estendida (as setas). Devolve
/// `false` quando o Windows recusou o envio.
///
/// Privado: quem chama passa **nome** de tecla por `tap_afk_key`,
/// `press_recording_key` ou `press_python_key`, nunca um virtual key cru.
fn send_key_flags(vk: u16, scan: u16, up: bool, extended: bool) -> bool {
    let mut flags = if up { KEYEVENTF_KEYUP } else { 0 };
    if extended {
        flags |= KEYEVENTF_EXTENDEDKEY;
    }
    let input = INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: scan,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };
    send_single_input(&input)
}

/// Respiro entre os dois toques de um par de setas: o jogo lê a primeira
/// tecla solta antes de a segunda descer.
const AFK_PAIR_GAP_MS: u64 = 40;

/// Um toque na tecla `key` (gravada no campo do AFK mode) na janela que está em
/// primeiro plano: pressiona, espera `hold_ms` e solta. Numa combinação
/// (`Ctrl+Shift+E`) os modificadores descem antes da tecla e sobem depois dela. Um par de setas (`Right+Left`,
/// `Up+Down`) é a primeira tocada assim e, depois de um respiro, a segunda, do
/// mesmo tamanho — para o personagem terminar onde começou.
///
/// Antes de **cada** toque depois do primeiro, `ok_to_continue` confere que
/// ainda dá para enviar (a janela do alvo continua na frente e ninguém mandou
/// parar): entre os dois toques há um respiro, e no meio dele o usuário pode
/// clicar em outra janela — a segunda tecla cairia fora. Se não der, o par para
/// ali, e nenhuma tecla fica apertada (cada toque solta a sua antes do respiro).
///
/// O "solta" é tentado até três vezes: se ele falhar, a tecla fica logicamente
/// pressionada dentro do cliente e o personagem sai andando. Se o Windows
/// recusa um toque, o par para ali: a segunda tecla sozinha deixaria a câmera
/// (ou o personagem) fora do lugar.
pub fn tap_afk_key(
    key: &str,
    hold_ms: u64,
    mut ok_to_continue: impl FnMut() -> bool,
) -> Result<(), String> {
    let taps =
        afk_taps_with_scan(key).ok_or_else(|| format!("Key not allowed in AFK mode: {}", key))?;

    for (index, tap) in taps.into_iter().enumerate() {
        if index > 0 {
            std::thread::sleep(std::time::Duration::from_millis(AFK_PAIR_GAP_MS));
            // A janela saiu da frente ou pararam durante o respiro: o segundo
            // toque cairia na janela do usuário. Para aqui — o primeiro já
            // reiniciou o relógio de inatividade, e nada ficou apertado.
            if !ok_to_continue() {
                return Ok(());
            }
        }
        // Combinação (Ctrl+Shift+E): os modificadores descem antes, na ordem, e
        // sobem depois, na ordem inversa — **todos** os que desceram sobem,
        // mesmo quando a tecla do meio foi recusada.
        let mut pressed: Vec<(u16, u16)> = Vec::with_capacity(tap.modifiers.len());
        let mut modifiers_down = true;
        for (vk, scan) in &tap.modifiers {
            if !send_key_flags(*vk, *scan, false, false) {
                modifiers_down = false;
                break;
            }
            pressed.push((*vk, *scan));
        }
        let down = modifiers_down && send_key_flags(tap.vk, tap.scan, false, tap.extended);
        if down {
            std::thread::sleep(std::time::Duration::from_millis(hold_ms));
        }
        let up = !down || release_key(tap.vk, tap.scan, tap.extended);
        let mut modifiers_up = true;
        for (vk, scan) in pressed.iter().rev() {
            modifiers_up &= release_key(*vk, *scan, false);
        }

        if !down {
            return Err("Windows refused the synthetic key".into());
        }
        if !up || !modifiers_up {
            return Err("Windows refused to release the key".into());
        }
    }
    Ok(())
}

/// Área interna (cliente) da janela, em coordenadas de tela. `None` para janela
/// nula, fechada ou sem área.
pub fn client_rect_on_screen(hwnd: HWND) -> Option<crate::AfkClientRect> {
    if !window_exists(hwnd) {
        return None;
    }
    let mut rect = RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    if unsafe { GetClientRect(hwnd, &mut rect) } == 0 {
        return None;
    }
    let mut origin = POINT { x: 0, y: 0 };
    if unsafe { ClientToScreen(hwnd, &mut origin) } == 0 {
        return None;
    }
    let (width, height) = (rect.right - rect.left, rect.bottom - rect.top);
    if width <= 0 || height <= 0 {
        return None;
    }
    Some(crate::AfkClientRect {
        left: origin.x,
        top: origin.y,
        width,
        height,
    })
}

/// Posição do cursor. **Só a posição**: nunca botão, nunca tecla.
pub fn cursor_position() -> Option<(i32, i32)> {
    let mut point = POINT { x: 0, y: 0 };
    if unsafe { GetCursorPos(&mut point) } == 0 {
        None
    } else {
        Some((point.x, point.y))
    }
}

/// Um evento de mouse cru: movimento (`dx`, `dy`) e/ou botão, conforme `flags`.
/// Privado: as portas são `click_afk_point`, que decide tudo a partir da
/// janela, da porcentagem e da receita do clique, e `nudge_for_focus_back`.
fn send_mouse(dx: i32, dy: i32, flags: u32) -> bool {
    let input = INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx,
                dy,
                mouseData: 0,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };
    send_single_input(&input)
}

/// Um movimento de mouse de **zero** pixel, para o AFK mode poder trazer a janela
/// da conta e, no fim do ciclo, devolver o foco (issue #23).
///
/// O Windows só aceita o `SetForegroundWindow` de quem gerou a última entrada.
/// No ciclo normal essa entrada é a tecla ou o clique do AFK; se o usuário
/// mexe em outra janela depois dela (o outro monitor), a volta do foco é
/// recusada e o Roblox fica na frente. Este evento não move o cursor, não
/// aperta nada e não lê nada: só faz deste processo, de novo, o da última
/// entrada. Medido em 10/10/2026: recusado sem ele, aceito com ele (4 de 4).
pub fn nudge_for_focus_back() -> bool {
    // Movimento do app: a parada de emergência (commands/shake_stop.rs) não o
    // conta como chacoalhar do usuário.
    let _app_move = crate::app_cursor_move();
    crate::afk_focus_nudge(|| send_mouse(0, 0, MOUSEEVENTF_MOVE), release_unused_key)
}

/// Solta a F24 (nenhum teclado a tem): entrada que não aperta nada, para o
/// caso de o Windows recusar o movimento de zero pixel (`afk_focus_nudge`).
fn release_unused_key() -> bool {
    const VK_F24: u16 = 0x87;
    send_key_flags(VK_F24, 0, true, false)
}

/// Põe o cursor no ponto de tela (`SetCursorPos`) e confere que ele ficou lá.
/// Não é entrada injetada: é o caminho quando o Windows recusa o movimento.
fn place_cursor(x: i32, y: i32) -> bool {
    // SAFETY: só coordenadas.
    if unsafe { SetCursorPos(x, y) } == 0 {
        return false;
    }
    cursor_position() == Some((x, y))
}

/// A área de trabalho virtual (todos os monitores), em pixels de tela.
fn virtual_desktop() -> Option<crate::AfkClientRect> {
    let desktop = unsafe {
        crate::AfkClientRect {
            left: GetSystemMetrics(SM_XVIRTUALSCREEN),
            top: GetSystemMetrics(SM_YVIRTUALSCREEN),
            width: GetSystemMetrics(SM_CXVIRTUALSCREEN),
            height: GetSystemMetrics(SM_CYVIRTUALSCREEN),
        }
    };
    (desktop.width > 0 && desktop.height > 0).then_some(desktop)
}

/// Um clique esquerdo no ponto relativo `point` da área interna da janela
/// `hwnd`, que o chamador **já confirmou** estar em primeiro plano.
///
/// Executa a receita de `afk_click_plan`: o movimento sai pelo `SendInput` (o
/// Roblox lê o mouse por entrada crua e não enxerga só o cursor posto no
/// lugar), com tremor e dois cliques — o primeiro pode só focar o jogo. No fim o
/// cursor do usuário volta para onde estava, inclusive quando o clique falha.
///
/// O "solta" é tentado até três vezes: botão que fica pressionado vira arrastar
/// dentro do jogo.
/// Por que um clique não saiu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClickFailure {
    /// Outra janela estava por cima do ponto: o botão **não** desceu ali.
    /// `by` é a janela de topo que cobre o ponto (para o aviso dizer qual) e
    /// `pressed`, se um clique anterior da mesma receita já tinha descido no
    /// jogo (a janela apareceu entre os dois cliques).
    Covered { by: isize, pressed: bool },
    /// O Windows recusou o movimento ou o botão, ou a janela não tem área.
    Refused(String),
}

impl std::fmt::Display for ClickFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ClickFailure::Covered { .. } => f.write_str("Another window covers the click point, so nothing was clicked"),
            ClickFailure::Refused(message) => f.write_str(message),
        }
    }
}

pub fn click_afk_point(hwnd: HWND, point: crate::AfkPoint, hold_ms: u64) -> Result<(), ClickFailure> {
    click_point_with_plan(hwnd, point, hold_ms, MousePlan::Click { focus_click: true })
}

/// Move o mouse até o ponto `point` da área interna de `hwnd` e treme ali, como
/// a receita do clique, mas **sem botão** (`crate::afk_move_plan`). O Roblox lê
/// o movimento pela entrada crua e conta como atividade. É o resgate do ponto
/// coberto do AFK; o cursor do usuário volta para onde estava.
pub fn move_afk_pointer(hwnd: HWND, point: crate::AfkPoint) -> Result<(), ClickFailure> {
    click_point_with_plan(hwnd, point, 0, MousePlan::MoveOnly)
}

/// Qual receita o executor roda: o clique (com ou sem o clique de foco) ou só
/// o movimento, sem botão.
#[derive(Clone, Copy)]
enum MousePlan {
    Click { focus_click: bool },
    MoveOnly,
    /// O clique rápido do auto clicker (`crate::auto_click_plan`): sem receita
    /// de foco, botão esquerdo ou direito, e o cursor **fica** no ponto — é
    /// assim que o auto clicker percebe a pessoa mexendo o mouse.
    Auto { right: bool, double: bool, hold_ms: u64, move_first: bool },
}

/// Um clique do auto clicker (onda 10, docs/features/auto-clicker.md) no
/// ponto relativo `point` da área interna de `hwnd`, que o chamador **já
/// confirmou** estar em primeiro plano. Botão esquerdo ou direito, simples ou
/// duplo; `move_first` leva o cursor até o ponto (o primeiro clique e o
/// primeiro de cada ponto novo) — os outros só apertam. O cursor **não** volta:
/// fica no ponto, e devolve onde ficou, para o auto clicker parar quando a
/// pessoa mexer o mouse. O "solta" é tentado até três vezes (botão preso vira
/// arrastar) e o ponto coberto por outra janela não recebe nada.
pub fn auto_click_point(
    hwnd: HWND,
    point: crate::AfkPoint,
    right: bool,
    double: bool,
    hold_ms: u64,
    move_first: bool,
) -> Result<(i32, i32), ClickFailure> {
    click_point_with_plan(hwnd, point, hold_ms, MousePlan::Auto { right, double, hold_ms, move_first })?;
    cursor_position().ok_or_else(|| ClickFailure::Refused("Could not read the cursor".into()))
}

/// O ponto `point` da área interna de `hwnd` está livre — a janela de topo
/// embaixo dele é a do alvo? Só pergunta ao Windows (`root_window_at`): não
/// move o cursor nem envia nada. É o filtro dos pontos alternativos do AFK
/// (`afk_rescue_covered_click`); o executor confere de novo antes de cada clique.
pub fn afk_point_is_free(hwnd: HWND, point: crate::AfkPoint) -> bool {
    if hwnd.is_null() {
        return false;
    }
    let Some(rect) = client_rect_on_screen(hwnd) else {
        return false;
    };
    let Some((x, y)) = crate::afk_point_to_pixel(rect, point) else {
        return false;
    };
    let target_root = unsafe { GetAncestor(hwnd, GA_ROOT) };
    crate::afk_press_lands_on_target(root_window_at(x, y) as isize, target_root as isize)
}

fn click_point_with_plan(
    hwnd: HWND,
    point: crate::AfkPoint,
    hold_ms: u64,
    plan: MousePlan,
) -> Result<(), ClickFailure> {
    let refused = |message: &str| ClickFailure::Refused(message.to_string());
    // Daqui até o fim da função (inclusive a volta do cursor) o movimento é do
    // app: a parada de emergência por chacoalhar (commands/shake_stop.rs)
    // descarta o que ler neste meio-tempo.
    let _app_move = crate::app_cursor_move();
    let rect = client_rect_on_screen(hwnd).ok_or_else(|| refused("The window has no game area"))?;
    let steps = match plan {
        MousePlan::Click { focus_click } => crate::afk_click_plan_with(rect, point, hold_ms, focus_click),
        MousePlan::MoveOnly => crate::afk_move_plan(rect, point),
        MousePlan::Auto { double, hold_ms, move_first, .. } => {
            crate::auto_click_plan(rect, point, double, hold_ms, move_first)
        }
    }
    .ok_or_else(|| refused("The window has no game area"))?;
    let desktop = virtual_desktop().ok_or_else(|| refused("Could not read the screen size"))?;
    // Outra janela por cima do ponto? Então o clique cairia nela (outro
    // programa, um overlay): nada desce. Conferido antes de **cada** vez que o
    // botão desce — entre os dois cliques da receita passa quase 1 s, e uma
    // janela pode aparecer nesse meio-tempo. Não antes de mover o cursor: a
    // janela que acabou de sair de minimizada ainda está assentando (os 500 ms
    // da receita), e mover o cursor não clica em nada (ele volta no fim).
    let target_root = if hwnd.is_null() { hwnd } else { unsafe { GetAncestor(hwnd, GA_ROOT) } };
    // A janela que cobre o ponto, ou `None` quando o botão cai no alvo.
    let covered_by = |(x, y): (i32, i32)| {
        let at = root_window_at(x, y) as isize;
        (!crate::afk_press_lands_on_target(at, target_root as isize)).then_some(at)
    };
    let first_point = crate::afk_point_to_pixel(rect, point).ok_or_else(|| refused("The window has no game area"))?;
    // O auto clicker deixa o cursor no ponto (ver `MousePlan::Auto`).
    let back = if matches!(plan, MousePlan::Auto { .. }) { None } else { cursor_position() };
    let (down_flag, up_flag) = match plan {
        MousePlan::Auto { right: true, .. } => (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP),
        _ => (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP),
    };

    let result = (|| {
        // Onde o botão vai descer: a última posição absoluta da receita (o
        // `Press` sempre vem logo depois de reafirmar o ponto exato).
        let mut at = first_point;
        // Algum botão já desceu no jogo nesta receita?
        let mut pressed = false;
        for step in steps {
            match step {
                crate::AfkMouseStep::MoveTo(x, y) => {
                    at = (x, y);
                    let (nx, ny) = crate::afk_absolute_input(x, y, desktop);
                    // Movimento injetado recusado (driver de proteção de jogos, por
                    // exemplo): o cursor é posto no ponto (`afk_move_to_point`).
                    let moved = crate::afk_move_to_point(
                        || send_mouse(nx, ny, MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK),
                        || place_cursor(x, y),
                    );
                    // Só mover (sem botão): o cursor posto no ponto não chega ao
                    // jogo, então não conta (`afk_move_counts`).
                    if !crate::afk_move_counts(moved, matches!(plan, MousePlan::MoveOnly)) {
                        return Err(refused("Windows refused to move the mouse"));
                    }
                }
                crate::AfkMouseStep::Nudge(dx, dy) => {
                    // O tremor só ajuda o jogo a notar o mouse: recusado, o
                    // clique segue (o `MoveTo` seguinte reafirma o ponto).
                    let _ = send_mouse(dx, dy, MOUSEEVENTF_MOVE);
                }
                crate::AfkMouseStep::Wait(ms) => {
                    std::thread::sleep(std::time::Duration::from_millis(ms));
                }
                crate::AfkMouseStep::Press => {
                    if let Some(by) = covered_by(at) {
                        return Err(ClickFailure::Covered { by, pressed });
                    }
                    if !send_mouse(0, 0, down_flag) {
                        return Err(refused("Windows refused the synthetic click"));
                    }
                    pressed = true;
                }
                crate::AfkMouseStep::Release => {
                    let mut released = false;
                    for attempt in 0..KEY_UP_ATTEMPTS {
                        if send_mouse(0, 0, up_flag) {
                            released = true;
                            break;
                        }
                        if attempt + 1 < KEY_UP_ATTEMPTS {
                            std::thread::sleep(std::time::Duration::from_millis(KEY_UP_RETRY_MS));
                        }
                    }
                    if !released {
                        return Err(refused("Windows refused to release the click"));
                    }
                }
            }
        }
        Ok(())
    })();

    // Devolver o cursor só reposiciona o ponteiro: não gera movimento que o
    // jogo leia, então não mexe em nada dentro dele.
    if let Some((bx, by)) = back {
        unsafe { SetCursorPos(bx, by) };
    }
    result
}

// ── Portas de entrada da edição PRO (teclas, câmera, roda, cursor) ─────────────
//
// Teclas por nome de uma lista fechada, câmera (botão direito apertado + movimento
// relativo do mouse dentro da janela) e roda. Quem chama garante que a janela está
// em primeiro plano (o `SendInput` vai para ela) e solta tudo ao parar. Nada aqui
// lê teclado ou botão do usuário.


#[cfg(test)]
mod win_input_tests {
    use super::*;

    // Nada aqui envia entrada: `send_key_flags`/`tap_afk_key` e `send_mouse`/
    // `click_afk_point` só são chamados com janela nula, que é recusada antes de
    // qualquer envio. `afk_taps_with_scan` só traduz um código de tecla pelo layout
    // ativo.

    #[test]
    fn a_listed_key_gets_a_virtual_key_and_a_scan_code() {
        let taps = afk_taps_with_scan("Space").expect("Space está no vocabulário");
        assert_eq!(taps.len(), 1);
        assert_eq!(taps[0].vk, 0x20);
        assert_ne!(taps[0].scan, 0, "o layout tem de dar um scan code para o espaço");
        assert!(!taps[0].extended);
        assert!(taps[0].modifiers.is_empty());

        let taps_w = afk_taps_with_scan("w").expect("o nome não é sensível a caixa");
        assert_eq!(taps_w[0].vk, 0x57);
    }

    /// Combinação: Ctrl e Shift (esquerdos) com scan code, na ordem em que descem.
    #[test]
    fn a_combination_gets_scan_codes_for_its_modifiers() {
        let taps = afk_taps_with_scan("Ctrl+Shift+E").expect("combinação válida");
        assert_eq!(taps.len(), 1);
        let vks: Vec<u16> = taps[0].modifiers.iter().map(|(vk, _)| *vk).collect();
        assert_eq!(vks, vec![0xA2, 0xA0]);
        assert!(taps[0].modifiers.iter().all(|(_, scan)| *scan != 0));
        assert_eq!(taps[0].vk, 0x45);
    }

    /// O par manda as duas setas, nessa ordem, como teclas estendidas (sem a
    /// marca, o Windows as trata como as do teclado numérico).
    #[test]
    fn an_arrow_pair_is_two_extended_taps_in_order() {
        let taps = afk_taps_with_scan("Right+Left").expect("o par vale");
        let codes: Vec<(u16, bool)> = taps.iter().map(|tap| (tap.vk, tap.extended)).collect();
        assert_eq!(codes, vec![(0x27, true), (0x25, true)]);
        assert!(taps.iter().all(|tap| tap.scan != 0));

        let up_down = afk_taps_with_scan("up+down").expect("sem caixa");
        let codes: Vec<u16> = up_down.iter().map(|tap| tap.vk).collect();
        assert_eq!(codes, vec![0x26, 0x28]);
    }

    #[test]
    fn a_key_the_afk_mode_refuses_has_no_codes() {
        for outside in ["Escape", "Alt+F4", "Alt+Tab", "Alt", "LWin", "", "Left+Right", "Semicolon"] {
            assert!(
                afk_taps_with_scan(outside).is_none(),
                "tecla recusada foi traduzida: {outside:?}"
            );
        }
    }

    #[test]
    fn a_null_window_never_counts_as_existing() {
        assert!(!window_exists(std::ptr::null_mut()));
    }

    #[test]
    fn a_null_window_has_no_game_area() {
        assert_eq!(client_rect_on_screen(std::ptr::null_mut()), None);
    }

    #[test]
    fn a_null_window_is_never_clicked() {
        // Recusado antes de mover o cursor: nada é enviado.
        assert!(click_afk_point(std::ptr::null_mut(), crate::AFK_DEFAULT_POINT, 1).is_err());
    }
}
