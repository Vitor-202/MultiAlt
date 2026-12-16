use windows_sys::Win32::Graphics::Gdi::{
    MonitorFromPoint, MonitorFromWindow, MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTOPRIMARY,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AdjustWindowRectEx, GetWindow, GetWindowLongW, GetWindowPlacement, IsZoomed, SetWindowLongW,
    SetWindowPlacement, SetWindowPos, WINDOWPLACEMENT,
    GWL_EXSTYLE, GWL_STYLE, GW_HWNDPREV, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOOWNERZORDER, SWP_NOSENDCHANGING, SWP_NOSIZE, SWP_NOZORDER, SW_SHOWMINNOACTIVE,
    SW_SHOWNOACTIVATE, WS_CAPTION, WS_EX_TOPMOST, WS_OVERLAPPEDWINDOW, WS_POPUP, WS_THICKFRAME,
};

/// O que o `EnumWindows` leva para achar a janela principal de um PID.
struct MainWindowSearch {
    pid: u32,
    found: HWND,
}

unsafe extern "system" fn main_window_probe(hwnd: HWND, lparam: isize) -> i32 {
    let search = &mut *(lparam as *mut MainWindowSearch);
    if window_pid(hwnd) == Some(search.pid) && IsWindowVisible(hwnd) != 0 {
        search.found = hwnd;
        // Achou: a enumeração para aqui.
        return 0;
    }
    1
}

/// A primeira janela de topo visível do PID, na ordem do `EnumWindows` (de
/// cima para baixo na pilha). `None` quando o processo não tem nenhuma.
pub fn find_main_window(pid: u32) -> Option<HWND> {
    if pid == 0 {
        return None;
    }
    let mut search = MainWindowSearch { pid, found: std::ptr::null_mut() };
    // SAFETY: `search` vive até o fim da enumeração, que é síncrona.
    unsafe {
        EnumWindows(Some(main_window_probe), &mut search as *mut MainWindowSearch as isize);
    }
    (!search.found.is_null()).then_some(search.found)
}

struct WindowTitlesData {
    target_pid: u32,
    titles: Vec<String>,
}

unsafe extern "system" fn window_titles_callback(hwnd: HWND, lparam: isize) -> i32 {
    let data = &mut *(lparam as *mut WindowTitlesData);
    if window_pid(hwnd) == Some(data.target_pid) && IsWindowVisible(hwnd) != 0 {
        data.titles.push(get_window_title(hwnd));
    }
    1
}

/// Os títulos das janelas visíveis do processo (a caixa de erro do Roblox é
/// outra janela, ao lado da principal).
pub fn window_titles_of(target_pid: u32) -> Vec<String> {
    let mut data = WindowTitlesData {
        target_pid,
        titles: Vec::new(),
    };
    unsafe {
        EnumWindows(Some(window_titles_callback), &mut data as *mut _ as isize);
    }
    data.titles
}

/// `(x, y, largura, altura)` da janela (`GetWindowRect`); `None` para janela
/// nula ou que já fechou.
pub fn get_window_position(hwnd: HWND) -> Option<(i32, i32, i32, i32)> {
    if hwnd.is_null() {
        return None;
    }
    let mut rect = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    if unsafe { GetWindowRect(hwnd, &mut rect) } == 0 {
        return None;
    }
    Some((rect.left, rect.top, rect.right - rect.left, rect.bottom - rect.top))
}

#[cfg(test)]
#[allow(dead_code)]
pub fn set_window_position(hwnd: HWND, x: i32, y: i32, width: i32, height: i32) -> bool {
    unsafe { MoveWindow(hwnd, x, y, width, height, 1) != 0 }
}

/// Minimiza a janela; devolve o que o Windows respondeu. Janela nula: `false`.
pub fn minimize_window(hwnd: HWND) -> bool {
    !hwnd.is_null() && unsafe { ShowWindow(hwnd, SW_MINIMIZE) } != 0
}

/// A janela está minimizada? O AFK mode pergunta antes de trazer a janela para
/// frente, para devolvê-la ao estado em que o usuário a deixou.
pub fn window_is_minimized(hwnd: HWND) -> bool {
    if hwnd.is_null() {
        return false;
    }
    unsafe { IsIconic(hwnd) != 0 }
}

/// A janela de topo sob um ponto da tela — a janela do programa, não um
/// controle filho dela. É o Marcar do AFK mode que pergunta.
pub fn root_window_at(x: i32, y: i32) -> HWND {
    let hwnd = unsafe { WindowFromPoint(POINT { x, y }) };
    if hwnd.is_null() {
        return hwnd;
    }
    unsafe { GetAncestor(hwnd, GA_ROOT) }
}

/// O PID dono da janela, ou `None` para janela nula.
pub fn window_pid(hwnd: HWND) -> Option<u32> {
    if hwnd.is_null() {
        return None;
    }
    let mut pid: u32 = 0;
    unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
    (pid != 0).then_some(pid)
}

/// Para que a janela vem para frente — é isso que decide se o estado dela
/// (minimizada, normal, maximizada) pode mudar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FocusPurpose {
    /// Trazer uma janela para frente para ela receber algo: o cliente da conta
    /// no AFK mode, o "focar a janela" da conta. Minimizada é restaurada (não dá
    /// para receber tecla minimizada); normal ou maximizada fica como está.
    Bring,
    /// Devolver o primeiro plano à janela que estava lá antes — a janela em que
    /// o usuário estava trabalhando. Nunca mexe no estado dela.
    GiveBack,
}

/// O `ShowWindow` que vai antes do `SetForegroundWindow`, se algum.
///
/// `SW_RESTORE` só em janela **minimizada**: numa maximizada ele a devolve ao
/// tamanho normal. Aplicado sempre, o AFK mode tirava do maximizado o cliente
/// alvo e — ao devolver o foco — a janela em que o usuário estava trabalhando,
/// a cada ciclo, até quando o foco tinha sido negado e nada foi enviado.
fn show_command_before_focus(purpose: FocusPurpose, minimized: bool) -> Option<i32> {
    match purpose {
        FocusPurpose::Bring if minimized => Some(SW_RESTORE),
        FocusPurpose::Bring | FocusPurpose::GiveBack => None,
    }
}

fn bring_to_foreground(hwnd: HWND, purpose: FocusPurpose) -> bool {
    if let Some(command) = show_command_before_focus(purpose, window_is_minimized(hwnd)) {
        unsafe {
            let _ = ShowWindow(hwnd, command);
        }
    }
    unsafe { SetForegroundWindow(hwnd) != 0 }
}

/// Traz a janela para o primeiro plano. Minimizada volta ao tamanho de antes;
/// normal ou maximizada vem como está.
pub fn focus_window(hwnd: HWND) -> bool {
    bring_to_foreground(hwnd, FocusPurpose::Bring)
}

/// Devolve o primeiro plano à janela que estava lá, **sem mexer no estado
/// dela**: nem restaurar, nem desmaximizar.
pub fn give_focus_back(hwnd: HWND) -> bool {
    bring_to_foreground(hwnd, FocusPurpose::GiveBack)
}

/// Como terminou a devolução do foco no fim de um ciclo do AFK mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GiveBack {
    /// A janela do usuário está na frente de novo.
    Restored,
    /// O usuário escolheu outra janela durante o ciclo: ela fica na frente.
    UserMovedOn,
    /// A janela de antes não existe mais.
    Gone,
    /// O Windows recusou todas as tentativas.
    Denied,
}

/// O que a devolução do foco usa do Windows — trocável nos testes.
trait ForegroundApi {
    fn foreground(&self) -> isize;
    fn exists(&self, hwnd: isize) -> bool;
    fn set_foreground(&self, hwnd: isize) -> bool;
    /// `SetForegroundWindow` depois de um movimento de mouse de zero pixel
    /// (`nudge_for_focus_back`): o Windows só aceita o pedido de quem gerou a
    /// última entrada, e o usuário pode ter mexido em outra janela depois da
    /// tecla do ciclo. Não lê entrada nenhuma.
    fn set_foreground_after_nudge(&self, hwnd: isize) -> bool;
    /// `focus_window`: traz a janela da conta (desminimiza, se preciso).
    fn bring(&self, hwnd: isize) -> bool;
    /// `focus_window` depois do movimento de zero pixel.
    fn bring_after_nudge(&self, hwnd: isize) -> bool;
    fn settle(&self);
}

/// Tentativas ao todo: a simples e, se recusada, as depois do movimento de zero pixel.
const GIVE_BACK_ATTEMPTS: usize = 3;
const GIVE_BACK_SETTLE_MS: u64 = 60;

/// Devolve o primeiro plano a `target` depois de o ciclo ter trazido as
/// janelas `cycle_windows` para frente (issue #23).
///
/// O `SetForegroundWindow` é recusado sem aviso quando outra janela recebeu a
/// última entrada do usuário — quem trabalha no outro monitor durante o ciclo.
/// Por isso o resultado é conferido na tela e a volta tenta de novo; e se o que
/// está na frente não é nenhuma janela do ciclo, foi o usuário que escolheu
/// outra janela, e ela fica.
fn give_focus_back_with(api: &impl ForegroundApi, target: isize, cycle_windows: &[isize]) -> GiveBack {
    if !api.exists(target) {
        return GiveBack::Gone;
    }
    for attempt in 0..GIVE_BACK_ATTEMPTS {
        let front = api.foreground();
        if front == target {
            return GiveBack::Restored;
        }
        if front != 0 && !cycle_windows.contains(&front) {
            return GiveBack::UserMovedOn;
        }
        if attempt == 0 {
            api.set_foreground(target);
        } else {
            api.set_foreground_after_nudge(target);
        }
        api.settle();
    }
    let front = api.foreground();
    if front == target {
        GiveBack::Restored
    } else if front != 0 && !cycle_windows.contains(&front) {
        GiveBack::UserMovedOn
    } else {
        GiveBack::Denied
    }
}

/// Traz a janela da conta para frente no começo do envio do AFK mode e diz se
/// ela ficou na frente.
///
/// Mesma regra da volta: o Windows recusa quem não gerou a última entrada — o
/// usuário trabalhando em outra janela. Recusado, manda o movimento de zero
/// pixel e tenta mais uma vez. Medido no teste do dono (10/10/2026): sem isso,
/// com o foco devolvido de verdade no fim do ciclo, todo ciclo seguinte pulava
/// todas as contas.
fn bring_forward_with(api: &impl ForegroundApi, target: isize) -> bool {
    if api.foreground() == target {
        return true;
    }
    api.bring(target);
    api.settle();
    if api.foreground() == target {
        return true;
    }
    api.bring_after_nudge(target);
    api.settle();
    api.foreground() == target
}

struct RealDesktop;

impl ForegroundApi for RealDesktop {
    fn foreground(&self) -> isize {
        unsafe { GetForegroundWindow() as isize }
    }
    fn exists(&self, hwnd: isize) -> bool {
        hwnd != 0 && window_exists(hwnd as HWND)
    }
    fn set_foreground(&self, hwnd: isize) -> bool {
        give_focus_back(hwnd as HWND)
    }
    fn set_foreground_after_nudge(&self, hwnd: isize) -> bool {
        nudge_for_focus_back();
        give_focus_back(hwnd as HWND)
    }
    fn bring(&self, hwnd: isize) -> bool {
        focus_window(hwnd as HWND)
    }
    fn bring_after_nudge(&self, hwnd: isize) -> bool {
        nudge_for_focus_back();
        focus_window(hwnd as HWND)
    }
    fn settle(&self) {
        std::thread::sleep(Duration::from_millis(GIVE_BACK_SETTLE_MS));
    }
}

/// Começo do envio do AFK mode para uma conta: traz a janela dela e diz se
/// ficou na frente, tentando de novo se o Windows recusar.
pub fn bring_forward_for_cycle(hwnd: HWND) -> bool {
    bring_forward_with(&RealDesktop, hwnd as isize)
}

/// Fim do ciclo do AFK mode: devolve o foco à janela em que o usuário estava,
/// conferindo na tela e tentando de novo se o Windows recusar.
pub fn give_focus_back_after_cycle(target: HWND, cycle_windows: &[HWND]) -> GiveBack {
    let cycle: Vec<isize> = cycle_windows.iter().map(|h| *h as isize).collect();
    give_focus_back_with(&RealDesktop, target as isize, &cycle)
}

// ── devolver a janela da conta ao lugar (ideia 44) ──────────────────────────
//
// Trazer a janela para frente a tira de onde ela estava: a minimizada fica na
// tela, e a que estava aberta atrás de outras janelas fica por cima delas. O
// ciclo do AFK mode anota antes onde cada uma estava e, no fim, depois de
// devolver o foco, põe cada uma de volta **sem ativar janela nenhuma**.

/// O `ShowWindow` que devolve à barra de tarefas a janela que o ciclo
/// desminimizou. `SW_MINIMIZE` não serve: com a janela do Roblox em primeiro
/// plano, ele faz o Windows **ativar a próxima janela** da pilha — às vezes
/// outro Roblox —, e as janelas piscavam umas por cima das outras.
/// `SW_SHOWMINNOACTIVE` minimiza sem ativar ninguém, e a janela lembra se
/// estava maximizada.
const QUIET_MINIMIZE: i32 = SW_SHOWMINNOACTIVE;

/// Os flags do `SetWindowPos` que devolve a janela à profundidade de antes:
/// só a ordem muda — nem ativa, nem move, nem redimensiona.
const PUT_BACK_SWP_FLAGS: u32 = SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE;

/// Teto da caminhada pela pilha de janelas em `window_above` (nunca chega
/// perto disso; é só para não depender de a pilha não mudar no meio).
const WINDOW_ABOVE_MAX_STEPS: usize = 1_024;

/// Uma janela da pilha acima de outra, como `window_above` a enxerga.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ZNeighbor {
    hwnd: isize,
    visible: bool,
    minimized: bool,
    topmost: bool,
}

/// A janela de referência para devolver uma janela à profundidade de antes: a
/// primeira acima dela que **aparece na tela** (visível e não minimizada).
/// Janela "sempre no topo" não serve — pôr outra janela embaixo dela a faria
/// sempre no topo também (a mesma armadilha que o Nudge Nest anota) —, e aí a
/// resposta é `0`: a janela já estava no topo das janelas comuns.
fn pick_window_above(chain: impl IntoIterator<Item = ZNeighbor>) -> isize {
    for neighbor in chain {
        if !neighbor.visible || neighbor.minimized {
            continue;
        }
        return if neighbor.topmost { 0 } else { neighbor.hwnd };
    }
    0
}

/// A janela logo acima de `hwnd` (ver `pick_window_above`), ou nula quando ela
/// está no topo. Só lê a ordem das janelas.
pub fn window_above(hwnd: HWND) -> HWND {
    if hwnd.is_null() {
        return std::ptr::null_mut();
    }
    let chain = std::iter::successors(Some(hwnd), |current| {
        let previous = unsafe { GetWindow(*current, GW_HWNDPREV) };
        (!previous.is_null()).then_some(previous)
    })
    .skip(1)
    .take(WINDOW_ABOVE_MAX_STEPS)
    .map(|candidate| ZNeighbor {
        hwnd: candidate as isize,
        visible: unsafe { IsWindowVisible(candidate) } != 0,
        minimized: window_is_minimized(candidate),
        topmost: (unsafe { GetWindowLongW(candidate, GWL_EXSTYLE) } as u32 & WS_EX_TOPMOST) != 0,
    });
    pick_window_above(chain) as HWND
}

/// Devolve à barra de tarefas, sem ativar janela nenhuma, a janela que o ciclo
/// desminimizou. Diz se ela ficou minimizada.
pub fn minimize_window_quietly(hwnd: HWND) -> bool {
    if !window_exists(hwnd) {
        return false;
    }
    unsafe {
        // O retorno do `ShowWindow` é "estava visível", não "deu certo".
        let _ = ShowWindow(hwnd, QUIET_MINIMIZE);
    }
    window_is_minimized(hwnd)
}

/// Põe `hwnd` logo abaixo de `above` na pilha, sem ativar, mover nem
/// redimensionar nada.
pub fn put_window_below(hwnd: HWND, above: HWND) -> bool {
    if !window_exists(hwnd) || !window_exists(above) {
        return false;
    }
    unsafe { SetWindowPos(hwnd, above, 0, 0, 0, 0, PUT_BACK_SWP_FLAGS) != 0 }
}

/// O PID é de um cliente do Roblox aberto. Só processo do Roblox conta: um
/// PID reaproveitado por outro programa não é "cliente vivo".
pub fn is_roblox_pid_alive(pid: u32) -> bool {
    get_roblox_pids().contains(&pid)
}

/// Espera o cliente `pid` sair, olhando a cada 150 ms, até `timeout`. Devolve
/// se ele saiu (PID que não é do Roblox: `true` na hora). Não fecha nada.
pub fn wait_for_process_exit(pid: u32, timeout: Duration) -> bool {
    let deadline = std::time::Instant::now() + timeout;
    while is_roblox_pid_alive(pid) {
        if std::time::Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(150));
    }
    true
}

pub fn get_foreground_hwnd() -> HWND {
    unsafe { GetForegroundWindow() }
}

/// O título da janela (UTF-16, com perda). Sem título ou janela nula: `""`.
pub fn get_window_title(hwnd: HWND) -> String {
    if hwnd.is_null() {
        return String::new();
    }
    let length = unsafe { GetWindowTextLengthW(hwnd) };
    if length <= 0 {
        return String::new();
    }
    let mut text = vec![0u16; length as usize + 1];
    let copied = unsafe { GetWindowTextW(hwnd, text.as_mut_ptr(), text.len() as i32) };
    String::from_utf16_lossy(&text[..copied.clamp(0, length) as usize])
}

/// A janela está "Não respondendo" (o Windows diz isso de quem passou 5 s sem
/// tratar mensagens). Só pergunta ao sistema: não manda nada para a janela.
pub fn is_window_hung(hwnd: HWND) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::IsHungAppWindow;
    unsafe { IsHungAppWindow(hwnd) != 0 }
}

/// Troca o título da janela de um cliente (nome da conta na barra de tarefas,
/// `commands/client_health.rs`). `WM_SETTEXT` com teto de 1 s e desistindo se
/// a janela estiver travada: um cliente "Não respondendo" nunca prende o app.
pub fn set_window_title(hwnd: HWND, title: &str) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SendMessageTimeoutW, SMTO_ABORTIFHUNG, WM_SETTEXT,
    };
    let wide: Vec<u16> = title.encode_utf16().chain(std::iter::once(0)).collect();
    let mut result: usize = 0;
    unsafe {
        SendMessageTimeoutW(
            hwnd,
            WM_SETTEXT,
            0,
            wide.as_ptr() as isize,
            SMTO_ABORTIFHUNG,
            1000,
            &mut result,
        ) != 0
            && result != 0
    }
}

// ── tamanho da janela imposto pelo PID, depois do spawn ────────────────────
//
// O `StartScreenSize` do XML é compartilhado por todos os clientes (ver
// `spawn_client_window_enforcement`, em `commands/launch_shared.rs`). Depois que
// a janela do PID novo aparece, ela recebe o tamanho resolvido para a conta
// dela — o mesmo que o XML deveria ter dado.
//
// O que o `StartScreenSize` mede (área cliente ou janela inteira, com borda e
// barra de título) não está documentado pelo Roblox. Em vez de chutar, a
// primeira olhada em cada janela aprende: o patch acabou de gravar o tamanho
// desta conta, então se a janela nasceu com a área cliente igual a ele, o
// sentido é área cliente; se nasceu com o retângulo inteiro igual, é janela
// inteira. O aprendido vale para as próximas janelas (inclusive as que
// nasceram com o tamanho errado, que não ensinam nada). Antes de aprender, o
// padrão é área cliente — o que um jogo costuma querer dizer com "tamanho da
// tela". A borda é medida na própria janela (GetWindowRect − GetClientRect),
// então DPI e estilo de janela entram sozinhos.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum SizeSemantics {
    /// O tamanho é o da área cliente; a borda vai por fora.
    Client = 1,
    /// O tamanho é o do retângulo inteiro da janela.
    Outer = 2,
}

impl SizeSemantics {
    const UNKNOWN: u8 = 0;

    fn from_u8(value: u8) -> Self {
        if value == SizeSemantics::Outer as u8 {
            SizeSemantics::Outer
        } else {
            SizeSemantics::Client
        }
    }
}

static LEARNED_SIZE_SEMANTICS: std::sync::atomic::AtomicU8 =
    std::sync::atomic::AtomicU8::new(SizeSemantics::UNKNOWN);

fn learned_size_semantics() -> SizeSemantics {
    SizeSemantics::from_u8(LEARNED_SIZE_SEMANTICS.load(Ordering::Relaxed))
}

/// O sentido que uma janela recém-aberta revela, comparando o tamanho que o
/// XML pediu com o retângulo e a área cliente dela. `None` quando nenhum dos
/// dois bate (o XML tinha o tamanho de outra conta).
fn infer_size_semantics(
    target: (i32, i32),
    outer: (i32, i32),
    client: (i32, i32),
) -> Option<SizeSemantics> {
    if client == target {
        Some(SizeSemantics::Client)
    } else if outer == target {
        Some(SizeSemantics::Outer)
    } else {
        None
    }
}

/// O retângulo inteiro que dá à janela o tamanho pedido.
fn outer_size_for_target(
    target: (i32, i32),
    semantics: SizeSemantics,
    outer: (i32, i32),
    client: (i32, i32),
) -> (i32, i32) {
    match semantics {
        SizeSemantics::Outer => target,
        SizeSemantics::Client => (
            target.0 + (outer.0 - client.0).max(0),
            target.1 + (outer.1 - client.1).max(0),
        ),
    }
}

/// Em que estado a janela está.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowMode {
    Normal,
    /// Maximizada, com barra de título.
    Maximized,
    /// Sem barra de título cobrindo o monitor inteiro: a tela cheia do Roblox.
    Fullscreen,
}

fn window_mode(
    zoomed: bool,
    style: u32,
    rect: (i32, i32, i32, i32),
    monitor: (i32, i32, i32, i32),
) -> WindowMode {
    let captionless = style & WS_CAPTION != WS_CAPTION;
    let covers = rect.0 <= monitor.0
        && rect.1 <= monitor.1
        && rect.0 + rect.2 >= monitor.0 + monitor.2
        && rect.1 + rect.3 >= monitor.1 + monitor.3;
    if captionless && covers {
        WindowMode::Fullscreen
    } else if zoomed {
        WindowMode::Maximized
    } else {
        WindowMode::Normal
    }
}

/// Maximizada ou em tela cheia: sem um plano que diga o contrário, o usuário
/// pediu, e mexer desfaria.
fn is_fullscreen_like(
    zoomed: bool,
    style: u32,
    rect: (i32, i32, i32, i32),
    monitor: (i32, i32, i32, i32),
) -> bool {
    window_mode(zoomed, style, rect, monitor) != WindowMode::Normal
}

// ── sair da tela cheia herdada ─────────────────────────────────────────────
//
// O `Fullscreen` do XML também é um arquivo para todos: o cliente da conta
// principal com a exceção "Tela: cheia" o regrava, e a alt sem exceção nascia
// em tela cheia (03/10/2026). Quando o plano da alt diz "em janela"
// (`leave_fullscreen`), a janela dela é tirada da tela cheia **sem foco e sem
// tecla**: o estilo de janela comum volta (`WS_OVERLAPPEDWINDOW` no lugar do
// `WS_POPUP`) e a janela recebe o tamanho do plano, centralizada na área de
// trabalho do monitor em que estava. Mandar F11 exigiria trazer a janela para
// frente a cada alt (o `SendInput` do `input.rs` só entrega na janela em
// primeiro plano) — roubaria o foco de quem está jogando na principal.
//
// Uma tentativa só: se o Roblox voltar a janela para a tela cheia, o app não
// briga com ele (a conferência seguinte vê a tela cheia e para).

/// O plano pede "em janela", a janela está na tela cheia do Roblox e ainda não
/// se tentou tirá-la. Maximizada não conta: não é a tela cheia herdada.
pub fn should_leave_fullscreen(requested: bool, mode: WindowMode, already_tried: bool) -> bool {
    requested && mode == WindowMode::Fullscreen && !already_tried
}

/// A grade vai pôr a janela numa célula, mas ela nasceu maximizada (o Roblox
/// abre como foi fechado: quem joga maximizado pelo site tem
/// `StartMaximized=true`). Sem isto a grade desistia dela (relato do Discord,
/// reproduzido em 25/10/2026: as janelas ficavam maximizadas no monitor
/// principal). Uma vez só: se maximizar de novo depois, o app não briga.
pub fn should_leave_maximized(grid: bool, mode: WindowMode, already_tried: bool) -> bool {
    grid && mode == WindowMode::Maximized && !already_tried
}

/// Tira a janela de maximizada sem ativá-la (volta ao tamanho normal dela).
pub fn leave_maximized(hwnd: HWND) -> bool {
    if hwnd.is_null() || unsafe { IsZoomed(hwnd) } == 0 {
        return false;
    }
    unsafe { ShowWindow(hwnd, SW_SHOWNOACTIVATE) };
    (unsafe { IsZoomed(hwnd) }) == 0
}

/// A exceção da conta pede "janela maximizada" e a janela nasceu normal (o
/// `StartMaximized=true` do XML foi regravado por outro cliente antes de este
/// o ler) — ou acabou de sair da tela cheia herdada. Uma vez só: se a pessoa
/// restaurar a janela depois, o app não briga.
pub fn should_maximize(requested: bool, mode: WindowMode, already_tried: bool) -> bool {
    requested && mode == WindowMode::Normal && !already_tried
}

/// Maximiza a janela no monitor em que ela está (é o Windows que escolhe a
/// área de trabalho dele). Não existe "maximizar sem ativar": o `SW_MAXIMIZE`
/// traz a janela para frente. Só roda no caminho de correção acima, logo
/// depois de o cliente abrir — quando ele mesmo já tomou o foco.
pub fn maximize_window(hwnd: HWND) -> bool {
    if hwnd.is_null() || window_is_minimized(hwnd) {
        return false;
    }
    unsafe { ShowWindow(hwnd, windows_sys::Win32::UI::WindowsAndMessaging::SW_MAXIMIZE) };
    (unsafe { IsZoomed(hwnd) }) != 0
}

/// O estilo da janela comum a partir do da tela cheia: sai o `WS_POPUP`, volta
/// a moldura inteira (barra de título, borda, botões); o resto fica.
fn windowed_style(style: u32) -> u32 {
    (style & !WS_POPUP) | WS_OVERLAPPEDWINDOW
}

/// O retângulo da janela ao sair da tela cheia. `work`: área de trabalho do
/// monitor; `frame`: a moldura que o estilo comum acrescenta (largura,
/// altura). Sem tamanho no plano, um tamanho modesto (1280x720, ou 2/3 da área
/// de trabalho se ela for menor). Nunca maior que a área de trabalho.
fn exit_fullscreen_rect(
    work: (i32, i32, i32, i32),
    size: Option<(u32, u32)>,
    semantics: SizeSemantics,
    frame: (i32, i32),
) -> (i32, i32, i32, i32) {
    let target = match size {
        Some((w, h)) => (w as i32, h as i32),
        None => ((work.2 * 2 / 3).min(1280), (work.3 * 2 / 3).min(720)),
    };
    let (w, h) = match semantics {
        SizeSemantics::Client => (target.0 + frame.0.max(0), target.1 + frame.1.max(0)),
        SizeSemantics::Outer => target,
    };
    let (w, h) = (w.min(work.2).max(1), h.min(work.3).max(1));
    (work.0 + (work.2 - w) / 2, work.1 + (work.3 - h) / 2, w, h)
}

/// O resultado de tentar tirar a janela da tela cheia.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FullscreenExit {
    /// A janela não estava na tela cheia do Roblox: nada feito.
    NotFullscreen,
    /// Saiu: a janela está em modo janela, no retângulo devolvido.
    Left((i32, i32, i32, i32)),
    /// O Windows recusou, ou a janela continua cobrindo o monitor.
    Refused,
}

fn monitor_info_of(hwnd: HWND) -> Option<MONITORINFO> {
    unsafe {
        let hmon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        if hmon.is_null() {
            return None;
        }
        let mut mi: MONITORINFO = std::mem::zeroed();
        mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        if GetMonitorInfoW(hmon, &mut mi) == 0 {
            return None;
        }
        Some(mi)
    }
}

/// O estado da janela agora; `None` se ela sumiu.
pub fn window_mode_of(hwnd: HWND) -> Option<WindowMode> {
    if hwnd.is_null() {
        return None;
    }
    current_window_mode(hwnd)
}

fn current_window_mode(hwnd: HWND) -> Option<WindowMode> {
    let rect = get_window_position(hwnd)?;
    let zoomed = unsafe { IsZoomed(hwnd) != 0 };
    let style = unsafe { GetWindowLongW(hwnd, GWL_STYLE) } as u32;
    let monitor = monitor_rect_of(hwnd)?;
    Some(window_mode(zoomed, style, rect, monitor))
}

/// A moldura que `style` acrescenta em volta da área cliente.
fn frame_for_style(hwnd: HWND, style: u32) -> (i32, i32) {
    let ex_style = unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) } as u32;
    let mut rect = RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    if unsafe { AdjustWindowRectEx(&mut rect, style, 0, ex_style) } == 0 {
        return (0, 0);
    }
    (rect.right - rect.left, rect.bottom - rect.top)
}

/// Tira da tela cheia do Roblox uma janela cujo plano é "em janela", sem
/// ativá-la nem mudar a ordem das janelas. Ver o bloco acima.
pub fn leave_fullscreen(hwnd: HWND, size: Option<(u32, u32)>) -> FullscreenExit {
    if hwnd.is_null() || window_is_minimized(hwnd) {
        return FullscreenExit::NotFullscreen;
    }
    if current_window_mode(hwnd) != Some(WindowMode::Fullscreen) {
        return FullscreenExit::NotFullscreen;
    }
    let Some(info) = monitor_info_of(hwnd) else {
        return FullscreenExit::Refused;
    };
    let w = info.rcWork;
    let work = (w.left, w.top, w.right - w.left, w.bottom - w.top);

    let style = unsafe { GetWindowLongW(hwnd, GWL_STYLE) } as u32;
    let windowed = windowed_style(style);
    let rect = exit_fullscreen_rect(work, size, learned_size_semantics(), frame_for_style(hwnd, windowed));
    unsafe {
        if IsZoomed(hwnd) != 0 {
            // Popup maximizado: volta ao estado normal sem ativar.
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        }
        SetWindowLongW(hwnd, GWL_STYLE, windowed as i32);
        let moved = SetWindowPos(
            hwnd,
            std::ptr::null_mut(),
            rect.0,
            rect.1,
            rect.2,
            rect.3,
            SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_FRAMECHANGED,
        ) != 0;
        if !moved {
            return FullscreenExit::Refused;
        }
    }
    match current_window_mode(hwnd) {
        Some(WindowMode::Fullscreen) | None => FullscreenExit::Refused,
        Some(_) => FullscreenExit::Left(get_window_position(hwnd).unwrap_or(rect)),
    }
}

/// Para onde a janela vai: a posição salva (ou a atual) e o tamanho do plano
/// (ou o salvo, ou o atual).
fn client_window_target(
    current: (i32, i32, i32, i32),
    client: (i32, i32),
    size: Option<(u32, u32)>,
    saved_rect: Option<(i32, i32, i32, i32)>,
    semantics: SizeSemantics,
) -> (i32, i32, i32, i32) {
    let (x, y) = saved_rect.map(|r| (r.0, r.1)).unwrap_or((current.0, current.1));
    let (w, h) = match size {
        Some((tw, th)) => outer_size_for_target(
            (tw as i32, th as i32),
            semantics,
            (current.2, current.3),
            client,
        ),
        None => saved_rect
            .map(|r| (r.2, r.3))
            .unwrap_or((current.2, current.3)),
    };
    (x, y, w, h)
}

fn client_area_size(hwnd: HWND) -> Option<(i32, i32)> {
    unsafe {
        let mut rect = RECT { left: 0, top: 0, right: 0, bottom: 0 };
        if GetClientRect(hwnd, &mut rect) == 0 {
            return None;
        }
        Some((rect.right - rect.left, rect.bottom - rect.top))
    }
}

fn monitor_rect_of(hwnd: HWND) -> Option<(i32, i32, i32, i32)> {
    let r = monitor_info_of(hwnd)?.rcMonitor;
    Some((r.left, r.top, r.right - r.left, r.bottom - r.top))
}

fn window_is_fullscreen_like(hwnd: HWND, rect: (i32, i32, i32, i32)) -> bool {
    let zoomed = unsafe { IsZoomed(hwnd) != 0 };
    let style = unsafe { GetWindowLongW(hwnd, GWL_STYLE) } as u32;
    match monitor_rect_of(hwnd) {
        Some(monitor) => is_fullscreen_like(zoomed, style, rect, monitor),
        None => zoomed,
    }
}

#[cfg(test)]
/// Move/redimensiona sem roubar o foco nem mudar a ordem das janelas.
fn place_window(hwnd: HWND, rect: (i32, i32, i32, i32)) -> bool {
    place_window_with(hwnd, rect, grid_swp_flags(false))
}

fn place_window_with(hwnd: HWND, rect: (i32, i32, i32, i32), flags: u32) -> bool {
    unsafe { SetWindowPos(hwnd, std::ptr::null_mut(), rect.0, rect.1, rect.2, rect.3, flags) != 0 }
}

pub fn is_roblox_pid_running(pid: u32) -> bool {
    is_roblox_pid_alive(pid)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowEnforcement {
    /// Minimizada, maximizada ou em tela cheia (ou a janela sumiu): fica como
    /// está, e a conferência para por aqui.
    Skipped,
    /// A janela está (ou já estava) neste retângulo.
    Placed((i32, i32, i32, i32)),
}

/// A janela num estado em que dá para mexer: o retângulo e a área cliente
/// dela, ou `None` se está minimizada, maximizada ou em tela cheia.
fn movable_window(hwnd: HWND) -> Option<((i32, i32, i32, i32), (i32, i32))> {
    if hwnd.is_null() || window_is_minimized(hwnd) {
        return None;
    }
    let current = get_window_position(hwnd)?;
    let client = client_area_size(hwnd)?;
    if window_is_fullscreen_like(hwnd, current) {
        return None;
    }
    Some((current, client))
}

/// Primeira olhada na janela: o tamanho dela ainda é o que o XML deu, e é
/// dela que se aprende o sentido do `StartScreenSize`.
fn learn_size_semantics(
    size: Option<(u32, u32)>,
    current: (i32, i32, i32, i32),
    client: (i32, i32),
) {
    if let Some((tw, th)) = size {
        if let Some(learned) =
            infer_size_semantics((tw as i32, th as i32), (current.2, current.3), client)
        {
            LEARNED_SIZE_SEMANTICS.store(learned as u8, Ordering::Relaxed);
        }
    }
}

fn move_to(hwnd: HWND, current: (i32, i32, i32, i32), target: (i32, i32, i32, i32)) -> WindowEnforcement {
    move_to_with(hwnd, current, target, false)
}

/// `allow_small`: ver `grid_swp_flags`.
fn move_to_with(
    hwnd: HWND,
    current: (i32, i32, i32, i32),
    target: (i32, i32, i32, i32),
    allow_small: bool,
) -> WindowEnforcement {
    if target == current || place_window_with(hwnd, target, grid_swp_flags(allow_small)) {
        WindowEnforcement::Placed(target)
    } else {
        WindowEnforcement::Skipped
    }
}

/// Aplica o plano numa janela fora da grade. `first_look`: é a primeira vez
/// que o app olha para esta janela (ver `learn_size_semantics`).
pub fn enforce_client_window(
    hwnd: HWND,
    size: Option<(u32, u32)>,
    saved_rect: Option<(i32, i32, i32, i32)>,
    first_look: bool,
) -> WindowEnforcement {
    let Some((current, client)) = movable_window(hwnd) else {
        return WindowEnforcement::Skipped;
    };
    if first_look {
        learn_size_semantics(size, current, client);
    }
    let target = client_window_target(current, client, size, saved_rect, learned_size_semantics());
    move_to(hwnd, current, target)
}

/// Devolve a janela ao retângulo já escolhido, se o cliente a tiver mexido.
/// `allow_small`: a célula é menor que o mínimo do Roblox (grade com
/// `GridAllowSmallWindows`) — sem isso a conferência devolveria o tamanho
/// mínimo que ela acabou de tirar.
pub fn hold_window_rect(hwnd: HWND, rect: (i32, i32, i32, i32), allow_small: bool) -> WindowEnforcement {
    let Some((current, _)) = movable_window(hwnd) else {
        return WindowEnforcement::Skipped;
    };
    move_to_with(hwnd, current, rect, allow_small)
}

// ── Grid layout of Roblox windows across monitors ──────────────────────────
//
// Ported from the Robeats "calibração" grid feature: enumerate physical
// monitors, normalize every Roblox window to the most common size, then place
// them cell-by-cell (left→right, top→bottom) across the selected monitors with
// a gap. A cell is only used if the window fits entirely inside the monitor;
// when a monitor runs out of cells, the next one is used.
//
// Grade por células fixas (03/10/2026): as células ("slots") são todas as que
// cabem nos monitores escolhidos, na ordem acima. Uma janela ocupa a célula em
// que está o centro dela. A janela nova (grade automática no launch) pega a
// primeira célula livre, e nenhuma janela já aberta se mexe — o usuário pode
// estar jogando nela. Grade cheia: dá a volta e sobrepõe a partir da célula 0
// (a menos ocupada, empate na de menor índice). O botão manual usa as mesmas
// células, na ordem das janelas, e também dá a volta. Janelas de contas com
// tamanho próprio (exceção de launch) ficam fora dos dois: nem são movidas,
// nem contam como ocupando célula.

#[derive(Clone, Serialize)]
pub struct MonitorInfoDto {
    /// 1-based, in left→top order. É o que `General.GridMonitors` guarda:
    /// continua posicional para as seleções salvas apontarem para o mesmo
    /// monitor físico de antes.
    pub index: usize,
    /// O número que o Windows dá ao monitor (`\\.\DISPLAYn` → n), o mesmo de
    /// Configurações › Tela. Só para a tela: a ordem e a seleção salva seguem
    /// `index`. `None` quando o nome do dispositivo não diz.
    pub display: Option<u32>,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub primary: bool,
}

#[derive(Clone, Copy)]
pub struct RobloxWin {
    pub hwnd: isize,
    pub pid: u32,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct GridCell {
    x: i32,
    y: i32,
}

struct MonitorCollect {
    /// `(área útil, monitor inteiro, principal, número do Windows)`.
    list: Vec<(RECT, RECT, bool, Option<u32>)>,
}

/// O número do monitor no nome do dispositivo: `\\.\DISPLAY2` → 2.
///
/// Medido no PC do dono (13/11/2026): a grade numerava da esquerda para a
/// direita, e o monitor principal (o "1" do Windows), à direita, aparecia como
/// "Monitor 2 (main)".
fn display_number(device: &str) -> Option<u32> {
    let upper = device.trim_end_matches(char::from(0)).to_ascii_uppercase();
    let digits = upper.rsplit_once("DISPLAY")?.1;
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok().filter(|n| *n > 0)
}

unsafe extern "system" fn monitor_enum_cb(
    hmon: HMONITOR,
    _hdc: HDC,
    _rc: *mut RECT,
    lparam: isize,
) -> i32 {
    use windows_sys::Win32::Graphics::Gdi::MONITORINFOEXW;
    let data = &mut *(lparam as *mut MonitorCollect);
    let mut mi: MONITORINFOEXW = std::mem::zeroed();
    mi.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
    if GetMonitorInfoW(hmon, &mut mi as *mut MONITORINFOEXW as *mut MONITORINFO) != 0 {
        let primary = (mi.monitorInfo.dwFlags & MONITORINFOF_PRIMARY) != 0;
        let len = mi.szDevice.iter().position(|&c| c == 0).unwrap_or(mi.szDevice.len());
        let device = String::from_utf16_lossy(&mi.szDevice[..len]);
        // Use the work area (rcWork) so windows don't hide behind the taskbar.
        data.list.push((mi.monitorInfo.rcWork, mi.monitorInfo.rcMonitor, primary, display_number(&device)));
    }
    1
}

/// Physical monitors (work areas), ordered left→top, 1-based index.
pub fn list_monitors() -> Vec<MonitorInfoDto> {
    grid_monitor_list(false)
}

/// Os monitores como a grade os usa. `cover_taskbar`
/// (`General.GridCoverTaskbar`, lote RAM+ onda 2): o monitor inteiro em vez da
/// área útil, para as janelas irem até embaixo da barra de tarefas. A ordem e
/// os índices são sempre os da área útil (os mesmos de `General.GridMonitors`).
pub fn grid_monitor_list(cover_taskbar: bool) -> Vec<MonitorInfoDto> {
    let mut data = MonitorCollect { list: Vec::new() };
    unsafe {
        EnumDisplayMonitors(
            std::ptr::null_mut(),
            std::ptr::null(),
            Some(monitor_enum_cb),
            &mut data as *mut _ as isize,
        );
    }
    grid_monitors_from_rects(data.list, cover_taskbar)
}

/// A parte pura de `grid_monitor_list`: `(área útil, monitor inteiro,
/// principal, número)` → monitores da grade, na ordem da área útil.
fn grid_monitors_from_rects(mut list: Vec<(RECT, RECT, bool, Option<u32>)>, cover_taskbar: bool) -> Vec<MonitorInfoDto> {
    list.sort_by_key(|(r, _, _, _)| (r.left, r.top));
    list
        .into_iter()
        .enumerate()
        .map(|(i, (work, full, primary, display))| (i, if cover_taskbar { full } else { work }, primary, display))
        .map(|(i, r, primary, display)| MonitorInfoDto {
            index: i + 1,
            display,
            x: r.left,
            y: r.top,
            width: r.right - r.left,
            height: r.bottom - r.top,
            primary,
        })
        .collect()
}

struct RobloxWinCollect {
    pids: std::collections::HashSet<u32>,
    out: Vec<RobloxWin>,
}

unsafe extern "system" fn roblox_win_cb(hwnd: HWND, lparam: isize) -> i32 {
    let data = &mut *(lparam as *mut RobloxWinCollect);
    if IsWindowVisible(hwnd) == 0 || IsIconic(hwnd) != 0 {
        return 1;
    }
    let mut pid: u32 = 0;
    GetWindowThreadProcessId(hwnd, &mut pid);
    if !data.pids.contains(&pid) {
        return 1;
    }
    let mut rect: RECT = std::mem::zeroed();
    if GetWindowRect(hwnd, &mut rect) == 0 {
        return 1;
    }
    let w = rect.right - rect.left;
    let h = rect.bottom - rect.top;
    if w < 200 || h < 200 {
        return 1;
    }
    data.out.push(RobloxWin {
        hwnd: hwnd as isize,
        pid,
        x: rect.left,
        y: rect.top,
        w,
        h,
    });
    1
}

/// Janelas de grade: as visíveis e as minimizadas (no retângulo que voltam a
/// ter ao restaurar), em ordem de leitura. Só as visíveis contavam, então uma
/// janela minimizada não ocupava célula nenhuma e as abertas depois caíam em
/// cima dela.
fn grid_windows(mut visible: Vec<RobloxWin>, minimized: Vec<RobloxWin>) -> Vec<RobloxWin> {
    visible.extend(minimized);
    visible.sort_by_key(|w| (w.y, w.x));
    visible
}

/// O `GetWindowPlacement` dá `rcNormalPosition` em coordenadas da **área de
/// trabalho**, cuja origem é o canto da área útil do monitor principal — não o
/// da tela. Com a barra de tarefas no topo ou à esquerda, as duas diferem.
/// `work` = canto da área útil, `monitor` = canto do monitor.
fn workspace_offset(work: (i32, i32), monitor: (i32, i32)) -> (i32, i32) {
    (work.0 - monitor.0, work.1 - monitor.1)
}

fn workspace_to_screen(rect: (i32, i32, i32, i32), offset: (i32, i32)) -> (i32, i32, i32, i32) {
    (rect.0 + offset.0, rect.1 + offset.1, rect.2, rect.3)
}

fn screen_to_workspace(rect: (i32, i32, i32, i32), offset: (i32, i32)) -> (i32, i32, i32, i32) {
    (rect.0 - offset.0, rect.1 - offset.1, rect.2, rect.3)
}

/// O deslocamento da área de trabalho do monitor principal.
fn primary_workspace_offset() -> (i32, i32) {
    unsafe {
        let monitor = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
        let mut info: MONITORINFO = std::mem::zeroed();
        info.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        if GetMonitorInfoW(monitor, &mut info) == 0 {
            return (0, 0);
        }
        workspace_offset(
            (info.rcWork.left, info.rcWork.top),
            (info.rcMonitor.left, info.rcMonitor.top),
        )
    }
}

struct MinimizedCollect {
    pids: std::collections::HashSet<u32>,
    offset: (i32, i32),
    out: Vec<RobloxWin>,
}

unsafe extern "system" fn minimized_win_cb(hwnd: HWND, lparam: isize) -> i32 {
    let data = &mut *(lparam as *mut MinimizedCollect);
    if IsWindowVisible(hwnd) == 0 || IsIconic(hwnd) == 0 {
        return 1;
    }
    let pid = window_pid(hwnd).unwrap_or(0);
    if !data.pids.contains(&pid) {
        return 1;
    }
    let mut placement: WINDOWPLACEMENT = std::mem::zeroed();
    placement.length = std::mem::size_of::<WINDOWPLACEMENT>() as u32;
    if GetWindowPlacement(hwnd, &mut placement) == 0 {
        return 1;
    }
    let r = placement.rcNormalPosition;
    let (x, y, w, h) =
        workspace_to_screen((r.left, r.top, r.right - r.left, r.bottom - r.top), data.offset);
    if w < 200 || h < 200 {
        return 1;
    }
    data.out.push(RobloxWin {
        hwnd: hwnd as isize,
        pid,
        x,
        y,
        w,
        h,
    });
    1
}

/// Roblox windows that are minimized, at the rectangle they get back when
/// restored (not the -32000 placeholder of a minimized window).
pub fn list_minimized_roblox_windows() -> Vec<RobloxWin> {
    let mut data = MinimizedCollect {
        pids: get_roblox_pids().into_iter().collect(),
        offset: primary_workspace_offset(),
        out: Vec::new(),
    };
    unsafe {
        EnumWindows(Some(minimized_win_cb), &mut data as *mut _ as isize);
    }
    data.out
}

/// Muda onde uma janela **minimizada** volta ao restaurar, sem restaurá-la nem
/// roubar o foco. `rect` em coordenadas da tela.
fn place_minimized_window(hwnd: HWND, rect: (i32, i32, i32, i32)) -> bool {
    let (x, y, w, h) = screen_to_workspace(rect, primary_workspace_offset());
    unsafe {
        let mut placement: WINDOWPLACEMENT = std::mem::zeroed();
        placement.length = std::mem::size_of::<WINDOWPLACEMENT>() as u32;
        if GetWindowPlacement(hwnd, &mut placement) == 0 {
            return false;
        }
        placement.rcNormalPosition = RECT {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        };
        placement.showCmd = SW_SHOWMINNOACTIVE as u32;
        // Maximizada e depois minimizada: o Windows a restauraria maximizada,
        // por cima da grade inteira. Organizar em grade a põe na célula.
        placement.flags &= !windows_sys::Win32::UI::WindowsAndMessaging::WPF_RESTORETOMAXIMIZED;
        SetWindowPlacement(hwnd, &placement) != 0
    }
}

/// Visible, non-minimized Roblox windows, ordered top→bottom, left→right.
pub fn list_roblox_windows() -> Vec<RobloxWin> {
    let pids: std::collections::HashSet<u32> = get_roblox_pids().into_iter().collect();
    let mut data = RobloxWinCollect {
        pids,
        out: Vec::new(),
    };
    unsafe {
        EnumWindows(Some(roblox_win_cb), &mut data as *mut _ as isize);
    }
    data.out.sort_by_key(|w| (w.y, w.x));
    data.out
}

/// Most frequent (width, height); ties broken by largest area.
fn most_common_size(wins: &[RobloxWin]) -> (i32, i32) {
    use std::collections::HashMap as Map;
    let mut counts: Map<(i32, i32), usize> = Map::new();
    for w in wins {
        *counts.entry((w.w, w.h)).or_insert(0) += 1;
    }
    let top = counts.values().copied().max().unwrap_or(0);
    counts
        .into_iter()
        .filter(|(_, c)| *c == top)
        .map(|(s, _)| s)
        .max_by_key(|(w, h)| (*w as i64) * (*h as i64))
        .unwrap_or((800, 600))
}

/// A borda invisível de redimensionar que o Windows 10/11 põe em volta de uma
/// janela com moldura: o retângulo da janela passa da parte visível por estes
/// pixels de cada lado (em 100% de escala, 7 dos lados e embaixo, 0 em cima).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct FrameMargins {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

/// O espaço entre as janelas da grade, medido entre as partes **visíveis**.
///
/// Relato do Discord (31/10/2026): com a moldura do Roblox, gap 0 ainda
/// deixava ~14 px entre as colunas e ~7 px entre as linhas — a grade encostava
/// os retângulos das janelas, que incluem a borda invisível. Sem moldura a
/// borda some e o gap já batia. Agora as células descontam `frame`: os
/// retângulos se cruzam só na parte invisível, e o que aparece encosta.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct GridGap {
    gap: i32,
    frame: FrameMargins,
    /// Onde o bloco de células fica em cada monitor (`General.GridAlign`).
    align: GridAlign,
}

impl From<i32> for GridGap {
    fn from(gap: i32) -> Self {
        GridGap { gap, frame: FrameMargins::default(), align: GridAlign::default() }
    }
}

/// Onde a grade começa em cada monitor (`General.GridAlign`).
///
/// Pedido do dono (14/11/2026, monitor de 2560): quatro janelas de 520 px
/// ficavam no meio com ~210 px vazios de cada lado, e ele esperava a grade
/// começando no canto de cima à esquerda, enchendo da esquerda para a direita
/// e de cima para baixo. `Start` (o padrão) faz isso, com o gap de margem à
/// esquerda e em cima; `Center` é o bloco centralizado de 13/11 (a sobra
/// dividida igual entre os lados).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum GridAlign {
    #[default]
    Start,
    Center,
}

impl GridAlign {
    /// O valor gravado no INI: `center` centraliza; qualquer outro (vazio,
    /// `start`, lixo) é o padrão.
    pub fn from_setting(value: &str) -> Self {
        if value.trim().eq_ignore_ascii_case("center") {
            GridAlign::Center
        } else {
            GridAlign::Start
        }
    }

    /// O canto de `area_slots_aligned`.
    fn corner(self) -> (i8, i8) {
        match self {
            GridAlign::Start => (-1, -1),
            GridAlign::Center => (0, 0),
        }
    }
}

/// Para os testes: a grade centralizada (`General.GridAlign = center`).
#[cfg(test)]
fn centered(gap: i32) -> GridGap {
    GridGap { align: GridAlign::Center, ..GridGap::from(gap) }
}

/// Mais que isto não é borda invisível (é medida errada): fica sem desconto.
const MAX_INVISIBLE_FRAME: i32 = 32;

/// A borda invisível de uma janela visível com moldura, ou `None` se não dá
/// para medir.
fn invisible_frame(hwnd: HWND) -> Option<FrameMargins> {
    let (x, y, w, h) = get_window_position(hwnd)?;
    let visible = visible_bounds(hwnd)?;
    let frame = FrameMargins {
        left: visible.left - x,
        top: visible.top - y,
        right: x + w - visible.right,
        bottom: y + h - visible.bottom,
    };
    let plausible = |v: i32| (0..=MAX_INVISIBLE_FRAME).contains(&v);
    (plausible(frame.left) && plausible(frame.top) && plausible(frame.right) && plausible(frame.bottom))
        .then_some(frame)
}

/// A borda das janelas da grade: medida em `probe` (uma janela com moldura
/// normal — maximizada ou em tela cheia diz outra coisa), nenhuma sem moldura.
fn grid_frame(style: GridWindowStyle, probe: Option<HWND>) -> FrameMargins {
    if style.borderless {
        return FrameMargins::default();
    }
    probe.and_then(invisible_frame).unwrap_or_default()
}

/// A primeira janela com moldura normal (nem minimizada, nem maximizada, nem
/// em tela cheia): é nela que a borda invisível da grade é medida.
fn framed_window(candidates: impl IntoIterator<Item = (HWND, (i32, i32, i32, i32))>) -> Option<HWND> {
    candidates
        .into_iter()
        .find(|&(hwnd, rect)| unsafe { IsIconic(hwnd) } == 0 && window_enforces_min_size(hwnd, rect))
        .map(|(hwnd, _)| hwnd)
}

/// O retângulo de uma janela na célula: a parte visível da célula (sem a
/// borda `grid`) mais a borda que a própria janela tem. Uma janela sem moldura
/// (a tela cheia do Roblox) no meio das com moldura fica só na parte visível —
/// do tamanho da célula, cobriria 7 px da vizinha.
fn rect_in_cell(cell: (i32, i32, i32, i32), grid: FrameMargins, own: FrameMargins) -> (i32, i32, i32, i32) {
    (
        cell.0 + grid.left - own.left,
        cell.1 + grid.top - own.top,
        cell.2 - grid.left - grid.right + own.left + own.right,
        cell.3 - grid.top - grid.bottom + own.top + own.bottom,
    )
}

/// A borda da própria janela. Sem moldura (pelo estilo, que vale até
/// minimizada): nenhuma. Minimizada, maximizada ou sem medida: a da grade.
fn own_frame(hwnd: HWND, grid: FrameMargins) -> FrameMargins {
    if grid == FrameMargins::default() {
        return grid;
    }
    let style = unsafe { GetWindowLongW(hwnd, GWL_STYLE) } as u32;
    if !frame_enforces_min_size(style) {
        return FrameMargins::default();
    }
    if unsafe { IsIconic(hwnd) } != 0 || unsafe { IsZoomed(hwnd) } != 0 {
        return grid;
    }
    invisible_frame(hwnd).unwrap_or(grid)
}

/// A janela vista pela célula em que está (o inverso de `rect_in_cell`): a sem
/// moldura conta com o tamanho da célula inteira. Sem isso, três janelas sem
/// moldura viravam o "tamanho mais comum" da grade e a próxima célula saía
/// menor, por cima da vizinha (fuzz de 31/10/2026).
fn cell_of_window(w: RobloxWin, grid: FrameMargins) -> RobloxWin {
    let own = own_frame(w.hwnd as HWND, grid);
    RobloxWin {
        x: w.x - grid.left + own.left,
        y: w.y - grid.top + own.top,
        w: w.w + grid.left + grid.right - own.left - own.right,
        h: w.h + grid.top + grid.bottom - own.top - own.bottom,
        ..w
    }
}

/// Os retângulos das janelas de fora, vistos pelas partes visíveis contra a
/// célula: encostada (gap 0), a vizinha não bloqueia a célula só porque as
/// bordas invisíveis se cruzam.
fn visible_blockers(blockers: &[(i32, i32, i32, i32)], frame: FrameMargins) -> Vec<(i32, i32, i32, i32)> {
    let (dx, dy) = (frame.left + frame.right, frame.top + frame.bottom);
    blockers
        .iter()
        .map(|&(x, y, w, h)| (x + dx, y + dy, (w - 2 * dx).max(0), (h - 2 * dy).max(0)))
        .collect()
}

/// Um retângulo da tela `(x, y, w, h)` medido nas partes **visíveis**: a área
/// de trabalho de um monitor, ou um pedaço dela ao lado de uma janela de fora.
/// As células se centralizam dentro dele.
type GridArea = (i32, i32, i32, i32);

fn monitor_area(m: &MonitorInfoDto) -> GridArea {
    (m.x, m.y, m.width, m.height)
}

/// Quantas partes visíveis de `cell` (com `gap` entre elas **e nas duas
/// bordas**) cabem em `length`.
fn cells_along(length: i32, cell: i32, gap: i32) -> i32 {
    if cell <= 0 || length < cell + 2 * gap {
        return 0;
    }
    (length - gap) / (cell + gap)
}

/// As células de `cell_w`×`cell_h` (o retângulo da janela, com a borda
/// invisível) que cabem em `area`, em ordem de leitura, com o bloco onde
/// `gap.align` manda (`General.GridAlign`):
/// - `Start` (padrão): no canto de cima à esquerda, com o gap de margem à
///   esquerda e em cima; a sobra fica à direita e embaixo (ver `GridAlign`);
/// - `Center`: **centralizado**, a sobra dividida igual entre esquerda e
///   direita, e entre cima e baixo.
///
/// Nos dois, o gap vale nas quatro bordas (a última coluna nunca encosta na
/// borda direita). Medido no PC do dono (13/11/2026, 2560x1392, gap 20): antes
/// a última coluna podia encostar na borda direita.
fn area_slots(area: GridArea, cell_w: i32, cell_h: i32, gap: GridGap) -> Vec<GridCell> {
    area_slots_aligned(area, cell_w, cell_h, gap, gap.align.corner())
}

/// `area_slots` com o bloco encostado num canto (`-1` = esquerda/cima, `1` =
/// direita/baixo, `0` = no meio). Também para monitor com janela de fora: lá
/// um bloco encostado às vezes deixa livre uma célula que o centralizado põe
/// por baixo dela (a tabela de resoluções achou 25 casos em que a grade
/// centralizada saía menor que a de antes).
fn area_slots_aligned(area: GridArea, cell_w: i32, cell_h: i32, gap: GridGap, align: (i8, i8)) -> Vec<GridCell> {
    let (g, f) = (gap.gap.max(0), gap.frame);
    let (vw, vh) = (cell_w - f.left - f.right, cell_h - f.top - f.bottom);
    let (ax, ay, aw, ah) = area;
    let cols = cells_along(aw, vw, g);
    let rows = cells_along(ah, vh, g);
    if cols <= 0 || rows <= 0 {
        return Vec::new();
    }
    let block_w = cols * vw + (cols - 1) * g;
    let block_h = rows * vh + (rows - 1) * g;
    let place = |start: i32, length: i32, block: i32, side: i8| match side {
        -1 => start + g,
        1 => start + length - g - block,
        _ => start + (length - block) / 2,
    };
    let (left, top) = (place(ax, aw, block_w, align.0), place(ay, ah, block_h, align.1));
    let mut cells = Vec::new();
    for row in 0..rows {
        for col in 0..cols {
            cells.push(GridCell {
                x: left + col * (vw + g) - f.left,
                y: top + row * (vh + g) - f.top,
            });
            if cells.len() >= MAX_GRID_SLOTS {
                return cells;
            }
        }
    }
    cells
}

/// Distribute `count` windows of `win_w`×`win_h` into cells across `monitors`
/// (each monitor's block placed by `gap.align` in its work area).
fn compute_grid(
    monitors: &[MonitorInfoDto],
    win_w: i32,
    win_h: i32,
    count: usize,
    gap: impl Into<GridGap>,
) -> Vec<GridCell> {
    let gap: GridGap = gap.into();
    let mut cells: Vec<GridCell> = Vec::new();
    for mon in monitors {
        if cells.len() >= count {
            break;
        }
        cells.extend(area_slots(monitor_area(mon), win_w, win_h, gap));
    }
    cells.truncate(count);
    cells
}

/// Teto de células: um monitor gigante com janelas pequenas não gera uma lista
/// sem fim.
const MAX_GRID_SLOTS: usize = 512;

/// Todas as células de `cell_w`×`cell_h` que cabem nos monitores, em ordem.
fn grid_slots(monitors: &[MonitorInfoDto], cell_w: i32, cell_h: i32, gap: impl Into<GridGap>) -> Vec<GridCell> {
    if cell_w <= 0 || cell_h <= 0 {
        return Vec::new();
    }
    compute_grid(monitors, cell_w, cell_h, MAX_GRID_SLOTS, gap)
}

/// A parte visível de uma janela de fora, a partir do retângulo que
/// `visible_blockers` deu (o inverso dele).
fn blocker_visible_rect(b: (i32, i32, i32, i32), f: FrameMargins) -> GridArea {
    (b.0 - f.right, b.1 - f.bottom, b.2 + f.left + f.right, b.3 + f.top + f.bottom)
}

/// As formas de dividir um monitor com janelas de fora (`blockers`, já vistos
/// por `visible_blockers`): o monitor inteiro (o de sempre — as células que
/// elas cobrem saem), as faixas à esquerda e à direita delas na altura toda, as
/// de cima e de baixo na largura toda, e as duas molduras em volta (faixas
/// laterais + os pedaços de cima/baixo entre elas, ou o contrário).
///
/// Medido no PC do dono (13/11/2026): a principal de 986x993 no meio do
/// monitor espremia as 4 alts em células de 620x468 nos cantos; nas faixas dos
/// lados elas cabem bem maiores. O monitor inteiro vem primeiro: no empate, a
/// grade fica como antes.
fn area_layouts(area: GridArea, blockers: &[(i32, i32, i32, i32)], frame: FrameMargins) -> Vec<Vec<GridArea>> {
    let (ax, ay, aw, ah) = area;
    let (ar, ab) = (ax + aw, ay + ah);
    let mut layouts = vec![vec![area]];
    // A caixa que junta as janelas de fora que caem neste monitor, cortada nele.
    let mut bbox: Option<(i32, i32, i32, i32)> = None;
    for &b in blockers {
        let (bx, by, bw, bh) = blocker_visible_rect(b, frame);
        let (l, t, r, btm) = (bx.max(ax), by.max(ay), (bx + bw).min(ar), (by + bh).min(ab));
        if l >= r || t >= btm {
            continue;
        }
        bbox = Some(match bbox {
            None => (l, t, r, btm),
            Some((l0, t0, r0, b0)) => (l0.min(l), t0.min(t), r0.max(r), b0.max(btm)),
        });
    }
    let Some((l, t, r, b)) = bbox else {
        return layouts;
    };
    let left = (ax, ay, l - ax, ah);
    let right = (r, ay, ar - r, ah);
    let top = (ax, ay, aw, t - ay);
    let bottom = (ax, b, aw, ab - b);
    let top_mid = (l, ay, r - l, t - ay);
    let bottom_mid = (l, b, r - l, ab - b);
    let left_mid = (ax, t, l - ax, b - t);
    let right_mid = (r, t, ar - r, b - t);
    for v in [
        vec![left, right],
        vec![top, bottom],
        vec![left, right, top_mid, bottom_mid],
        vec![top, bottom, left_mid, right_mid],
    ] {
        let v: Vec<GridArea> = v.into_iter().filter(|a| a.2 > 0 && a.3 > 0).collect();
        if !v.is_empty() && !layouts.contains(&v) {
            layouts.push(v);
        }
    }
    layouts
}

/// As células livres (nenhuma janela de fora por cima) de uma divisão.
fn layout_free_slots(
    areas: &[GridArea],
    cell: (i32, i32),
    gap: GridGap,
    blockers: &[(i32, i32, i32, i32)],
) -> Vec<GridCell> {
    unblocked_in_reading_order(areas.iter().flat_map(|&a| area_slots(a, cell.0, cell.1, gap)).collect(), cell, blockers)
}

/// Sem as células que alguma janela de fora cobre, em ordem de leitura.
fn unblocked_in_reading_order(slots: Vec<GridCell>, cell: (i32, i32), blockers: &[(i32, i32, i32, i32)]) -> Vec<GridCell> {
    let mut slots: Vec<GridCell> =
        slots.into_iter().filter(|s| !blockers.iter().any(|&b| slot_overlaps(s, cell, b))).collect();
    // Faixas lado a lado: em ordem de leitura no monitor, não faixa por faixa.
    slots.sort_by_key(|s| (s.y, s.x));
    slots.dedup();
    slots
}

/// As células livres de um monitor, na divisão (ver `area_layouts`) em que
/// cabem mais; empate fica com o monitor inteiro.
fn monitor_free_slots(
    mon: &MonitorInfoDto,
    cell: (i32, i32),
    gap: GridGap,
    blockers: &[(i32, i32, i32, i32)],
) -> Vec<GridCell> {
    let whole = monitor_area(mon);
    let layouts = area_layouts(whole, blockers, gap.frame);
    let divided = layouts.len() > 1;
    let mut candidates: Vec<Vec<GridCell>> =
        layouts.iter().map(|areas| layout_free_slots(areas, cell, gap, blockers)).collect();
    if divided {
        for align in [(-1, -1), (1, -1), (-1, 1), (1, 1)] {
            let slots = area_slots_aligned(whole, cell.0, cell.1, gap, align);
            candidates.push(unblocked_in_reading_order(slots, cell, blockers));
        }
    }
    // A primeira com mais células: no empate, o monitor inteiro no alinhamento
    // escolhido (`gap.align`).
    let mut best: Vec<GridCell> = Vec::new();
    for (i, slots) in candidates.into_iter().enumerate() {
        if i == 0 || slots.len() > best.len() {
            best = slots;
        }
    }
    best
}

/// As células livres de todos os monitores, monitor por monitor.
fn free_grid_slots(
    monitors: &[MonitorInfoDto],
    cell: (i32, i32),
    gap: impl Into<GridGap>,
    blockers: &[(i32, i32, i32, i32)],
) -> Vec<GridCell> {
    if cell.0 <= 0 || cell.1 <= 0 {
        return Vec::new();
    }
    let gap: GridGap = gap.into();
    let mut slots: Vec<GridCell> = Vec::new();
    for mon in monitors {
        slots.extend(monitor_free_slots(mon, cell, gap, blockers));
        if slots.len() >= MAX_GRID_SLOTS {
            slots.truncate(MAX_GRID_SLOTS);
            break;
        }
    }
    slots
}

/// As células que a grade usa (no botão e no launch): as livres, na melhor
/// divisão de cada monitor. Se as janelas de fora cobrem tudo, a grade inteira
/// (como antes: arrumar por cima é melhor que não arrumar nada).
fn layout_slots(
    monitors: &[MonitorInfoDto],
    cell: (i32, i32),
    gap: impl Into<GridGap>,
    blockers: &[(i32, i32, i32, i32)],
) -> Vec<GridCell> {
    let gap: GridGap = gap.into();
    let free = free_grid_slots(monitors, cell, gap, blockers);
    if free.is_empty() {
        grid_slots(monitors, cell.0, cell.1, gap)
    } else {
        free
    }
}

/// A célula da grade cruza o retângulo `(x, y, w, h)`?
fn slot_overlaps(slot: &GridCell, cell: (i32, i32), rect: (i32, i32, i32, i32)) -> bool {
    let (x, y, w, h) = rect;
    slot.x < x + w && x < slot.x + cell.0 && slot.y < y + h && y < slot.y + cell.1
}

/// Quantas janelas ocupam cada célula (pelo centro) ou a cobrem por fora.
fn slot_occupancy(
    slots: &[GridCell],
    cell: (i32, i32),
    occupants: &[(i32, i32, i32, i32)],
    blockers: &[(i32, i32, i32, i32)],
) -> Vec<usize> {
    let mut counts = vec![0usize; slots.len()];
    for &(x, y, w, h) in occupants {
        let (cx, cy) = (x + w / 2, y + h / 2);
        if let Some(i) = slots
            .iter()
            .position(|s| cx >= s.x && cx < s.x + cell.0 && cy >= s.y && cy < s.y + cell.1)
        {
            counts[i] += 1;
        }
    }
    for (i, slot) in slots.iter().enumerate() {
        if blockers.iter().any(|&b| slot_overlaps(slot, cell, b)) {
            counts[i] += 1;
        }
    }
    counts
}

/// A grade não tem célula livre: a próxima janela cairia por cima de outra.
fn grid_is_full(
    slots: &[GridCell],
    cell: (i32, i32),
    occupants: &[(i32, i32, i32, i32)],
    blockers: &[(i32, i32, i32, i32)],
) -> bool {
    !slot_occupancy(slots, cell, occupants, blockers).contains(&0)
}

/// A maior célula, na mesma proporção de `cell`, em que cabem `count` janelas
/// sem dar a volta (fora as células cobertas por `blockers`). `cell` mesmo se
/// já cabem; `None` se nem no piso (`MIN_SMALL_GRID_CELL`) cabem.
///
/// Relato do Discord (25/10/2026): com mais janelas do que cabem no monitor no
/// tamanho mínimo do Roblox, a grade dava a volta e empilhava ("they come on
/// top of one another"). Encolher a célula é o que faz todas caberem.
fn cell_that_fits(
    monitors: &[MonitorInfoDto],
    cell: (i32, i32),
    gap: impl Into<GridGap>,
    count: usize,
    blockers: &[(i32, i32, i32, i32)],
) -> Option<(i32, i32)> {
    let gap: GridGap = gap.into();
    let fits = |c: (i32, i32)| free_grid_slots(monitors, c, gap, blockers).len() >= count;
    if count == 0 || cell.0 <= 0 || cell.1 <= 0 || fits(cell) {
        return Some(cell);
    }
    let mut w = cell.0;
    while w > MIN_SMALL_GRID_CELL.0 {
        w -= 1;
        let h = ((w as i64 * cell.1 as i64) / cell.0 as i64) as i32;
        if h < MIN_SMALL_GRID_CELL.1 {
            break;
        }
        if fits((w, h)) {
            return Some((w, h));
        }
    }
    None
}

/// Formatos aceitos no "melhor tamanho": deitado, de 4:3 a 16:9 — nem
/// esticado para um lado, nem em pé.
const AUTO_FIT_RATIOS: [(i64, i64); 4] = [(4, 3), (3, 2), (16, 10), (16, 9)];

/// A maior célula, num dos `AUTO_FIT_RATIOS`, em que `count` janelas cabem nos
/// `monitors` com o `gap` (fora as células cobertas por `blockers`). `None` sem
/// nada a arrumar, sem monitor, ou se nem no piso (`MIN_SMALL_GRID_CELL`) cabem.
///
/// A melhor célula sempre encosta numa borda de alguma área (o monitor, ou uma
/// faixa ao lado de uma janela de fora — ver `area_layouts`): ou a largura é a
/// de `c` colunas, ou a altura é a de `r` linhas, com o gap nas duas bordas.
/// Basta testar esses tamanhos, do maior para o menor, em vez de varrer pixel a
/// pixel.
fn best_fit_cell(
    monitors: &[MonitorInfoDto],
    gap: impl Into<GridGap>,
    count: usize,
    blockers: &[(i32, i32, i32, i32)],
) -> Option<(i32, i32)> {
    if count == 0 || monitors.is_empty() {
        return None;
    }
    let gap: GridGap = gap.into();
    let (g, f) = (gap.gap.max(0), gap.frame);
    let fits = |c: (i32, i32)| free_grid_slots(monitors, c, gap, blockers).len() >= count;
    let lines = count.min(MAX_GRID_SLOTS) as i32;
    let mut areas: Vec<GridArea> = monitors
        .iter()
        .flat_map(|m| area_layouts(monitor_area(m), blockers, f).into_iter().flatten())
        .collect();
    areas.sort_unstable();
    areas.dedup();
    let mut best: Option<(i32, i32)> = None;
    for &(a, b) in &AUTO_FIT_RATIOS {
        let mut widths: Vec<i32> = Vec::new();
        for &(_, _, aw, ah) in &areas {
            for n in 1..=lines {
                // `n` colunas: gap + n*w + (n-1)*gap + gap <= largura, com `w`
                // a parte visível (a janela é ela mais a borda invisível).
                widths.push((aw - (n + 1) * g) / n + f.left + f.right);
                // `n` linhas, convertidas em largura pelo formato.
                let h = (ah - (n + 1) * g) / n + f.top + f.bottom;
                widths.push(((h as i64 * a) / b) as i32);
            }
        }
        widths.sort_unstable_by(|x, y| y.cmp(x));
        widths.dedup();
        for w in widths {
            let h = ((w as i64 * b) / a) as i32;
            if w < MIN_SMALL_GRID_CELL.0 || h < MIN_SMALL_GRID_CELL.1 {
                break;
            }
            if fits((w, h)) {
                let area = |c: (i32, i32)| c.0 as i64 * c.1 as i64;
                if best.map_or(true, |cur| area((w, h)) > area(cur)) {
                    best = Some((w, h));
                }
                break;
            }
        }
    }
    best
}

/// A célula do "melhor tamanho": só deitada (`keep_landscape`, a regra de
/// antes) ou enchendo a área (o padrão desde 06/12/2026).
fn auto_fit_cell(
    monitors: &[MonitorInfoDto],
    gap: impl Into<GridGap>,
    count: usize,
    blockers: &[(i32, i32, i32, i32)],
    keep_landscape: bool,
) -> Option<(i32, i32)> {
    if keep_landscape {
        best_fit_cell(monitors, gap, count, blockers)
    } else {
        best_fill_cell(monitors, gap, count, blockers)
    }
}

/// "Melhor tamanho" que **enche** a área, como a referência (item 7, dono em
/// 06/12/2026): sem margem em cima e embaixo, mesmo que a janela fique mais
/// alta ou mais larga que o normal.
///
/// Para cada área (cada monitor, ou cada faixa ao lado de uma janela de fora —
/// `area_layouts`), cada `c` colunas e `r` linhas dão a célula que encosta nas
/// quatro bordas: `(largura - (c+1)*gap) / c` × `(altura - (r+1)*gap) / r`, mais
/// a borda invisível. Das que cabem (`free_grid_slots` acha `count` células
/// livres) e passam do piso, vence a que mostra a maior imagem 4:3 — `min(w,
/// h*4/3)` da parte visível, a conta da referência —; empate fica com a de mais área
/// e depois com a de menos colunas.
///
/// As coordenadas são as do `MONITORINFO` (área útil ou o monitor inteiro, por
/// `General.GridCoverTaskbar`), em pixels físicos: não há conta de DPI aqui.
fn best_fill_cell(
    monitors: &[MonitorInfoDto],
    gap: impl Into<GridGap>,
    count: usize,
    blockers: &[(i32, i32, i32, i32)],
) -> Option<(i32, i32)> {
    if count == 0 || monitors.is_empty() {
        return None;
    }
    let gap: GridGap = gap.into();
    let (g, f) = (gap.gap.max(0), gap.frame);
    let (frame_w, frame_h) = (f.left + f.right, f.top + f.bottom);
    let lines = count.min(MAX_GRID_SLOTS) as i32;
    let mut areas: Vec<GridArea> = monitors
        .iter()
        .flat_map(|m| area_layouts(monitor_area(m), blockers, f).into_iter().flatten())
        .collect();
    areas.sort_unstable();
    areas.dedup();
    // (imagem 4:3, área, -colunas, largura, altura): ordenado do melhor ao pior.
    let mut candidates: Vec<(i64, i64, i32, i32, i32)> = Vec::new();
    for &(_, _, aw, ah) in &areas {
        for c in 1..=lines {
            let w = (aw - (c + 1) * g) / c + frame_w;
            if w < MIN_SMALL_GRID_CELL.0 {
                break;
            }
            for r in 1..=lines {
                let h = (ah - (r + 1) * g) / r + frame_h;
                if h < MIN_SMALL_GRID_CELL.1 {
                    break;
                }
                let (vw, vh) = ((w - frame_w) as i64, (h - frame_h) as i64);
                let picture = vw.min(vh * 4 / 3);
                candidates.push((picture, w as i64 * h as i64, -c, w, h));
            }
        }
    }
    candidates.sort_unstable_by(|a, b| b.cmp(a));
    candidates.dedup_by_key(|c| (c.3, c.4));
    candidates
        .into_iter()
        .map(|(_, _, _, w, h)| (w, h))
        .find(|&cell| free_grid_slots(monitors, cell, gap, blockers).len() >= count)
}

/// A célula para a janela nova: a menos ocupada, empate na de menor índice —
/// ou seja, a primeira livre; com a grade cheia, dá a volta a partir da 0.
/// `occupants`: retângulos `(x, y, w, h)` das janelas da grade já abertas; uma
/// janela ocupa a célula em que está o centro dela.
/// `blockers`: janelas fora da grade (contas com tamanho próprio, como a
/// principal). Elas não se mexem, então toda célula que elas cobrem conta como
/// ocupada — senão a alt nasce por cima da principal.
fn pick_grid_slot(
    slots: &[GridCell],
    cell: (i32, i32),
    occupants: &[(i32, i32, i32, i32)],
    blockers: &[(i32, i32, i32, i32)],
) -> Option<usize> {
    let counts = slot_occupancy(slots, cell, occupants, blockers);
    counts
        .iter()
        .enumerate()
        .min_by_key(|(i, c)| (**c, *i))
        .map(|(i, _)| i)
}

/// O tamanho da célula: o pedido, ou o que a janela de fato ficou se ela não
/// encolheu até lá. O Roblox tem tamanho mínimo (~800x600 de área útil): um
/// 520x420 na configuração vira 816x638, e células de 520 sobrepõem as janelas.
///
/// Com `allow_small` (`GridAllowSmallWindows`) a janela é posta sem o aviso de
/// "vou mudar de tamanho" (`SWP_NOSENDCHANGING`), que é onde o Roblox impõe o
/// mínimo: a célula fica do tamanho pedido, com um piso de 200x200 (janela
/// menor que isso a grade nem enxerga, ver `roblox_win_cb`).
fn grid_cell_size(requested: (i32, i32), actual: (i32, i32), allow_small: bool) -> (i32, i32) {
    if allow_small {
        return (
            requested.0.max(MIN_SMALL_GRID_CELL.0),
            requested.1.max(MIN_SMALL_GRID_CELL.1),
        );
    }
    (requested.0.max(actual.0), requested.1.max(actual.1))
}

// ── grade menor que o mínimo e sem moldura (ideia 22) ──────────────────────
//
// Duas opções da grade, desligadas por padrão, só para clientes que o app
// abriu (rastreados e não adotados):
// - `General.GridAllowSmallWindows`: célula menor que o mínimo do Roblox. A
//   janela é posta com `SWP_NOSENDCHANGING` — o `WM_WINDOWPOSCHANGING` não é
//   enviado e o Roblox não tem onde aumentar o tamanho. Só constante nova, a
//   mesma `SetWindowPos` de sempre.
// - `General.GridBorderless`: tira a barra de título e a borda
//   (`WS_CAPTION | WS_THICKFRAME`) e as janelas encostam. A moldura original
//   fica guardada e volta quando a opção desliga (olhada de 1 s), quando o
//   botão manual arruma sem ela, ou ao fechar o app.

/// Piso da célula com `allow_small`.
const MIN_SMALL_GRID_CELL: (i32, i32) = (200, 200);

/// Os bits de moldura que a grade sem moldura tira e devolve.
const GRID_FRAME_BITS: u32 = WS_CAPTION | WS_THICKFRAME;

/// Como a grade trata as janelas que o app abriu.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct GridWindowStyle {
    /// `General.GridAllowSmallWindows`.
    pub allow_small: bool,
    /// `General.GridBorderless`.
    pub borderless: bool,
    /// `General.GridAutoFit`: a célula é a maior em que todas as janelas cabem
    /// nos monitores escolhidos (`best_fit_cell`), não o tamanho configurado.
    pub auto_fit: bool,
    /// `General.GridAlign`: onde a grade começa em cada monitor.
    pub align: GridAlign,
    /// `General.GridCoverTaskbar`: a grade usa o monitor inteiro, por baixo
    /// da barra de tarefas (desligado por padrão).
    pub cover_taskbar: bool,
    /// `General.GridKeepLandscape` (item 7 da referência, dono em 06/12/2026): o
    /// "melhor tamanho" fica só nos formatos deitados (`best_fit_cell`, a regra
    /// de antes, que pode deixar margem). Desligado (padrão), ele enche a área
    /// inteira (`best_fill_cell`).
    pub keep_landscape: bool,
}

impl GridWindowStyle {
    /// Célula menor que o mínimo do Roblox: pedida, ou implícita no "melhor
    /// tamanho" (sem ela a conta dá células que o Roblox cresce de volta).
    pub fn small_cells(&self) -> bool {
        self.allow_small || self.auto_fit
    }
}

/// Os flags do `SetWindowPos` da grade: nunca rouba o foco nem mexe na ordem;
/// com `allow_small`, também não avisa a janela (ver acima).
fn grid_swp_flags(allow_small: bool) -> u32 {
    let base = SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER;
    if allow_small {
        base | SWP_NOSENDCHANGING
    } else {
        base
    }
}

/// Os flags de trazer uma janela da grade para a frente: só a ordem muda —
/// nem posição, nem tamanho (o Roblox não tem onde crescer de volta), nem foco.
fn raise_swp_flags() -> u32 {
    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_NOSENDCHANGING
}

/// Por onde a janela passa para ir à frente de tudo sem ser ativada: sempre
/// visível e de volta ao normal. Um `HWND_TOP` sozinho, vindo de um processo
/// que não é o da frente, o Windows pode ignorar; o par "sempre visível → não"
/// deixa a janela no topo das normais. Janela que já é sempre visível (alguma
/// ferramenta da pessoa) fica como está: o "não" tiraria isso dela.
fn raise_steps(already_topmost: bool) -> &'static [isize] {
    if already_topmost {
        &[]
    } else {
        &[-1, -2] // HWND_TOPMOST, HWND_NOTOPMOST
    }
}

/// Traz a janela para a frente das outras sem roubar o foco (só no botão
/// Arrange in grid — a grade do launch nunca mexe na ordem).
///
/// Medido no PC do dono (13/11/2026): o botão arrumava as janelas atrás do que
/// estava por cima (`SWP_NOZORDER` em todo `SetWindowPos` da grade), e ele
/// precisava minimizar tudo para vê-las.
fn raise_without_focus(hwnd: HWND) -> bool {
    let ex = unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) } as u32;
    let mut ok = true;
    for &after in raise_steps(ex & WS_EX_TOPMOST != 0) {
        ok &= unsafe { SetWindowPos(hwnd, after as HWND, 0, 0, 0, 0, raise_swp_flags()) } != 0;
    }
    ok
}

/// Retângulos `(esquerda, topo, direita, base)` que se sobrepõem de verdade
/// (borda encostada não conta).
fn rects_overlap(a: (i32, i32, i32, i32), b: (i32, i32, i32, i32)) -> bool {
    a.0 < b.2 && b.0 < a.2 && a.1 < b.3 && b.1 < a.3
}

/// Depois do Arrange in grid: a quem passa o primeiro plano. Só quando a
/// janela ativa é do MultiAlt e alguma janela trazida a cobre — aí a última
/// delas. Sem isso o MultiAlt ficava ativo **atrás** da grade, e clicar nele
/// não o trazia de volta (o Windows não reativa a janela que já está ativa).
/// Grade em outro monitor ou outro programa na frente: o foco fica onde está.
fn foreground_after_raise(
    foreground_is_ours: bool,
    foreground: (i32, i32, i32, i32),
    raised: &[(isize, (i32, i32, i32, i32))],
) -> Option<isize> {
    if !foreground_is_ours {
        return None;
    }
    raised
        .iter()
        .rev()
        .find(|(_, rect)| rects_overlap(foreground, *rect))
        .map(|(hwnd, _)| *hwnd)
}

fn outer_rect(hwnd: HWND) -> Option<(i32, i32, i32, i32)> {
    if hwnd.is_null() {
        return None;
    }
    let mut rect: RECT = unsafe { std::mem::zeroed() };
    (unsafe { GetWindowRect(hwnd, &mut rect) } != 0).then_some((rect.left, rect.top, rect.right, rect.bottom))
}

/// Aplica [`foreground_after_raise`] às janelas que o botão trouxe.
fn hand_foreground_to_raised_grid(raised: &[isize]) {
    let foreground = get_foreground_hwnd();
    let ours = window_pid(foreground) == Some(std::process::id());
    let Some(foreground_rect) = outer_rect(foreground) else {
        return;
    };
    let rects: Vec<(isize, (i32, i32, i32, i32))> = raised
        .iter()
        .filter_map(|&hwnd| outer_rect(hwnd as HWND).map(|rect| (hwnd, rect)))
        .collect();
    if let Some(target) = foreground_after_raise(ours, foreground_rect, &rects) {
        let _ = focus_window(target as HWND);
    }
}

/// O estilo sem moldura: sai a barra de título e a borda; o resto fica (o
/// botão da barra de tarefas continua minimizando).
fn borderless_style(style: u32) -> u32 {
    style & !GRID_FRAME_BITS
}

/// O estilo com a moldura devolvida: só os bits de moldura que a janela tinha
/// antes voltam — uma janela que nunca teve borda não ganha uma.
fn restored_frame_style(current: u32, original: u32) -> u32 {
    current | (original & GRID_FRAME_BITS)
}

/// Janelas sem moldura pela grade: `hwnd -> (pid, estilo original)`.
static BORDERLESS_WINDOWS: LazyLock<Mutex<HashMap<isize, (u32, u32)>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn borderless_windows() -> std::sync::MutexGuard<'static, HashMap<isize, (u32, u32)>> {
    BORDERLESS_WINDOWS.lock().unwrap_or_else(|e| e.into_inner())
}

/// Aplica um estilo e manda a janela redesenhar a moldura, sem mover, sem
/// redimensionar e sem foco.
fn apply_frame_style(hwnd: HWND, style: u32) {
    unsafe {
        SetWindowLongW(hwnd, GWL_STYLE, style as i32);
        SetWindowPos(
            hwnd,
            std::ptr::null_mut(),
            0,
            0,
            0,
            0,
            SWP_NOMOVE
                | SWP_NOSIZE
                | SWP_NOZORDER
                | SWP_NOACTIVATE
                | SWP_NOOWNERZORDER
                | SWP_FRAMECHANGED,
        );
    }
}

/// Tira a moldura da janela de um cliente do app e guarda a original.
fn make_borderless(hwnd: HWND, pid: u32) {
    let style = unsafe { GetWindowLongW(hwnd, GWL_STYLE) } as u32;
    let bare = borderless_style(style);
    if bare == style {
        return;
    }
    borderless_windows()
        .entry(hwnd as isize)
        .or_insert((pid, style));
    apply_frame_style(hwnd, bare);
}

/// Devolve a moldura a uma janela que a grade tirou (se ela ainda é do mesmo
/// cliente).
/// `true` quando a janela foi de fato mexida (já com moldura: nada a fazer).
fn restore_border(hwnd: isize, pid: u32, original: u32) -> bool {
    let hwnd = hwnd as HWND;
    if window_pid(hwnd) != Some(pid) {
        return false;
    }
    let style = unsafe { GetWindowLongW(hwnd, GWL_STYLE) } as u32;
    let framed = restored_frame_style(style, original);
    if framed != style {
        apply_frame_style(hwnd, framed);
        return true;
    }
    false
}

/// Devolve a moldura a todas as janelas que a grade tirou. Devolve quantas
/// foram mexidas; entre uma e outra há uma pausa curta (ao fechar o app, a
/// mudança não chega a todos os clientes de uma vez).
pub fn release_borderless_windows() -> usize {
    let taken: Vec<(isize, (u32, u32))> = borderless_windows().drain().collect();
    let mut touched = 0;
    for (hwnd, (pid, original)) in taken {
        let before = touched;
        if touched > 0 && window_pid(hwnd as HWND) == Some(pid) {
            crate::exit_release_pause();
        }
        if restore_border(hwnd, pid, original) {
            touched = before + 1;
        }
    }
    touched
}

/// Devolve a moldura às janelas destes PIDs (botão manual sem a opção).
fn release_borderless_for(pids: &std::collections::HashSet<u32>) {
    let taken: Vec<(isize, (u32, u32))> = {
        let mut map = borderless_windows();
        let hwnds: Vec<isize> = map
            .iter()
            .filter(|(_, (pid, _))| pids.contains(pid))
            .map(|(hwnd, _)| *hwnd)
            .collect();
        hwnds
            .into_iter()
            .filter_map(|hwnd| map.remove(&hwnd).map(|v| (hwnd, v)))
            .collect()
    };
    for (hwnd, (pid, original)) in taken {
        restore_border(hwnd, pid, original);
    }
}

/// A célula que a grade deu a cada janela de cliente aberto pelo app, e se a
/// janela estava minimizada na última olhada. Ao restaurar uma minimizada o
/// Roblox impõe o mínimo (~802x631) por cima da célula — quando a célula é
/// menor que isso, as janelas voltavam umas por cima das outras (bateria de
/// testes de 25/10/2026). Vale tanto para a que estava minimizada na hora de
/// organizar quanto para a que a pessoa minimizou depois.
#[derive(Debug, Clone, Copy)]
struct GridCellMemory {
    rect: (i32, i32, i32, i32),
    was_minimized: bool,
    /// "Manter nas vagas" (`General.GridKeepInSlots`, `grid_rules.rs`).
    keep: KeepSlotState,
}

static GRID_CELLS: std::sync::LazyLock<Mutex<HashMap<isize, GridCellMemory>>> =
    std::sync::LazyLock::new(|| Mutex::new(HashMap::new()));

/// `Some(rect)` anota a célula da janela (`minimized`: se ela está minimizada
/// agora); `None` esquece (a grade a deixou fora).
fn remember_grid_cell(hwnd: isize, rect: Option<(i32, i32, i32, i32)>, minimized: bool) {
    let mut map = GRID_CELLS.lock().unwrap_or_else(|e| e.into_inner());
    match rect {
        Some(rect) => {
            map.insert(hwnd, GridCellMemory { rect, was_minimized: minimized, keep: KeepSlotState::default() });
        }
        None => {
            map.remove(&hwnd);
        }
    }
}

/// Janela em que o Windows impõe o tamanho mínimo (o `WM_GETMINMAXINFO` só vale
/// para janela redimensionável): moldura normal, sem estar maximizada nem em
/// tela cheia.
fn window_enforces_min_size(hwnd: HWND, rect: (i32, i32, i32, i32)) -> bool {
    let style = unsafe { GetWindowLongW(hwnd, GWL_STYLE) } as u32;
    frame_enforces_min_size(style) && unsafe { IsZoomed(hwnd) } == 0 && !window_is_fullscreen_like(hwnd, rect)
}

fn frame_enforces_min_size(style: u32) -> bool {
    style & WS_THICKFRAME != 0 && style & WS_POPUP == 0
}

/// O que a olhada faz com uma janela anotada.
#[derive(Debug, PartialEq, Eq)]
enum GridCellStep {
    /// Fechou: sai da lista.
    Forget,
    /// Minimizada: anota, para pegar a volta.
    MarkMinimized,
    /// Acabou de voltar de minimizada, na própria célula: vai para a célula
    /// no tamanho dela.
    Snap,
    /// Nada a fazer (maximizada, em tela cheia, arrastada pela pessoa...).
    Keep,
}

/// `at_cell`: o canto da janela está no canto da célula — é onde ela volta ao
/// restaurar. Janela que a pessoa arrastou para outro lugar não é tocada, e
/// janela que não estava minimizada também não: quem a redimensionou no canto
/// foi a pessoa, e a olhada não briga com ela.
fn grid_cell_step(exists: bool, minimized: bool, maximized: bool, was_minimized: bool, at_cell: bool) -> GridCellStep {
    if !exists {
        GridCellStep::Forget
    } else if minimized {
        GridCellStep::MarkMinimized
    } else if was_minimized && !maximized && at_cell {
        GridCellStep::Snap
    } else {
        GridCellStep::Keep
    }
}

/// Tolerância do "no canto da célula", em pixels.
const AT_CELL_TOLERANCE: i32 = 2;

fn is_at_cell(current: Option<(i32, i32, i32, i32)>, cell: (i32, i32, i32, i32)) -> bool {
    current.is_some_and(|r| (r.0 - cell.0).abs() <= AT_CELL_TOLERANCE && (r.1 - cell.1).abs() <= AT_CELL_TOLERANCE)
}

/// A olhada (a cada 250 ms, `start_grid_snap_loop`): a janela anotada que
/// voltou de minimizada vai para a célula sem o aviso de tamanho, como as
/// visíveis.
pub fn snap_restored_small_windows() {
    let entries: Vec<(isize, GridCellMemory)> = {
        let map = GRID_CELLS.lock().unwrap_or_else(|e| e.into_inner());
        if map.is_empty() {
            return;
        }
        map.iter().map(|(h, m)| (*h, *m)).collect()
    };
    let _guard = GRID_PLACEMENT.lock().unwrap_or_else(|e| e.into_inner());
    let keep_on = keep_in_slots_enabled();
    let foreground = if keep_on { get_foreground_hwnd() as isize } else { 0 };
    for (raw, memory) in entries {
        let hwnd = raw as HWND;
        let (exists, minimized, maximized) = unsafe {
            (
                windows_sys::Win32::UI::WindowsAndMessaging::IsWindow(hwnd) != 0,
                IsIconic(hwnd) != 0,
                IsZoomed(hwnd) != 0,
            )
        };
        let current = if exists && !minimized { get_window_position(hwnd) } else { None };
        let at_cell = exists && !minimized && is_at_cell(current, memory.rect);
        let step = grid_cell_step(exists, minimized, maximized, memory.was_minimized, at_cell);
        // "Manter nas vagas" (desligado por padrão): decide antes de tomar a
        // trava do mapa — as leituras do Windows ficam fora dela.
        let keep_view = (keep_on && exists).then(|| KeepSlotView {
            minimized,
            maximized: maximized || current.is_some_and(|r| window_is_fullscreen_like(hwnd, r)),
            foreground: foreground == raw,
            moving: !minimized && window_in_move_size(hwnd),
            at_cell: rect_matches_cell(current, memory.rect),
            came_back_from_minimized: memory.was_minimized && !minimized,
            rect: current,
        });
        let mut map = GRID_CELLS.lock().unwrap_or_else(|e| e.into_inner());
        if let (Some(view), Some(m)) = (keep_view, map.get_mut(&raw)) {
            if keep_slot_step(&mut m.keep, &view) == KeepSlotAction::PutBack && !is_window_hung(hwnd) {
                // Assíncrono: uma janela que trava no meio não segura a trava
                // da grade (a colocação do launch espera por ela — regra nº 1).
                let _ = place_window_with(hwnd, memory.rect, grid_swp_flags(true) | windows_sys::Win32::UI::WindowsAndMessaging::SWP_ASYNCWINDOWPOS);
            }
        }
        match step {
            GridCellStep::Forget => {
                map.remove(&raw);
            }
            GridCellStep::MarkMinimized => {
                if let Some(m) = map.get_mut(&raw) {
                    m.was_minimized = true;
                }
            }
            GridCellStep::Snap => {
                let _ = place_window_with(hwnd, memory.rect, grid_swp_flags(true));
                if let Some(m) = map.get_mut(&raw) {
                    m.was_minimized = false;
                }
            }
            GridCellStep::Keep => {
                if let Some(m) = map.get_mut(&raw) {
                    m.was_minimized = false;
                }
            }
        }
    }
}

/// A olhada de 1 s: cliente que saiu do rastreamento é esquecido; opção
/// desligada devolve as molduras.
pub fn grid_borders_tick(settings: &SettingsStore) {
    let ours = launched_client_pids();
    let pending = {
        let mut map = borderless_windows();
        map.retain(|_, (pid, _)| ours.contains(pid));
        !map.is_empty()
    };
    if pending && !settings.get_bool("General", "GridBorderless") {
        release_borderless_windows();
    }
    // A olhada de 250 ms não lê o INI: a chave chega por aqui, uma vez por segundo.
    set_keep_in_slots(settings.get_bool("General", "GridKeepInSlots"));
}

/// O botão manual põe a i-ésima janela na célula i, dando a volta.
fn manual_slot(index: usize, slot_count: usize) -> usize {
    index % slot_count.max(1)
}

/// Os monitores escolhidos (índices de 1 em diante; vazio = todos), sem os
/// índices que não existem nem repetidos, na ordem da esquerda para a direita.
/// Nenhum dos salvos existe mais: todos — como o cartão da grade mostra.
///
/// Achado no PC do dono (13/11/2026): `GridMonitors=2,3` com dois monitores.
/// O botão funcionava (o cartão manda só os que existem), mas a grade do launch
/// lia o INI direto; com só um índice que sumiu, ela ficava sem monitor e a
/// janela nova não ia para a grade.
fn selected_monitors(all: &[MonitorInfoDto], indices: &[usize]) -> Vec<MonitorInfoDto> {
    let mut picked: Vec<usize> = indices
        .iter()
        .filter_map(|&i| i.checked_sub(1).filter(|idx| *idx < all.len()))
        .collect();
    picked.sort_unstable();
    picked.dedup();
    if picked.is_empty() {
        return all.to_vec();
    }
    picked.into_iter().map(|idx| all[idx].clone()).collect()
}

/// Uma janela da grade por vez: duas janelas da fila aparecendo juntas não
/// escolhem a mesma célula.
static GRID_PLACEMENT: Mutex<()> = Mutex::new(());

/// Onde e com quem a janela nova divide a grade.
pub struct GridRequest {
    /// Índices de 1 em diante; vazio = todos os monitores.
    pub monitor_indices: Vec<usize>,
    pub gap: i32,
    /// PIDs fora da grade (contas com janela própria).
    pub excluded_pids: std::collections::HashSet<u32>,
    /// Célula menor que o mínimo e sem moldura.
    pub style: GridWindowStyle,
    /// Vaga fixa e "preencher" por conta (`grid_rules.rs`). Os PIDs de
    /// "preencher" e "fora da grade" também estão em `excluded_pids`.
    pub rules: GridAccountRules,
}

/// Põe a janela do PID na primeira célula livre da grade. A célula tem o
/// tamanho global (`size`, no sentido do `StartScreenSize`), ou, sem ele, o
/// tamanho com que a janela abriu. Sem célula que caiba, só o tamanho é
/// imposto. `first_look`: ver `enforce_client_window` — falso quando o app
/// acabou de tirar a janela da tela cheia (o tamanho dela é o do app, não o
/// que o XML deu, e não ensina nada).
pub fn place_in_grid(
    hwnd: HWND,
    pid: u32,
    size: Option<(u32, u32)>,
    request: &GridRequest,
    first_look: bool,
) -> WindowEnforcement {
    let _guard = GRID_PLACEMENT.lock().unwrap_or_else(|e| e.into_inner());
    let Some((current, client)) = movable_window(hwnd) else {
        return WindowEnforcement::Skipped;
    };
    if first_look {
        learn_size_semantics(size, current, client);
    }
    // "Preencher": a janela cobre o monitor dela e não entra na grade.
    if request.rules.fill.contains(&pid) {
        let w = RobloxWin { hwnd: hwnd as isize, pid, x: current.0, y: current.1, w: current.2, h: current.3 };
        return match apply_fill(&w, false, false) {
            Some(rect) => WindowEnforcement::Placed(rect),
            None => WindowEnforcement::Skipped,
        };
    }
    // "Fora da grade": a grade não mexe nela (o launch já não pede a grade
    // para essa conta; isto é a segunda trava).
    if request.excluded_pids.contains(&pid) {
        return WindowEnforcement::Skipped;
    }
    let fixed_slot = request.rules.fixed_slots.get(&pid).copied();
    // A grade só é chamada para clientes que o app abriu. A moldura sai antes
    // de medir: sem ela a janela inteira é área útil.
    let small = request.style.small_cells();
    let (current, client) = if request.style.borderless {
        make_borderless(hwnd, pid);
        match movable_window(hwnd) {
            Some(measured) => measured,
            None => return WindowEnforcement::Skipped,
        }
    } else {
        (current, client)
    };
    let requested = match size {
        Some((tw, th)) => outer_size_for_target(
            (tw as i32, th as i32),
            learned_size_semantics(),
            (current.2, current.3),
            client,
        ),
        None => (current.2, current.3),
    };
    let others: Vec<RobloxWin> = grid_windows(list_roblox_windows(), list_minimized_roblox_windows())
        .into_iter()
        .filter(|w| w.pid != pid)
        .collect();
    let (blocker_wins, occupant_wins): (Vec<RobloxWin>, Vec<RobloxWin>) =
        others.into_iter().partition(|w| request.excluded_pids.contains(&w.pid));
    // A grade já foi encolhida para caber mais janelas (`cell_that_fits`): a
    // nova entra no tamanho dela, não no mínimo do Roblox — senão as células
    // não batem e ela cai por cima das outras.
    // E vale também para célula maior: com a grade organizada em 1272x695 (a
    // base era uma janela que a pessoa aumentou), a nova num 816x639 caía numa
    // célula que só existe nesse tamanho, por cima das outras. Vale com janela
    // aberta pelo site na grade: ela também vai sem o mínimo (ver
    // `arrange_roblox_grid_locked`).
    let grid_in_use = !occupant_wins.is_empty();
    // O gap conta da parte visível: a borda invisível da moldura sai da conta,
    // medida nesta janela ou numa das outras (esta pode estar sem moldura).
    let probe = framed_window(
        std::iter::once((hwnd, current)).chain(occupant_wins.iter().map(|w| (w.hwnd as HWND, (w.x, w.y, w.w, w.h)))),
    );
    let gap = GridGap { gap: request.gap, frame: grid_frame(request.style, probe), align: request.style.align };
    let own = own_frame(hwnd, gap.frame);
    let occupant_wins: Vec<RobloxWin> = occupant_wins.into_iter().map(|w| cell_of_window(w, gap.frame)).collect();
    // "Melhor tamanho" (`General.GridAutoFit`, grátis nas duas edições desde
    // 03/12/2026): o ramo que põe a janela na célula calculada.
    {
        if request.style.auto_fit {
            let monitors = selected_monitors(&grid_monitor_list(request.style.cover_taskbar), &request.monitor_indices);
            let rect = |w: &RobloxWin| (w.x, w.y, w.w, w.h);
            let occupants: Vec<(i32, i32, i32, i32)> = occupant_wins.iter().map(rect).collect();
            let blockers = visible_blockers(&blocker_wins.iter().map(rect).collect::<Vec<_>>(), gap.frame);
            if let Some(best) = auto_fit_cell(&monitors, gap, occupants.len() + 1, &blockers, request.style.keep_landscape) {
                // Uma janela a mais muda o melhor tamanho: rearruma todas nele.
                // Com o tamanho igual, a nova só pega a primeira célula livre e
                // ninguém se mexe.
                if !occupant_wins.is_empty() && grid_cell_in_use(&occupant_wins) != Some(best) {
                    let _ = arrange_roblox_grid_locked(
                        &request.monitor_indices,
                        request.gap,
                        size,
                        &request.excluded_pids,
                        &request.rules,
                        request.style,
                        false,
                        false,
                    );
                    return match get_window_position(hwnd) {
                        Some(r) => WindowEnforcement::Placed(r),
                        None => WindowEnforcement::Skipped,
                    };
                }
                let slots = layout_slots(&monitors, best, gap, &blockers);
                let target = match slot_for_new_window(&slots, best, &occupants, &blockers, fixed_slot) {
                    Some(i) => rect_in_cell((slots[i].x, slots[i].y, best.0, best.1), gap.frame, own),
                    None => (current.0, current.1, best.0, best.1),
                };
                remember_grid_cell(hwnd as isize, Some(target), false);
                return move_to_with(hwnd, current, target, true);
            }
        }
    }
    // Janela que já está no tamanho da grade (uma organização anterior a pegou,
    // quando várias contas abrem quase juntas) também vai sem o mínimo do
    // Roblox: medi-la de novo a fazia crescer até ele, por cima das outras
    // (teste real `real_grid_scenario_launch_placement_with_more_windows_than_cells`,
    // 26/10/2026). A célula é a que as outras já têm, então não há o que medir.
    let (small, requested) = match grid_cell_in_use(&occupant_wins) {
        Some(cell) if grid_in_use => (small || cell == requested || grid_already_shrunk(cell, requested), cell),
        _ => (small, requested),
    };
    let (cell_w, cell_h) =
        grid_cell_size(requested, accepted_size(hwnd, current, requested, small), small);
    let monitors = selected_monitors(&grid_monitor_list(request.style.cover_taskbar), &request.monitor_indices);
    let rect = |w: &RobloxWin| (w.x, w.y, w.w, w.h);
    let occupants: Vec<(i32, i32, i32, i32)> = occupant_wins.iter().map(rect).collect();
    let blockers = visible_blockers(&blocker_wins.iter().map(rect).collect::<Vec<_>>(), gap.frame);
    let slots = layout_slots(&monitors, (cell_w, cell_h), gap, &blockers);
    // Grade lotada: em vez de pôr esta por cima de outra, rearruma todas num
    // tamanho em que caibam.
    if grid_is_full(&slots, (cell_w, cell_h), &occupants, &blockers)
        && cell_that_fits(&monitors, (cell_w, cell_h), gap, occupants.len() + 1, &blockers).is_some()
    {
        let _ = arrange_roblox_grid_locked(
            &request.monitor_indices,
            request.gap,
            size,
            &request.excluded_pids,
            &request.rules,
            request.style,
            false,
            false,
        );
        return match get_window_position(hwnd) {
            Some(r) => WindowEnforcement::Placed(r),
            None => WindowEnforcement::Skipped,
        };
    }
    let target = match slot_for_new_window(&slots, (cell_w, cell_h), &occupants, &blockers, fixed_slot) {
        Some(i) => rect_in_cell((slots[i].x, slots[i].y, cell_w, cell_h), gap.frame, own),
        None => (current.0, current.1, cell_w, cell_h),
    };
    remember_grid_cell(hwnd as isize, Some(target), false);
    move_to_with(hwnd, current, target, small)
}

/// O tamanho de célula que a grade está usando: o das outras janelas, quando
/// ele é de fato o da grade — de duas ou mais delas, ou da única aberta. Todas
/// de tamanhos diferentes (arrastadas uma a uma) não dizem nada.
fn grid_cell_in_use(occupants: &[RobloxWin]) -> Option<(i32, i32)> {
    if occupants.len() == 1 {
        return Some((occupants[0].w, occupants[0].h));
    }
    let common = most_common_size(occupants);
    let holders = occupants.iter().filter(|w| (w.w, w.h) == common).count();
    (holders >= 2).then_some(common)
}

/// A grade já foi encolhida (a célula das outras é menor que a da janela nova
/// em **alguma** medida). Exigir as duas deixava passar a célula mais larga e
/// mais baixa que o mínimo — que sai quando a base da grade era uma janela em
/// tela cheia — e a nova caía numa célula de 816x639 por cima das outras.
fn grid_already_shrunk(common: (i32, i32), requested: (i32, i32)) -> bool {
    common.0 < requested.0 || common.1 < requested.1
}

/// O tamanho que a janela aceita de verdade: pede `requested` no lugar onde ela
/// está e lê de volta. O mínimo do Roblox é aplicado na hora (WM_GETMINMAXINFO),
/// então a leitura já vem com o tamanho final.
fn accepted_size(
    hwnd: HWND,
    current: (i32, i32, i32, i32),
    requested: (i32, i32),
    allow_small: bool,
) -> (i32, i32) {
    // Pede sempre, mesmo já no tamanho: uma janela que a grade encolheu antes
    // já está nele, e pular o pedido escondia o mínimo — na segunda
    // "Organizar em grade" a célula parecia servir, as janelas iam sem
    // `SWP_NOSENDCHANGING` e cresciam umas por cima das outras.
    place_window_with(
        hwnd,
        (current.0, current.1, requested.0, requested.1),
        grid_swp_flags(allow_small),
    );
    get_window_position(hwnd).map(|r| (r.2, r.3)).unwrap_or(requested)
}

/// Arrange the open Roblox windows into the grid across the selected monitors
/// (1-based indices; empty = all). `size`: the global window size (in the
/// `StartScreenSize` sense) when it is on; without it the cell is the most
/// common window size. Windows of `excluded_pids` (accounts with their own
/// window size, outside the grid or filling their monitor) are left alone,
/// except the `rules.fill` ones, which fill their monitor. `rules.fixed_slots`
/// go to their slot first. Before arranging, the windows' places are kept for
/// `undo_last_arrange`. Returns (arranged, total_windows).
pub fn arrange_roblox_grid(
    monitor_indices: &[usize],
    gap: i32,
    size: Option<(u32, u32)>,
    excluded_pids: &std::collections::HashSet<u32>,
    rules: &GridAccountRules,
    style: GridWindowStyle,
) -> Result<(usize, usize), String> {
    let _guard = GRID_PLACEMENT.lock().unwrap_or_else(|e| e.into_inner());
    let before = snapshot_before_arrange(excluded_pids, rules);
    let result = arrange_roblox_grid_locked(monitor_indices, gap, size, excluded_pids, rules, style, true, false);
    if result.is_ok() {
        store_arrange_undo(before);
    }
    result
}

/// `arrange_roblox_grid` do botão **Arrange in grid**: além de arrumar, traz
/// cada janela arrumada para a frente, sem roubar o foco (`raise_without_focus`).
pub fn arrange_roblox_grid_in_front(
    monitor_indices: &[usize],
    gap: i32,
    size: Option<(u32, u32)>,
    excluded_pids: &std::collections::HashSet<u32>,
    rules: &GridAccountRules,
    style: GridWindowStyle,
) -> Result<(usize, usize), String> {
    let _guard = GRID_PLACEMENT.lock().unwrap_or_else(|e| e.into_inner());
    let before = snapshot_before_arrange(excluded_pids, rules);
    let result = arrange_roblox_grid_locked(monitor_indices, gap, size, excluded_pids, rules, style, true, true);
    if result.is_ok() {
        store_arrange_undo(before);
    }
    result
}

/// `arrange_roblox_grid` com a trava da grade já tomada (a colocação do launch
/// chama isto quando a grade lota). `bring_to_front` só no botão: a grade do
/// launch nunca mexe na ordem das janelas.
#[allow(clippy::too_many_arguments)]
fn arrange_roblox_grid_locked(
    monitor_indices: &[usize],
    gap: i32,
    size: Option<(u32, u32)>,
    excluded_pids: &std::collections::HashSet<u32>,
    rules: &GridAccountRules,
    style: GridWindowStyle,
    restore_minimized: bool,
    bring_to_front: bool,
) -> Result<(usize, usize), String> {
    // Moldura só nos clientes que o app abriu. A célula pequena vale para
    // todas as janelas da grade, inclusive a do cliente aberto pelo site:
    // antes, uma janela dele na grade fazia **nenhuma** encolher (relato do
    // Discord, 30/10/2026: "Windows stopped shrinking"). O `SWP_NOSENDCHANGING`
    // passa por baixo do mínimo em qualquer janela do Roblox, seja quem a abriu.
    let own: std::collections::HashSet<u32> = launched_client_pids()
        .into_iter()
        .filter(|pid| !excluded_pids.contains(pid))
        .collect();
    if style.borderless {
        for w in list_roblox_windows().iter().filter(|w| own.contains(&w.pid)) {
            make_borderless(w.hwnd as HWND, w.pid);
        }
    } else {
        release_borderless_for(&own);
    }
    // As minimizadas entram na grade e ganham a célula delas (ficam minimizadas,
    // e voltam ao lugar certo ao restaurar): sem isso, as visíveis ocupavam as
    // mesmas células e tudo se sobrepunha ao restaurar.
    let minimized = list_minimized_roblox_windows();
    let minimized_hwnds: std::collections::HashSet<isize> = minimized.iter().map(|w| w.hwnd).collect();
    let (excluded, wins): (Vec<RobloxWin>, Vec<RobloxWin>) =
        grid_windows(list_roblox_windows(), minimized)
            .into_iter()
            .partition(|w| excluded_pids.contains(&w.pid));
    let mut small = style.small_cells();
    let monitors_all = grid_monitor_list(style.cover_taskbar);
    // "Preencher" (grid_rules.rs): cada uma cobre o monitor dela antes de a
    // grade contar as células; depois, conta como janela de fora.
    let mut fill_on: Vec<usize> = Vec::new();
    let excluded: Vec<RobloxWin> = excluded
        .into_iter()
        .map(|w| {
            if !rules.fill.contains(&w.pid) {
                return w;
            }
            let was_minimized = minimized_hwnds.contains(&w.hwnd);
            match apply_fill(&w, was_minimized, restore_minimized) {
                Some((x, y, width, height)) => {
                    if let Some(i) = fill_monitor((x, y, width, height), &monitors_all) {
                        fill_on.push(monitors_all[i].index);
                    }
                    RobloxWin { x, y, w: width, h: height, ..w }
                }
                None => w,
            }
        })
        .collect();
    if wins.is_empty() {
        // Só janelas que preenchem: elas já foram postas.
        let filled = excluded.iter().filter(|w| rules.fill.contains(&w.pid)).count();
        if filled > 0 {
            return Ok((filled, filled));
        }
        return Err("Nenhuma janela de Roblox aberta foi encontrada.".to_string());
    }
    if monitors_all.is_empty() {
        return Err("Nenhum monitor foi detectado.".to_string());
    }
    let monitors = selected_monitors(&monitors_all, monitor_indices);
    if monitors.is_empty() {
        return Err("Selecione ao menos um monitor válido.".to_string());
    }
    let selected_indices: Vec<usize> = monitors.iter().map(|m| m.index).collect();
    let fill_blocks = fill_windows_block_the_grid(&selected_indices, &fill_on);
    let blockers: Vec<(i32, i32, i32, i32)> = excluded
        .iter()
        .filter(|w| fill_blocks || !rules.fill.contains(&w.pid))
        .map(|w| (w.x, w.y, w.w, w.h))
        .collect();
    // Medir e testar o tamanho só numa janela visível: numa minimizada o
    // retângulo vivo não diz nada.
    // E de preferência numa com moldura normal: em tela cheia (sem borda),
    // maximizada ou sem moldura o Windows não impõe o mínimo, a medida dizia
    // que a célula pequena servia e as outras cresciam por cima umas das outras.
    let visible: Vec<RobloxWin> = wins.iter().filter(|w| !minimized_hwnds.contains(&w.hwnd)).copied().collect();
    let probe = visible
        .iter()
        .find(|w| window_enforces_min_size(w.hwnd as HWND, (w.x, w.y, w.w, w.h)))
        .or_else(|| visible.first())
        .copied();
    // O gap conta da parte visível (ver `GridGap`). A borda é medida só numa
    // janela com moldura normal: maximizada, a conta sai errada.
    let framed = framed_window(visible.iter().map(|w| (w.hwnd as HWND, (w.x, w.y, w.w, w.h))));
    let gap = GridGap { gap, frame: grid_frame(style, framed), align: style.align };
    let wins: Vec<RobloxWin> = wins.into_iter().map(|w| cell_of_window(w, gap.frame)).collect();
    let blockers = visible_blockers(&blockers, gap.frame);
    // "Melhor tamanho": a célula sai da conta, não do tamanho configurado.
    let auto_cell = if style.auto_fit {
        auto_fit_cell(&monitors, gap, wins.len(), &blockers, style.keep_landscape)
    } else {
        None
    };
    let (cell_w, cell_h) = match (auto_cell, size) {
        (Some(best), _) => best,
        (None, Some((tw, th))) => {
            let first = probe.unwrap_or(wins[0]);
            let client = if probe.is_some() {
                client_area_size(first.hwnd as HWND).unwrap_or((first.w, first.h))
            } else {
                (first.w, first.h)
            };
            outer_size_for_target(
                (tw as i32, th as i32),
                learned_size_semantics(),
                (first.w, first.h),
                client,
            )
        }
        (None, None) => most_common_size(&wins),
    };
    let (cell_w, cell_h) = match probe {
        // A célula do "melhor tamanho" já é a final: medir a janela aqui só
        // traria o mínimo do Roblox de volta.
        _ if auto_cell.is_some() => (cell_w, cell_h),
        Some(first) => grid_cell_size(
            (cell_w, cell_h),
            accepted_size(
                first.hwnd as HWND,
                (first.x, first.y, first.w, first.h),
                (cell_w, cell_h),
                small,
            ),
            small,
        ),
        None => (cell_w, cell_h),
    };
    // Mais janelas do que cabem: encolhe a célula até caberem todas, em vez de
    // dar a volta e empilhar.
    let (cell_w, cell_h) = match cell_that_fits(&monitors, (cell_w, cell_h), gap, wins.len(), &blockers) {
        Some(fit) if fit != (cell_w, cell_h) => {
            small = true;
            fit
        }
        _ => (cell_w, cell_h),
    };
    let slots = layout_slots(&monitors, (cell_w, cell_h), gap, &blockers);
    if slots.is_empty() {
        return Err("Nenhuma célula coube nos monitores (janelas grandes demais para o gap?).".to_string());
    }
    let mut arranged = 0;
    let mut raised: Vec<isize> = Vec::new();
    // Vaga fixa primeiro; o resto na ordem de leitura (`assign_grid_slots`).
    let fixed: Vec<Option<usize>> = wins.iter().map(|w| rules.fixed_slots.get(&w.pid).copied()).collect();
    let assignment = assign_grid_slots(&fixed, slots.len());
    for (i, w) in wins.iter().enumerate() {
        let cell = slots[assignment[i]];
        let hwnd = w.hwnd as HWND;
        if minimized_hwnds.contains(&w.hwnd) && restore_minimized {
            // O botão traz a minimizada de volta, já na célula (pedido do dono,
            // 26/10/2026: abria uma por uma). Antes de restaurar, a posição
            // normal vira a célula e sai o "voltar maximizada"; restaura sem
            // roubar o foco e põe no tamanho da célula como as visíveis.
            let rect = rect_in_cell((cell.x, cell.y, cell_w, cell_h), gap.frame, own_frame(hwnd, gap.frame));
            let _ = place_minimized_window(hwnd, rect);
            unsafe {
                let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            }
            if place_window_with(hwnd, rect, grid_swp_flags(small)) {
                arranged += 1;
            }
            if bring_to_front && raise_without_focus(hwnd) {
                raised.push(w.hwnd);
            }
            remember_grid_cell(w.hwnd, (small || own.contains(&w.pid)).then_some(rect), false);
            continue;
        }
        if minimized_hwnds.contains(&w.hwnd) {
            let rect = rect_in_cell((cell.x, cell.y, cell_w, cell_h), gap.frame, own_frame(hwnd, gap.frame));
            if place_minimized_window(hwnd, rect) {
                arranged += 1;
            }
            // Célula que pode ser menor que o mínimo: ao restaurar o Roblox a
            // aumentaria de volta; a olhada de 1 s a põe na célula
            // (`snap_restored_small_windows`). Vale para todo cliente aberto
            // pelo app, não só quando a célula encolheu agora: na segunda
            // organização o `rcNormalPosition` já é pequeno, a célula cabe sem
            // encolher e `small` fica falso (bateria de 25/10/2026).
            remember_grid_cell(w.hwnd, (small || own.contains(&w.pid)).then_some(rect), true);
            continue;
        }
        if unsafe { IsZoomed(hwnd) } != 0 {
            unsafe {
                let _ = ShowWindow(hwnd, SW_RESTORE);
            }
        }
        let rect = rect_in_cell((cell.x, cell.y, cell_w, cell_h), gap.frame, own_frame(hwnd, gap.frame));
        if place_window_with(hwnd, rect, grid_swp_flags(small)) {
            arranged += 1;
        }
        // Na ordem da grade: cada uma vai para o topo, sem ativar.
        if bring_to_front && raise_without_focus(hwnd) {
            raised.push(w.hwnd);
        }
        // A pessoa pode minimizá-la depois: ao voltar, ela volta para cá.
        remember_grid_cell(w.hwnd, (small || own.contains(&w.pid)).then_some(rect), false);
    }
    if bring_to_front {
        hand_foreground_to_raised_grid(&raised);
    }
    Ok((arranged, wins.len()))
}

/// Os contadores de memória de um processo (`PROCESS_MEMORY_COUNTERS_EX2`). Os
/// dez primeiros campos são o `PROCESS_MEMORY_COUNTERS` antigo; os três do fim
/// só existem no Windows 10 1809+ (antes disso a chamada com este tamanho falha
/// e a leitura cai para o tamanho antigo).
#[repr(C)]
#[allow(dead_code)]
#[derive(Default)]
struct ProcessMemoryCountersEx2 {
    cb: u32,
    fault_count: u32,
    peak_ws: usize,
    working_set_size: usize,
    paged_pool_peak: usize,
    paged_pool: usize,
    nonpaged_pool_peak: usize,
    nonpaged_pool: usize,
    pagefile: usize,
    pagefile_peak: usize,
    private_usage: usize,
    private_working_set_size: usize,
    shared_commit_usage: u64,
}

/// Tamanho do `PROCESS_MEMORY_COUNTERS` antigo: até `peak_pagefile_usage`.
const PROCESS_MEMORY_COUNTERS_SIZE: u32 = (2 * std::mem::size_of::<u32>() + 8 * std::mem::size_of::<usize>()) as u32;

/// A leitura em MB a partir dos contadores: a memória privada (`private_ws`,
/// bytes) quando o Windows a deu; senão o working set inteiro. `Some(0)` com
/// working set > 0 é tratado como "não deu" (nenhum processo vivo tem 0 de
/// memória privada).
fn memory_reading_mb(private_ws: Option<usize>, working_set: usize) -> u64 {
    let bytes = match private_ws {
        Some(private) if private > 0 || working_set == 0 => private,
        _ => working_set,
    };
    bytes as u64 / 1024 / 1024
}

/// Lê os contadores com o handle já aberto: primeiro o formato novo (com a
/// memória privada), depois o antigo. `None` se as duas leituras falharam.
unsafe fn read_memory_counters(handle: HANDLE) -> Option<(Option<usize>, usize)> {
    extern "system" {
        fn K32GetProcessMemoryInfo(
            process_handle: HANDLE,
            ppsmemcounters: *mut ProcessMemoryCountersEx2,
            size: u32,
        ) -> i32;
    }
    let full = std::mem::size_of::<ProcessMemoryCountersEx2>() as u32;
    let mut counters = ProcessMemoryCountersEx2 {
        cb: full,
        ..Default::default()
    };
    if K32GetProcessMemoryInfo(handle, &mut counters, full) != 0 {
        return Some((Some(counters.private_working_set_size), counters.working_set_size));
    }
    let mut counters = ProcessMemoryCountersEx2 {
        cb: PROCESS_MEMORY_COUNTERS_SIZE,
        ..Default::default()
    };
    if K32GetProcessMemoryInfo(handle, &mut counters, PROCESS_MEMORY_COUNTERS_SIZE) != 0 {
        return Some((None, counters.working_set_size));
    }
    None
}

/// Abre o processo com `access` e lê os contadores.
fn read_process_memory_with(pid: u32, access: u32) -> Option<(Option<usize>, usize)> {
    unsafe {
        let handle = OpenProcess(access, 0, pid);
        if handle.is_null() {
            return None;
        }
        let counters = read_memory_counters(handle);
        CloseHandle(handle);
        counters
    }
}

/// Memória do processo em MB, **a mesma da coluna "Memória" do Gerenciador de
/// Tarefas**: o working set privado (`PrivateWorkingSetSize`). É o número da
/// linha "Em jogo" da página Session, o que o teto de memória compara com o
/// limite e o que o "Close If Memory Low" do Watcher compara com o mínimo.
///
/// Até 11/10/2026 era o `WorkingSetSize` (working set inteiro, com as páginas
/// compartilhadas e a memória de vídeo mapeada): num cliente Roblox dava ~4 GB
/// com o Gerenciador mostrando ~1,2 GB, quase não mexia (a parte compartilhada é
/// estável) e ficava acima do limite logo depois de cada liberação.
///
/// Sem a memória privada (Windows anterior ao 10 1809), cai para o working set
/// inteiro — maior que o do Gerenciador, mas é o que dá para ler sem percorrer
/// as páginas do processo. Abre com o acesso mínimo (o mesmo do Gerenciador) e,
/// se o sistema recusar, com o acesso antigo (leitura de memória).
pub fn get_process_memory_mb(pid: u32) -> Option<u64> {
    use windows_sys::Win32::System::Threading::PROCESS_QUERY_LIMITED_INFORMATION;
    if pid == 0 {
        return None;
    }
    let (private_ws, working_set) = read_process_memory_with(pid, PROCESS_QUERY_LIMITED_INFORMATION)
        .or_else(|| read_process_memory_with(pid, PROCESS_QUERY_INFORMATION | PROCESS_VM_READ))?;
    Some(memory_reading_mb(private_ws, working_set))
}

/// Memória do Windows em MB: `((física livre, total), (confirmada livre, limite))`.
/// A confirmada é RAM + arquivo de paginação; é ela que, ao acabar, faz os
/// programas quebrarem. Só leitura.
pub fn system_memory_detail() -> Option<((u64, u64), (u64, u64))> {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    const MB: u64 = 1024 * 1024;
    // SAFETY: MEMORYSTATUSEX é uma struct C simples; zerada e com o
    // `dwLength` certo é o que a função pede.
    let mut status: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
    status.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
    if unsafe { GlobalMemoryStatusEx(&mut status) } == 0 {
        return None;
    }
    Some((
        (status.ullAvailPhys / MB, status.ullTotalPhys / MB),
        (status.ullAvailPageFile / MB, status.ullTotalPageFile / MB),
    ))
}

#[cfg(test)]
mod win_process_memory_tests {
    use super::*;

    const MB: usize = 1024 * 1024;

    /// O número do Gerenciador de Tarefas: a memória privada, não o working
    /// set inteiro (o caso do dono: 4 GB no app, 1,2 GB no Gerenciador).
    #[test]
    fn the_reading_is_the_private_working_set() {
        assert_eq!(memory_reading_mb(Some(1229 * MB), 4096 * MB), 1229);
    }

    /// Windows sem a memória privada: cai para o working set inteiro.
    #[test]
    fn without_the_private_number_it_falls_back_to_the_working_set() {
        assert_eq!(memory_reading_mb(None, 4096 * MB), 4096);
        assert_eq!(memory_reading_mb(Some(0), 4096 * MB), 4096, "0 private bytes = not supported");
        assert_eq!(memory_reading_mb(Some(0), 0), 0);
    }

    /// O formato antigo é o começo do novo (a queda para o tamanho antigo
    /// depende disso).
    #[test]
    fn the_old_counters_are_the_start_of_the_new_ones() {
        let offset = std::mem::offset_of!(ProcessMemoryCountersEx2, private_usage);
        assert_eq!(offset as u32, PROCESS_MEMORY_COUNTERS_SIZE);
        if cfg!(target_pointer_width = "64") {
            assert_eq!(PROCESS_MEMORY_COUNTERS_SIZE, 72);
            assert_eq!(std::mem::size_of::<ProcessMemoryCountersEx2>(), 96);
        }
    }

    /// Leitura de verdade, no próprio processo de teste: com o acesso mínimo
    /// dá a memória privada, menor ou igual ao working set inteiro.
    #[test]
    fn the_own_process_reads_with_the_minimal_access() {
        use windows_sys::Win32::System::Threading::PROCESS_QUERY_LIMITED_INFORMATION;
        let (private_ws, working_set) =
            read_process_memory_with(std::process::id(), PROCESS_QUERY_LIMITED_INFORMATION).expect("read");
        let private_ws = private_ws.expect("Windows 10 1809+ gives the private working set");
        assert!(private_ws > 0);
        assert!(private_ws <= working_set);
        assert!(get_process_memory_mb(std::process::id()).is_some());
        assert_eq!(get_process_memory_mb(0), None);
    }
}

#[cfg(test)]
mod win_windowing_tests {
    use super::*;

    // Only the pure geometry is covered: `most_common_size` and `compute_grid`
    // together are everything `arrange_roblox_grid` decides before it calls
    // MoveWindow. Enumeration and window moving need a live desktop.

    fn win(x: i32, y: i32, w: i32, h: i32) -> RobloxWin {
        RobloxWin {
            hwnd: 0,
            pid: 0,
            x,
            y,
            w,
            h,
        }
    }

    fn monitor(index: usize, x: i32, y: i32, width: i32, height: i32) -> MonitorInfoDto {
        MonitorInfoDto {
            index,
            x,
            y,
            width,
            height,
            primary: index == 1,
            display: Some(index as u32),
        }
    }

    // ── most_common_size ───────────────────────────────────────────────────

    #[test]
    fn most_common_size_picks_the_modal_window_size() {
        let wins = vec![
            win(0, 0, 800, 600),
            win(0, 0, 800, 600),
            win(0, 0, 1280, 720),
        ];
        assert_eq!(most_common_size(&wins), (800, 600));
    }

    #[test]
    fn most_common_size_breaks_ties_with_the_largest_area() {
        let wins = vec![
            win(0, 0, 800, 600),
            win(0, 0, 1280, 720),
            win(0, 0, 640, 480),
        ];
        assert_eq!(most_common_size(&wins), (1280, 720));
    }

    #[test]
    fn most_common_size_falls_back_to_800x600_for_no_windows() {
        assert_eq!(most_common_size(&[]), (800, 600));
    }

    #[test]
    fn most_common_size_returns_the_only_size_when_all_windows_match() {
        let wins = vec![win(0, 0, 1920, 1080); 5];
        assert_eq!(most_common_size(&wins), (1920, 1080));
    }

    // ── compute_grid ───────────────────────────────────────────────────────

    #[test]
    fn compute_grid_lays_cells_out_left_to_right_then_top_to_bottom() {
        // 1000x1000 monitor, 400x400 windows, gap 10 on every side: 2 columns
        // (10 + 400 + 10 + 400 + 10 = 830), the block of 810 centered → 95.
        let monitors = vec![monitor(1, 0, 0, 1000, 1000)];
        let cells = compute_grid(&monitors, 400, 400, 4, centered(10));

        assert_eq!(cells.len(), 4);
        assert_eq!((cells[0].x, cells[0].y), (95, 95));
        assert_eq!((cells[1].x, cells[1].y), (505, 95));
        assert_eq!((cells[2].x, cells[2].y), (95, 505));
        assert_eq!((cells[3].x, cells[3].y), (505, 505));
    }

    /// Pedido do dono (14/11/2026, 2560 de largura): 4 janelas de 520 ficavam
    /// no meio com ~210 px vazios de cada lado. Com `Start` (o padrão) a grade
    /// começa no canto de cima à esquerda, com o gap de margem.
    #[test]
    fn the_default_grid_starts_at_the_top_left_with_the_gap_as_the_margin() {
        let monitors = vec![monitor(1, 0, 0, 2560, 1392)];
        let gap = GridGap::from(20);
        assert_eq!(gap.align, GridAlign::Start, "start is the default");
        let cells = compute_grid(&monitors, 520, 420, 6, gap);
        let xy: Vec<(i32, i32)> = cells.iter().map(|c| (c.x, c.y)).collect();
        // (2560 - 20) / 540 = 4 colunas: da esquerda para a direita, e a quinta
        // janela abre a segunda linha na esquerda.
        assert_eq!(xy, vec![(20, 20), (560, 20), (1100, 20), (1640, 20), (20, 460), (560, 460)]);
        // A sobra fica toda à direita (2560 - 2160 = 400), não 210 de cada lado.
        assert_eq!(2560 - (1640 + 520), 400);
        // Centralizado, o mesmo bloco fica no meio.
        let mid = compute_grid(&monitors, 520, 420, 4, centered(20));
        assert_eq!(mid[0].x, (2560 - (4 * 520 + 3 * 20)) / 2);
    }

    #[test]
    fn the_start_grid_honours_the_monitor_origin_and_the_next_monitor() {
        let monitors = vec![monitor(1, -1920, 120, 1000, 1000), monitor(2, 2000, 0, 1000, 1000)];
        let cells = compute_grid(&monitors, 400, 400, 6, 10);
        let xy: Vec<(i32, i32)> = cells.iter().map(|c| (c.x, c.y)).collect();
        assert_eq!(
            xy,
            vec![(-1910, 130), (-1500, 130), (-1910, 540), (-1500, 540), (2010, 10), (2420, 10)]
        );
    }

    /// Com a moldura do Roblox, o gap de margem conta da parte visível.
    #[test]
    fn the_start_grid_margin_is_measured_on_the_visible_frame() {
        let frame = FrameMargins { left: 7, top: 0, right: 7, bottom: 7 };
        let monitors = vec![monitor(1, 0, 0, 1000, 1000)];
        let cells = compute_grid(&monitors, 414, 407, 4, GridGap { gap: 20, frame, align: GridAlign::Start });
        assert_eq!((cells[0].x + 7, cells[0].y), (20, 20));
        assert_eq!(cells[1].x + 7 - (cells[0].x + 414 - 7), 20);
    }

    /// A prévia e o checkup leem o mesmo valor: `center` centraliza, o resto
    /// começa no canto.
    #[test]
    fn grid_align_reads_the_saved_value() {
        assert_eq!(GridAlign::from_setting("center"), GridAlign::Center);
        assert_eq!(GridAlign::from_setting(" Center "), GridAlign::Center);
        assert_eq!(GridAlign::from_setting("start"), GridAlign::Start);
        assert_eq!(GridAlign::from_setting(""), GridAlign::Start);
        assert_eq!(GridAlign::from_setting("left"), GridAlign::Start);
    }

    #[test]
    fn compute_grid_never_returns_more_cells_than_requested() {
        let monitors = vec![monitor(1, 0, 0, 1000, 1000)];
        for count in 0..=4 {
            assert_eq!(compute_grid(&monitors, 400, 400, count, 10).len(), count);
        }
    }

    #[test]
    fn compute_grid_stops_when_the_monitor_runs_out_of_room() {
        // Only 4 cells fit; asking for 10 yields 4.
        let monitors = vec![monitor(1, 0, 0, 1000, 1000)];
        assert_eq!(compute_grid(&monitors, 400, 400, 10, 10).len(), 4);
    }

    #[test]
    fn compute_grid_honours_the_monitor_origin() {
        let monitors = vec![monitor(1, -1920, 120, 1000, 1000)];
        let cells = compute_grid(&monitors, 400, 400, 2, centered(10));
        assert_eq!((cells[0].x, cells[0].y), (-1825, 215));
        assert_eq!((cells[1].x, cells[1].y), (-1415, 215));
    }

    #[test]
    fn compute_grid_continues_onto_the_next_monitor() {
        // First monitor fits exactly one cell, second takes the remainder.
        let monitors = vec![
            monitor(1, 0, 0, 500, 500),
            monitor(2, 2000, 0, 1000, 1000),
        ];
        let cells = compute_grid(&monitors, 400, 400, 3, centered(10));

        assert_eq!(cells.len(), 3);
        assert_eq!((cells[0].x, cells[0].y), (50, 50));
        assert_eq!((cells[1].x, cells[1].y), (2095, 95));
        assert_eq!((cells[2].x, cells[2].y), (2505, 95));
    }

    #[test]
    fn compute_grid_skips_a_monitor_too_small_for_even_one_window() {
        let monitors = vec![
            monitor(1, 0, 0, 200, 200), // 400x400 cannot fit
            monitor(2, 1000, 0, 1000, 1000),
        ];
        let cells = compute_grid(&monitors, 400, 400, 2, centered(10));
        assert_eq!(cells.len(), 2);
        assert_eq!((cells[0].x, cells[0].y), (1095, 95));
        assert_eq!((cells[1].x, cells[1].y), (1505, 95));
    }

    #[test]
    fn compute_grid_returns_nothing_when_the_windows_are_larger_than_every_monitor() {
        let monitors = vec![monitor(1, 0, 0, 800, 600)];
        assert!(compute_grid(&monitors, 1920, 1080, 4, 10).is_empty());
    }

    #[test]
    fn compute_grid_returns_nothing_without_monitors() {
        assert!(compute_grid(&[], 400, 400, 4, 10).is_empty());
    }

    #[test]
    fn compute_grid_with_a_zero_gap_still_leaves_no_overlap() {
        let monitors = vec![monitor(1, 0, 0, 800, 800)];
        let cells = compute_grid(&monitors, 400, 400, 4, 0);
        assert_eq!(cells.len(), 4);
        assert_eq!((cells[0].x, cells[0].y), (0, 0));
        assert_eq!((cells[1].x, cells[1].y), (400, 0));
        assert_eq!((cells[2].x, cells[2].y), (0, 400));
        assert_eq!((cells[3].x, cells[3].y), (400, 400));

        // No two cells of the same size may overlap.
        for (i, a) in cells.iter().enumerate() {
            for b in cells.iter().skip(i + 1) {
                let overlaps_x = a.x < b.x + 400 && b.x < a.x + 400;
                let overlaps_y = a.y < b.y + 400 && b.y < a.y + 400;
                assert!(!(overlaps_x && overlaps_y), "cells overlap");
            }
        }
    }

    /// Relato do Discord (31/10/2026): gap 0 com a moldura do Roblox ainda
    /// deixava espaço entre as janelas — a borda invisível de redimensionar
    /// (7 px dos lados e embaixo). O gap vale entre as partes visíveis.
    #[test]
    fn the_gap_is_measured_between_the_visible_frames() {
        let frame = FrameMargins { left: 7, top: 0, right: 7, bottom: 7 };
        let monitors = vec![monitor(1, 0, 0, 1000, 1000)];
        // Janela de 414x407 = 400x400 visíveis.
        let visible = |c: &GridCell| (c.x + 7, c.y, c.x + 414 - 7, c.y + 407 - 7);
        for gap in [0, 10] {
            let cells = compute_grid(&monitors, 414, 407, 16, GridGap { frame, ..centered(gap) });
            assert_eq!(cells.len(), 4, "gap {gap}");
            let v: Vec<_> = cells.iter().map(visible).collect();
            // O bloco centralizado: a mesma margem dos dois lados, e ao menos o gap.
            assert_eq!(v[0].0, 1000 - v[1].2, "gap {gap}: left and right margins");
            assert_eq!(v[0].1, 1000 - v[2].3, "gap {gap}: top and bottom margins");
            assert!(v[0].0 >= gap && v[0].1 >= gap, "gap {gap}: margin below the gap");
            assert_eq!(v[1].0 - v[0].2, gap, "gap {gap}: between columns");
            assert_eq!(v[2].1 - v[0].3, gap, "gap {gap}: between rows");
            assert!(v.iter().all(|r| r.2 <= 1000 && r.3 <= 1000), "gap {gap}: left the monitor");
        }
        // Sem borda invisível (sem moldura), nada muda.
        assert_eq!(
            compute_grid(&monitors, 400, 400, 4, centered(0)),
            compute_grid(&monitors, 400, 400, 4, centered(0))
        );
        // O "melhor tamanho" também conta a borda: 2x2 em 1000x1000 com gap 0.
        let best = best_fit_cell(&monitors, GridGap { frame, ..GridGap::from(0) }, 4, &[]).expect("fits");
        assert_eq!(compute_grid(&monitors, best.0, best.1, 4, GridGap { frame, ..GridGap::from(0) }).len(), 4);
        assert!(best.0 - 14 >= 495, "the visible cell should fill the monitor: {best:?}");
    }

    /// Janela sem moldura (tela cheia do Roblox) numa grade com moldura fica só
    /// na parte visível da célula; com moldura, na célula inteira.
    #[test]
    fn a_window_without_a_frame_takes_only_the_visible_part_of_the_cell() {
        let frame = FrameMargins { left: 7, top: 0, right: 7, bottom: 7 };
        let cell = (393, 0, 414, 407);
        assert_eq!(rect_in_cell(cell, frame, frame), cell);
        assert_eq!(rect_in_cell(cell, frame, FrameMargins::default()), (400, 0, 400, 400));
        assert_eq!(rect_in_cell(cell, FrameMargins::default(), FrameMargins::default()), cell);
    }

    /// Janela de fora encostada na célula (gap 0) não a bloqueia: só as bordas
    /// invisíveis se cruzam.
    #[test]
    fn a_blocker_touching_a_cell_only_by_the_invisible_frame_does_not_block_it() {
        let frame = FrameMargins { left: 7, top: 0, right: 7, bottom: 7 };
        let slot = GridCell { x: 393, y: 0 };
        // A vizinha da esquerda, visível de 0 a 400; a célula começa em 400.
        let blocker = (-7, 0, 414, 407);
        assert!(slot_overlaps(&slot, (414, 407), blocker));
        let seen = visible_blockers(&[blocker], frame);
        assert!(!slot_overlaps(&slot, (414, 407), seen[0]));
        // Por cima de verdade continua bloqueando.
        let on_top = visible_blockers(&[(393, 0, 414, 407)], frame);
        assert!(slot_overlaps(&slot, (414, 407), on_top[0]));
    }

    #[test]
    fn a_larger_gap_fits_fewer_cells() {
        let monitors = vec![monitor(1, 0, 0, 1000, 1000)];
        let small_gap = compute_grid(&monitors, 400, 400, 16, 10).len();
        let large_gap = compute_grid(&monitors, 400, 400, 16, 150).len();
        assert_eq!(small_gap, 4);
        assert!(
            large_gap < small_gap,
            "a bigger gap should fit fewer cells ({} vs {})",
            large_gap,
            small_gap
        );
    }

    #[test]
    fn every_cell_stays_inside_its_monitor_work_area() {
        let monitors = vec![
            monitor(1, 0, 0, 1920, 1040),
            monitor(2, 1920, -200, 2560, 1400),
        ];
        let (w, h) = (640, 360);
        let cells = compute_grid(&monitors, w, h, 40, 12);
        assert!(!cells.is_empty());

        for cell in &cells {
            let inside = monitors.iter().any(|m| {
                cell.x >= m.x
                    && cell.y >= m.y
                    && cell.x + w <= m.x + m.width
                    && cell.y + h <= m.y + m.height
            });
            assert!(inside, "cell ({}, {}) escaped every monitor", cell.x, cell.y);
        }
    }

    #[test]
    fn monitor_info_dto_serializes_its_fields() {
        let json = serde_json::to_value(monitor(1, -100, 0, 1920, 1080)).unwrap();
        assert_eq!(json["index"], 1);
        assert_eq!(json["display"], 1);
        assert_eq!(json["x"], -100);
        assert_eq!(json["width"], 1920);
        assert_eq!(json["height"], 1080);
        assert_eq!(json["primary"], true);
    }
}

#[cfg(test)]
mod win_grid_auto_fit_tests {
    use super::*;

    // "Melhor tamanho em cada monitor" (General.GridAutoFit, pedido do dono em
    // 26/10/2026): ele chutava largura e altura até achar o maior tamanho em que
    // todas as contas cabiam. A célula sai da conta: a maior, em formato
    // deitado (entre 4:3 e 16:9), em que `count` janelas cabem com o gap.

    fn monitor(index: usize, x: i32, y: i32, width: i32, height: i32) -> MonitorInfoDto {
        MonitorInfoDto { index, display: Some(index as u32), x, y, width, height, primary: index == 1 }
    }

    fn fits(monitors: &[MonitorInfoDto], cell: (i32, i32), gap: i32, count: usize, blockers: &[(i32, i32, i32, i32)]) -> bool {
        free_grid_slots(monitors, cell, gap, blockers).len() >= count
    }

    #[test]
    fn one_window_takes_the_whole_monitor() {
        let m = [monitor(1, 0, 0, 1920, 1080)];
        assert_eq!(best_fit_cell(&m, 0, 1, &[]), Some((1920, 1080)));
    }

    #[test]
    fn four_windows_on_one_monitor_make_the_largest_two_by_two() {
        let m = [monitor(1, 0, 0, 1920, 1080)];
        let cell = best_fit_cell(&m, 20, 4, &[]).expect("fits");
        // Gap nas quatro bordas: (1080 - 3*20) / 2 = 510 de altura, 16:9.
        assert_eq!(cell, (906, 509));
        assert!(fits(&m, cell, 20, 4, &[]));
    }

    #[test]
    fn the_cell_is_the_largest_that_fits_and_one_pixel_more_does_not() {
        let m = [monitor(1, 0, 0, 2560, 1400), monitor(2, 2560, 0, 1920, 1040)];
        for count in [2usize, 3, 5, 7, 9, 12, 16] {
            let (w, h) = best_fit_cell(&m, 20, count, &[]).expect("fits");
            assert!(fits(&m, (w, h), 20, count, &[]), "{count} windows must fit in {w}x{h}");
            let ratio = w as f64 / h as f64;
            assert!((4.0 / 3.0 - 0.01..=16.0 / 9.0 + 0.01).contains(&ratio), "{count}: {w}x{h} is not landscape");
            // Uma célula maior no mesmo formato já não cabe.
            let bigger = (w + 2, ((w + 2) as i64 * h as i64 / w as i64) as i32 + 1);
            assert!(!fits(&m, bigger, 20, count, &[]), "{count}: {w}x{h} was not the largest");
        }
    }

    #[test]
    fn more_windows_never_get_a_bigger_cell() {
        let m = [monitor(1, 0, 0, 2560, 1400)];
        let mut last = i64::MAX;
        for count in 1..=30 {
            let (w, h) = best_fit_cell(&m, 10, count, &[]).expect("fits");
            let area = w as i64 * h as i64;
            assert!(area <= last, "{count} windows got a bigger cell than {}", count - 1);
            last = area;
        }
    }

    #[test]
    fn a_window_outside_the_grid_is_left_room() {
        let m = [monitor(1, 0, 0, 1920, 1080)];
        // A principal com tamanho próprio no canto esquerdo.
        let blockers = [(0, 0, 960, 1080)];
        let cell = best_fit_cell(&m, 0, 2, &blockers).expect("fits");
        assert!(fits(&m, cell, 0, 2, &blockers));
        assert!(cell.0 <= 960);
    }

    #[test]
    fn nothing_to_arrange_or_no_room_gives_none() {
        let m = [monitor(1, 0, 0, 1920, 1080)];
        assert_eq!(best_fit_cell(&m, 10, 0, &[]), None);
        assert_eq!(best_fit_cell(&[], 10, 3, &[]), None);
        // Abaixo do piso da célula pequena (200x200) não serve.
        assert_eq!(best_fit_cell(&[monitor(1, 0, 0, 800, 600)], 10, 40, &[]), None);
    }

    #[test]
    fn auto_fit_implies_cells_smaller_than_the_roblox_minimum() {
        let style = GridWindowStyle { allow_small: false, borderless: false, auto_fit: true, align: GridAlign::Start, cover_taskbar: false, keep_landscape: false };
        assert!(style.small_cells());
        assert!(!GridWindowStyle::default().small_cells());
    }
}

#[cfg(test)]
mod win_grid_fill_tests {
    use super::*;

    // Item 7 da referência (dono, 06/12/2026): o "melhor tamanho" enche a área
    // inteira por padrão — sem margem embaixo, respeitando a barra de tarefas
    // (`General.GridCoverTaskbar`). "Manter deitadas" (`GridKeepLandscape`) é a
    // regra de antes.

    fn monitor(index: usize, x: i32, y: i32, width: i32, height: i32) -> MonitorInfoDto {
        MonitorInfoDto { index, display: Some(index as u32), x, y, width, height, primary: index == 1 }
    }

    /// As células que a grade usaria (`layout_slots`, a mesma do botão e do
    /// launch) com a célula do melhor tamanho, como retângulos `(x, y, r, b)`.
    fn placed(m: &[MonitorInfoDto], gap: i32, count: usize, blockers: &[(i32, i32, i32, i32)]) -> Vec<(i32, i32, i32, i32)> {
        let cell = auto_fit_cell(m, gap, count, blockers, false).expect("fits");
        let slots = layout_slots(m, cell, gap, blockers);
        assert!(slots.len() >= count, "{count} windows need {count} cells, got {}", slots.len());
        slots.iter().take(count).map(|s| (s.x, s.y, s.x + cell.0, s.y + cell.1)).collect()
    }

    /// A união das células cobre a área de ponta a ponta (± `slack` px do
    /// arredondamento da divisão inteira) e nada sai dela.
    fn assert_fills(cells: &[(i32, i32, i32, i32)], area: (i32, i32, i32, i32), slack: i32, what: &str) {
        let (ax, ay, aw, ah) = area;
        let left = cells.iter().map(|c| c.0).min().unwrap();
        let top = cells.iter().map(|c| c.1).min().unwrap();
        let right = cells.iter().map(|c| c.2).max().unwrap();
        let bottom = cells.iter().map(|c| c.3).max().unwrap();
        assert_eq!((left, top), (ax, ay), "{what}: the grid must start at the corner of the area");
        assert!(right <= ax + aw && right >= ax + aw - slack, "{what}: right edge {right}, area ends at {}", ax + aw);
        assert!(bottom <= ay + ah && bottom >= ay + ah - slack, "{what}: bottom edge {bottom}, area ends at {}", ay + ah);
    }

    #[test]
    fn six_accounts_fill_edge_to_edge() {
        let m = [monitor(1, 0, 0, 1920, 1040)];
        let cells = placed(&m, 0, 6, &[]);
        // 3 colunas × 2 linhas de 640×520.
        assert_eq!(auto_fit_cell(&m, 0, 6, &[], false), Some((640, 520)));
        assert_eq!(cells[0], (0, 0, 640, 520));
        assert_eq!(cells[5], (1280, 520, 1920, 1040));
        let big = [monitor(1, 0, 0, 2560, 1392)];
        assert_eq!(auto_fit_cell(&big, 0, 6, &[], false), Some((853, 696)));
        assert_fills(&placed(&big, 0, 6, &[]), (0, 0, 2560, 1392), 3, "2560x1392");
    }

    #[test]
    fn fill_covers_the_work_area_for_n_windows() {
        let m = [monitor(1, 0, 0, 1920, 1040)];
        for n in 1..=12usize {
            let cells = placed(&m, 0, n, &[]);
            let cols = cells.iter().map(|c| c.0).collect::<std::collections::BTreeSet<_>>().len() as i32;
            let rows = cells.iter().map(|c| c.1).collect::<std::collections::BTreeSet<_>>().len() as i32;
            assert_fills(&cells, (0, 0, 1920, 1040), cols.max(rows), &format!("{n} windows"));
        }
    }

    #[test]
    fn cover_taskbar_fills_the_full_monitor() {
        // Monitor 1920×1080 com a barra de 40 px embaixo.
        let rect = |l, t, r, b| RECT { left: l, top: t, right: r, bottom: b };
        let raw = vec![(rect(0, 0, 1920, 1040), rect(0, 0, 1920, 1080), true, Some(1))];
        let full = grid_monitors_from_rects(raw.clone(), true);
        let work = grid_monitors_from_rects(raw, false);
        assert_eq!(placed(&full, 0, 6, &[]).iter().map(|c| c.3).max(), Some(1080));
        assert_eq!(placed(&work, 0, 6, &[]).iter().map(|c| c.3).max(), Some(1040));
    }

    #[test]
    fn fill_covers_a_work_area_with_left_taskbar() {
        let m = [monitor(1, 48, 0, 1872, 1080)];
        let cells = placed(&m, 0, 6, &[]);
        assert_eq!(cells[0].0, 48);
        assert_eq!(cells.iter().map(|c| c.2).max(), Some(1920));
        assert_fills(&cells, (48, 0, 1872, 1080), 3, "left taskbar");
    }

    #[test]
    fn fill_covers_a_work_area_with_top_taskbar() {
        let m = [monitor(1, 0, 40, 1920, 1040)];
        let cells = placed(&m, 0, 6, &[]);
        assert_eq!(cells[0].1, 40);
        assert_fills(&cells, (0, 40, 1920, 1040), 3, "top taskbar");
    }

    #[test]
    fn fill_covers_a_scaled_work_area() {
        // 125% (área em pixels lógicos de 1920×1080) e 150% (2560×1440 físico).
        for area in [(0, 0, 1536, 816), (0, 0, 2560, 1392)] {
            let m = [monitor(1, area.0, area.1, area.2, area.3)];
            assert_fills(&placed(&m, 0, 6, &[]), area, 3, &format!("{area:?}"));
        }
    }

    #[test]
    fn fill_handles_a_monitor_at_negative_x() {
        let m = [monitor(1, -1920, 0, 1920, 1040)];
        let cells = placed(&m, 0, 6, &[]);
        assert!(cells.iter().all(|c| c.0 >= -1920 && c.2 <= 0), "a window left the monitor: {cells:?}");
        assert_fills(&cells, (-1920, 0, 1920, 1040), 3, "negative x");
    }

    #[test]
    fn two_monitors_still_split_windows_across_both() {
        let m = [monitor(1, 0, 0, 1920, 1040), monitor(2, 1920, 0, 1920, 1040)];
        let cells = placed(&m, 0, 6, &[]);
        let on_first: Vec<_> = cells.iter().copied().filter(|c| c.2 <= 1920).collect();
        let on_second: Vec<_> = cells.iter().copied().filter(|c| c.0 >= 1920).collect();
        assert_eq!(on_first.len() + on_second.len(), 6, "a window straddles the monitors: {cells:?}");
        assert!(!on_first.is_empty() && !on_second.is_empty(), "both monitors take windows: {cells:?}");
        // O primeiro monitor enche de ponta a ponta; o segundo leva o resto,
        // nas mesmas células, sem sair dele.
        assert_fills(&on_first, (0, 0, 1920, 1040), 3, "first");
        assert!(on_second.iter().all(|c| c.2 <= 3840 && c.3 <= 1040), "second: {on_second:?}");
    }

    #[test]
    fn a_blocker_is_still_left_room() {
        let m = [monitor(1, 0, 0, 1920, 1080)];
        // A principal com tamanho próprio na metade esquerda.
        let blockers = [(0, 0, 960, 1080)];
        let cells = placed(&m, 0, 2, &blockers);
        for c in &cells {
            assert!(c.0 >= 960, "a cell went under the main window: {c:?}");
            assert!(c.2 <= 1920 && c.3 <= 1080, "a cell left the monitor: {c:?}");
        }
    }

    #[test]
    fn a_gap_and_a_frame_still_work() {
        let m = [monitor(1, 0, 0, 1920, 1040)];
        let gap = GridGap { gap: 10, frame: FrameMargins { left: 7, top: 0, right: 7, bottom: 7 }, align: GridAlign::Start };
        let cell = auto_fit_cell(&m, gap, 6, &[], false).expect("fits");
        // Parte visível: (1920 - 4*10)/3 × (1040 - 3*10)/2.
        assert_eq!((cell.0 - 14, cell.1 - 7), (626, 505));
        assert_eq!(free_grid_slots(&m, cell, gap, &[]).len(), 6);
    }

    #[test]
    fn keep_landscape_keeps_todays_cells() {
        let m = [monitor(1, 0, 0, 2560, 1400), monitor(2, 2560, 0, 1920, 1040)];
        for count in [2usize, 3, 5, 7, 9, 12, 16] {
            assert_eq!(auto_fit_cell(&m, 20, count, &[], true), best_fit_cell(&m, 20, count, &[]), "{count}");
        }
        // E a regra de antes deixa margem embaixo com 6 contas; a nova, não.
        let one = [monitor(1, 0, 0, 1920, 1040)];
        let (w, h) = auto_fit_cell(&one, 0, 6, &[], true).expect("fits");
        assert!(w as f64 / h as f64 >= 4.0 / 3.0 - 0.01, "landscape: {w}x{h}");
        assert!(h * 2 < 1040, "the old rule leaves a margin: {w}x{h}");
    }

    #[test]
    fn keep_landscape_defaults_to_off_when_missing() {
        assert!(!GridWindowStyle::default().keep_landscape);
    }

    #[test]
    fn nothing_to_arrange_or_no_room_gives_none() {
        let m = [monitor(1, 0, 0, 1920, 1080)];
        assert_eq!(best_fill_cell(&m, 10, 0, &[]), None);
        assert_eq!(best_fill_cell(&[], 10, 3, &[]), None);
        assert_eq!(best_fill_cell(&[monitor(1, 0, 0, 800, 600)], 10, 40, &[]), None);
    }
}

#[cfg(test)]
mod win_grid_slot_tests {
    use super::*;

    // A grade por células fixas: a janela nova pega a primeira célula livre e
    // nenhuma janela já aberta se mexe.

    fn monitor(index: usize, x: i32, y: i32, width: i32, height: i32) -> MonitorInfoDto {
        MonitorInfoDto {
            index,
            x,
            y,
            width,
            height,
            primary: index == 1,
            display: Some(index as u32),
        }
    }

    fn slots_1000() -> Vec<GridCell> {
        // 1000x1000, células 400x400, gap 10 (centralizadas): (95,95) (505,95)
        // (95,505) (505,505).
        grid_slots(&[monitor(1, 0, 0, 1000, 1000)], 400, 400, centered(10))
    }

    #[test]
    fn grid_slots_are_every_cell_that_fits_the_monitors_in_order() {
        let slots = slots_1000();
        let xy: Vec<(i32, i32)> = slots.iter().map(|c| (c.x, c.y)).collect();
        assert_eq!(xy, vec![(95, 95), (505, 95), (95, 505), (505, 505)]);

        let two = grid_slots(
            &[monitor(1, 0, 0, 500, 500), monitor(2, 2000, 0, 1000, 500)],
            400,
            400,
            centered(10),
        );
        let xy: Vec<(i32, i32)> = two.iter().map(|c| (c.x, c.y)).collect();
        assert_eq!(xy, vec![(50, 50), (2095, 50), (2505, 50)]);
    }

    #[test]
    fn grid_slots_refuse_a_degenerate_cell() {
        assert!(grid_slots(&[monitor(1, 0, 0, 1000, 1000)], 0, 400, 10).is_empty());
        assert!(grid_slots(&[monitor(1, 0, 0, 1000, 1000)], 400, -1, 10).is_empty());
    }

    // Relato (23/10/2026): com as janelas organizadas e minimizadas, duas contas
    // abertas à mão caíam nas células 0 e 1 — as das minimizadas — e, ao
    // restaurar, tudo ficava por cima. A janela minimizada ocupa a célula do
    // retângulo que ela volta a ter ao restaurar.

    fn robloxwin(x: i32, y: i32, w: i32, h: i32) -> RobloxWin {
        RobloxWin { hwnd: 0, pid: 0, x, y, w, h }
    }

    // Relato do Discord (25/10/2026): mais janelas do que cabem no tamanho
    // mínimo do Roblox → a grade dava a volta e empilhava.

    #[test]
    fn the_cell_shrinks_until_every_window_fits() {
        let monitors = [monitor(1, 0, 0, 2560, 1392)];
        // 816x639 + gap 8: 3 x 2 = 6 células.
        assert_eq!(grid_slots(&monitors, 816, 639, 8).len(), 6);
        assert_eq!(cell_that_fits(&monitors, (816, 639), 8, 6, &[]), Some((816, 639)));
        let (w, h) = cell_that_fits(&monitors, (816, 639), 8, 8, &[]).expect("fits smaller");
        assert!(w < 816 && h < 639, "{w}x{h}");
        assert!(grid_slots(&monitors, w, h, 8).len() >= 8);
        // A mesma proporção.
        assert!(((w as f64 / h as f64) - 816.0 / 639.0).abs() < 0.01);
    }

    #[test]
    fn it_gives_up_below_the_smallest_cell() {
        let tiny = [monitor(1, 0, 0, 400, 400)];
        assert_eq!(cell_that_fits(&tiny, (816, 639), 8, 50, &[]), None);
    }

    #[test]
    fn a_grid_with_no_free_cell_is_full() {
        let slots = slots_1000();
        let all = [(10, 10, 400, 400), (420, 10, 400, 400), (10, 420, 400, 400), (420, 420, 400, 400)];
        assert!(grid_is_full(&slots, (400, 400), &all, &[]));
        assert!(!grid_is_full(&slots, (400, 400), &all[..3], &[]));
        // Célula coberta por uma janela fora da grade também conta.
        assert!(grid_is_full(&slots, (400, 400), &all[..3], &[(420, 420, 400, 400)]));
    }

    #[test]
    fn minimized_windows_join_the_visible_ones_in_reading_order() {
        let visible = vec![robloxwin(420, 10, 400, 400)];
        let minimized = vec![robloxwin(10, 420, 400, 400), robloxwin(10, 10, 400, 400)];
        let all = grid_windows(visible, minimized);
        let xy: Vec<(i32, i32)> = all.iter().map(|w| (w.x, w.y)).collect();
        assert_eq!(xy, vec![(10, 10), (420, 10), (10, 420)]);
    }

    #[test]
    fn a_minimized_window_still_occupies_its_slot() {
        let visible = vec![robloxwin(10, 10, 400, 400)];
        let minimized = vec![robloxwin(420, 10, 400, 400)];
        let all = grid_windows(visible, minimized);
        let occupants: Vec<(i32, i32, i32, i32)> = all.iter().map(|w| (w.x, w.y, w.w, w.h)).collect();
        // A nova janela não pode cair na célula 1, onde a minimizada volta.
        assert_eq!(pick_grid_slot(&slots_1000(), (400, 400), &occupants, &[]), Some(2));
    }

    #[test]
    fn workspace_coordinates_are_shifted_by_the_taskbar_edge() {
        // Barra de tarefas embaixo: a área de trabalho começa em (0, 0).
        assert_eq!(workspace_offset((0, 0), (0, 0)), (0, 0));
        // Barra no topo (48 px) e à esquerda (60 px).
        assert_eq!(workspace_offset((0, 48), (0, 0)), (0, 48));
        assert_eq!(workspace_offset((60, 0), (0, 0)), (60, 0));
        // Monitor principal que não começa em (0, 0).
        assert_eq!(workspace_offset((-1920, 48), (-1920, 0)), (0, 48));
    }

    #[test]
    fn screen_and_workspace_rects_round_trip() {
        let offset = (0, 48);
        let workspace = (100, 20, 800, 600);
        let screen = workspace_to_screen(workspace, offset);
        assert_eq!(screen, (100, 68, 800, 600));
        assert_eq!(screen_to_workspace(screen, offset), workspace);
    }

    #[test]
    fn the_first_window_takes_the_first_slot() {
        assert_eq!(pick_grid_slot(&slots_1000(), (400, 400), &[], &[]), Some(0));
    }

    #[test]
    fn the_next_window_takes_the_first_free_slot() {
        let occupants = [(10, 10, 400, 400), (10, 420, 400, 400)];
        assert_eq!(pick_grid_slot(&slots_1000(), (400, 400), &occupants, &[]), Some(1));
    }

    /// A janela que o usuário arrastou um pouco continua ocupando a célula
    /// enquanto o centro dela estiver lá dentro.
    #[test]
    fn a_window_nudged_inside_its_slot_still_occupies_it() {
        let occupants = [(60, 35, 400, 400)];
        assert_eq!(pick_grid_slot(&slots_1000(), (400, 400), &occupants, &[]), Some(1));
    }

    #[test]
    fn a_window_outside_every_slot_occupies_none() {
        let occupants = [(5000, 5000, 400, 400)];
        assert_eq!(pick_grid_slot(&slots_1000(), (400, 400), &occupants, &[]), Some(0));
    }

    /// Grade cheia: dá a volta e sobrepõe a partir da célula 0.
    #[test]
    fn a_full_grid_wraps_around_from_the_first_slot() {
        let full = [
            (10, 10, 400, 400),
            (420, 10, 400, 400),
            (10, 420, 400, 400),
            (420, 420, 400, 400),
        ];
        assert_eq!(pick_grid_slot(&slots_1000(), (400, 400), &full, &[]), Some(0));

        let mut fuller = full.to_vec();
        fuller.push((10, 10, 400, 400));
        assert_eq!(pick_grid_slot(&slots_1000(), (400, 400), &fuller, &[]), Some(1));
    }

    #[test]
    fn no_slots_means_no_placement() {
        assert_eq!(pick_grid_slot(&[], (400, 400), &[], &[]), None);
    }

    /// Teste real (03/10/2026): a principal de 1000x1000 fica fora da grade em
    /// (0,0); as alts de 816x638 não podem cair por cima dela.
    #[test]
    fn a_window_kept_out_of_the_grid_blocks_the_slots_under_it() {
        let slots = grid_slots(&[monitor(1, 0, 0, 2560, 1392)], 816, 638, centered(20));
        let main = [(0, 0, 1000, 1000)];
        let picked = pick_grid_slot(&slots, (816, 638), &[], &main).unwrap();
        assert_eq!((slots[picked].x, slots[picked].y), (1708, 48));
    }

    #[test]
    fn with_every_slot_blocked_the_grid_still_wraps_from_the_first() {
        let slots = slots_1000();
        let everything = [(0, 0, 1000, 1000)];
        assert_eq!(pick_grid_slot(&slots, (400, 400), &[], &everything), Some(0));
    }

    /// O Roblox não deixa a janela menor que ~800x600: com 520x420 na
    /// configuração, a célula tem de ser do tamanho que a janela ficou, senão as
    /// janelas se sobrepõem.
    #[test]
    fn the_cell_grows_to_the_size_the_window_really_took() {
        assert_eq!(grid_cell_size((536, 459), (816, 638), false), (816, 638));
        assert_eq!(grid_cell_size((1296, 759), (816, 638), false), (1296, 759));
        assert_eq!(grid_cell_size((900, 500), (816, 638), false), (900, 638));
    }

    #[test]
    fn manual_arrangement_skips_slots_under_windows_kept_out_of_the_grid() {
        let m = [monitor(1, 0, 0, 1000, 1000)];
        let free = layout_slots(&m, (400, 400), centered(10), &[(0, 0, 410, 410)]);
        let xy: Vec<(i32, i32)> = free.iter().map(|c| (c.x, c.y)).collect();
        assert_eq!(xy, vec![(505, 95), (95, 505), (505, 505)]);
        // Tudo bloqueado: usa a grade inteira em vez de não arrumar nada.
        assert_eq!(layout_slots(&m, (400, 400), 10, &[(0, 0, 1000, 1000)]).len(), 4);
    }

    #[test]
    fn manual_arrangement_wraps_around_the_slots() {
        assert_eq!(manual_slot(0, 4), 0);
        assert_eq!(manual_slot(3, 4), 3);
        assert_eq!(manual_slot(5, 4), 1);
    }

    #[test]
    fn selected_monitors_default_to_all_and_drop_invalid_indices() {
        let all = vec![monitor(1, 0, 0, 1920, 1080), monitor(2, 1920, 0, 1920, 1080)];
        let idx = |m: Vec<MonitorInfoDto>| m.iter().map(|m| m.index).collect::<Vec<_>>();
        assert_eq!(idx(selected_monitors(&all, &[])), vec![1, 2]);
        assert_eq!(idx(selected_monitors(&all, &[2])), vec![2]);
        assert_eq!(idx(selected_monitors(&all, &[0, 2, 7])), vec![2]);
        // Repetido não vira duas grades por cima uma da outra; a ordem é a da tela.
        assert_eq!(idx(selected_monitors(&all, &[2, 1, 2])), vec![1, 2]);
        // No PC do dono (13/11/2026): `GridMonitors=2,3` com dois monitores
        // mantém o 2; só índices que sumiram valem todos (como o cartão mostra),
        // e não "nenhum monitor" na grade do launch.
        assert_eq!(idx(selected_monitors(&all, &[3])), vec![1, 2]);
        assert_eq!(idx(selected_monitors(&all, &[2, 3])), vec![2]);
    }
}

#[cfg(test)]
mod win_grid_style_tests {
    use super::*;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        WS_CLIPCHILDREN, WS_MAXIMIZEBOX, WS_MINIMIZEBOX, WS_SYSMENU, WS_VISIBLE,
    };

    // ── célula menor que o mínimo ──────────────────────────────────────────

    #[test]
    fn with_small_windows_allowed_the_cell_keeps_the_requested_size() {
        // O Roblox levaria 520x420 a 816x638; com a opção, fica 520x420.
        assert_eq!(grid_cell_size((520, 420), (816, 638), true), (520, 420));
    }

    #[test]
    fn small_cells_never_go_below_what_the_grid_can_see() {
        assert_eq!(grid_cell_size((120, 90), (816, 638), true), (200, 200));
    }

    #[test]
    fn without_the_option_the_cell_still_grows_to_the_roblox_minimum() {
        assert_eq!(grid_cell_size((520, 420), (816, 638), false), (816, 638));
    }

    #[test]
    fn only_small_cells_skip_the_size_change_notice() {
        let base = SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER;
        assert_eq!(grid_swp_flags(false), base);
        assert_eq!(grid_swp_flags(true), base | SWP_NOSENDCHANGING);
        // Nunca rouba o foco de quem está jogando.
        assert_ne!(grid_swp_flags(true) & SWP_NOACTIVATE, 0);
        assert_ne!(grid_swp_flags(false) & SWP_NOACTIVATE, 0);
    }

    /// A olhada só encaixa a janela que acabou de voltar de minimizada na
    /// própria célula; não briga com quem arrastou ou redimensionou.
    #[test]
    fn the_grid_snaps_a_window_only_when_it_comes_back_from_minimized_at_its_cell() {
        assert_eq!(grid_cell_step(false, false, false, true, true), GridCellStep::Forget);
        assert_eq!(grid_cell_step(true, true, false, false, false), GridCellStep::MarkMinimized);
        assert_eq!(grid_cell_step(true, false, false, true, true), GridCellStep::Snap);
        // Voltou maximizada, ou a pessoa a arrastou antes de minimizar: fica.
        assert_eq!(grid_cell_step(true, false, true, true, true), GridCellStep::Keep);
        assert_eq!(grid_cell_step(true, false, false, true, false), GridCellStep::Keep);
        // Não estava minimizada: quem mudou o tamanho foi a pessoa.
        assert_eq!(grid_cell_step(true, false, false, false, true), GridCellStep::Keep);
    }

    /// A medida do mínimo só serve numa janela com moldura normal.
    #[test]
    fn only_a_resizable_framed_window_shows_the_minimum_size() {
        assert!(frame_enforces_min_size(WS_OVERLAPPEDWINDOW));
        assert!(!frame_enforces_min_size(WS_POPUP));
        assert!(!frame_enforces_min_size(WS_OVERLAPPEDWINDOW & !GRID_FRAME_BITS));
    }

    #[test]
    fn the_corner_of_the_cell_tolerates_a_couple_of_pixels() {
        assert!(is_at_cell(Some((100, 200, 800, 600)), (101, 198, 500, 400)));
        assert!(!is_at_cell(Some((110, 200, 800, 600)), (100, 200, 500, 400)));
        assert!(!is_at_cell(None, (100, 200, 500, 400)));
    }

    /// O tamanho da grade é o de duas ou mais janelas (ou da única aberta).
    #[test]
    fn the_cell_in_use_is_the_size_shared_by_the_grid_windows() {
        let at = |w, h| RobloxWin { hwnd: 0, pid: 0, x: 0, y: 0, w, h };
        assert_eq!(grid_cell_in_use(&[at(1272, 695)]), Some((1272, 695)));
        assert_eq!(grid_cell_in_use(&[at(1272, 695), at(1272, 695), at(816, 639)]), Some((1272, 695)));
        assert_eq!(grid_cell_in_use(&[at(900, 700), at(1000, 700), at(816, 639)]), None);
        assert_eq!(grid_cell_in_use(&[]), None);
    }

    /// Célula das outras mais larga e mais baixa que a da nova também conta
    /// como grade encolhida.
    #[test]
    fn a_grid_shrunk_in_one_dimension_counts_as_shrunk() {
        assert!(grid_already_shrunk((845, 461), (816, 639)));
        assert!(grid_already_shrunk((600, 450), (816, 639)));
        assert!(!grid_already_shrunk((816, 639), (816, 639)));
        assert!(!grid_already_shrunk((1000, 700), (816, 639)));
    }

    // ── sem moldura ────────────────────────────────────────────────────────

    #[test]
    fn borderless_removes_the_title_bar_and_the_border_only() {
        let roblox = WS_OVERLAPPEDWINDOW | WS_VISIBLE | WS_CLIPCHILDREN;
        let bare = borderless_style(roblox);
        assert_eq!(bare & WS_CAPTION, 0);
        assert_eq!(bare & WS_THICKFRAME, 0);
        assert_ne!(bare & WS_VISIBLE, 0);
        assert_ne!(bare & WS_CLIPCHILDREN, 0);
        // O botão da barra de tarefas continua minimizando.
        assert_ne!(bare & WS_MINIMIZEBOX, 0);
        assert_ne!(bare & WS_MAXIMIZEBOX, 0);
        assert_ne!(bare & WS_SYSMENU, 0);
    }

    #[test]
    fn restoring_gives_back_exactly_the_frame_the_window_had() {
        let roblox = WS_OVERLAPPEDWINDOW | WS_VISIBLE | WS_CLIPCHILDREN;
        assert_eq!(restored_frame_style(borderless_style(roblox), roblox), roblox);
        // Uma janela sem borda redimensionável não ganha uma.
        let fixed = (WS_OVERLAPPEDWINDOW & !WS_THICKFRAME) | WS_VISIBLE;
        let restored = restored_frame_style(borderless_style(fixed), fixed);
        assert_eq!(restored & WS_THICKFRAME, 0);
        assert_eq!(restored, fixed);
    }

    #[test]
    fn a_borderless_cell_is_not_mistaken_for_fullscreen() {
        let bare = borderless_style(WS_OVERLAPPEDWINDOW | WS_VISIBLE);
        let monitor = (0, 0, 1920, 1080);
        assert_eq!(window_mode(false, bare, (0, 0, 640, 480), monitor), WindowMode::Normal);
    }

    #[test]
    fn the_grid_options_are_off_by_default() {
        assert_eq!(
            GridWindowStyle::default(),
            GridWindowStyle {
                allow_small: false,
                borderless: false,
                auto_fit: false,
                align: GridAlign::Start,
                cover_taskbar: false,
                keep_landscape: false,
            }
        );
    }
}

#[cfg(test)]
mod win_client_window_tests {
    use super::*;
    use windows_sys::Win32::UI::WindowsAndMessaging::{WS_CLIPCHILDREN, WS_VISIBLE};

    // Só as decisões: medir e mover a janela de verdade precisa de um cliente
    // Roblox aberto.

    /// Janela típica do Windows 11 a 100%: 8 px de borda de cada lado, 31 px
    /// de barra de título.
    const OUTER: (i32, i32) = (536, 459);
    const CLIENT: (i32, i32) = (520, 420);

    #[test]
    fn a_window_whose_client_area_matches_the_xml_reveals_client_semantics() {
        assert_eq!(
            infer_size_semantics((520, 420), OUTER, CLIENT),
            Some(SizeSemantics::Client)
        );
    }

    #[test]
    fn a_window_whose_outer_size_matches_the_xml_reveals_outer_semantics() {
        assert_eq!(
            infer_size_semantics((536, 459), OUTER, CLIENT),
            Some(SizeSemantics::Outer)
        );
    }

    /// O caso do bug: o XML foi reescrito por outro cliente e a janela abriu
    /// com o tamanho de outra conta — ela não ensina nada.
    #[test]
    fn a_window_that_matches_neither_teaches_nothing() {
        assert_eq!(infer_size_semantics((1000, 1000), OUTER, CLIENT), None);
    }

    #[test]
    fn with_client_semantics_the_frame_is_added_on_top_of_the_size() {
        assert_eq!(
            outer_size_for_target((520, 420), SizeSemantics::Client, OUTER, CLIENT),
            (536, 459)
        );
        // A borda medida é a desta janela: com outro DPI ela é outra.
        assert_eq!(
            outer_size_for_target((520, 420), SizeSemantics::Client, (540, 469), (520, 420)),
            (540, 469)
        );
    }

    #[test]
    fn with_outer_semantics_the_size_is_the_window_rectangle() {
        assert_eq!(
            outer_size_for_target((520, 420), SizeSemantics::Outer, OUTER, CLIENT),
            (520, 420)
        );
    }

    #[test]
    fn the_learned_semantics_starts_as_client_area() {
        assert_eq!(SizeSemantics::from_u8(SizeSemantics::UNKNOWN), SizeSemantics::Client);
        assert_eq!(SizeSemantics::from_u8(SizeSemantics::Outer as u8), SizeSemantics::Outer);
    }

    // ── client_window_target ────────────────────────────────────────────────

    #[test]
    fn a_size_only_plan_keeps_the_window_where_it_is() {
        let target = client_window_target(
            (300, 200, 1016, 1039),
            (1000, 1000),
            Some((520, 420)),
            None,
            SizeSemantics::Client,
        );
        // Borda desta janela: 16 x 39.
        assert_eq!(target, (300, 200, 536, 459));
    }

    #[test]
    fn a_saved_rectangle_moves_the_window_and_the_size_still_comes_from_the_plan() {
        let target = client_window_target(
            (300, 200, 1016, 1039),
            (1000, 1000),
            Some((1000, 1000)),
            Some((-1910, 20, 700, 500)),
            SizeSemantics::Client,
        );
        assert_eq!(target, (-1910, 20, 1016, 1039));
    }

    #[test]
    fn a_saved_rectangle_without_a_size_restores_the_saved_size() {
        let target = client_window_target(
            (300, 200, 1016, 1039),
            (1000, 1000),
            None,
            Some((-1910, 20, 700, 500)),
            SizeSemantics::Client,
        );
        assert_eq!(target, (-1910, 20, 700, 500));
    }

    // ── tela cheia / maximizada ─────────────────────────────────────────────

    const MONITOR: (i32, i32, i32, i32) = (0, 0, 1920, 1080);

    #[test]
    fn a_maximized_window_is_left_alone() {
        assert!(is_fullscreen_like(true, WS_CAPTION, (0, 0, 1920, 1040), MONITOR));
    }

    #[test]
    fn a_captionless_window_covering_the_monitor_is_fullscreen() {
        assert!(is_fullscreen_like(false, 0, (0, 0, 1920, 1080), MONITOR));
    }

    #[test]
    fn a_normal_window_is_not_fullscreen() {
        assert!(!is_fullscreen_like(false, WS_CAPTION, (100, 100, 536, 459), MONITOR));
        // Sem barra de título, mas menor que o monitor: janela comum.
        assert!(!is_fullscreen_like(false, 0, (100, 100, 536, 459), MONITOR));
    }

    // ── sair da tela cheia herdada (03/10/2026) ─────────────────────────────

    /// Maximizada (com barra de título) e tela cheia do Roblox (sem barra,
    /// cobrindo o monitor) são coisas diferentes: só a segunda é tirada.
    #[test]
    fn the_window_mode_tells_maximized_from_fullscreen() {
        assert_eq!(window_mode(true, WS_CAPTION, (0, 0, 1920, 1040), MONITOR), WindowMode::Maximized);
        assert_eq!(window_mode(false, WS_POPUP, (0, 0, 1920, 1080), MONITOR), WindowMode::Fullscreen);
        // Popup maximizado cobrindo o monitor continua sendo tela cheia.
        assert_eq!(window_mode(true, WS_POPUP, (0, 0, 1920, 1080), MONITOR), WindowMode::Fullscreen);
        assert_eq!(window_mode(false, WS_OVERLAPPEDWINDOW, (100, 100, 536, 459), MONITOR), WindowMode::Normal);
        // Monitor da esquerda, com origem negativa.
        assert_eq!(
            window_mode(false, WS_POPUP, (-1920, 0, 1920, 1080), (-1920, 0, 1920, 1080)),
            WindowMode::Fullscreen
        );
    }

    #[test]
    fn leaving_fullscreen_only_when_the_plan_asks_and_once() {
        assert!(should_leave_fullscreen(true, WindowMode::Fullscreen, false));
        // Uma tentativa só: se o Roblox voltar para a tela cheia, o app não briga.
        assert!(!should_leave_fullscreen(true, WindowMode::Fullscreen, true));
        // Plano sem "em janela": a tela cheia é do jogador.
        assert!(!should_leave_fullscreen(false, WindowMode::Fullscreen, false));
        // Maximizada não é tela cheia herdada — o usuário (ou o Roblox dele) pôs.
        assert!(!should_leave_fullscreen(true, WindowMode::Maximized, false));
        assert!(!should_leave_fullscreen(true, WindowMode::Normal, false));
    }

    /// Com a grade, a janela maximizada volta ao normal — uma vez: se o Roblox
    /// (ou a pessoa) maximizar de novo depois, o app não briga.
    #[test]
    fn leaving_maximized_only_for_the_grid_and_once() {
        assert!(should_leave_maximized(true, WindowMode::Maximized, false));
        assert!(!should_leave_maximized(true, WindowMode::Maximized, true));
        assert!(!should_leave_maximized(false, WindowMode::Maximized, false));
        assert!(!should_leave_maximized(true, WindowMode::Normal, false));
        assert!(!should_leave_maximized(true, WindowMode::Fullscreen, false));
    }

    /// "Janela maximizada" da exceção: só a janela normal é maximizada, e uma
    /// vez — se a pessoa restaurar depois, o app não briga. Tela cheia ainda
    /// não: ela sai antes (`leave_fullscreen`) e a próxima olhada vê "normal".
    #[test]
    fn maximizing_only_a_normal_window_and_once() {
        assert!(should_maximize(true, WindowMode::Normal, false));
        assert!(!should_maximize(true, WindowMode::Normal, true));
        assert!(!should_maximize(false, WindowMode::Normal, false));
        assert!(!should_maximize(true, WindowMode::Maximized, false));
        assert!(!should_maximize(true, WindowMode::Fullscreen, false));
    }

    #[test]
    fn the_windowed_style_brings_back_the_frame_and_drops_the_popup() {
        let fullscreen = WS_POPUP | WS_VISIBLE | WS_CLIPCHILDREN;
        let windowed = windowed_style(fullscreen);
        assert_eq!(windowed & WS_POPUP, 0);
        assert_eq!(windowed & WS_OVERLAPPEDWINDOW, WS_OVERLAPPEDWINDOW);
        // O resto do estilo fica como estava.
        assert_eq!(windowed & (WS_VISIBLE | WS_CLIPCHILDREN), WS_VISIBLE | WS_CLIPCHILDREN);
    }

    const WORK: (i32, i32, i32, i32) = (0, 0, 1920, 1040);

    /// A janela sai da tela cheia já no tamanho do plano, centralizada na área
    /// de trabalho do monitor em que estava.
    #[test]
    fn the_window_leaves_fullscreen_at_the_planned_size_centered() {
        let rect = exit_fullscreen_rect(WORK, Some((520, 420)), SizeSemantics::Client, (16, 39));
        assert_eq!(rect, (692, 290, 536, 459));
        let outer = exit_fullscreen_rect(WORK, Some((520, 420)), SizeSemantics::Outer, (16, 39));
        assert_eq!((outer.2, outer.3), (520, 420));
    }

    #[test]
    fn without_a_planned_size_the_window_gets_a_modest_one() {
        let rect = exit_fullscreen_rect(WORK, None, SizeSemantics::Client, (16, 39));
        // 1280 x (1040 * 2/3), mais a borda.
        assert_eq!((rect.2, rect.3), (1296, 732));
        let small = exit_fullscreen_rect((0, 0, 1200, 900), None, SizeSemantics::Client, (0, 0));
        assert_eq!((small.2, small.3), (800, 600));
    }

    #[test]
    fn the_exit_rectangle_never_leaves_the_work_area() {
        let rect = exit_fullscreen_rect((-1920, 0, 1920, 1040), Some((4000, 3000)), SizeSemantics::Client, (16, 39));
        assert_eq!(rect, (-1920, 0, 1920, 1040));
    }
}

#[cfg(test)]
mod win_focus_tests {
    use super::*;

    // Só a decisão é coberta: `ShowWindow` e `SetForegroundWindow` de verdade
    // precisam de janela e de desktop.

    #[test]
    fn a_minimized_window_is_restored_before_it_comes_to_the_front() {
        assert_eq!(
            show_command_before_focus(FocusPurpose::Bring, true),
            Some(SW_RESTORE)
        );
    }

    /// `SW_RESTORE` numa janela maximizada a devolve ao tamanho normal: era o
    /// AFK mode tirando do maximizado o cliente alvo a cada ciclo.
    #[test]
    fn a_maximized_or_normal_window_comes_to_the_front_as_it_is() {
        assert_eq!(show_command_before_focus(FocusPurpose::Bring, false), None);
    }

    /// Devolver o foco é devolver a janela em que o usuário estava trabalhando:
    /// nem desmaximizar, nem restaurar — nem quando o foco tinha sido negado e
    /// nada foi enviado.
    #[test]
    fn giving_the_focus_back_never_changes_the_window_state() {
        assert_eq!(show_command_before_focus(FocusPurpose::GiveBack, false), None);
        assert_eq!(show_command_before_focus(FocusPurpose::GiveBack, true), None);
    }

    // ── devolver a janela da conta ao lugar (ideia 44) ──────────────────────

    /// `SW_MINIMIZE` na janela em primeiro plano faz o Windows ativar a próxima
    /// da pilha (outro Roblox, às vezes): era o piscar entre janelas.
    #[test]
    fn the_window_goes_back_to_the_taskbar_without_activating_another() {
        assert_eq!(QUIET_MINIMIZE, SW_SHOWMINNOACTIVE);
        assert_ne!(QUIET_MINIMIZE, SW_MINIMIZE);
    }

    #[test]
    fn putting_a_window_back_in_depth_never_activates_moves_or_resizes_it() {
        assert_ne!(PUT_BACK_SWP_FLAGS & SWP_NOACTIVATE, 0);
        assert_ne!(PUT_BACK_SWP_FLAGS & SWP_NOMOVE, 0);
        assert_ne!(PUT_BACK_SWP_FLAGS & SWP_NOSIZE, 0);
        // A ordem é justamente o que muda.
        assert_eq!(PUT_BACK_SWP_FLAGS & SWP_NOZORDER, 0);
    }

    fn neighbor(hwnd: isize, visible: bool, minimized: bool, topmost: bool) -> ZNeighbor {
        ZNeighbor {
            hwnd,
            visible,
            minimized,
            topmost,
        }
    }

    #[test]
    fn the_window_above_is_the_first_one_that_shows_on_screen() {
        let chain = [
            neighbor(1, false, false, false),
            neighbor(2, true, true, false),
            neighbor(3, true, false, false),
            neighbor(4, true, false, false),
        ];
        assert_eq!(pick_window_above(chain), 3);
    }

    /// Embaixo de uma janela "sempre no topo", a janela da conta viraria
    /// "sempre no topo" também.
    #[test]
    fn an_always_on_top_window_is_never_the_reference() {
        let chain = [neighbor(1, true, false, true), neighbor(2, true, false, false)];
        assert_eq!(pick_window_above(chain), 0);
    }

    #[test]
    fn a_window_at_the_top_has_nothing_above_it() {
        assert_eq!(pick_window_above([]), 0);
        assert_eq!(pick_window_above([neighbor(1, false, false, false)]), 0);
        assert_eq!(window_above(std::ptr::null_mut()), std::ptr::null_mut());
    }

    #[test]
    fn a_null_window_is_never_put_back() {
        assert!(!minimize_window_quietly(std::ptr::null_mut()));
        assert!(!put_window_below(std::ptr::null_mut(), std::ptr::null_mut()));
    }

    // ── devolver o foco depois do ciclo (issue #23) ─────────────────────────

    /// Windows de mentira: guarda quem está na frente e recusa o
    /// `SetForegroundWindow` quantas vezes mandarem — o que o Windows faz
    /// quando o usuário mexe em outra janela durante o ciclo.
    struct FakeDesktop {
        foreground: std::cell::Cell<isize>,
        plain_refusals: std::cell::Cell<u32>,
        nudged_refusals: std::cell::Cell<u32>,
        user_clicks_during_settle: Option<isize>,
        calls: std::cell::RefCell<Vec<&'static str>>,
    }

    impl FakeDesktop {
        fn new(foreground: isize) -> Self {
            Self {
                foreground: std::cell::Cell::new(foreground),
                plain_refusals: std::cell::Cell::new(0),
                nudged_refusals: std::cell::Cell::new(0),
                user_clicks_during_settle: None,
                calls: std::cell::RefCell::new(Vec::new()),
            }
        }
    }

    impl ForegroundApi for FakeDesktop {
        fn foreground(&self) -> isize {
            self.foreground.get()
        }
        fn exists(&self, hwnd: isize) -> bool {
            hwnd != 0
        }
        fn set_foreground(&self, hwnd: isize) -> bool {
            self.calls.borrow_mut().push("plain");
            if self.plain_refusals.get() > 0 {
                self.plain_refusals.set(self.plain_refusals.get() - 1);
                return false;
            }
            self.foreground.set(hwnd);
            true
        }
        fn set_foreground_after_nudge(&self, hwnd: isize) -> bool {
            self.calls.borrow_mut().push("nudged");
            if self.nudged_refusals.get() > 0 {
                self.nudged_refusals.set(self.nudged_refusals.get() - 1);
                return false;
            }
            self.foreground.set(hwnd);
            true
        }
        fn bring(&self, hwnd: isize) -> bool {
            self.calls.borrow_mut().push("bring");
            if self.plain_refusals.get() > 0 {
                self.plain_refusals.set(self.plain_refusals.get() - 1);
                return false;
            }
            self.foreground.set(hwnd);
            true
        }
        fn bring_after_nudge(&self, hwnd: isize) -> bool {
            self.calls.borrow_mut().push("bring_nudged");
            if self.nudged_refusals.get() > 0 {
                self.nudged_refusals.set(self.nudged_refusals.get() - 1);
                return false;
            }
            self.foreground.set(hwnd);
            true
        }
        fn settle(&self) {
            if let Some(other) = self.user_clicks_during_settle {
                self.foreground.set(other);
            }
        }
    }

    const USER: isize = 100;
    const ROBLOX: isize = 7;

    #[test]
    fn the_focus_goes_back_when_windows_allows_it() {
        let desk = FakeDesktop::new(ROBLOX);
        assert_eq!(give_focus_back_with(&desk, USER, &[ROBLOX]), GiveBack::Restored);
        assert_eq!(desk.foreground(), USER);
    }

    /// Issue #23: com o usuário mexendo no outro monitor, o Windows recusa o
    /// `SetForegroundWindow` e o Roblox ficava na frente. Agora a recusa é
    /// vista e a volta tenta de novo depois de um movimento de mouse de zero
    /// pixel, que devolve a este processo o direito de trocar o foco.
    #[test]
    fn a_refused_give_back_is_retried_and_the_focus_returns() {
        let desk = FakeDesktop::new(ROBLOX);
        desk.plain_refusals.set(5);
        assert_eq!(give_focus_back_with(&desk, USER, &[ROBLOX]), GiveBack::Restored);
        assert_eq!(desk.foreground(), USER);
        assert!(desk.calls.borrow().contains(&"nudged"));
    }

    /// A chamada pode "dar certo" e a janela não vir: vale o que está na
    /// frente depois, não o retorno.
    #[test]
    fn the_result_is_checked_on_screen_not_trusted_from_the_call() {
        struct Liar(std::cell::Cell<isize>);
        impl ForegroundApi for Liar {
            fn foreground(&self) -> isize {
                self.0.get()
            }
            fn exists(&self, _: isize) -> bool {
                true
            }
            fn set_foreground(&self, _: isize) -> bool {
                true
            }
            fn set_foreground_after_nudge(&self, hwnd: isize) -> bool {
                self.0.set(hwnd);
                true
            }
            fn bring(&self, _: isize) -> bool {
                true
            }
            fn bring_after_nudge(&self, hwnd: isize) -> bool {
                self.0.set(hwnd);
                true
            }
            fn settle(&self) {}
        }
        let desk = Liar(std::cell::Cell::new(ROBLOX));
        assert_eq!(give_focus_back_with(&desk, USER, &[ROBLOX]), GiveBack::Restored);
        assert_eq!(desk.foreground(), USER);
    }

    /// Tudo recusado: o resultado diz isso, sem insistir para sempre.
    #[test]
    fn a_give_back_refused_every_time_is_reported_and_stops() {
        let desk = FakeDesktop::new(ROBLOX);
        desk.plain_refusals.set(99);
        desk.nudged_refusals.set(99);
        assert_eq!(give_focus_back_with(&desk, USER, &[ROBLOX]), GiveBack::Denied);
        assert!(desk.calls.borrow().len() <= 4);
    }

    /// Clicou em outra janela durante o ciclo: a pessoa já foi para outro
    /// lugar. Puxar de volta a janela de antes roubaria o foco dela.
    #[test]
    fn a_window_the_user_picked_during_the_cycle_keeps_the_focus() {
        let desk = FakeDesktop::new(55);
        assert_eq!(give_focus_back_with(&desk, USER, &[ROBLOX]), GiveBack::UserMovedOn);
        assert_eq!(desk.foreground(), 55);
        assert!(desk.calls.borrow().is_empty());
    }

    #[test]
    fn a_user_click_while_waiting_stops_the_retries() {
        let mut desk = FakeDesktop::new(ROBLOX);
        desk.plain_refusals.set(5);
        desk.user_clicks_during_settle = Some(55);
        assert_eq!(give_focus_back_with(&desk, USER, &[ROBLOX]), GiveBack::UserMovedOn);
        assert_eq!(desk.foreground(), 55);
    }

    // ── trazer a janela da conta no começo do envio ─────────────────────────

    /// Teste do dono (10/10/2026) com o hotfix do #23: com o foco devolvido de
    /// verdade, o ciclo seguinte encontrava a janela dele na frente e o Windows
    /// recusava trazer o Roblox — todas as contas ficavam "não enviada". Mesma
    /// causa e mesma saída: o movimento de zero pixel e uma nova tentativa.
    #[test]
    fn a_refused_bring_is_retried_after_the_nudge() {
        let desk = FakeDesktop::new(USER);
        desk.plain_refusals.set(1);
        assert!(bring_forward_with(&desk, ROBLOX));
        assert_eq!(desk.foreground(), ROBLOX);
        assert_eq!(*desk.calls.borrow(), vec!["bring", "bring_nudged"]);
    }

    #[test]
    fn a_bring_that_works_needs_no_nudge() {
        let desk = FakeDesktop::new(USER);
        assert!(bring_forward_with(&desk, ROBLOX));
        assert_eq!(*desk.calls.borrow(), vec!["bring"]);
    }

    /// Recusado mesmo assim: devolve falso e o ciclo não envia nada (a
    /// conferência de `afk_window_is_ready` continua valendo).
    #[test]
    fn a_bring_refused_twice_reports_false() {
        let desk = FakeDesktop::new(USER);
        desk.plain_refusals.set(9);
        desk.nudged_refusals.set(9);
        assert!(!bring_forward_with(&desk, ROBLOX));
        assert_eq!(desk.foreground(), USER);
        assert_eq!(desk.calls.borrow().len(), 2);
    }

    #[test]
    fn nothing_is_done_when_the_focus_is_already_back_or_the_window_is_gone() {
        let desk = FakeDesktop::new(USER);
        assert_eq!(give_focus_back_with(&desk, USER, &[ROBLOX]), GiveBack::Restored);
        assert!(desk.calls.borrow().is_empty());
        let desk = FakeDesktop::new(ROBLOX);
        assert_eq!(give_focus_back_with(&desk, 0, &[ROBLOX]), GiveBack::Gone);
        assert!(desk.calls.borrow().is_empty());
    }
}

#[cfg(test)]
mod grid_overflow_real_tests {
    use super::*;

    // ---- Cenário de verdade (rodar à mão, sem Roblox aberto) -----------------
    //
    //   cargo test --all-features real_grid_scenario -- --ignored --test-threads=1
    //
    // Relato do Discord (25/10/2026): "they come on top of one another". Mais
    // janelas do que cabem no monitor no tamanho mínimo do Roblox (~816x639):
    // a grade dava a volta e empilhava. As janelas daqui são de verdade — uma
    // cópia do PowerShell com o nome do cliente abrindo um formulário com o
    // **mesmo tamanho mínimo** do Roblox (o Windows o impõe pelo mesmo
    // `WM_GETMINMAXINFO`) — e ficam registradas como abertas pelo app.

    const POWERSHELL: &str = r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe";
    // Janela Win32 crua (`NativeWindow`, sem a lógica do `Form`): o mínimo vem
    // só do `WM_GETMINMAXINFO`, como no Roblox. O `Form` do WinForms guardava a
    // própria posição de restauração e a reaplicava — ao contrário do Roblox,
    // que volta onde o `rcNormalPosition` manda.
    const FAKE_CLIENT: &str = r#"Add-Type -AssemblyName System.Windows.Forms
Add-Type -ReferencedAssemblies System.Windows.Forms -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
using System.Windows.Forms;
public class FakeRobloxWindow : NativeWindow {
    [StructLayout(LayoutKind.Sequential)] struct Pt { public int X, Y; }
    [StructLayout(LayoutKind.Sequential)] struct MinMax { public Pt Reserved, MaxSize, MaxPos, MinTrack, MaxTrack; }
    public FakeRobloxWindow() {
        CreateParams cp = new CreateParams();
        cp.Caption = "FakeRobloxGrid";
        cp.X = 200; cp.Y = 200; cp.Width = 816; cp.Height = 639;
        cp.Style = 0x10CF0000; // WS_OVERLAPPEDWINDOW | WS_VISIBLE
        CreateHandle(cp);
    }
    protected override void WndProc(ref Message m) {
        if (m.Msg == 0x0024) { // WM_GETMINMAXINFO
            MinMax mm = (MinMax)Marshal.PtrToStructure(m.LParam, typeof(MinMax));
            mm.MinTrack.X = 816; mm.MinTrack.Y = 639;
            Marshal.StructureToPtr(mm, m.LParam, false);
            m.Result = IntPtr.Zero;
            return;
        }
        base.WndProc(ref m);
    }
}
'@
$w = New-Object FakeRobloxWindow
[Windows.Forms.Application]::Run()
"#;

    struct FakeClients {
        children: Vec<std::process::Child>,
        dir: std::path::PathBuf,
        user_ids: Vec<i64>,
        exe: std::path::PathBuf,
        script: std::path::PathBuf,
        next_uid: i64,
    }

    impl FakeClients {
        fn start_child(&self) -> std::process::Child {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            std::process::Command::new(&self.exe)
                .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-File"])
                .arg(&self.script)
                .creation_flags(CREATE_NO_WINDOW)
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
                .expect("spawn fake client")
        }

        fn track(&mut self, pid: u32) {
            let uid = self.next_uid;
            self.next_uid += 1;
            tracker().track(uid, pid, String::new());
            self.user_ids.push(uid);
        }

        /// Uma conta nova abrindo (o caminho do launch): devolve a janela.
        fn spawn_one(&mut self) -> HWND {
            let child = self.start_child();
            let pid = child.id();
            self.children.push(child);
            for _ in 0..200 {
                let found = find_main_window(pid);
                if let Some(hwnd) = found {
                    self.track(pid);
                    return hwnd;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            panic!("the fake client did not open");
        }

        /// O cliente `i` fecha (a conta saiu do jogo).
        fn close(&mut self, i: usize) {
            let mut child = self.children.remove(i);
            let _ = child.kill();
            let _ = child.wait();
            let uid = self.user_ids.remove(i);
            tracker().untrack(uid);
        }

        fn windows(&self) -> Vec<HWND> {
            self.children.iter().filter_map(|c| find_main_window(c.id())).collect()
        }
    }

    impl Drop for FakeClients {
        fn drop(&mut self) {
            for child in &mut self.children {
                let _ = child.kill();
                let _ = child.wait();
            }
            for uid in &self.user_ids {
                tracker().untrack(*uid);
            }
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    fn spawn_fake_clients(count: usize) -> FakeClients {
        assert!(get_roblox_pids().is_empty(), "close every Roblox client first");
        let dir = std::env::temp_dir().join(format!("ram-fake-grid-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        let exe = dir.join("RobloxPlayerBeta.exe");
        std::fs::copy(POWERSHELL, &exe).expect("copy");
        let script = dir.join("fake-client.ps1");
        std::fs::write(&script, FAKE_CLIENT).expect("script");
        let mut clients = FakeClients {
            children: Vec::new(),
            dir,
            user_ids: Vec::new(),
            exe,
            script,
            next_uid: 900_000,
        };
        for _ in 0..count {
            let child = clients.start_child();
            clients.children.push(child);
        }
        for _ in 0..200 {
            if list_roblox_windows().len() >= count {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        assert_eq!(list_roblox_windows().len(), count, "the fake clients did not open");
        let pids: Vec<u32> = clients.children.iter().map(|c| c.id()).collect();
        for pid in pids {
            clients.track(pid);
        }
        clients
    }

    fn primary_monitor_index() -> usize {
        list_monitors().into_iter().find(|m| m.primary).map(|m| m.index).expect("primary monitor")
    }

    /// Pares de janelas cujas áreas visíveis se cruzam.
    fn overlapping_pairs() -> Vec<(ScreenRect, ScreenRect)> {
        let rects: Vec<ScreenRect> = list_roblox_windows()
            .into_iter()
            .filter_map(|w| visible_bounds(w.hwnd as HWND))
            .collect();
        let mut pairs = Vec::new();
        for i in 0..rects.len() {
            for j in i + 1..rects.len() {
                if !rects[i].intersect(&rects[j]).is_empty() {
                    pairs.push((rects[i], rects[j]));
                }
            }
        }
        pairs
    }

    /// Janelas cuja área visível sai do monitor da grade.
    fn windows_outside(monitor: usize) -> usize {
        let m = selected_monitors(&list_monitors(), &[monitor])[0].clone();
        list_roblox_windows()
            .into_iter()
            .filter_map(|w| visible_bounds(w.hwnd as HWND))
            .filter(|r| r.left < m.x || r.top < m.y || r.right > m.x + m.width || r.bottom > m.y + m.height)
            .count()
    }

    fn slots_at_min_size(monitor: usize, gap: i32) -> usize {
        let monitors = selected_monitors(&list_monitors(), &[monitor]);
        grid_slots(&monitors, 816, 639, gap).len()
    }

    /// Versão lenta para gravar em vídeo: espera `RAM_GRID_DEMO_START_S`
    /// segundos (para começar a gravação), abre as janelas empilhadas, mostra
    /// assim por 5 s, arruma e deixa o resultado 10 s na tela.
    #[test]
    #[ignore]
    fn real_grid_demo_for_recording() {
        let start_s: u64 = std::env::var("RAM_GRID_DEMO_START_S").ok().and_then(|v| v.parse().ok()).unwrap_or(0);
        std::thread::sleep(Duration::from_secs(start_s));
        let monitor = primary_monitor_index();
        let gap = 8;
        let count = slots_at_min_size(monitor, gap) + 8;
        let _clients = spawn_fake_clients(count);
        std::thread::sleep(Duration::from_secs(5));
        let result = arrange_roblox_grid(
            &[monitor],
            gap,
            None,
            &std::collections::HashSet::new(),
            &GridAccountRules::default(),
            GridWindowStyle::default(),
        );
        std::thread::sleep(Duration::from_secs(10));
        eprintln!("demo: {count} windows -> {result:?}, overlapping pairs: {}", overlapping_pairs().len());
    }

    #[test]
    #[ignore]
    fn real_grid_scenario_arrange_with_more_windows_than_cells() {
        let monitor = primary_monitor_index();
        let gap = 8;
        for extra in [2usize, 8] {
        let count = slots_at_min_size(monitor, gap) + extra;
        let _clients = spawn_fake_clients(count);
        let result = arrange_roblox_grid(
            &[monitor],
            gap,
            None,
            &std::collections::HashSet::new(),
            &GridAccountRules::default(),
            GridWindowStyle::default(),
        );
        std::thread::sleep(Duration::from_millis(600));
        let overlaps = overlapping_pairs();
        eprintln!("arrange {count} windows -> {result:?}, overlapping pairs: {}", overlaps.len());
        assert!(overlaps.is_empty(), "windows on top of one another: {overlaps:?}");
        assert_eq!(windows_outside(monitor), 0, "a window left the monitor");
        }
    }

    /// Bateria de testes de 25/10/2026: minimizar tudo, "Organizar em grade" e
    /// restaurar. Com célula menor que o mínimo, a minimizada só ganhava o
    /// `rcNormalPosition`; ao restaurar, o Roblox impunha o mínimo e as janelas
    /// voltavam umas por cima das outras, saindo do monitor.
    #[test]
    #[ignore]
    fn real_grid_scenario_minimized_windows_keep_the_small_cell_when_restored() {
        let monitor = primary_monitor_index();
        let gap = 8;
        let count = slots_at_min_size(monitor, gap) + 2;
        // Os dois caminhos: minimizar antes da primeira organização (a célula
        // encolhe agora) e organizar → minimizar → organizar de novo (o
        // `rcNormalPosition` já é pequeno e a célula cabe sem encolher — o
        // caso da bateria com 4 contas de verdade).
        for arrange_first in [false, true] {
            let clients = spawn_fake_clients(count);
            let hwnds: Vec<HWND> = clients
                .children
                .iter()
                .map(|c| find_main_window(c.id()).expect("window"))
                .collect();
            // O caminho do launch, que deixa as minimizadas minimizadas (o
            // botão as traz de volta: teste abaixo).
            let arrange = || {
                arrange_roblox_grid_locked(
                    &[monitor],
                    gap,
                    None,
                    &std::collections::HashSet::new(),
                    &GridAccountRules::default(),
                    GridWindowStyle::default(),
                    false,
                    false,
                )
            };
            if arrange_first {
                let _ = arrange();
                std::thread::sleep(Duration::from_millis(400));
            }
            for &hwnd in &hwnds {
                unsafe { ShowWindow(hwnd, SW_MINIMIZE) };
            }
            std::thread::sleep(Duration::from_millis(400));
            let result = arrange();
            for &hwnd in &hwnds {
                unsafe { ShowWindow(hwnd, SW_SHOWNOACTIVATE) };
            }
            std::thread::sleep(Duration::from_millis(400));
            // A olhada de 1 s do app.
            snap_restored_small_windows();
            std::thread::sleep(Duration::from_millis(600));
            let overlaps = overlapping_pairs();
            eprintln!(
                "arrange_first={arrange_first}: minimized + arrange + restore of {count} windows -> {result:?}, overlapping pairs: {}",
                overlaps.len()
            );
            assert!(overlaps.is_empty(), "arrange_first={arrange_first}: windows on top of one another: {overlaps:?}");
            assert_eq!(windows_outside(monitor), 0, "arrange_first={arrange_first}: a window left the monitor");
        }
    }

    #[test]
    #[ignore]
    fn real_grid_scenario_a_website_client_shrinks_with_the_rest() {
        // Relato do Discord (30/10/2026): "Windows stopped shrinking". Com uma
        // janela aberta pelo site na grade, nenhuma encolhia — nem as do app.
        let monitor = primary_monitor_index();
        let mut clients = spawn_fake_clients(3);
        // A última vira "aberta pelo site": sai do rastreamento do app.
        let site_uid = clients.user_ids.pop().expect("uid");
        tracker().untrack(site_uid);
        let style = GridWindowStyle { allow_small: true, ..GridWindowStyle::default() };
        let result = arrange_roblox_grid_locked(
            &[monitor],
            8,
            Some((400, 300)),
            &std::collections::HashSet::new(),
            &GridAccountRules::default(),
            style,
            true,
            false,
        );
        std::thread::sleep(Duration::from_millis(600));
        let sizes: Vec<(i32, i32)> = list_roblox_windows().iter().map(|w| (w.w, w.h)).collect();
        eprintln!("arrange with a website client -> {result:?}, sizes: {sizes:?}");
        assert_eq!(sizes.len(), 3);
        for (w, h) in sizes {
            assert!(w < 816 && h < 639, "a window kept the Roblox minimum: {w}x{h}");
        }
        assert!(overlapping_pairs().is_empty());
    }

    #[test]
    #[ignore]
    fn real_grid_scenario_a_zero_gap_with_borders_leaves_no_space() {
        // Relato do Discord (31/10/2026): gap 0 com a moldura ainda deixava
        // espaço; sem a moldura, não. As partes visíveis têm que encostar.
        let monitor = primary_monitor_index();
        let _clients = spawn_fake_clients(3);
        let result = arrange_roblox_grid(
            &[monitor],
            0,
            None,
            &std::collections::HashSet::new(),
            &GridAccountRules::default(),
            GridWindowStyle::default(),
        );
        std::thread::sleep(Duration::from_millis(600));
        let rects: Vec<ScreenRect> = list_roblox_windows()
            .into_iter()
            .filter_map(|w| visible_bounds(w.hwnd as HWND))
            .collect();
        eprintln!("zero gap with borders -> {result:?}, visible: {rects:?}");
        let mut neighbours = 0;
        for a in &rects {
            for b in &rects {
                if b.top == a.top && b.left > a.left {
                    let space = b.left - rects.iter().filter(|r| r.top == a.top && r.left < b.left).map(|r| r.right).max().unwrap();
                    assert!(space.abs() <= 1, "space between columns: {space}px");
                    neighbours += 1;
                }
                if b.left == a.left && b.top > a.top {
                    let space = b.top - rects.iter().filter(|r| r.left == a.left && r.top < b.top).map(|r| r.bottom).max().unwrap();
                    assert!(space.abs() <= 1, "space between rows: {space}px");
                    neighbours += 1;
                }
            }
        }
        assert!(neighbours >= 2, "the windows were not side by side: {rects:?}");
        assert!(overlapping_pairs().is_empty(), "windows on top of one another");
        assert_eq!(windows_outside(monitor), 0, "a window left the monitor");
    }

    // O motor de miniaturas é grátis desde 06/12/2026 (preview da Sessão).
    #[test]
    #[ignore]
    fn real_grid_scenario_live_keeps_a_window_minimized_later_rendering() {
        // Relato do Discord (30/10/2026): conta minimizada com a Live aberta
        // congelava. Minimizar depois de a Live montar a grade também tem que
        // voltar (invisível), inclusive minimizar de novo a mesma janela.
        let clients = spawn_fake_clients(1);
        let uid = clients.user_ids[0];
        let hwnd = find_main_window(clients.children[0].id()).expect("window");
        let iconic = || unsafe { IsIconic(hwnd) } != 0;
        for round in 0..2 {
            unsafe { ShowWindow(hwnd, SW_MINIMIZE) };
            std::thread::sleep(Duration::from_millis(300));
            assert!(iconic(), "round {round}: not minimized");
            assert!(thumbs_keep_rendering(ThumbOwner::Live, uid, hwnd as isize), "round {round}");
            std::thread::sleep(Duration::from_millis(300));
            assert!(!iconic(), "round {round}: still minimized, the Live would freeze");
        }
        // A Live fecha: volta a minimizar, e a transparência sai.
        thumbs_release_hidden(ThumbOwner::Live);
        std::thread::sleep(Duration::from_millis(300));
        assert!(iconic());
    }

    /// Pedido do dono (26/10/2026): com as janelas minimizadas, o botão
    /// "Arrange in grid" só mudava onde elas voltariam, e ele tinha de abrir uma
    /// por uma. O botão agora as traz de volta, cada uma na sua célula.
    #[test]
    #[ignore]
    fn real_grid_scenario_arrange_button_brings_minimized_windows_back() {
        let monitor = primary_monitor_index();
        let gap = 8;
        let count = 4;
        let clients = spawn_fake_clients(count);
        let hwnds: Vec<HWND> = clients
            .children
            .iter()
            .map(|c| find_main_window(c.id()).expect("window"))
            .collect();
        // Metade minimizada, metade aberta — e uma minimizada depois de maximizada.
        unsafe { ShowWindow(hwnds[0], windows_sys::Win32::UI::WindowsAndMessaging::SW_MAXIMIZE) };
        std::thread::sleep(Duration::from_millis(300));
        for &hwnd in &hwnds[..2] {
            unsafe { ShowWindow(hwnd, SW_MINIMIZE) };
        }
        std::thread::sleep(Duration::from_millis(400));
        let result = arrange_roblox_grid(
            &[monitor],
            gap,
            None,
            &std::collections::HashSet::new(),
            &GridAccountRules::default(),
            GridWindowStyle::default(),
        );
        std::thread::sleep(Duration::from_millis(600));
        let still_minimized = hwnds.iter().filter(|&&h| unsafe { IsIconic(h) } != 0).count();
        let maximized = hwnds.iter().filter(|&&h| unsafe { IsZoomed(h) } != 0).count();
        let overlaps = overlapping_pairs();
        eprintln!(
            "arrange with {count} windows (2 minimized) -> {result:?}, still minimized: {still_minimized}, maximized: {maximized}, overlapping pairs: {}",
            overlaps.len()
        );
        assert_eq!(still_minimized, 0, "the button left windows minimized");
        assert_eq!(maximized, 0, "a window came back maximized over the grid");
        assert!(overlaps.is_empty(), "windows on top of one another: {overlaps:?}");
        assert_eq!(windows_outside(monitor), 0, "a window left the monitor");
    }

    /// "Best size for each monitor" com janelas de verdade: todas cabem, sem
    /// sobrepor nem sair do monitor, e na célula que a conta deu — inclusive
    /// abrindo uma por uma, como no launch.
    #[test]
    #[ignore]
    fn real_grid_scenario_best_size_fits_every_window() {
        let monitor = primary_monitor_index();
        let gap = 10;
        let style = GridWindowStyle { auto_fit: true, ..GridWindowStyle::default() };
        let monitors = selected_monitors(&list_monitors(), &[monitor]);
        for count in [3usize, 7] {
            let clients = spawn_fake_clients(count);
            let result = arrange_roblox_grid(&[monitor], gap, None, &std::collections::HashSet::new(), &GridAccountRules::default(), style);
            std::thread::sleep(Duration::from_millis(500));
            // A célula conta a borda invisível da moldura (GridGap).
            let framed = GridGap { gap, align: GridAlign::Start, frame: invisible_frame(find_main_window(clients.children[0].id()).expect("window")).unwrap_or_default() };
            let best = auto_fit_cell(&monitors, framed, count, &[], style.keep_landscape).expect("fits");
            let sizes: Vec<(i32, i32)> = list_roblox_windows().iter().map(|w| (w.w, w.h)).collect();
            eprintln!("best size, {count} windows -> {result:?}, cell {best:?}, sizes {sizes:?}");
            assert!(sizes.iter().all(|&s| s == best), "{count}: not every window got the best cell");
            assert!(overlapping_pairs().is_empty(), "{count}: windows on top of one another");
            assert_eq!(windows_outside(monitor), 0, "{count}: a window left the monitor");
            drop(clients);
            std::thread::sleep(Duration::from_millis(500));
        }
        // Uma por vez: cada janela nova rearruma no tamanho novo.
        let clients = spawn_fake_clients(5);
        let request = GridRequest {
            monitor_indices: vec![monitor],
            gap,
            excluded_pids: std::collections::HashSet::new(),
            style,
            rules: GridAccountRules::default(),
        };
        for child in &clients.children {
            let hwnd = find_main_window(child.id()).expect("window");
            let _ = place_in_grid(hwnd, child.id(), None, &request, true);
            std::thread::sleep(Duration::from_millis(300));
        }
        std::thread::sleep(Duration::from_millis(500));
        let framed = GridGap { gap, align: GridAlign::Start, frame: invisible_frame(find_main_window(clients.children[0].id()).expect("window")).unwrap_or_default() };
        let best = auto_fit_cell(&monitors, framed, 5, &[], style.keep_landscape).expect("fits");
        let sizes: Vec<(i32, i32)> = list_roblox_windows().iter().map(|w| (w.w, w.h)).collect();
        eprintln!("best size, 5 windows one by one -> cell {best:?}, sizes {sizes:?}");
        assert!(sizes.iter().all(|&s| s == best), "one by one: not every window got the best cell");
        assert!(overlapping_pairs().is_empty(), "one by one: windows on top of one another");
        assert_eq!(windows_outside(monitor), 0, "one by one: a window left the monitor");
    }

    /// Gerador com semente (xorshift): a rodada que falhar se repete com
    /// `RAM_GRID_FUZZ_SEED`.
    struct Rng(u64);

    impl Rng {
        fn next(&mut self) -> u64 {
            let mut x = self.0;
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            self.0 = x;
            x
        }
        fn below(&mut self, n: usize) -> usize {
            (self.next() % n.max(1) as u64) as usize
        }
        fn chance(&mut self, percent: u64) -> bool {
            self.next() % 100 < percent
        }
    }

    fn env_number(name: &str, default: u64) -> u64 {
        std::env::var(name).ok().and_then(|v| v.parse().ok()).unwrap_or(default)
    }

    /// O monitor da rodada: o mais à direita (fora do principal, para não
    /// atrapalhar quem está usando o PC), ou `RAM_GRID_FUZZ_MONITOR`.
    fn fuzz_monitor() -> MonitorInfoDto {
        let all = list_monitors();
        let wanted = env_number("RAM_GRID_FUZZ_MONITOR", 0) as usize;
        all.iter()
            .find(|m| m.index == wanted)
            .or_else(|| all.iter().max_by_key(|m| m.x))
            .cloned()
            .expect("monitor")
    }

    /// Pedido do dono (25/10/2026): martelar a grade do jeito mais aleatório
    /// possível — minimizar, maximizar, tela cheia, arrastar, abrir e fechar
    /// contas — e conferir, a cada "Organizar em grade", que nada fica uma por
    /// cima da outra nem sai do monitor (inclusive depois de restaurar as
    /// minimizadas e de abrir conta nova).
    ///
    ///   cargo test --all-features real_grid_fuzz -- --ignored --test-threads=1 --nocapture
    ///
    /// `RAM_GRID_FUZZ_SEED`, `RAM_GRID_FUZZ_ROUNDS` (padrão 4), `RAM_GRID_FUZZ_STEPS` (padrão 40).
    #[test]
    #[ignore]
    fn real_grid_fuzz_random_user_actions() {
        let seed = env_number(
            "RAM_GRID_FUZZ_SEED",
            std::time::SystemTime::now()
                .duration_since(std::time::SystemTime::UNIX_EPOCH)
                .map(|d| d.as_nanos() as u64)
                .unwrap_or(1)
                | 1,
        );
        let rounds = env_number("RAM_GRID_FUZZ_ROUNDS", 4);
        let steps = env_number("RAM_GRID_FUZZ_STEPS", 40);
        let monitor = fuzz_monitor();
        let gap = 8;
        let slots = grid_slots(std::slice::from_ref(&monitor), 816, 639, gap).len();
        let mut rng = Rng(seed);
        eprintln!("grid fuzz: seed={seed} rounds={rounds} steps={steps} monitor={} slots_at_min={slots}", monitor.index);
        let request = GridRequest {
            monitor_indices: vec![monitor.index],
            gap,
            excluded_pids: std::collections::HashSet::new(),
            style: GridWindowStyle::default(),
            rules: GridAccountRules::default(),
        };
        let arrange = || {
            arrange_roblox_grid(
                &[monitor.index],
                gap,
                None,
                &std::collections::HashSet::new(),
                &GridAccountRules::default(),
                GridWindowStyle::default(),
            )
        };
        let pause = |ms: u64| std::thread::sleep(Duration::from_millis(ms));
        let random_rect = |rng: &mut Rng| -> (i32, i32, i32, i32) {
            let w = 816 + rng.below(500) as i32;
            let h = 639 + rng.below(300) as i32;
            let x = monitor.x + rng.below((monitor.width - w).max(1) as usize) as i32;
            let y = monitor.y + rng.below((monitor.height - h).max(1) as usize) as i32;
            (x, y, w, h)
        };
        let check = |seed: u64, label: &str, log: &[String]| {
            let overlaps = overlapping_pairs();
            let outside = windows_outside(monitor.index);
            if !overlaps.is_empty() || outside > 0 {
                let windows: Vec<String> = list_roblox_windows()
                    .into_iter()
                    .map(|w| {
                        let h = w.hwnd as HWND;
                        let style = unsafe { GetWindowLongW(h, GWL_STYLE) } as u32;
                        format!(
                            "    pid={} at ({},{}) {}x{} zoomed={} popup={}",
                            w.pid,
                            w.x,
                            w.y,
                            w.w,
                            w.h,
                            unsafe { IsZoomed(h) } != 0,
                            style & WS_POPUP != 0
                        )
                    })
                    .collect();
                panic!(
                    "seed={seed} {label}: {} overlapping pairs, {outside} outside the monitor\n{}\n{}\n{overlaps:?}",
                    overlaps.len(),
                    log.join("\n"),
                    windows.join("\n")
                );
            }
        };

        for round in 0..rounds {
            let count = 2 + rng.below(slots + 5);
            let mut clients = spawn_fake_clients(count);
            let _ = arrange();
            pause(300);
            // Tela cheia simulada (estilo do Roblox): janela -> (estilo, retângulo de antes).
            let mut fullscreen: HashMap<isize, (u32, (i32, i32, i32, i32))> = HashMap::new();
            let mut log: Vec<String> = vec![format!("round {round}: {count} windows")];
            let mut checkpoint_in = 3 + rng.below(6);

            for step in 0..steps {
                let wins = clients.windows();
                if wins.is_empty() {
                    break;
                }
                let hwnd = wins[rng.below(wins.len())];
                let iconic = unsafe { IsIconic(hwnd) } != 0;
                let zoomed = unsafe { IsZoomed(hwnd) } != 0;
                let what = match rng.below(10) {
                    0 => {
                        unsafe { ShowWindow(hwnd, SW_SHOWMINNOACTIVE) };
                        "minimize"
                    }
                    1 => {
                        unsafe { ShowWindow(hwnd, SW_SHOWNOACTIVATE) };
                        "restore"
                    }
                    2 if !iconic => {
                        unsafe { ShowWindow(hwnd, windows_sys::Win32::UI::WindowsAndMessaging::SW_MAXIMIZE) };
                        "maximize"
                    }
                    3 if !iconic && !zoomed && !fullscreen.contains_key(&(hwnd as isize)) => {
                        let style = unsafe { GetWindowLongW(hwnd, GWL_STYLE) } as u32;
                        let before = get_window_position(hwnd).unwrap_or((monitor.x, monitor.y, 816, 639));
                        fullscreen.insert(hwnd as isize, (style, before));
                        unsafe {
                            SetWindowLongW(hwnd, GWL_STYLE, ((style & !WS_OVERLAPPEDWINDOW) | WS_POPUP) as i32);
                            SetWindowPos(
                                hwnd,
                                std::ptr::null_mut(),
                                monitor.x,
                                monitor.y,
                                monitor.width,
                                monitor.height,
                                SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
                            );
                        }
                        "enter fullscreen"
                    }
                    4 if fullscreen.contains_key(&(hwnd as isize)) => {
                        let (style, before) = fullscreen.remove(&(hwnd as isize)).unwrap();
                        unsafe {
                            SetWindowLongW(hwnd, GWL_STYLE, style as i32);
                            SetWindowPos(
                                hwnd,
                                std::ptr::null_mut(),
                                before.0,
                                before.1,
                                before.2,
                                before.3,
                                SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
                            );
                        }
                        "leave fullscreen"
                    }
                    5 if !iconic && !zoomed => {
                        let r = random_rect(&mut rng);
                        unsafe {
                            SetWindowPos(hwnd, std::ptr::null_mut(), r.0, r.1, r.2, r.3, SWP_NOZORDER | SWP_NOACTIVATE)
                        };
                        "drag/resize"
                    }
                    6 => {
                        let new = clients.spawn_one();
                        let pid = clients.children.last().map(|c| c.id()).unwrap_or(0);
                        let _ = place_in_grid(new, pid, None, &request, true);
                        "new account (launch placement)"
                    }
                    7 if wins.len() > 2 => {
                        let i = rng.below(clients.children.len());
                        clients.close(i);
                        "close a client"
                    }
                    8 => {
                        pause(200);
                        snap_restored_small_windows();
                        "one second passes (tick)"
                    }
                    _ => "nothing",
                };
                log.push(format!("  step {step}: {what}"));
                pause(120);
                // A olhada de 250 ms do app roda entre duas ações de gente.
                snap_restored_small_windows();

                checkpoint_in = checkpoint_in.saturating_sub(1);
                if checkpoint_in > 0 {
                    continue;
                }
                checkpoint_in = 3 + rng.below(6);

                // ── ponto de controle ─────────────────────────────────────
                let result = arrange();
                log.push(format!("  ARRANGE -> {result:?}"));
                pause(300);
                if std::env::var("RAM_GRID_FUZZ_TRACE").is_ok() {
                    for w in list_roblox_windows() {
                        log.push(format!("    after arrange: pid={} at ({},{}) {}x{}", w.pid, w.x, w.y, w.w, w.h));
                    }
                    for w in list_minimized_roblox_windows() {
                        log.push(format!("    after arrange (minimized): pid={} normal ({},{}) {}x{}", w.pid, w.x, w.y, w.w, w.h));
                    }
                }
                // Depois de organizar, a pessoa minimiza e restaura algumas
                // vezes (com a olhada de 1 s rodando no meio, ou não).
                for _ in 0..rng.below(5) {
                    let wins = clients.windows();
                    let h = wins[rng.below(wins.len())];
                    if unsafe { IsIconic(h) } != 0 {
                        unsafe { ShowWindow(h, SW_SHOWNOACTIVATE) };
                        log.push("    then restore one".into());
                    } else {
                        unsafe { ShowWindow(h, SW_SHOWMINNOACTIVE) };
                        log.push("    then minimize one".into());
                    }
                    pause(150);
                    snap_restored_small_windows();
                }
                // E no fim traz todas de volta.
                for h in clients.windows() {
                    if unsafe { IsIconic(h) } != 0 {
                        unsafe { ShowWindow(h, SW_SHOWNOACTIVATE) };
                    }
                }
                pause(300);
                snap_restored_small_windows();
                pause(400);
                check(seed, "after arrange + restore", &log);
                if rng.chance(40) {
                    let new = clients.spawn_one();
                    let pid = clients.children.last().map(|c| c.id()).unwrap_or(0);
                    let _ = place_in_grid(new, pid, None, &request, true);
                    pause(400);
                    log.push("  then a new account opens".into());
                    check(seed, "after a new account opened", &log);
                }
                log.push("  checkpoint ok".into());
                fullscreen.clear();
            }
            eprintln!("round {round}: ok ({} windows at the end)", clients.children.len());
        }
    }

    #[test]
    #[ignore]
    fn real_grid_scenario_launch_placement_with_more_windows_than_cells() {
        let monitor = primary_monitor_index();
        let gap = 8;
        for extra in [2usize, 8] {
        let count = slots_at_min_size(monitor, gap) + extra;
        let clients = spawn_fake_clients(count);
        let request = GridRequest {
            monitor_indices: vec![monitor],
            gap,
            excluded_pids: std::collections::HashSet::new(),
            style: GridWindowStyle::default(),
            rules: GridAccountRules::default(),
        };
        // Uma por vez, como no launch: cada janela nova vai para a grade.
        for child in &clients.children {
            let hwnd = find_main_window(child.id()).expect("window");
            let _ = place_in_grid(hwnd, child.id(), None, &request, true);
            std::thread::sleep(Duration::from_millis(300));
        }
        std::thread::sleep(Duration::from_millis(600));
        let overlaps = overlapping_pairs();
        eprintln!("launch placement of {count} windows, overlapping pairs: {}", overlaps.len());
        assert!(overlaps.is_empty(), "windows on top of one another: {overlaps:?}");
        assert_eq!(windows_outside(monitor), 0, "a window left the monitor");
        }
    }
}

#[cfg(test)]
mod win_grid_layout_tests {
    use super::*;

    // Grade centralizada, faixas em volta da janela de fora, números do
    // Windows nos monitores e trazer para a frente (13/11/2026). Medido no PC
    // do dono: dois monitores 2560x1440 (área útil 2560x1392), o principal
    // (DISPLAY1) em (0,0) e o DISPLAY2 em x=-2560, y=5; gap 20; 4 alts e a
    // principal "luanpode" com tamanho próprio (986x993 visível) no meio do
    // monitor principal.

    fn monitor(index: usize, x: i32, y: i32, width: i32, height: i32) -> MonitorInfoDto {
        MonitorInfoDto { index, display: Some(index as u32), x, y, width, height, primary: index == 1 }
    }

    const ROBLOX_FRAME: FrameMargins = FrameMargins { left: 7, top: 0, right: 7, bottom: 7 };

    /// A parte visível da célula, `(esquerda, cima, direita, baixo)`.
    fn visible(slot: &GridCell, cell: (i32, i32), f: FrameMargins) -> (i32, i32, i32, i32) {
        (slot.x + f.left, slot.y + f.top, slot.x + cell.0 - f.right, slot.y + cell.1 - f.bottom)
    }

    // ── o código de antes (até 13/11/2026), para comparar ─────────────────

    fn legacy_compute_grid(monitors: &[MonitorInfoDto], win_w: i32, win_h: i32, count: usize, gap: GridGap) -> Vec<GridCell> {
        let GridGap { gap, frame: f, .. } = gap;
        let gap = gap.max(0);
        let (step_x, step_y) = (win_w + gap - f.left - f.right, win_h + gap - f.top - f.bottom);
        if step_x <= 0 || step_y <= 0 {
            return Vec::new();
        }
        let mut cells: Vec<GridCell> = Vec::new();
        for mon in monitors {
            let mut row = 0;
            while cells.len() < count {
                let cell_y = mon.y + gap - f.top + row * step_y;
                if cell_y + win_h - f.bottom > mon.y + mon.height {
                    break;
                }
                let mut col = 0;
                let mut placed_in_row = false;
                while cells.len() < count {
                    let cell_x = mon.x + gap - f.left + col * step_x;
                    if cell_x + win_w - f.right > mon.x + mon.width {
                        break;
                    }
                    cells.push(GridCell { x: cell_x, y: cell_y });
                    placed_in_row = true;
                    col += 1;
                }
                if !placed_in_row {
                    break;
                }
                row += 1;
            }
        }
        cells.truncate(count);
        cells
    }

    fn legacy_free_slots(monitors: &[MonitorInfoDto], c: (i32, i32), gap: GridGap, blockers: &[(i32, i32, i32, i32)]) -> Vec<GridCell> {
        legacy_compute_grid(monitors, c.0, c.1, MAX_GRID_SLOTS, gap)
            .into_iter()
            .filter(|s| !blockers.iter().any(|&b| slot_overlaps(s, c, b)))
            .collect()
    }

    fn legacy_best_fit_cell(monitors: &[MonitorInfoDto], gap: GridGap, count: usize, blockers: &[(i32, i32, i32, i32)]) -> Option<(i32, i32)> {
        if count == 0 || monitors.is_empty() {
            return None;
        }
        let (g, f) = (gap.gap.max(0), gap.frame);
        let lines = count.min(MAX_GRID_SLOTS) as i32;
        let mut best: Option<(i32, i32)> = None;
        for &(a, b) in &AUTO_FIT_RATIOS {
            let mut widths: Vec<i32> = Vec::new();
            for m in monitors {
                for n in 1..=lines {
                    widths.push((m.width - n * g) / n + f.left + f.right);
                    let h = (m.height - n * g) / n + f.top + f.bottom;
                    widths.push(((h as i64 * a) / b) as i32);
                }
            }
            widths.sort_unstable_by(|x, y| y.cmp(x));
            widths.dedup();
            for w in widths {
                let h = ((w as i64 * b) / a) as i32;
                if w < MIN_SMALL_GRID_CELL.0 || h < MIN_SMALL_GRID_CELL.1 {
                    break;
                }
                if legacy_free_slots(monitors, (w, h), gap, blockers).len() >= count {
                    let area = |c: (i32, i32)| c.0 as i64 * c.1 as i64;
                    if best.map_or(true, |cur| area((w, h)) > area(cur)) {
                        best = Some((w, h));
                    }
                    break;
                }
            }
        }
        best
    }

    // ── o que tem de valer sempre ──────────────────────────────────────────

    /// As regras que uma grade arrumada precisa cumprir. Devolve a lista do
    /// que quebrou (vazia = tudo certo). `slots`: as células da grade, em
    /// ordem; as `count` primeiras são as usadas. `symmetric`: conferir as
    /// margens (só sem janela de fora — com ela o bloco fica nas faixas).
    fn broken_rules(
        monitors: &[MonitorInfoDto],
        cell: Option<(i32, i32)>,
        slots: &[GridCell],
        count: usize,
        gap: GridGap,
        blockers_raw: &[(i32, i32, i32, i32)],
        symmetric: bool,
    ) -> Vec<&'static str> {
        let mut broken = Vec::new();
        let Some(cell) = cell else {
            return vec!["not all windows placed (no cell)"];
        };
        if slots.len() < count {
            broken.push("not all windows placed");
        }
        let f = gap.frame;
        let used: Vec<(i32, i32, i32, i32)> = slots.iter().take(count).map(|s| visible(s, cell, f)).collect();
        let mon_of = |r: &(i32, i32, i32, i32)| {
            monitors
                .iter()
                .position(|m| r.0 >= m.x && r.1 >= m.y && r.2 <= m.x + m.width && r.3 <= m.y + m.height)
        };
        if used.iter().any(|r| mon_of(r).is_none()) {
            broken.push("cell outside its monitor's work area");
        }
        let g = gap.gap.max(0);
        for (i, a) in used.iter().enumerate() {
            for b in used.iter().skip(i + 1) {
                if a.0 < b.2 && b.0 < a.2 && a.1 < b.3 && b.1 < a.3 {
                    broken.push("two cells overlap");
                } else if !(b.0 - a.2 >= g || a.0 - b.2 >= g || b.1 - a.3 >= g || a.1 - b.3 >= g) {
                    broken.push("two cells closer than the gap");
                }
            }
        }
        for b in blockers_raw {
            // O retângulo da janela de fora inclui a borda invisível dela.
            let v = (b.0 + f.left, b.1 + f.top, b.0 + b.2 - f.right, b.1 + b.3 - f.bottom);
            if used.iter().any(|a| a.0 < v.2 && v.0 < a.2 && a.1 < v.3 && v.1 < a.3) {
                broken.push("cell covers a window outside the grid");
            }
        }
        if symmetric {
            for m in monitors {
                let all: Vec<(i32, i32, i32, i32)> =
                    slots.iter().map(|s| visible(s, cell, f)).filter(|r| r.0 >= m.x && r.2 <= m.x + m.width && r.1 >= m.y && r.3 <= m.y + m.height).collect();
                if all.is_empty() {
                    continue;
                }
                let left = all.iter().map(|r| r.0).min().unwrap() - m.x;
                let right = m.x + m.width - all.iter().map(|r| r.2).max().unwrap();
                let top = all.iter().map(|r| r.1).min().unwrap() - m.y;
                let bottom = m.y + m.height - all.iter().map(|r| r.3).max().unwrap();
                match gap.align {
                    GridAlign::Center => {
                        if (left - right).abs() > 1 {
                            broken.push("left and right margins differ");
                        }
                        if (top - bottom).abs() > 1 {
                            broken.push("top and bottom margins differ");
                        }
                    }
                    // A grade começa no canto: o gap à esquerda e em cima, a
                    // sobra à direita e embaixo.
                    GridAlign::Start => {
                        if left != g {
                            broken.push("left margin is not the gap");
                        }
                        if top != g {
                            broken.push("top margin is not the gap");
                        }
                    }
                }
                if left.min(right).min(top).min(bottom) < g {
                    broken.push("margin smaller than the gap");
                }
            }
        }
        broken.sort_unstable();
        broken.dedup();
        broken
    }

    /// Os monitores da tabela: resoluções comuns, barra de tarefas embaixo, à
    /// esquerda e em cima (área útil deslocada), um, dois e três lado a lado,
    /// um com coordenada negativa, empilhados e de alturas diferentes.
    fn layouts() -> Vec<(String, Vec<MonitorInfoDto>)> {
        const RES: [(i32, i32); 6] = [(1366, 768), (1600, 900), (1920, 1080), (2560, 1440), (3440, 1440), (3840, 2160)];
        let work = |x: i32, y: i32, w: i32, h: i32, bar: &str| -> (i32, i32, i32, i32) {
            match bar {
                "left" => (x + 48, y, w - 48, h),
                "top" => (x, y + 48, w, h - 48),
                _ => (x, y, w, h - 48),
            }
        };
        let mon = |i: usize, r: (i32, i32, i32, i32)| monitor(i, r.0, r.1, r.2, r.3);
        let mut out = Vec::new();
        for &(w, h) in &RES {
            for bar in ["bottom", "left", "top"] {
                out.push((format!("{w}x{h} bar {bar}"), vec![mon(1, work(0, 0, w, h, bar))]));
            }
        }
        // O PC do dono: o DISPLAY2 à esquerda, em x negativo e 5 px abaixo.
        out.push((
            "owner 2x2560x1440".into(),
            vec![mon(1, (-2560, 5, 2560, 1392)), mon(2, (0, 0, 2560, 1392))],
        ));
        out.push(("1920+1920".into(), vec![mon(1, work(0, 0, 1920, 1080, "bottom")), mon(2, (1920, 0, 1920, 1080))]));
        out.push(("2560+1920 heights".into(), vec![mon(1, work(0, 0, 2560, 1440, "bottom")), mon(2, (2560, 200, 1920, 1080))]));
        out.push(("1366 left of 1920".into(), vec![mon(1, (-1366, 312, 1366, 768)), mon(2, work(0, 0, 1920, 1080, "left"))]));
        out.push((
            "1920+2560+1920".into(),
            vec![mon(1, (-1920, 180, 1920, 1080)), mon(2, work(0, 0, 2560, 1440, "bottom")), mon(3, (2560, 180, 1920, 1080))],
        ));
        out.push(("3440+3840".into(), vec![mon(1, work(0, 0, 3440, 1440, "top")), mon(2, (3440, -360, 3840, 2160))]));
        out.push(("stacked 1920".into(), vec![mon(1, (0, -1080, 1920, 1080)), mon(2, work(0, 0, 1920, 1080, "bottom"))]));
        out.push(("stacked 2560 over 1600".into(), vec![mon(1, (-480, -1440, 2560, 1440)), mon(2, work(0, 0, 1600, 900, "top"))]));
        out
    }

    /// A conta com tamanho próprio no meio do primeiro monitor, na proporção
    /// da principal do dono (986x993 num 2560x1392).
    fn centered_blocker(m: &MonitorInfoDto, f: FrameMargins) -> (i32, i32, i32, i32) {
        let (vw, vh) = (m.width * 385 / 1000, m.height * 713 / 1000);
        let (vx, vy) = (m.x + (m.width - vw) / 2, m.y + (m.height - vh) / 2);
        (vx - f.left, vy - f.top, vw + f.left + f.right, vh + f.top + f.bottom)
    }

    struct Tally {
        cases: usize,
        broken: std::collections::BTreeMap<&'static str, (usize, String)>,
        smaller: usize,
        smaller_example: String,
        unplaceable: usize,
    }

    impl Tally {
        fn new() -> Self {
            Tally { cases: 0, broken: Default::default(), smaller: 0, smaller_example: String::new(), unplaceable: 0 }
        }
        fn add(&mut self, rules: Vec<&'static str>, case: &str) {
            for r in rules {
                let e = self.broken.entry(r).or_insert((0, case.to_string()));
                e.0 += 1;
            }
        }
    }

    /// Roda a tabela inteira: `(layout, gap, frame, alinhamento, count, blocker)`.
    fn for_each_case(mut each: impl FnMut(&str, &[MonitorInfoDto], GridGap, usize, Vec<(i32, i32, i32, i32)>)) {
        for (name, monitors) in layouts() {
            for gap in [0, 10, 20, 40] {
                for frame in [FrameMargins::default(), ROBLOX_FRAME] {
                    for align in [GridAlign::Start, GridAlign::Center] {
                        for with_blocker in [false, true] {
                            let raw: Vec<(i32, i32, i32, i32)> =
                                if with_blocker { vec![centered_blocker(&monitors[0], frame)] } else { Vec::new() };
                            for count in 1..=13 {
                                let case = format!(
                                    "{name} gap {gap} frame {} {align:?} count {count} blocker {with_blocker}",
                                    frame.left
                                );
                                each(&case, &monitors, GridGap { gap, frame, align }, count, raw.clone());
                            }
                        }
                    }
                }
            }
        }
    }

    /// Pedido do dono: mudar a resolução para achar mais quebras. Mudar a tela
    /// dele não dá; a tabela cobre as resoluções e posições comuns e confere as
    /// regras em cada caso do "melhor tamanho".
    #[test]
    fn best_size_keeps_every_rule_across_resolutions_monitors_gaps_and_counts() {
        let mut tally = Tally::new();
        for_each_case(|case, monitors, gap, count, raw| {
            let blockers = visible_blockers(&raw, gap.frame);
            let cell = best_fit_cell(monitors, gap, count, &blockers);
            let slots = cell.map(|c| layout_slots(monitors, c, gap, &blockers)).unwrap_or_default();
            tally.cases += 1;
            if cell.is_none() {
                // Nem no piso de 200x200 cabem (monitor pequeno, muitas
                // janelas): é o limite da tela, não da conta — desde que o de
                // antes também não coubesse (conferido abaixo).
                tally.unplaceable += 1;
            } else {
                tally.add(broken_rules(monitors, cell, &slots, count, gap, &raw, raw.is_empty()), case);
            }
            // Nunca menor que o de antes num monitor com um gap a menos de
            // cada lado (o espaço que a margem simétrica pede).
            let shrunk: Vec<MonitorInfoDto> = monitors
                .iter()
                .map(|m| MonitorInfoDto { width: m.width - gap.gap, height: m.height - gap.gap, ..m.clone() })
                .collect();
            let old = legacy_best_fit_cell(&shrunk, gap, count, &blockers);
            let area = |c: Option<(i32, i32)>| c.map_or(0, |c| c.0 as i64 * c.1 as i64);
            if area(cell) < area(old) {
                tally.smaller += 1;
                if tally.smaller_example.is_empty() {
                    tally.smaller_example = format!("{case}: {cell:?} < {old:?}");
                }
            }
        });
        assert!(tally.cases > 5000, "{} cases", tally.cases);
        assert!(tally.unplaceable * 10 < tally.cases, "{} of {} cases had no cell", tally.unplaceable, tally.cases);
        assert!(tally.broken.is_empty(), "rules broken: {:?}", tally.broken);
        assert_eq!(tally.smaller, 0, "smaller than before: {}", tally.smaller_example);
    }

    /// O mesmo para o tamanho fixo (sem "melhor tamanho"): a célula do mínimo
    /// do Roblox, encolhida só se não couber (`cell_that_fits`).
    #[test]
    fn the_fixed_size_grid_keeps_every_rule_across_the_table() {
        let mut broken: Vec<String> = Vec::new();
        for (name, monitors) in layouts() {
            for with_blocker in [false, true] {
                let frame = ROBLOX_FRAME;
                let gap = GridGap { frame, ..centered(20) };
                let raw: Vec<(i32, i32, i32, i32)> =
                    if with_blocker { vec![centered_blocker(&monitors[0], frame)] } else { Vec::new() };
                let blockers = visible_blockers(&raw, frame);
                for count in [1usize, 4, 7, 10, 13] {
                    let cell = cell_that_fits(&monitors, (830, 646), gap, count, &blockers);
                    // Nem no piso cabem: só vale se nem o "melhor tamanho" acha célula.
                    if cell.is_none() && best_fit_cell(&monitors, gap, count, &blockers).is_none() {
                        continue;
                    }
                    let slots = cell.map(|c| layout_slots(&monitors, c, gap, &blockers)).unwrap_or_default();
                    let rules = broken_rules(&monitors, cell, &slots, count, gap, &raw, raw.is_empty());
                    if !rules.is_empty() {
                        broken.push(format!("{name} count {count} blocker {with_blocker}: {rules:?}"));
                    }
                }
            }
        }
        assert!(broken.is_empty(), "{broken:#?}");
    }

    /// O relatório do código de antes contra as mesmas regras (só para ver o
    /// que quebrava: `cargo test --all-features legacy_grid_report -- --ignored --nocapture`).
    #[test]
    #[ignore]
    fn legacy_grid_report() {
        let mut tally = Tally::new();
        for_each_case(|case, monitors, gap, count, raw| {
            let blockers = visible_blockers(&raw, gap.frame);
            let cell = legacy_best_fit_cell(monitors, gap, count, &blockers);
            let slots = cell.map(|c| legacy_free_slots(monitors, c, gap, &blockers)).unwrap_or_default();
            tally.cases += 1;
            if cell.is_none() {
                tally.unplaceable += 1;
                return;
            }
            tally.add(broken_rules(monitors, cell, &slots, count, gap, &raw, raw.is_empty()), case);
        });
        println!("legacy: {} cases ({} with no cell at all)", tally.cases, tally.unplaceable);
        for (rule, (n, example)) in &tally.broken {
            println!("  {rule}: {n} (e.g. {example})");
        }
    }

    // ── os casos medidos no PC do dono ─────────────────────────────────────

    /// Antes: 1200x675 em x=-2540 e -1320 (margem 20 à esquerda, 120 à
    /// direita, 20 em cima e 2 embaixo).
    #[test]
    fn four_windows_on_the_left_monitor_get_even_margins() {
        let m = [monitor(2, -2560, 5, 2560, 1392)];
        let gap = centered(20);
        let cell = best_fit_cell(&m, gap, 4, &[]).expect("fits");
        assert_eq!(cell, (1184, 666));
        let slots = layout_slots(&m, cell, gap, &[]);
        let xy: Vec<(i32, i32)> = slots.iter().map(|s| (s.x, s.y)).collect();
        assert_eq!(xy, vec![(-2474, 25), (-1270, 25), (-2474, 711), (-1270, 711)]);
        // 86 dos dois lados, 20 em cima e embaixo.
        assert_eq!(-2474 - -2560, 86);
        assert_eq!(0 - (-1270 + 1184), 86);
        assert_eq!(25 - 5, 20);
        assert_eq!((5 + 1392) - (711 + 666), 20);
        // O de antes deixava a sobra toda à direita.
        let old = legacy_best_fit_cell(&m, gap, 4, &[]).expect("fits");
        assert_eq!(old, (1201, 675));
        assert_eq!(legacy_compute_grid(&m, old.0, old.1, 4, gap)[0], GridCell { x: -2540, y: 25 });
    }

    /// Antes: a principal no meio espremia as 4 alts em 620x468 nos cantos.
    #[test]
    fn a_window_in_the_middle_leaves_the_strips_beside_it_to_the_grid() {
        let m = [monitor(1, 0, 0, 2560, 1392)];
        let gap = GridGap { frame: ROBLOX_FRAME, ..centered(20) };
        // 986x993 visível, no meio.
        let raw = [(787 - 7, 199, 986 + 14, 993 + 7)];
        let blockers = visible_blockers(&raw, ROBLOX_FRAME);
        let old = legacy_best_fit_cell(&m, gap, 4, &blockers).expect("fits");
        let cell = best_fit_cell(&m, gap, 4, &blockers).expect("fits");
        let area = |c: (i32, i32)| c.0 as i64 * c.1 as i64;
        assert!(area(cell) > area(old) * 13 / 10, "{cell:?} is not much bigger than {old:?}");
        let slots = layout_slots(&m, cell, gap, &blockers);
        assert!(slots.len() >= 4);
        assert!(broken_rules(&m, Some(cell), &slots, 4, gap, &raw, false).is_empty());
        // Duas de cada lado, em ordem de leitura: esquerda, direita, esquerda, direita.
        let v: Vec<_> = slots.iter().take(4).map(|s| visible(s, cell, ROBLOX_FRAME)).collect();
        assert!(v[0].2 <= 787 - 20 && v[2].2 <= 787 - 20, "{v:?}");
        assert!(v[1].0 >= 787 + 986 + 20 && v[3].0 >= 787 + 986 + 20, "{v:?}");
        assert!(v[0].1 < v[2].1);
    }

    #[test]
    fn without_a_window_outside_the_grid_the_whole_monitor_is_the_only_layout() {
        let area = (0, 0, 1920, 1040);
        assert_eq!(area_layouts(area, &[], FrameMargins::default()), vec![vec![area]]);
        // Janela de fora em outro monitor também não divide este.
        assert_eq!(area_layouts(area, &[(3000, 0, 800, 600)], FrameMargins::default()), vec![vec![area]]);
    }

    #[test]
    fn the_strips_stop_at_the_visible_edge_of_the_window_outside() {
        let area = (0, 0, 2000, 1000);
        let raw = [(793, 100, 414, 407)]; // visível de 800 a 1200, 100 a 500
        let seen = visible_blockers(&raw, ROBLOX_FRAME);
        assert_eq!(blocker_visible_rect(seen[0], ROBLOX_FRAME), (800, 100, 400, 400));
        let layouts = area_layouts(area, &seen, ROBLOX_FRAME);
        assert_eq!(layouts[0], vec![area]);
        assert!(layouts.contains(&vec![(0, 0, 800, 1000), (1200, 0, 800, 1000)]));
        assert!(layouts.contains(&vec![(0, 0, 2000, 100), (0, 500, 2000, 500)]));
    }

    /// Quando dividir não ganha nada, a grade é a de sempre (no monitor
    /// inteiro, sem as células cobertas).
    #[test]
    fn a_tie_keeps_the_whole_monitor_layout() {
        let m = [monitor(1, 0, 0, 1000, 1000)];
        let corner = [(0, 0, 410, 410)];
        let whole = layout_free_slots(&[(0, 0, 1000, 1000)], (400, 400), GridGap::from(10), &corner);
        assert_eq!(layout_slots(&m, (400, 400), 10, &corner), whole);
    }

    // ── número do monitor ──────────────────────────────────────────────────

    #[test]
    fn the_monitor_number_is_the_one_windows_shows() {
        assert_eq!(display_number(r"\\.\DISPLAY1"), Some(1));
        assert_eq!(display_number(r"\\.\DISPLAY12"), Some(12));
        assert_eq!(display_number("\\\\.\\display2\0\0"), Some(2));
        assert_eq!(display_number(r"\\.\DISPLAY"), None);
        assert_eq!(display_number(r"\\.\DISPLAY0"), None);
        assert_eq!(display_number(r"\\.\DISPLAY1\Monitor0"), None);
        assert_eq!(display_number(""), None);
    }

    // ── trazer para a frente ───────────────────────────────────────────────

    #[test]
    fn raising_a_window_never_takes_focus_moves_or_resizes_it() {
        let flags = raise_swp_flags();
        assert_ne!(flags & SWP_NOACTIVATE, 0);
        assert_ne!(flags & SWP_NOMOVE, 0);
        assert_ne!(flags & SWP_NOSIZE, 0);
        assert_eq!(flags & SWP_NOZORDER, 0, "raising is a z-order change");
        // A grade do launch continua sem mexer na ordem.
        assert_ne!(grid_swp_flags(false) & SWP_NOZORDER, 0);
        assert_ne!(grid_swp_flags(true) & SWP_NOZORDER, 0);
    }

    #[test]
    fn raising_goes_through_topmost_and_back_unless_the_window_already_is_topmost() {
        use windows_sys::Win32::UI::WindowsAndMessaging::{HWND_NOTOPMOST, HWND_TOPMOST};
        assert_eq!(raise_steps(false), &[HWND_TOPMOST as isize, HWND_NOTOPMOST as isize]);
        assert!(raise_steps(true).is_empty());
    }

}

#[cfg(test)]
mod win_grid_foreground_tests {
    use super::*;

    const MAIN: (i32, i32, i32, i32) = (-2560, 5, 0, 1397);

    /// Medido no PC do dono em 13/11/2026: com o MultiAlt e a grade no mesmo
    /// monitor, o Arrange in grid trazia as janelas para a frente e o MultiAlt
    /// continuava a janela ativa, atrás delas — clicar nele não o trazia de
    /// volta (o Windows não reativa a janela que já está ativa). O primeiro
    /// plano passa para a última janela trazida que cobre o MultiAlt.
    #[test]
    fn a_grid_over_the_app_takes_the_foreground() {
        let raised = [(11, (-2354, 239, -1832, 691)), (12, (-1812, 239, -1290, 691))];
        assert_eq!(foreground_after_raise(true, MAIN, &raised), Some(12));
    }

    /// Grade no outro monitor: nada cobre o MultiAlt, o foco fica com ele.
    #[test]
    fn a_grid_on_another_monitor_leaves_the_focus_alone() {
        let raised = [(11, (199, 234, 735, 693)), (12, (741, 234, 1277, 693))];
        assert_eq!(foreground_after_raise(true, MAIN, &raised), None);
    }

    /// A janela ativa é de outro programa: o botão não mexe no foco dela.
    #[test]
    fn another_programs_window_keeps_the_focus() {
        let raised = [(11, (-2354, 239, -1832, 691))];
        assert_eq!(foreground_after_raise(false, MAIN, &raised), None);
    }

    #[test]
    fn touching_edges_do_not_count_as_covering() {
        let raised = [(11, (0, 5, 500, 500))];
        assert_eq!(foreground_after_raise(true, MAIN, &raised), None);
    }
}

// Contrato do lote B04 (docs/gpl-rewrite/specs/B04-versions-windows-optimization.md, §12).
#[cfg(test)]
#[path = "__contract__/b04_windowing_contract_tests.rs"]
mod b04_windowing_contract_tests;
