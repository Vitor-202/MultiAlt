// Controle de CPU por cliente: página Session, ao lado do limite de memória.
// Ver docs/features/performance.md ("Controle de CPU") e a análise em
// docs/analise-cpu-e-easy-setup.md (seção 1).
//
// Duas ferramentas, num Job do Windows por cliente:
//
// - **Prioridade de CPU por peso** (a padrão): Alta / Normal / Baixa, por conta
//   (campo `CpuPriority`) e um padrão de todas (`Optimization.CpuPriority`).
//   `JOB_OBJECT_CPU_RATE_CONTROL_WEIGHT_BASED`, peso 9 / — / 1: um cliente só
//   cede CPU **quando falta CPU**. Com CPU sobrando, todos rodam livres e
//   ninguém atrasa — o que o teste de 11/10/2026 mostrou ser o problema de
//   desacelerar o fundo (a conta "teleportava" para os outros jogadores).
//   Normal = sem controle (o cliente fica como o Windows o abriu).
// - **Teto rígido**, opcional, por conta (campo `CpuCapCores`) ou padrão de todas
//   (`Optimization.CpuCapCores`, o seletor "CPU limit per client" da página
//   Session; a escolha da conta, até Normal, vence o padrão), para alt
//   parada (AFK). Em núcleos ("até 1 núcleo", "½ núcleo") e convertido para o
//   `CpuRate` do Job, que é fração da máquina inteira:
//   `CpuRate = 10000 × núcleos / threads lógicas`. Os 25% do perfil de
//   otimização num PC de 28 threads são 7 núcleos — não limitam nada. O teto
//   desacelera de verdade: a tela avisa que a conta que anda pode atrasar e
//   teleportar para os outros.
//
// Peso e teto são exclusivos no mesmo Job; trocar de um para o outro é
// reconfigurar o mesmo Job (`set_client_job_cpu_rate`, platform/windows). O
// Job que o launch criou (perfil com teto de CPU/memória) é reaproveitado;
// sem nenhum, o app cria um só com o controle de CPU. Voltar ao normal devolve
// o que o launch deu (o teto do perfil, se tinha; senão, sem controle). O
// processo não sai do Job (o Windows não deixa), mas um Job sem controle é o
// mesmo que nenhum.
//
// Regras (as do teto de memória e as da regra nº 1):
// - Só clientes **que o app abriu** (rastreados e não adotados). Cliente do
//   site nunca é tocado.
// - O PID é conferido como Roblox logo antes de mexer (o Windows reaproveita
//   PIDs).
// - Nunca fecha nada (o Job não tem `KILL_ON_JOB_CLOSE`), nunca atrasa nem
//   recusa launch: roda no laço do monitor de quedas, a cada 2 s, e falha vira
//   uma linha no Console (uma vez por escolha — não insiste em laço).
// - Carência de 20 s para cliente novo: o launch aplica o perfil (com até 15 s
//   de atraso) e o Job dele é o que o controle reaproveita.
// - **Grátis nas duas builds** desde 05/12/2026 (decisão do dono; era PRO,
//   `ProFeature::CpuControl`): nenhum passo pede licença. As escolhas gravadas
//   na época do PRO (INI e campos da conta) valem como estão. Fechar o app
//   devolve os clientes ao normal (o Job continua com o processo depois que o
//   app sai).

/// Carência de um cliente recém-aberto (ver o topo).
const CPU_STARTUP_GRACE_MS: i64 = 20_000;
/// Pesos do Job (1–9; 5 é o de todo processo sem controle).
const CPU_WEIGHT_HIGH: u32 = 9;
const CPU_WEIGHT_LOW: u32 = 1;
/// Teto mínimo e máximo, em núcleos. Abaixo de ¼ o cliente mal desenha.
const CPU_CAP_MIN_CORES: f64 = 0.25;
const CPU_CAP_MAX_CORES: f64 = 256.0;
/// Campos da conta e chave do INI.
const CPU_PRIORITY_FIELD: &str = "CpuPriority";
const CPU_CAP_FIELD: &str = "CpuCapCores";
/// Chave do INI (seção `Optimization`) com o teto padrão de todas as contas.
const CPU_DEFAULT_CAP_KEY: &str = "CpuCapCores";
/// Modo de eficiência (EcoQoS), núcleos e "só no fundo" (05/12/2026): o mesmo
/// nome no campo da conta e na chave do padrão em `[Optimization]`. Vazio =
/// segue o padrão; o padrão vazio = desligado.
const CPU_ECO_FIELD: &str = "CpuEcoMode";
const CPU_CORES_FIELD: &str = "CpuCores";
const CPU_BACKGROUND_ONLY_FIELD: &str = "CpuBackgroundOnly";
/// "Só no fundo": quanto tempo um cliente fica fora de uso antes de voltar ao
/// limite. Soltar o cliente que a pessoa abriu é imediato; limitar de novo
/// espera, para ir e voltar entre janelas não ficar trocando (sem vaivém).
const CPU_BACKGROUND_SETTLE_MS: i64 = 10_000;
/// Olhadas seguidas (2 s cada) com a janela de um cliente na frente para ele
/// virar o "em uso": passar por uma janela no alt-tab não troca nada.
const CPU_FOCUS_CONFIRM_TICKS: u32 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CpuPriority {
    High,
    Normal,
    Low,
}

/// `high` / `normal` / `low` (sem diferença de maiúsculas). Vazio ou outro
/// texto = `None` (segue o padrão).
fn parse_cpu_priority(raw: &str) -> Option<CpuPriority> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "high" => Some(CpuPriority::High),
        "normal" => Some(CpuPriority::Normal),
        "low" => Some(CpuPriority::Low),
        _ => None,
    }
}

/// O teto escrito no campo da conta, em núcleos (`0.5`, `1`, `0,5`). `None` =
/// sem teto (vazio, `0`, `off` ou ilegível).
fn parse_cpu_cap_cores(raw: &str) -> Option<f64> {
    let raw = raw.trim();
    if raw.is_empty() || raw.eq_ignore_ascii_case("off") {
        return None;
    }
    let cores = raw.replace(',', ".").parse::<f64>().ok()?;
    if !cores.is_finite() || cores <= 0.0 {
        return None;
    }
    Some(cores.clamp(CPU_CAP_MIN_CORES, CPU_CAP_MAX_CORES))
}

/// Núcleos → `CpuRate` do Job (fração da máquina inteira, 1–10000). `None`
/// quando o teto não limitaria nada (núcleos ≥ threads lógicas do PC).
fn cpu_rate_for_cores(cores: f64, logical_threads: u32) -> Option<u32> {
    let threads = f64::from(logical_threads.max(1));
    let rate = (10_000.0 * cores / threads).round();
    if rate >= 10_000.0 {
        return None;
    }
    Some(rate.max(1.0) as u32)
}

/// O controle que um cliente deve ter agora.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CpuControl {
    /// Sem controle: como o Windows o abriu.
    Off,
    /// Peso 1–9 (`WEIGHT_BASED`).
    Weight(u32),
    /// `CpuRate` 1–10000 (`HARD_CAP`).
    Cap(u32),
}

fn control_for_priority(priority: CpuPriority) -> CpuControl {
    match priority {
        CpuPriority::High => CpuControl::Weight(CPU_WEIGHT_HIGH),
        CpuPriority::Normal => CpuControl::Off,
        CpuPriority::Low => CpuControl::Weight(CPU_WEIGHT_LOW),
    }
}

/// O que vale para a conta, da escolha mais específica para a mais geral:
/// o teto dela; a prioridade dela (até Normal, que a tira do teto padrão);
/// o teto padrão de todas (`Optimization.CpuCapCores`); a prioridade padrão
/// (`Optimization.CpuPriority`); Normal se nada estiver escrito.
fn effective_cpu_control(
    priority_field: Option<&str>,
    cap_field: Option<&str>,
    default_raw: &str,
    default_cap_raw: &str,
    logical_threads: u32,
) -> CpuControl {
    let rate_of = |raw: &str| parse_cpu_cap_cores(raw).and_then(|cores| cpu_rate_for_cores(cores, logical_threads));
    if let Some(rate) = cap_field.and_then(rate_of) {
        return CpuControl::Cap(rate);
    }
    let own_priority = priority_field.and_then(parse_cpu_priority);
    if own_priority.is_none() {
        if let Some(rate) = rate_of(default_cap_raw) {
            return CpuControl::Cap(rate);
        }
    }
    let priority = own_priority
        .or_else(|| parse_cpu_priority(default_raw))
        .unwrap_or(CpuPriority::Normal);
    control_for_priority(priority)
}

// ── modo de eficiência, núcleos e "só no fundo" ─────────────────────────────

/// Em que núcleos o cliente roda.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum CoreChoice {
    #[default]
    All,
    /// Só os E-cores (os de menor classe de eficiência).
    Efficiency,
    /// Só os P-cores.
    Performance,
}

impl CoreChoice {
    fn code(self) -> &'static str {
        match self {
            CoreChoice::All => "all",
            CoreChoice::Efficiency => "efficiency",
            CoreChoice::Performance => "performance",
        }
    }
}

/// `on`/`off` (e `true`/`1`/`yes`, `false`/`0`/`no`). Vazio ou outro texto =
/// `None` (segue o padrão).
fn parse_cpu_toggle(raw: &str) -> Option<bool> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "on" | "true" | "1" | "yes" => Some(true),
        "off" | "false" | "0" | "no" => Some(false),
        _ => None,
    }
}

/// `all` / `efficiency` / `performance`. Vazio ou outro texto = `None`.
fn parse_core_choice(raw: &str) -> Option<CoreChoice> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "all" => Some(CoreChoice::All),
        "efficiency" => Some(CoreChoice::Efficiency),
        "performance" => Some(CoreChoice::Performance),
        _ => None,
    }
}

/// O texto gravado de cada escolha (o campo da conta, ou a chave do padrão).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct CpuOptionFields {
    eco: Option<String>,
    cores: Option<String>,
    background_only: Option<String>,
}

/// O que vale para a conta: modo de eficiência, núcleos e "só no fundo".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct CpuOptions {
    eco: bool,
    cores: CoreChoice,
    background_only: bool,
}

/// A escolha da conta vence o padrão; vazio ou ilegível segue o padrão; nada
/// escrito em lugar nenhum = desligado. É o único ponto que junta os dois
/// níveis: a camada de padrões por grupo (wip/group-defaults: conta > grupo >
/// global) entra aqui, entre `own` e `defaults`.
fn effective_cpu_options(own: &CpuOptionFields, defaults: &CpuOptionFields) -> CpuOptions {
    fn pick<T>(own: &Option<String>, default: &Option<String>, parse: fn(&str) -> Option<T>) -> Option<T> {
        own.as_deref().and_then(parse).or_else(|| default.as_deref().and_then(parse))
    }
    CpuOptions {
        eco: pick(&own.eco, &defaults.eco, parse_cpu_toggle).unwrap_or(false),
        cores: pick(&own.cores, &defaults.cores, parse_core_choice).unwrap_or_default(),
        background_only: pick(&own.background_only, &defaults.background_only, parse_cpu_toggle).unwrap_or(false),
    }
}

/// Os núcleos do PC, como o controle precisa (vem de `cpu_core_topology` no
/// Windows; independente do sistema para os testes).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct CoreMasks {
    performance: u64,
    efficiency: u64,
    /// Processador híbrido, num grupo só: dá para separar.
    split: bool,
}

/// A máscara de afinidade de uma escolha. `None` = todos os núcleos (o
/// normal), e também quando o PC não tem dois tipos de núcleo: aí a escolha não
/// muda nada (a tela avisa). Nunca uma máscara vazia.
fn affinity_for(choice: CoreChoice, masks: CoreMasks) -> Option<u64> {
    if !masks.split {
        return None;
    }
    let mask = match choice {
        CoreChoice::All => return None,
        CoreChoice::Efficiency => masks.efficiency,
        CoreChoice::Performance => masks.performance,
    };
    (mask != 0).then_some(mask)
}

/// O que um cliente deve ter agora.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct CpuWant {
    job: CpuControl,
    eco: bool,
    cores: CoreChoice,
}

/// `always`: o controle do Job de sempre (teto ou peso); `lifted`: o do cliente
/// em uso com "só no fundo" (só a prioridade, sem teto). Sem "só no fundo", o
/// foco não muda nada. Com ele, o cliente em uso fica só com a prioridade (sem
/// teto, sem modo de eficiência, todos os núcleos) e os do fundo com tudo.
fn desired_cpu_want(always: CpuControl, lifted: CpuControl, options: CpuOptions, in_background: bool) -> CpuWant {
    if options.background_only && !in_background {
        return CpuWant {
            job: lifted,
            eco: false,
            cores: CoreChoice::All,
        };
    }
    CpuWant {
        job: always,
        eco: options.eco,
        cores: options.cores,
    }
}

/// Qual cliente está em uso, com histerese: a janela de um cliente nosso tem
/// que estar na frente por `CPU_FOCUS_CONFIRM_TICKS` olhadas seguidas. Janela
/// de fora (Discord, o próprio MultiAlt, um cliente do site) não troca nada: o
/// último cliente em uso continua sendo ele, enquanto existir (o mesmo do
/// `next_active_pid` da otimização que segue o foco).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct FocusTracker {
    active: Option<u32>,
    candidate: Option<u32>,
    streak: u32,
}

impl FocusTracker {
    fn observe(&mut self, foreground: Option<u32>, ours: &HashSet<u32>) {
        if self.active.is_some_and(|pid| !ours.contains(&pid)) {
            self.active = None;
        }
        match foreground.filter(|pid| ours.contains(pid)) {
            None => {}
            Some(pid) if Some(pid) == self.active => {
                self.candidate = None;
                self.streak = 0;
            }
            Some(pid) => {
                if self.candidate == Some(pid) {
                    self.streak += 1;
                } else {
                    self.candidate = Some(pid);
                    self.streak = 1;
                }
                if self.streak >= CPU_FOCUS_CONFIRM_TICKS {
                    self.active = Some(pid);
                    self.candidate = None;
                    self.streak = 0;
                }
            }
        }
    }
}

/// Um ajuste do cliente (modo de eficiência ou núcleos): o que o app pôs por
/// último (`None` = nada, ou já devolveu) e a escolha que o Windows recusou
/// (não insiste até ela mudar).
#[derive(Debug, Clone, PartialEq, Eq)]
struct Knob<T> {
    applied: Option<T>,
    failed: Option<Option<T>>,
}

impl<T> Default for Knob<T> {
    fn default() -> Self {
        Self { applied: None, failed: None }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum KnobStep<T> {
    Nothing,
    Apply(T),
    Restore,
}

/// `desired` `None` = o normal. Só mexe quando algo muda.
fn plan_knob<T: Copy + PartialEq>(desired: Option<T>, applied: Option<T>) -> KnobStep<T> {
    match (desired, applied) {
        (None, None) => KnobStep::Nothing,
        (Some(want), Some(have)) if want == have => KnobStep::Nothing,
        (None, Some(_)) => KnobStep::Restore,
        (Some(want), _) => KnobStep::Apply(want),
    }
}

/// Threads lógicas do PC (o `CpuRate` do Job é fração delas todas).
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn logical_threads() -> u32 {
    std::thread::available_parallelism()
        .map(|n| n.get() as u32)
        .unwrap_or(1)
        .max(1)
}

/// O que fazer com o Job de um cliente nesta passada.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CpuJobStep {
    Nothing,
    /// Põe o controle (reconfigura o Job que o cliente tem ou cria um).
    Apply(CpuControl),
    /// Volta ao que o launch deu.
    Restore(CpuControl),
}

/// `applied`: o que o app pôs por último (`None` = nunca mexeu, ou já
/// devolveu). `restore_to`: o que o launch deu.
fn plan_cpu_job(desired: CpuControl, applied: Option<CpuControl>, restore_to: CpuControl) -> CpuJobStep {
    match (desired, applied) {
        (CpuControl::Off, None) => CpuJobStep::Nothing,
        (want, Some(have)) if want == have => CpuJobStep::Nothing,
        (CpuControl::Off, Some(_)) => CpuJobStep::Restore(restore_to),
        (want, _) => CpuJobStep::Apply(want),
    }
}

/// O acompanhamento de um cliente.
#[derive(Debug, Clone, PartialEq, Eq)]
struct CpuWatch {
    pid: u32,
    first_seen_ms: i64,
    applied: Option<CpuControl>,
    /// O que o launch deu (lido na primeira vez que o app mexe).
    restore_to: Option<CpuControl>,
    /// Escolha que o Windows recusou: não insiste até a escolha mudar.
    failed: Option<CpuControl>,
    /// Modo de eficiência (aplicado = `Some(())`).
    eco: Knob<()>,
    /// A máscara de power throttling que o launch deu (lida antes de mexer).
    eco_base: Option<u32>,
    /// Núcleos (aplicado = a máscara).
    cores: Knob<u64>,
    cores_choice: CoreChoice,
    /// Os núcleos de antes (lidos antes de mexer): é para eles que volta.
    cores_restore: Option<u64>,
    /// Última olhada em que este cliente era o em uso ("só no fundo").
    last_active_ms: Option<i64>,
    /// Na última passada estava solto por ser o em uso.
    lifted: bool,
}

impl CpuWatch {
    fn new(pid: u32, now_ms: i64) -> Self {
        Self {
            pid,
            first_seen_ms: now_ms,
            applied: None,
            restore_to: None,
            failed: None,
            eco: Knob::default(),
            eco_base: None,
            cores: Knob::default(),
            cores_choice: CoreChoice::All,
            cores_restore: None,
            last_active_ms: None,
            lifted: false,
        }
    }
}

/// Um cliente do app nesta passada.
#[derive(Debug, Clone)]
struct CpuClient {
    user_id: i64,
    pid: u32,
    /// O controle do Job de sempre (`effective_cpu_control`).
    desired: CpuControl,
    /// O controle do Job do cliente em uso com "só no fundo" (sem teto).
    lifted: CpuControl,
    options: CpuOptions,
}

/// O que o controle precisa do sistema (dublê nos testes). Os métodos com
/// corpo são os do modo de eficiência e dos núcleos: o padrão é "não sei / o
/// Windows recusou", e o `WindowsCpuOs` responde de verdade.
trait CpuOs {
    /// O PID ainda é um cliente do Roblox?
    fn is_roblox(&self, pid: u32) -> bool;
    /// O que o launch deu a este cliente: o teto do perfil se o Job dele
    /// existe e tem teto; senão, sem controle.
    fn launch_control(&self, pid: u32) -> CpuControl;
    fn apply(&self, pid: u32, control: CpuControl) -> Result<(), String>;
    /// O PID dono da janela da frente.
    fn foreground(&self) -> Option<u32> {
        None
    }
    fn core_masks(&self) -> CoreMasks {
        CoreMasks::default()
    }
    /// A máscara de power throttling que o launch deu (o perfil de otimização).
    fn launch_eco_mask(&self, _pid: u32) -> u32 {
        0
    }
    fn apply_eco(&self, _pid: u32, _on: bool, _base: u32) -> Result<(), String> {
        Err("Efficiency mode is not available here".to_string())
    }
    /// Os núcleos do processo agora.
    fn affinity(&self, _pid: u32) -> Option<u64> {
        None
    }
    fn apply_affinity(&self, _pid: u32, _mask: u64) -> Result<(), String> {
        Err("The core choice is not available here".to_string())
    }
    /// Entre um cliente devolvido e o próximo, ao fechar o app: uma pausa curta
    /// para as mudanças não chegarem a todos de uma vez.
    fn pause_between_clients(&self) {}
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum CpuNotice {
    Applied { user_id: i64, control: CpuControl },
    Restored { user_id: i64 },
    Failed { user_id: i64, error: String },
    EcoOn { user_id: i64 },
    EcoOff { user_id: i64 },
    Cores { user_id: i64, choice: CoreChoice },
    CoresRestored { user_id: i64 },
}

impl CpuNotice {
    #[cfg_attr(not(target_os = "windows"), allow(dead_code))]
    fn user_id(&self) -> i64 {
        match self {
            CpuNotice::Applied { user_id, .. }
            | CpuNotice::Restored { user_id }
            | CpuNotice::Failed { user_id, .. }
            | CpuNotice::EcoOn { user_id }
            | CpuNotice::EcoOff { user_id }
            | CpuNotice::Cores { user_id, .. }
            | CpuNotice::CoresRestored { user_id } => *user_id,
        }
    }
}

#[derive(Default)]
struct CpuControlMonitor {
    watches: HashMap<i64, CpuWatch>,
    views: HashMap<i64, ClientCpuView>,
    focus: FocusTracker,
}

impl CpuControlMonitor {
    fn step(&mut self, os: &impl CpuOs, user_id: i64, desired: CpuControl) -> Option<CpuNotice> {
        let watch = self.watches.get_mut(&user_id)?;
        let restore_to = watch.restore_to.unwrap_or(CpuControl::Off);
        let step = plan_cpu_job(desired, watch.applied, restore_to);
        let target = match step {
            CpuJobStep::Nothing => return None,
            CpuJobStep::Apply(control) | CpuJobStep::Restore(control) => control,
        };
        if watch.failed == Some(desired) {
            return None;
        }
        if !os.is_roblox(watch.pid) {
            return None;
        }
        if watch.restore_to.is_none() {
            // Primeira vez neste cliente: guarda o que o launch deu, antes de
            // mexer (depois o Job já é do controle e não diz mais nada).
            watch.restore_to = Some(os.launch_control(watch.pid));
        }
        match os.apply(watch.pid, target) {
            Ok(()) => {
                watch.failed = None;
                Some(match step {
                    CpuJobStep::Restore(_) => {
                        watch.applied = None;
                        CpuNotice::Restored { user_id }
                    }
                    _ => {
                        watch.applied = Some(target);
                        CpuNotice::Applied { user_id, control: target }
                    }
                })
            }
            Err(error) => {
                watch.failed = Some(desired);
                Some(CpuNotice::Failed { user_id, error })
            }
        }
    }

    /// Modo de eficiência: liga por cima do que o launch deu, desliga de volta
    /// para ele.
    fn step_eco(&mut self, os: &impl CpuOs, user_id: i64, on: bool) -> Option<CpuNotice> {
        let watch = self.watches.get_mut(&user_id)?;
        let desired = on.then_some(());
        let step = plan_knob(desired, watch.eco.applied);
        if step == KnobStep::Nothing || watch.eco.failed == Some(desired) || !os.is_roblox(watch.pid) {
            return None;
        }
        let base = *watch.eco_base.get_or_insert_with(|| os.launch_eco_mask(watch.pid));
        match os.apply_eco(watch.pid, on, base) {
            Ok(()) => {
                watch.eco.failed = None;
                watch.eco.applied = desired;
                Some(if on { CpuNotice::EcoOn { user_id } } else { CpuNotice::EcoOff { user_id } })
            }
            Err(error) => {
                watch.eco.failed = Some(desired);
                Some(CpuNotice::Failed { user_id, error })
            }
        }
    }

    /// Núcleos: guarda os de antes na primeira vez (sem conseguir lê-los, não
    /// mexe — não daria para devolver) e volta para eles.
    fn step_cores(&mut self, os: &impl CpuOs, user_id: i64, choice: CoreChoice, masks: CoreMasks) -> Option<CpuNotice> {
        let watch = self.watches.get_mut(&user_id)?;
        let desired = affinity_for(choice, masks);
        let step = plan_knob(desired, watch.cores.applied);
        if step == KnobStep::Nothing || watch.cores.failed == Some(desired) || !os.is_roblox(watch.pid) {
            return None;
        }
        if watch.cores_restore.is_none() {
            watch.cores_restore = os.affinity(watch.pid);
        }
        let result = match (step, watch.cores_restore) {
            (_, None) => Err("Could not read the cores of this client".to_string()),
            (KnobStep::Apply(mask), Some(_)) => os.apply_affinity(watch.pid, mask),
            (_, Some(before)) => os.apply_affinity(watch.pid, before),
        };
        match result {
            Ok(()) => {
                watch.cores.failed = None;
                watch.cores.applied = desired;
                Some(match desired {
                    Some(_) => {
                        watch.cores_choice = choice;
                        CpuNotice::Cores { user_id, choice }
                    }
                    None => {
                        watch.cores_choice = CoreChoice::All;
                        CpuNotice::CoresRestored { user_id }
                    }
                })
            }
            Err(error) => {
                watch.cores.failed = Some(desired);
                Some(CpuNotice::Failed { user_id, error })
            }
        }
    }

    fn tick(&mut self, os: &impl CpuOs, clients: &[CpuClient], now_ms: i64) -> Vec<CpuNotice> {
        let present: HashSet<i64> = clients.iter().map(|c| c.user_id).collect();
        self.watches.retain(|uid, _| present.contains(uid));
        self.views.retain(|uid, _| present.contains(uid));
        // "Só no fundo": quem está em uso. Só pergunta ao Windows se alguma
        // conta pediu.
        if clients.iter().any(|c| c.options.background_only) {
            let ours: HashSet<u32> = clients.iter().map(|c| c.pid).collect();
            self.focus.observe(os.foreground(), &ours);
        } else {
            self.focus = FocusTracker::default();
        }
        let active = self.focus.active;
        let needs_masks = clients.iter().any(|c| c.options.cores != CoreChoice::All)
            || self.watches.values().any(|w| w.cores.applied.is_some());
        let masks = if needs_masks { os.core_masks() } else { CoreMasks::default() };
        let mut notices = Vec::new();
        for client in clients {
            let watch = self
                .watches
                .entry(client.user_id)
                .or_insert_with(|| CpuWatch::new(client.pid, now_ms));
            if watch.pid != client.pid {
                // Cliente novo da mesma conta (o Job do antigo foi com ele).
                *watch = CpuWatch::new(client.pid, now_ms);
            }
            if active == Some(client.pid) {
                watch.last_active_ms = Some(now_ms);
            }
            let in_background = active != Some(client.pid)
                && watch
                    .last_active_ms
                    .is_none_or(|t| now_ms.saturating_sub(t) > CPU_BACKGROUND_SETTLE_MS);
            let want = desired_cpu_want(client.desired, client.lifted, client.options, in_background);
            let lifted_now = client.options.background_only && !in_background;
            let in_grace = now_ms.saturating_sub(watch.first_seen_ms) < CPU_STARTUP_GRACE_MS;
            if !in_grace {
                let focus_changed = watch.lifted != lifted_now;
                watch.lifted = lifted_now;
                let mut mine: Vec<CpuNotice> = [
                    self.step(os, client.user_id, want.job),
                    self.step_eco(os, client.user_id, want.eco),
                    self.step_cores(os, client.user_id, want.cores, masks),
                ]
                .into_iter()
                .flatten()
                .collect();
                if focus_changed {
                    // Troca de janela: não enche o Console a cada alt-tab;
                    // só a recusa aparece.
                    mine.retain(|n| matches!(n, CpuNotice::Failed { .. }));
                }
                notices.extend(mine);
            }
            let watch = &self.watches[&client.user_id];
            let wanted_cores = affinity_for(want.cores, masks);
            let wants_any = want.job != CpuControl::Off || want.eco || wanted_cores.is_some();
            let job_failed = watch.failed == Some(want.job);
            let eco_failed = watch.eco.failed == Some(want.eco.then_some(()));
            let cores_failed = watch.cores.failed == Some(wanted_cores);
            let job_ok = watch.applied == (want.job != CpuControl::Off).then_some(want.job);
            let eco_ok = watch.eco.applied.is_some() == want.eco;
            let cores_ok = watch.cores.applied == wanted_cores;
            let pending = (want.job != CpuControl::Off && watch.applied != Some(want.job) && !job_failed)
                || (want.eco && watch.eco.applied.is_none() && !eco_failed)
                || (wanted_cores.is_some() && watch.cores.applied != wanted_cores && !cores_failed);
            self.views.insert(
                client.user_id,
                ClientCpuView {
                    applied: wants_any && job_ok && eco_ok && cores_ok,
                    pending,
                    failed: job_failed || eco_failed || cores_failed,
                    eco: watch.eco.applied.is_some(),
                    cores: watch.cores.applied.map(|_| watch.cores_choice.code().to_string()),
                    lifted: lifted_now,
                },
            );
        }
        notices
    }

    /// Devolve todo cliente que o app mexeu (licença vencida, app fechando).
    fn release_all(&mut self, os: &impl CpuOs) -> Vec<CpuNotice> {
        let ids: Vec<i64> = self.watches.keys().copied().collect();
        let last = ids.len().saturating_sub(1);
        let mut notices = Vec::new();
        for (index, user_id) in ids.into_iter().enumerate() {
            if let Some(watch) = self.watches.get_mut(&user_id) {
                watch.failed = None;
                watch.eco.failed = None;
                watch.cores.failed = None;
            }
            let mut mine: Vec<CpuNotice> = self.step(os, user_id, CpuControl::Off).into_iter().collect();
            mine.extend(self.step_eco(os, user_id, false));
            mine.extend(self.step_cores(os, user_id, CoreChoice::All, CoreMasks::default()));
            // Quem não foi mexido não custa pausa; quem foi dá um respiro ao próximo.
            let touched = !mine.is_empty();
            notices.extend(mine);
            if touched && index < last {
                os.pause_between_clients();
            }
        }
        self.watches.clear();
        self.views.clear();
        self.focus = FocusTracker::default();
        notices
    }

    /// PIDs cujo CPU (o Job) o controle manda agora.
    fn owned_pids(&self) -> HashSet<u32> {
        self.watches
            .values()
            .filter(|w| w.applied.is_some())
            .map(|w| w.pid)
            .collect()
    }

    /// PIDs com o modo de eficiência do controle ligado: o laço do foco não
    /// pode apagá-lo.
    fn eco_owned_pids(&self) -> HashSet<u32> {
        self.watches
            .values()
            .filter(|w| w.eco.applied.is_some())
            .map(|w| w.pid)
            .collect()
    }
}

/// `CpuRate` → núcleos, para a linha do Console ("0.5", "1", "0.25").
fn cores_for_rate(rate: u32, logical_threads: u32) -> String {
    let cores = (f64::from(rate) * f64::from(logical_threads.max(1)) / 10_000.0 * 100.0).round() / 100.0;
    let text = format!("{cores:.2}");
    text.trim_end_matches('0').trim_end_matches('.').to_string()
}

fn cpu_control_text(control: CpuControl, logical_threads: u32) -> LogMsg {
    match control {
        CpuControl::Weight(w) if w >= CPU_WEIGHT_HIGH => log_msg!("CPU priority set to High"),
        CpuControl::Weight(_) => log_msg!("CPU priority set to Low"),
        CpuControl::Cap(rate) => {
            let cores = cores_for_rate(rate, logical_threads);
            if cores == "1" {
                log_msg!("CPU limited to 1 core")
            } else {
                log_msg!("CPU limited to {{cores}} cores", cores = cores)
            }
        }
        CpuControl::Off => log_msg!("CPU back to normal"),
    }
}

/// Linha do Console de um aviso (traduzível, como as do teto de memória).
fn cpu_console_line(notice: &CpuNotice, logical_threads: u32) -> LogMsg {
    match notice {
        CpuNotice::Applied { control, .. } => cpu_control_text(*control, logical_threads),
        CpuNotice::Restored { .. } => log_msg!("CPU back to normal"),
        CpuNotice::Failed { error, .. } => {
            log_msg!("Could not change the CPU control of this client: {{error}}", error = error.clone())
        }
        CpuNotice::EcoOn { .. } => log_msg!("Efficiency mode on"),
        CpuNotice::EcoOff { .. } => log_msg!("Efficiency mode off"),
        CpuNotice::Cores { choice: CoreChoice::Efficiency, .. } => log_msg!("CPU kept on the efficiency cores"),
        CpuNotice::Cores { choice: CoreChoice::Performance, .. } => log_msg!("CPU kept on the performance cores"),
        CpuNotice::Cores { choice: CoreChoice::All, .. } | CpuNotice::CoresRestored { .. } => {
            log_msg!("CPU back on every core")
        }
    }
}

/// Último retrato, para o `get_running_instances`.
static CLIENT_CPU_VIEWS: LazyLock<Mutex<HashMap<i64, ClientCpuView>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

/// PIDs cujo CPU o controle manda. Trava folha (ninguém pega outra trava com
/// ela presa): o launch e o laço do foco perguntam por ela.
static CPU_CONTROL_OWNED: LazyLock<Mutex<HashSet<u32>>> = LazyLock::new(|| Mutex::new(HashSet::new()));

/// PIDs com o modo de eficiência do controle ligado. Trava folha, como a de cima:
/// o laço do foco pergunta por ela antes de gravar a máscara de power throttling.
static CPU_CONTROL_ECO_OWNED: LazyLock<Mutex<HashSet<u32>>> = LazyLock::new(|| Mutex::new(HashSet::new()));

pub(crate) fn client_cpu_of(user_id: i64) -> Option<ClientCpuView> {
    CLIENT_CPU_VIEWS.lock().ok()?.get(&user_id).cloned()
}

/// O controle de CPU manda no Job deste cliente? Aí o launch não cria outro Job
/// e o laço do foco não devolve o teto do perfil por cima.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(crate) fn cpu_control_owns_job(pid: u32) -> bool {
    CPU_CONTROL_OWNED.lock().map(|owned| owned.contains(&pid)).unwrap_or(false)
}

/// O controle de CPU ligou o modo de eficiência neste cliente? Aí o laço do
/// foco (FollowFocus) mantém o bit ao gravar a política dele.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(crate) fn cpu_control_owns_eco(pid: u32) -> bool {
    CPU_CONTROL_ECO_OWNED.lock().map(|owned| owned.contains(&pid)).unwrap_or(false)
}

/// O que o controle de CPU mantém agora num cliente (o "medir ao vivo" devolve
/// para isto ao fim de cada teste: vale o que está gravado agora, não o que
/// estava no começo do teste). `job: None` = o controle nunca mexeu no Job.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct CpuHeld {
    job: Option<CpuControl>,
    eco: bool,
    cores: Option<u64>,
}

static CPU_CONTROL_HELD: LazyLock<Mutex<HashMap<u32, CpuHeld>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

fn cpu_held_of(watch: &CpuWatch) -> CpuHeld {
    CpuHeld {
        job: watch.applied.or(watch.restore_to),
        eco: watch.eco.applied.is_some(),
        cores: watch.cores.applied.or(watch.cores_restore),
    }
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn cpu_control_held(pid: u32) -> Option<CpuHeld> {
    CPU_CONTROL_HELD.lock().ok()?.get(&pid).copied()
}

fn publish_cpu_state(monitor: &CpuControlMonitor) {
    if let Ok(mut held) = CPU_CONTROL_HELD.lock() {
        *held = monitor.watches.values().map(|w| (w.pid, cpu_held_of(w))).collect();
    }
    if let Ok(mut views) = CLIENT_CPU_VIEWS.lock() {
        *views = monitor.views.clone();
    }
    if let Ok(mut owned) = CPU_CONTROL_OWNED.lock() {
        *owned = monitor.owned_pids();
    }
    if let Ok(mut owned) = CPU_CONTROL_ECO_OWNED.lock() {
        *owned = monitor.eco_owned_pids();
    }
}

/// O que a tela do cartão precisa (`get_cpu_control_info`).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct CpuControlInfo {
    /// Threads lógicas: "½ núcleo" num PC de 28 é ~1,8% da máquina.
    logical_threads: u32,
    /// Processador com P-cores e E-cores (num grupo só): a escolha de núcleos
    /// funciona. Sem isso a tela avisa que ela não muda nada.
    hybrid: bool,
    /// Threads lógicas dos P-cores e dos E-cores (0 sem núcleos híbridos).
    performance_threads: u32,
    efficiency_threads: u32,
}

/// Os núcleos deste PC para o controle (`cpu_core_topology` no Windows).
#[cfg(target_os = "windows")]
fn this_pc_core_masks() -> CoreMasks {
    let t = platform::windows::cpu_core_topology();
    CoreMasks {
        performance: t.performance_mask,
        efficiency: t.efficiency_mask,
        split: t.can_split(),
    }
}

#[cfg(not(target_os = "windows"))]
fn this_pc_core_masks() -> CoreMasks {
    CoreMasks::default()
}

#[tauri::command]
fn get_cpu_control_info() -> Result<CpuControlInfo, String> {
    let masks = this_pc_core_masks();
    Ok(CpuControlInfo {
        logical_threads: logical_threads(),
        hybrid: masks.split,
        performance_threads: if masks.split { masks.performance.count_ones() } else { 0 },
        efficiency_threads: if masks.split { masks.efficiency.count_ones() } else { 0 },
    })
}

#[cfg(target_os = "windows")]
struct WindowsCpuOs<'a> {
    settings: &'a SettingsStore,
    alive: std::cell::OnceCell<HashSet<u32>>,
}

#[cfg(target_os = "windows")]
impl CpuOs for WindowsCpuOs<'_> {
    fn is_roblox(&self, pid: u32) -> bool {
        self.alive
            .get_or_init(|| platform::windows::get_roblox_pids().into_iter().collect())
            .contains(&pid)
    }
    fn launch_control(&self, pid: u32) -> CpuControl {
        // Um teste do "medir ao vivo" em andamento neste cliente: o que vale é o
        // de antes do teste, não o que o teste pôs no Job.
        if let Some(saved) = live_measure_saved_of(pid) {
            return saved.job;
        }
        if !platform::windows::client_has_job(pid) {
            return CpuControl::Off;
        }
        // O teto de CPU do Job que o perfil de otimização (grátis) deu no launch.
        match platform::windows::launch_job_cpu_cap_percent(self.settings, pid) {
            Some(percent) => CpuControl::Cap(percent.clamp(5, 100) * 100),
            None => CpuControl::Off,
        }
    }
    fn foreground(&self) -> Option<u32> {
        platform::windows::foreground_window_pid()
    }
    fn core_masks(&self) -> CoreMasks {
        this_pc_core_masks()
    }
    fn launch_eco_mask(&self, pid: u32) -> u32 {
        platform::windows::launch_power_throttling_mask(self.settings, pid)
    }
    fn apply_eco(&self, pid: u32, on: bool, base: u32) -> Result<(), String> {
        platform::windows::set_client_eco_qos(pid, on, base)
    }
    fn affinity(&self, pid: u32) -> Option<u64> {
        if let Some(saved) = live_measure_saved_of(pid) {
            return saved.affinity;
        }
        platform::windows::client_affinity(pid).map(|(own, _)| own)
    }
    fn apply_affinity(&self, pid: u32, mask: u64) -> Result<(), String> {
        platform::windows::set_client_affinity(pid, mask)
    }
    fn pause_between_clients(&self) {
        exit_release_pause();
    }
    fn apply(&self, pid: u32, control: CpuControl) -> Result<(), String> {
        use platform::windows::JobCpuRate;
        let rate = match control {
            CpuControl::Off => JobCpuRate::Off,
            CpuControl::Weight(w) => JobCpuRate::Weight(w),
            CpuControl::Cap(r) => JobCpuRate::HardCap(r),
        };
        platform::windows::set_client_job_cpu_rate(pid, rate).map(|_| ())
    }
}

#[cfg(target_os = "windows")]
static CPU_CONTROL_MONITOR: LazyLock<Mutex<CpuControlMonitor>> =
    LazyLock::new(|| Mutex::new(CpuControlMonitor::default()));

/// Uma passada (no laço do monitor de quedas, a cada 2 s).
#[cfg(target_os = "windows")]
fn cpu_control_pass(app: &tauri::AppHandle) -> Vec<CpuNotice> {
    let settings = app.state::<SettingsStore>();
    let os = WindowsCpuOs {
        settings: settings.inner(),
        alive: std::cell::OnceCell::new(),
    };
    let Ok(mut monitor) = CPU_CONTROL_MONITOR.lock() else {
        return Vec::new();
    };
    let launched: Vec<(i64, u32)> = platform::windows::tracker()
        .get_all()
        .into_iter()
        .filter(|process| !process.adopted)
        .map(|process| (process.user_id, process.pid))
        .collect();
    let default_raw = settings.get_string("Optimization", "CpuPriority");
    let default_cap_raw = settings.get_string("Optimization", CPU_DEFAULT_CAP_KEY);
    let defaults = CpuOptionFields {
        eco: Some(settings.get_string("Optimization", CPU_ECO_FIELD)),
        cores: Some(settings.get_string("Optimization", CPU_CORES_FIELD)),
        background_only: Some(settings.get_string("Optimization", CPU_BACKGROUND_ONLY_FIELD)),
    };
    let threads = logical_threads();
    type AccountCpuFields = (Option<String>, Option<String>, CpuOptionFields);
    let fields: HashMap<i64, AccountCpuFields> = if launched.is_empty() {
        HashMap::new()
    } else {
        // Com os padrões do grupo da conta por baixo (group_defaults.rs).
        let group_defaults = data::accounts::GroupDefaults::load(&settings);
        app.state::<AccountStore>()
            .get_all()
            .unwrap_or_default()
            .into_iter()
            .map(|a| {
                let f = group_defaults.resolve(&a);
                let own = CpuOptionFields {
                    eco: a.fields.get(CPU_ECO_FIELD).cloned(),
                    cores: a.fields.get(CPU_CORES_FIELD).cloned(),
                    background_only: a.fields.get(CPU_BACKGROUND_ONLY_FIELD).cloned(),
                };
                (
                    a.user_id,
                    (f.get(CPU_PRIORITY_FIELD).cloned(), f.get(CPU_CAP_FIELD).cloned(), own),
                )
            })
            .collect()
    };
    let clients: Vec<CpuClient> = launched
        .into_iter()
        .map(|(user_id, pid)| {
            let (priority, cap, own) = fields.get(&user_id).cloned().unwrap_or_default();
            CpuClient {
                user_id,
                pid,
                desired: effective_cpu_control(priority.as_deref(), cap.as_deref(), &default_raw, &default_cap_raw, threads),
                // O cliente em uso com "só no fundo": só a prioridade, sem teto.
                lifted: effective_cpu_control(priority.as_deref(), None, &default_raw, "", threads),
                options: effective_cpu_options(&own, &defaults),
            }
        })
        .collect();
    let notices = monitor.tick(&os, &clients, now_ms());
    publish_cpu_state(&monitor);
    notices
}

#[cfg(target_os = "windows")]
pub(crate) async fn cpu_control_tick(app: &tauri::AppHandle) {
    let handle = app.clone();
    let notices = tokio::task::spawn_blocking(move || cpu_control_pass(&handle))
        .await
        .unwrap_or_default();
    let threads = logical_threads();
    for notice in &notices {
        let level = if matches!(notice, CpuNotice::Failed { .. }) { "warn" } else { "info" };
        emit_launch_log(app, notice.user_id(), level, "cpu", cpu_console_line(notice, threads));
    }
}

/// Ao fechar o app: o Job continua com o processo depois que o app sai, então
/// cada cliente que o controle mexeu volta ao normal antes.
#[cfg(target_os = "windows")]
pub(crate) fn release_cpu_control_on_exit(app: &tauri::AppHandle) -> usize {
    let settings = app.state::<SettingsStore>();
    let os = WindowsCpuOs {
        settings: settings.inner(),
        alive: std::cell::OnceCell::new(),
    };
    let mut touched = 0;
    if let Ok(mut monitor) = CPU_CONTROL_MONITOR.lock() {
        let notices = monitor.release_all(&os);
        touched = notices.iter().map(CpuNotice::user_id).collect::<HashSet<_>>().len();
        publish_cpu_state(&monitor);
    }
    touched
}

#[cfg(test)]
mod cpu_control_tests {
    use super::*;
    use std::cell::RefCell;

    const START: i64 = 1_000_000;
    const AFTER_GRACE: i64 = START + CPU_STARTUP_GRACE_MS;

    // ── padrões por grupo: conta > grupo > global ──────────────────────────

    /// O que a passada faz: resolve os campos com o grupo por baixo e manda o
    /// par (prioridade, teto) para `effective_cpu_control`.
    fn cpu_through_group(own: &[(&str, &str)], group: &[(&str, &str)], default_raw: &str, default_cap: &str) -> CpuControl {
        let map = |pairs: &[(&str, &str)]| pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect::<HashMap<_, _>>();
        let f = crate::data::accounts::resolve_group_fields(&map(own), &map(group));
        effective_cpu_control(
            f.get(CPU_PRIORITY_FIELD).map(String::as_str),
            f.get(CPU_CAP_FIELD).map(String::as_str),
            default_raw,
            default_cap,
            8,
        )
    }

    #[test]
    fn the_group_cpu_default_sits_between_the_account_and_the_global_settings() {
        // Grupo vence o global (prioridade e teto).
        assert_eq!(cpu_through_group(&[], &[("CpuCapCores", "2")], "low", ""), CpuControl::Cap(2500));
        assert_eq!(cpu_through_group(&[], &[("CpuPriority", "high")], "low", "4"), CpuControl::Weight(9));
        // Conta vence o grupo: a prioridade dela não é engolida pelo teto do grupo.
        assert_eq!(cpu_through_group(&[("CpuPriority", "high")], &[("CpuCapCores", "2")], "", ""), CpuControl::Weight(9));
        assert_eq!(cpu_through_group(&[("CpuCapCores", "4")], &[("CpuPriority", "low")], "", ""), CpuControl::Cap(5000));
        // Sem nada no grupo, segue o global.
        assert_eq!(cpu_through_group(&[], &[], "low", ""), CpuControl::Weight(1));
        assert_eq!(cpu_through_group(&[], &[("CpuCapCores", "garbage")], "", "2"), CpuControl::Cap(2500));
    }

    // ── conta: prioridade e teto ───────────────────────────────────────────

    #[test]
    fn priority_maps_to_a_weight_and_normal_means_no_control() {
        assert_eq!(effective_cpu_control(Some("high"), None, "", "", 8), CpuControl::Weight(9));
        assert_eq!(effective_cpu_control(Some("LOW"), None, "", "", 8), CpuControl::Weight(1));
        assert_eq!(effective_cpu_control(Some("normal"), None, "low", "", 8), CpuControl::Off);
    }

    #[test]
    fn the_accounts_priority_wins_over_the_default_and_nothing_written_is_normal() {
        assert_eq!(effective_cpu_control(None, None, "low", "", 8), CpuControl::Weight(1));
        assert_eq!(effective_cpu_control(Some(""), None, "high", "", 8), CpuControl::Weight(9));
        assert_eq!(effective_cpu_control(Some("garbage"), None, "low", "", 8), CpuControl::Weight(1));
        assert_eq!(effective_cpu_control(None, None, "", "", 8), CpuControl::Off, "off by default");
        assert_eq!(effective_cpu_control(None, None, "nonsense", "", 8), CpuControl::Off);
    }

    #[test]
    fn a_hard_cap_wins_over_any_priority() {
        assert_eq!(effective_cpu_control(Some("high"), Some("1"), "high", "", 4), CpuControl::Cap(2_500));
        assert_eq!(effective_cpu_control(None, Some("0.5"), "low", "", 4), CpuControl::Cap(1_250));
    }

    #[test]
    fn an_empty_zero_or_off_cap_follows_the_priority() {
        for raw in ["", "0", "off", "OFF", "-1", "abc"] {
            assert_eq!(effective_cpu_control(Some("low"), Some(raw), "", "", 8), CpuControl::Weight(1), "{raw:?}");
        }
    }

    /// O teto padrão de todas as contas (`Optimization.CpuCapCores`, o seletor
    /// "CPU limit per client" da página Session): vale para quem não escolheu
    /// nada, vence a prioridade padrão e perde para qualquer escolha da conta.
    #[test]
    fn the_default_cap_covers_accounts_that_chose_nothing() {
        assert_eq!(effective_cpu_control(None, None, "", "1", 4), CpuControl::Cap(2_500));
        assert_eq!(effective_cpu_control(None, None, "high", "0.5", 4), CpuControl::Cap(1_250), "wins over the default priority");
        assert_eq!(effective_cpu_control(Some(""), Some(""), "low", "1", 4), CpuControl::Cap(2_500), "empty fields choose nothing");
    }

    #[test]
    fn an_account_choice_wins_over_the_default_cap() {
        // Prioridade da conta (até Normal) tira a conta do teto padrão: é como a
        // principal fica de fora.
        assert_eq!(effective_cpu_control(Some("normal"), None, "", "1", 4), CpuControl::Off);
        assert_eq!(effective_cpu_control(Some("high"), None, "", "1", 4), CpuControl::Weight(9));
        // Teto da conta vence o padrão.
        assert_eq!(effective_cpu_control(None, Some("2"), "", "0.5", 4), CpuControl::Cap(5_000));
    }

    #[test]
    fn an_unusable_default_cap_is_no_cap() {
        for raw in ["", "0", "off", "abc", "-1"] {
            assert_eq!(effective_cpu_control(None, None, "low", raw, 8), CpuControl::Weight(1), "{raw:?}");
        }
        // Teto padrão que não limitaria nada neste PC.
        assert_eq!(effective_cpu_control(None, None, "low", "8", 8), CpuControl::Weight(1));
    }

    // ── núcleos → CpuRate ──────────────────────────────────────────────────

    /// O `CpuRate` é fração da máquina inteira: o mesmo "1 núcleo" é 1/28 num
    /// PC de 28 threads e 1/4 num de 4.
    #[test]
    fn a_core_is_converted_by_the_number_of_logical_threads() {
        assert_eq!(cpu_rate_for_cores(1.0, 28), Some(357));
        assert_eq!(cpu_rate_for_cores(1.0, 4), Some(2_500));
        assert_eq!(cpu_rate_for_cores(0.5, 28), Some(179));
        assert_eq!(cpu_rate_for_cores(0.5, 8), Some(625));
        assert_eq!(cpu_rate_for_cores(2.0, 16), Some(1_250));
        assert_eq!(cpu_rate_for_cores(0.25, 64), Some(39));
    }

    #[test]
    fn a_cap_that_would_not_limit_anything_is_no_cap() {
        assert_eq!(cpu_rate_for_cores(4.0, 4), None);
        assert_eq!(cpu_rate_for_cores(8.0, 4), None);
        assert_eq!(effective_cpu_control(Some("low"), Some("8"), "", "", 4), CpuControl::Weight(1));
    }

    #[test]
    fn the_rate_never_rounds_to_zero_and_a_zero_thread_count_is_safe() {
        assert_eq!(cpu_rate_for_cores(0.25, 100_000), Some(1));
        assert_eq!(cpu_rate_for_cores(0.25, 0), Some(2_500), "0 threads read as 1");
    }

    #[test]
    fn cores_are_read_with_a_dot_or_a_comma_and_kept_in_range() {
        assert_eq!(parse_cpu_cap_cores("0,5"), Some(0.5));
        assert_eq!(parse_cpu_cap_cores(" 1.5 "), Some(1.5));
        assert_eq!(parse_cpu_cap_cores("0.01"), Some(CPU_CAP_MIN_CORES));
        assert_eq!(parse_cpu_cap_cores("99999"), Some(CPU_CAP_MAX_CORES));
        assert_eq!(parse_cpu_cap_cores("NaN"), None);
        assert_eq!(parse_cpu_cap_cores("inf"), None);
    }

    // ── plano do Job ───────────────────────────────────────────────────────

    #[test]
    fn the_plan_touches_a_client_only_when_something_changes() {
        let off = CpuControl::Off;
        assert_eq!(plan_cpu_job(off, None, off), CpuJobStep::Nothing, "never touched, still normal");
        let w = CpuControl::Weight(1);
        assert_eq!(plan_cpu_job(w, None, off), CpuJobStep::Apply(w));
        assert_eq!(plan_cpu_job(w, Some(w), off), CpuJobStep::Nothing);
    }

    /// Peso ↔ teto: o mesmo Job é reconfigurado com o controle novo.
    #[test]
    fn switching_between_weight_and_cap_is_one_apply_on_the_same_job() {
        let w = CpuControl::Weight(1);
        let cap = CpuControl::Cap(179);
        assert_eq!(plan_cpu_job(cap, Some(w), CpuControl::Off), CpuJobStep::Apply(cap));
        assert_eq!(plan_cpu_job(w, Some(cap), CpuControl::Off), CpuJobStep::Apply(w));
    }

    /// Voltar ao normal devolve o que o launch deu: o teto do perfil, se tinha.
    #[test]
    fn back_to_normal_restores_what_the_launch_gave() {
        assert_eq!(
            plan_cpu_job(CpuControl::Off, Some(CpuControl::Weight(9)), CpuControl::Off),
            CpuJobStep::Restore(CpuControl::Off)
        );
        assert_eq!(
            plan_cpu_job(CpuControl::Off, Some(CpuControl::Weight(9)), CpuControl::Cap(2_500)),
            CpuJobStep::Restore(CpuControl::Cap(2_500))
        );
    }

    // ── monitor ────────────────────────────────────────────────────────────

    #[derive(Default)]
    struct FakeOs {
        dead: HashSet<u32>,
        launch: HashMap<u32, CpuControl>,
        refuse: bool,
        applied: RefCell<Vec<(u32, CpuControl)>>,
        pauses: std::cell::Cell<u32>,
    }

    impl CpuOs for FakeOs {
        fn is_roblox(&self, pid: u32) -> bool {
            !self.dead.contains(&pid)
        }
        fn launch_control(&self, pid: u32) -> CpuControl {
            self.launch.get(&pid).copied().unwrap_or(CpuControl::Off)
        }
        fn apply(&self, pid: u32, control: CpuControl) -> Result<(), String> {
            if self.refuse {
                return Err("access denied".into());
            }
            self.applied.borrow_mut().push((pid, control));
            Ok(())
        }
        fn pause_between_clients(&self) {
            self.pauses.set(self.pauses.get() + 1);
        }
    }

    fn client(user_id: i64, pid: u32, desired: CpuControl) -> CpuClient {
        CpuClient { user_id, pid, desired, lifted: desired, options: CpuOptions::default() }
    }

    #[test]
    fn a_client_that_just_opened_is_left_alone() {
        let os = FakeOs::default();
        let mut monitor = CpuControlMonitor::default();
        let clients = [client(1, 10, CpuControl::Weight(1))];
        assert!(monitor.tick(&os, &clients, START).is_empty());
        assert!(monitor.tick(&os, &clients, START + 10_000).is_empty());
        assert!(os.applied.borrow().is_empty());
        assert!(monitor.views[&1].pending);
        assert_eq!(
            monitor.tick(&os, &clients, AFTER_GRACE),
            vec![CpuNotice::Applied { user_id: 1, control: CpuControl::Weight(1) }]
        );
        assert!(monitor.views[&1].applied);
        assert!(!monitor.views[&1].pending);
    }

    /// Live: mudar a escolha de um cliente aberto aplica na passada seguinte,
    /// sem reabrir, e o mesmo valor não é reaplicado a cada 2 s.
    #[test]
    fn a_change_applies_live_once() {
        let os = FakeOs::default();
        let mut monitor = CpuControlMonitor::default();
        monitor.tick(&os, &[client(1, 10, CpuControl::Weight(1))], START);
        monitor.tick(&os, &[client(1, 10, CpuControl::Weight(1))], AFTER_GRACE);
        monitor.tick(&os, &[client(1, 10, CpuControl::Weight(1))], AFTER_GRACE + 2_000);
        monitor.tick(&os, &[client(1, 10, CpuControl::Cap(179))], AFTER_GRACE + 4_000);
        monitor.tick(&os, &[client(1, 10, CpuControl::Cap(179))], AFTER_GRACE + 6_000);
        assert_eq!(
            *os.applied.borrow(),
            vec![(10, CpuControl::Weight(1)), (10, CpuControl::Cap(179))]
        );
    }

    #[test]
    fn turning_it_off_returns_the_client_to_normal() {
        let os = FakeOs::default();
        let mut monitor = CpuControlMonitor::default();
        monitor.tick(&os, &[client(1, 10, CpuControl::Cap(179))], START);
        monitor.tick(&os, &[client(1, 10, CpuControl::Cap(179))], AFTER_GRACE);
        assert!(monitor.owned_pids().contains(&10));
        let notices = monitor.tick(&os, &[client(1, 10, CpuControl::Off)], AFTER_GRACE + 2_000);
        assert_eq!(notices, vec![CpuNotice::Restored { user_id: 1 }]);
        assert_eq!(os.applied.borrow().last(), Some(&(10, CpuControl::Off)));
        assert!(monitor.owned_pids().is_empty(), "the launch's job settings are free again");
        assert!(!monitor.views[&1].applied);
    }

    /// O cliente abriu com o teto do perfil de otimização: voltar ao normal
    /// devolve esse teto, não "sem controle".
    #[test]
    fn turning_it_off_gives_back_the_launch_profiles_cap() {
        let os = FakeOs {
            launch: HashMap::from([(10, CpuControl::Cap(2_500))]),
            ..Default::default()
        };
        let mut monitor = CpuControlMonitor::default();
        monitor.tick(&os, &[client(1, 10, CpuControl::Weight(9))], START);
        monitor.tick(&os, &[client(1, 10, CpuControl::Weight(9))], AFTER_GRACE);
        monitor.tick(&os, &[client(1, 10, CpuControl::Off)], AFTER_GRACE + 2_000);
        assert_eq!(
            *os.applied.borrow(),
            vec![(10, CpuControl::Weight(9)), (10, CpuControl::Cap(2_500))]
        );
    }

    /// Normal sem nunca ter mexido: o cliente não é tocado (nem o teto do
    /// perfil que o launch deu).
    #[test]
    fn a_normal_client_is_never_touched() {
        let os = FakeOs::default();
        let mut monitor = CpuControlMonitor::default();
        monitor.tick(&os, &[client(1, 10, CpuControl::Off)], START);
        assert!(monitor.tick(&os, &[client(1, 10, CpuControl::Off)], AFTER_GRACE).is_empty());
        assert!(os.applied.borrow().is_empty());
        let view = &monitor.views[&1];
        assert!(!view.applied && !view.pending && !view.failed);
    }

    /// O Windows reaproveita PIDs: um PID que não é mais do Roblox não é tocado.
    #[test]
    fn a_pid_that_is_no_longer_roblox_is_never_touched() {
        let os = FakeOs {
            dead: HashSet::from([10]),
            ..Default::default()
        };
        let mut monitor = CpuControlMonitor::default();
        monitor.tick(&os, &[client(1, 10, CpuControl::Weight(1))], START);
        assert!(monitor.tick(&os, &[client(1, 10, CpuControl::Weight(1))], AFTER_GRACE).is_empty());
        assert!(os.applied.borrow().is_empty());
    }

    /// Falhou (o Roblox protege o processo, o Job aninhado foi recusado...):
    /// uma linha no Console e mais nada até a escolha mudar.
    #[test]
    fn a_refusal_is_reported_once_and_not_retried_in_a_loop() {
        let os = FakeOs {
            refuse: true,
            ..Default::default()
        };
        let mut monitor = CpuControlMonitor::default();
        let clients = [client(1, 10, CpuControl::Weight(1))];
        monitor.tick(&os, &clients, START);
        let first = monitor.tick(&os, &clients, AFTER_GRACE);
        assert!(matches!(first.as_slice(), [CpuNotice::Failed { user_id: 1, .. }]));
        assert!(monitor.views[&1].failed);
        for i in 1..30 {
            assert!(monitor.tick(&os, &clients, AFTER_GRACE + i * 2_000).is_empty());
        }
        // Outra escolha: tenta de novo.
        let again = monitor.tick(&os, &[client(1, 10, CpuControl::Cap(179))], AFTER_GRACE + 100_000);
        assert!(matches!(again.as_slice(), [CpuNotice::Failed { .. }]));
    }

    #[test]
    fn a_new_client_of_the_same_account_gets_a_new_grace() {
        let os = FakeOs::default();
        let mut monitor = CpuControlMonitor::default();
        monitor.tick(&os, &[client(1, 10, CpuControl::Weight(1))], START);
        monitor.tick(&os, &[client(1, 10, CpuControl::Weight(1))], AFTER_GRACE);
        assert!(monitor.tick(&os, &[client(1, 11, CpuControl::Weight(1))], AFTER_GRACE + 2_000).is_empty());
        assert!(!monitor.owned_pids().contains(&10));
    }

    #[test]
    fn a_client_that_left_is_forgotten() {
        let os = FakeOs::default();
        let mut monitor = CpuControlMonitor::default();
        monitor.tick(&os, &[client(1, 10, CpuControl::Weight(1))], START);
        monitor.tick(&os, &[client(1, 10, CpuControl::Weight(1))], AFTER_GRACE);
        monitor.tick(&os, &[], AFTER_GRACE + 2_000);
        assert!(monitor.views.is_empty());
        assert!(monitor.owned_pids().is_empty());
    }

    /// Licença vencida (ou app fechando): todo cliente mexido volta ao normal;
    /// o que nunca foi mexido não é tocado.
    #[test]
    fn release_all_returns_every_touched_client_to_normal() {
        let os = FakeOs::default();
        let mut monitor = CpuControlMonitor::default();
        let clients = [
            client(1, 10, CpuControl::Weight(1)),
            client(2, 20, CpuControl::Cap(179)),
            client(3, 30, CpuControl::Off),
        ];
        monitor.tick(&os, &clients, START);
        monitor.tick(&os, &clients, AFTER_GRACE);
        os.applied.borrow_mut().clear();
        let mut notices = monitor.release_all(&os);
        notices.sort_by_key(|n| match n {
            CpuNotice::Restored { user_id } => *user_id,
            _ => 0,
        });
        assert_eq!(notices, vec![CpuNotice::Restored { user_id: 1 }, CpuNotice::Restored { user_id: 2 }]);
        let mut applied = os.applied.borrow().clone();
        applied.sort_by_key(|(pid, _)| *pid);
        assert_eq!(applied, vec![(10, CpuControl::Off), (20, CpuControl::Off)]);
        assert!(monitor.views.is_empty() && monitor.owned_pids().is_empty());
    }

    /// Ao fechar o app a devolução vai um cliente por vez: há uma pausa depois de
    /// cada cliente mexido que não é o último, e nenhuma por quem não foi mexido.
    #[test]
    fn release_all_pauses_between_touched_clients_only() {
        let os = FakeOs::default();
        let mut monitor = CpuControlMonitor::default();
        let clients = [
            client(1, 10, CpuControl::Weight(1)),
            client(2, 20, CpuControl::Weight(1)),
            client(3, 30, CpuControl::Weight(1)),
        ];
        monitor.tick(&os, &clients, START);
        monitor.tick(&os, &clients, AFTER_GRACE);
        monitor.release_all(&os);
        assert_eq!(os.pauses.get(), 2, "three touched clients, a pause between each pair");

        let os = FakeOs::default();
        let mut monitor = CpuControlMonitor::default();
        let clients = [client(1, 10, CpuControl::Weight(1)), client(2, 20, CpuControl::Off), client(3, 30, CpuControl::Off)];
        monitor.tick(&os, &clients, START);
        monitor.tick(&os, &clients, AFTER_GRACE);
        monitor.release_all(&os);
        assert!(os.pauses.get() <= 1, "untouched clients cost no pause");
        let os = FakeOs::default();
        let mut monitor = CpuControlMonitor::default();
        monitor.release_all(&os);
        assert_eq!(os.pauses.get(), 0);
    }

    /// Mesmo depois de uma recusa, licença vencida tenta devolver.
    #[test]
    fn release_all_tries_even_after_a_refusal() {
        let mut os = FakeOs::default();
        let mut monitor = CpuControlMonitor::default();
        monitor.tick(&os, &[client(1, 10, CpuControl::Weight(1))], START);
        monitor.tick(&os, &[client(1, 10, CpuControl::Weight(1))], AFTER_GRACE);
        os.refuse = true;
        monitor.tick(&os, &[client(1, 10, CpuControl::Cap(179))], AFTER_GRACE + 2_000);
        os.refuse = false;
        monitor.release_all(&os);
        assert_eq!(os.applied.borrow().last(), Some(&(10, CpuControl::Off)));
    }

    // ── grátis (05/12/2026) ────────────────────────────────────────────────

    /// Era PRO: sem licença nenhuma (build grátis ou PRO sem key) o comando
    /// responde, e o arquivo entra nas duas builds.
    #[test]
    fn cpu_control_runs_without_a_license() {
        crate::license::set_test_pro(Some(false));
        assert!(get_cpu_control_info().unwrap().logical_threads >= 1);
        crate::license::set_test_pro(None);
        let lib = include_str!("../lib.rs");
        assert!(lib.contains("include!(\"commands/cpu_control.rs\");"));
        assert!(!lib.contains("#[cfg(feature = \"pro\")]\ninclude!(\"commands/cpu_control.rs\");"));
        assert!(!lib.contains("cpu_control_free_stub"));
        let source = include_str!("cpu_control.rs");
        assert!(!source.contains(concat!("require_pro", "(")));
        assert!(!source.contains(concat!("is_pro", "_active")));
    }

    // ── tela e Console ─────────────────────────────────────────────────────

    #[test]
    fn the_view_reaches_the_screen_in_camel_case() {
        let json = serde_json::to_value(ClientCpuView {
            applied: true,
            pending: false,
            failed: false,
            eco: false,
            cores: None,
            lifted: false,
        })
        .unwrap();
        assert_eq!(json["applied"], true);
        assert_eq!(json["pending"], false);
        assert_eq!(json["failed"], false);
        let info = serde_json::to_value(CpuControlInfo {
            logical_threads: 28,
            hybrid: false,
            performance_threads: 0,
            efficiency_threads: 0,
        })
        .unwrap();
        assert_eq!(info["logicalThreads"], 28);
    }

    #[test]
    fn the_console_line_says_what_happened() {
        let line = |n: CpuNotice| cpu_console_line(&n, 28).render();
        assert_eq!(line(CpuNotice::Applied { user_id: 1, control: CpuControl::Weight(9) }), "CPU priority set to High");
        assert_eq!(line(CpuNotice::Applied { user_id: 1, control: CpuControl::Weight(1) }), "CPU priority set to Low");
        assert_eq!(
            line(CpuNotice::Applied { user_id: 1, control: CpuControl::Cap(cpu_rate_for_cores(0.5, 28).unwrap()) }),
            "CPU limited to 0.5 cores"
        );
        assert_eq!(
            line(CpuNotice::Applied { user_id: 1, control: CpuControl::Cap(cpu_rate_for_cores(1.0, 28).unwrap()) }),
            "CPU limited to 1 core"
        );
        assert_eq!(cores_for_rate(cpu_rate_for_cores(0.25, 8).unwrap(), 8), "0.25");
        assert_eq!(cores_for_rate(cpu_rate_for_cores(2.0, 16).unwrap(), 16), "2");
        assert_eq!(line(CpuNotice::Restored { user_id: 1 }), "CPU back to normal");
        assert!(line(CpuNotice::Failed { user_id: 1, error: "x".into() }).starts_with("Could not change the CPU control"));
    }

    #[test]
    fn the_field_names_match_the_screen() {
        // src/utils/cpuControl.ts grava estes nomes.
        assert_eq!(CPU_PRIORITY_FIELD, "CpuPriority");
        assert_eq!(CPU_CAP_FIELD, "CpuCapCores");
        assert_eq!(CPU_DEFAULT_CAP_KEY, "CpuCapCores");
        assert_eq!(CPU_ECO_FIELD, "CpuEcoMode");
        assert_eq!(CPU_CORES_FIELD, "CpuCores");
        assert_eq!(CPU_BACKGROUND_ONLY_FIELD, "CpuBackgroundOnly");
    }
}

/// Modo de eficiência, núcleos e "só no fundo" (o gerente que segue o foco),
/// pedido do dono de 05/12/2026. Ver docs/features/performance.md.
#[cfg(test)]
mod cpu_control_extras_tests {
    use super::*;
    use std::cell::{Cell, RefCell};

    const START: i64 = 1_000_000;
    const AFTER_GRACE: i64 = START + CPU_STARTUP_GRACE_MS;
    const P_MASK: u64 = 0x0F;
    const E_MASK: u64 = 0xF0;
    const ALL: u64 = 0xFF;

    #[derive(Debug, Clone, PartialEq, Eq)]
    enum Call {
        Job(u32, CpuControl),
        Eco(u32, bool, u32),
        Cores(u32, u64),
    }

    struct FakeOs {
        foreground: Cell<Option<u32>>,
        split: bool,
        launch_eco: u32,
        refuse_eco: bool,
        refuse_cores: bool,
        unreadable_affinity: bool,
        calls: RefCell<Vec<Call>>,
    }

    impl Default for FakeOs {
        fn default() -> Self {
            Self {
                foreground: Cell::new(None),
                split: true,
                launch_eco: 0,
                refuse_eco: false,
                refuse_cores: false,
                unreadable_affinity: false,
                calls: RefCell::new(Vec::new()),
            }
        }
    }

    impl CpuOs for FakeOs {
        fn is_roblox(&self, _pid: u32) -> bool {
            true
        }
        fn launch_control(&self, _pid: u32) -> CpuControl {
            CpuControl::Off
        }
        fn apply(&self, pid: u32, control: CpuControl) -> Result<(), String> {
            self.calls.borrow_mut().push(Call::Job(pid, control));
            Ok(())
        }
        fn foreground(&self) -> Option<u32> {
            self.foreground.get()
        }
        fn core_masks(&self) -> CoreMasks {
            CoreMasks { performance: P_MASK, efficiency: E_MASK, split: self.split }
        }
        fn launch_eco_mask(&self, _pid: u32) -> u32 {
            self.launch_eco
        }
        fn apply_eco(&self, pid: u32, on: bool, base: u32) -> Result<(), String> {
            if self.refuse_eco {
                return Err("access denied".into());
            }
            self.calls.borrow_mut().push(Call::Eco(pid, on, base));
            Ok(())
        }
        fn affinity(&self, _pid: u32) -> Option<u64> {
            (!self.unreadable_affinity).then_some(ALL)
        }
        fn apply_affinity(&self, pid: u32, mask: u64) -> Result<(), String> {
            if self.refuse_cores {
                return Err("access denied".into());
            }
            self.calls.borrow_mut().push(Call::Cores(pid, mask));
            Ok(())
        }
    }

    fn opts(eco: bool, cores: CoreChoice, background_only: bool) -> CpuOptions {
        CpuOptions { eco, cores, background_only }
    }

    fn client_with(user_id: i64, pid: u32, desired: CpuControl, options: CpuOptions) -> CpuClient {
        CpuClient { user_id, pid, desired, lifted: CpuControl::Off, options }
    }

    fn take(os: &FakeOs) -> Vec<Call> {
        std::mem::take(&mut *os.calls.borrow_mut())
    }

    // ── leitura das escolhas ───────────────────────────────────────────────

    #[test]
    fn everything_new_is_off_unless_the_user_turns_it_on() {
        let none = CpuOptionFields::default();
        assert_eq!(effective_cpu_options(&none, &none), CpuOptions::default());
        assert_eq!(CpuOptions::default(), opts(false, CoreChoice::All, false));
    }

    #[test]
    fn the_accounts_choice_wins_over_the_default_and_empty_inherits() {
        let defaults = CpuOptionFields {
            eco: Some("on".into()),
            cores: Some("efficiency".into()),
            background_only: Some("on".into()),
        };
        assert_eq!(
            effective_cpu_options(&CpuOptionFields::default(), &defaults),
            opts(true, CoreChoice::Efficiency, true)
        );
        let own = CpuOptionFields {
            eco: Some("off".into()),
            cores: Some("all".into()),
            background_only: Some("".into()),
        };
        assert_eq!(effective_cpu_options(&own, &defaults), opts(false, CoreChoice::All, true));
    }

    #[test]
    fn toggles_and_core_choices_read_loosely_and_garbage_inherits() {
        for raw in ["on", "ON", "true", "1", "yes"] {
            assert_eq!(parse_cpu_toggle(raw), Some(true), "{raw:?}");
        }
        for raw in ["off", "false", "0", "no"] {
            assert_eq!(parse_cpu_toggle(raw), Some(false), "{raw:?}");
        }
        for raw in ["", "  ", "maybe"] {
            assert_eq!(parse_cpu_toggle(raw), None, "{raw:?}");
        }
        assert_eq!(parse_core_choice("Efficiency"), Some(CoreChoice::Efficiency));
        assert_eq!(parse_core_choice("performance"), Some(CoreChoice::Performance));
        assert_eq!(parse_core_choice("all"), Some(CoreChoice::All));
        assert_eq!(parse_core_choice("p-cores?"), None);
    }

    #[test]
    fn core_choices_map_to_the_detected_masks_and_do_nothing_without_hybrid_cores() {
        let split = CoreMasks { performance: P_MASK, efficiency: E_MASK, split: true };
        assert_eq!(affinity_for(CoreChoice::Efficiency, split), Some(E_MASK));
        assert_eq!(affinity_for(CoreChoice::Performance, split), Some(P_MASK));
        assert_eq!(affinity_for(CoreChoice::All, split), None);
        let flat = CoreMasks { split: false, ..split };
        assert_eq!(affinity_for(CoreChoice::Efficiency, flat), None);
        assert_eq!(affinity_for(CoreChoice::Performance, flat), None);
        let broken = CoreMasks { efficiency: 0, ..split };
        assert_eq!(affinity_for(CoreChoice::Efficiency, broken), None, "never an empty mask");
    }

    // ── gerente que segue o foco: o que cada cliente recebe ─────────────────

    #[test]
    fn background_only_lifts_every_limit_from_the_client_in_use() {
        let o = opts(true, CoreChoice::Efficiency, true);
        let cap = CpuControl::Cap(179);
        let low = CpuControl::Weight(1);
        assert_eq!(
            desired_cpu_want(cap, low, o, true),
            CpuWant { job: cap, eco: true, cores: CoreChoice::Efficiency },
            "in the background: the whole set"
        );
        assert_eq!(
            desired_cpu_want(cap, low, o, false),
            CpuWant { job: low, eco: false, cores: CoreChoice::All },
            "in use: only its priority"
        );
        let always = opts(true, CoreChoice::Efficiency, false);
        assert_eq!(desired_cpu_want(cap, low, always, false), desired_cpu_want(cap, low, always, true), "without background only, focus changes nothing");
    }

    #[test]
    fn the_client_in_use_needs_two_looks_and_an_outside_window_keeps_it() {
        let mut focus = FocusTracker::default();
        let ours: HashSet<u32> = [10, 20].into();
        focus.observe(Some(10), &ours);
        assert_eq!(focus.active, None, "one look is not enough");
        focus.observe(Some(10), &ours);
        assert_eq!(focus.active, Some(10));
        focus.observe(Some(999), &ours);
        focus.observe(None, &ours);
        assert_eq!(focus.active, Some(10), "Discord or MultiAlt in front keeps the last client");
        focus.observe(Some(20), &ours);
        focus.observe(Some(10), &ours);
        assert_eq!(focus.active, Some(10), "a one-look visit does not switch");
        focus.observe(Some(20), &ours);
        focus.observe(Some(20), &ours);
        assert_eq!(focus.active, Some(20));
        focus.observe(None, &[10].into());
        assert_eq!(focus.active, None, "a client that closed is not in use");
    }

    #[test]
    fn efficiency_mode_and_cores_apply_after_the_grace_and_only_once() {
        let os = FakeOs::default();
        let mut m = CpuControlMonitor::default();
        let c = [client_with(1, 10, CpuControl::Off, opts(true, CoreChoice::Efficiency, false))];
        m.tick(&os, &c, START);
        assert!(take(&os).is_empty(), "grace");
        assert!(m.views[&1].pending);
        let notices = m.tick(&os, &c, AFTER_GRACE);
        assert_eq!(take(&os), vec![Call::Eco(10, true, 0), Call::Cores(10, E_MASK)]);
        assert_eq!(notices, vec![CpuNotice::EcoOn { user_id: 1 }, CpuNotice::Cores { user_id: 1, choice: CoreChoice::Efficiency }]);
        for i in 1..10 {
            m.tick(&os, &c, AFTER_GRACE + i * 2_000);
        }
        assert!(take(&os).is_empty(), "never reapplied in a loop");
        let view = &m.views[&1];
        assert!(view.applied && view.eco && !view.pending);
        assert_eq!(view.cores.as_deref(), Some("efficiency"));
        assert!(m.eco_owned_pids().contains(&10));
        assert!(m.owned_pids().is_empty(), "the job is untouched");
    }

    #[test]
    fn turning_them_off_gives_back_what_the_launch_gave() {
        let os = FakeOs { launch_eco: PROCESS_TIMER_BIT, ..Default::default() };
        let mut m = CpuControlMonitor::default();
        let on = [client_with(1, 10, CpuControl::Off, opts(true, CoreChoice::Performance, false))];
        m.tick(&os, &on, START);
        m.tick(&os, &on, AFTER_GRACE);
        assert_eq!(take(&os), vec![Call::Eco(10, true, PROCESS_TIMER_BIT), Call::Cores(10, P_MASK)]);
        let off = [client_with(1, 10, CpuControl::Off, CpuOptions::default())];
        let notices = m.tick(&os, &off, AFTER_GRACE + 2_000);
        assert_eq!(take(&os), vec![Call::Eco(10, false, PROCESS_TIMER_BIT), Call::Cores(10, ALL)]);
        assert_eq!(notices, vec![CpuNotice::EcoOff { user_id: 1 }, CpuNotice::CoresRestored { user_id: 1 }]);
        assert!(m.eco_owned_pids().is_empty());
        let view = &m.views[&1];
        assert!(!view.applied && !view.eco && view.cores.is_none());
    }

    const PROCESS_TIMER_BIT: u32 = 4;

    #[test]
    fn release_all_gives_back_efficiency_mode_and_cores_too() {
        let os = FakeOs::default();
        let mut m = CpuControlMonitor::default();
        let c = [client_with(1, 10, CpuControl::Weight(1), opts(true, CoreChoice::Efficiency, false))];
        m.tick(&os, &c, START);
        m.tick(&os, &c, AFTER_GRACE);
        take(&os);
        m.release_all(&os);
        assert_eq!(
            take(&os),
            vec![Call::Job(10, CpuControl::Off), Call::Eco(10, false, 0), Call::Cores(10, ALL)]
        );
        assert!(m.eco_owned_pids().is_empty() && m.owned_pids().is_empty());
    }

    /// Uma recusa não custa as outras escolhas, e não é repetida em laço.
    #[test]
    fn one_refusal_does_not_block_the_others_and_is_not_retried() {
        let os = FakeOs { refuse_eco: true, ..Default::default() };
        let mut m = CpuControlMonitor::default();
        let c = [client_with(1, 10, CpuControl::Weight(1), opts(true, CoreChoice::Efficiency, false))];
        m.tick(&os, &c, START);
        let notices = m.tick(&os, &c, AFTER_GRACE);
        assert_eq!(take(&os), vec![Call::Job(10, CpuControl::Weight(1)), Call::Cores(10, E_MASK)]);
        assert_eq!(notices.iter().filter(|n| matches!(n, CpuNotice::Failed { .. })).count(), 1);
        assert!(m.views[&1].failed);
        for i in 1..10 {
            assert!(m.tick(&os, &c, AFTER_GRACE + i * 2_000).is_empty());
        }
    }

    /// Sem conseguir ler os núcleos de antes, não mexe: não daria para devolver.
    #[test]
    fn cores_are_never_changed_when_the_old_mask_cannot_be_read() {
        let os = FakeOs { unreadable_affinity: true, ..Default::default() };
        let mut m = CpuControlMonitor::default();
        let c = [client_with(1, 10, CpuControl::Off, opts(false, CoreChoice::Efficiency, false))];
        m.tick(&os, &c, START);
        let notices = m.tick(&os, &c, AFTER_GRACE);
        assert!(take(&os).is_empty());
        assert!(matches!(notices.as_slice(), [CpuNotice::Failed { .. }]));
    }

    #[test]
    fn a_core_choice_on_a_pc_without_hybrid_cores_touches_nothing() {
        let os = FakeOs { split: false, ..Default::default() };
        let mut m = CpuControlMonitor::default();
        let c = [client_with(1, 10, CpuControl::Off, opts(false, CoreChoice::Efficiency, false))];
        m.tick(&os, &c, START);
        assert!(m.tick(&os, &c, AFTER_GRACE).is_empty());
        assert!(take(&os).is_empty());
        let view = &m.views[&1];
        assert!(!view.applied && !view.pending && !view.failed);
    }

    // ── gerente que segue o foco: o laço ────────────────────────────────────

    fn adaptive_pair() -> [CpuClient; 2] {
        let o = opts(true, CoreChoice::Efficiency, true);
        let cap = CpuControl::Cap(179);
        [client_with(1, 10, cap, o), client_with(2, 20, cap, o)]
    }

    /// Duas contas com "só no fundo": a em uso roda livre, a outra fica com o
    /// teto, o modo de eficiência e os E-cores.
    #[test]
    fn the_client_in_use_runs_free_and_the_other_is_limited() {
        let os = FakeOs::default();
        let mut m = CpuControlMonitor::default();
        let c = adaptive_pair();
        os.foreground.set(Some(10));
        m.tick(&os, &c, START);
        m.tick(&os, &c, START + 2_000);
        take(&os);
        m.tick(&os, &c, AFTER_GRACE);
        assert_eq!(
            take(&os),
            vec![Call::Job(20, CpuControl::Cap(179)), Call::Eco(20, true, 0), Call::Cores(20, E_MASK)],
            "only the background one is limited"
        );
        assert!(m.views[&1].lifted);
        assert!(!m.views[&2].lifted);
    }

    /// Trocar de janela: a nova em uso é solta na hora em que se confirma; a que
    /// saiu só volta ao limite depois de 10 s fora (sem vaivém).
    #[test]
    fn switching_lifts_the_new_one_at_once_and_limits_the_old_one_later() {
        let os = FakeOs::default();
        let mut m = CpuControlMonitor::default();
        let c = adaptive_pair();
        os.foreground.set(Some(10));
        m.tick(&os, &c, START);
        m.tick(&os, &c, START + 2_000);
        m.tick(&os, &c, AFTER_GRACE);
        take(&os);
        os.foreground.set(Some(20));
        let t = AFTER_GRACE + 2_000;
        m.tick(&os, &c, t);
        assert!(take(&os).is_empty(), "one look: nothing yet");
        let lift_notices = m.tick(&os, &c, t + 2_000);
        assert_eq!(
            take(&os),
            vec![Call::Job(20, CpuControl::Off), Call::Eco(20, false, 0), Call::Cores(20, ALL)],
            "the new one is lifted; the old one is not limited yet"
        );
        assert!(lift_notices.is_empty(), "focus changes do not flood the Console");
        m.tick(&os, &c, t + 6_000);
        m.tick(&os, &c, t + 10_000);
        assert!(take(&os).is_empty(), "still inside the 10 s");
        m.tick(&os, &c, t + 2_000 + CPU_BACKGROUND_SETTLE_MS);
        assert_eq!(
            take(&os),
            vec![Call::Job(10, CpuControl::Cap(179)), Call::Eco(10, true, 0), Call::Cores(10, E_MASK)]
        );
    }

    /// Alt-tab rápido entre as duas, uma olhada em cada: nenhuma troca.
    #[test]
    fn quick_alt_tabbing_changes_nothing() {
        let os = FakeOs::default();
        let mut m = CpuControlMonitor::default();
        let c = adaptive_pair();
        os.foreground.set(Some(10));
        m.tick(&os, &c, START);
        m.tick(&os, &c, START + 2_000);
        m.tick(&os, &c, AFTER_GRACE);
        take(&os);
        for i in 1..30 {
            os.foreground.set(Some(if i % 2 == 0 { 10 } else { 20 }));
            m.tick(&os, &c, AFTER_GRACE + i * 2_000);
        }
        assert!(take(&os).is_empty());
    }

    /// Voltar para a primeira antes dos 10 s: ela nunca chegou a ser limitada.
    #[test]
    fn coming_back_within_the_settle_time_never_limits_the_first_one() {
        let os = FakeOs::default();
        let mut m = CpuControlMonitor::default();
        let c = adaptive_pair();
        os.foreground.set(Some(10));
        m.tick(&os, &c, START);
        m.tick(&os, &c, START + 2_000);
        m.tick(&os, &c, AFTER_GRACE);
        take(&os);
        os.foreground.set(Some(20));
        m.tick(&os, &c, AFTER_GRACE + 2_000);
        m.tick(&os, &c, AFTER_GRACE + 4_000);
        os.foreground.set(Some(10));
        m.tick(&os, &c, AFTER_GRACE + 6_000);
        m.tick(&os, &c, AFTER_GRACE + 8_000);
        for i in 5..20 {
            m.tick(&os, &c, AFTER_GRACE + i * 2_000);
        }
        let calls = take(&os);
        assert!(calls.iter().all(|call| !matches!(call, Call::Job(10, _) | Call::Eco(10, _, _) | Call::Cores(10, _))), "{calls:?}");
    }

    /// Sem cliente em uso (a pessoa está no MultiAlt desde o começo): todos
    /// ficam limitados — nenhum foi "o em uso".
    #[test]
    fn with_no_client_in_use_every_client_is_limited() {
        let os = FakeOs::default();
        let mut m = CpuControlMonitor::default();
        let c = adaptive_pair();
        m.tick(&os, &c, START);
        m.tick(&os, &c, AFTER_GRACE);
        let calls = take(&os);
        assert!(calls.contains(&Call::Eco(10, true, 0)) && calls.contains(&Call::Eco(20, true, 0)));
    }

    /// O laço do foco (FollowFocus) grava a máscara de power throttling a cada
    /// troca de janela: com o modo de eficiência do controle valendo, ele não
    /// pode apagá-lo.
    #[test]
    fn the_follow_focus_loop_keeps_the_efficiency_mode_of_the_cpu_control() {
        let os = FakeOs::default();
        let mut m = CpuControlMonitor::default();
        let c = [client_with(1, 10, CpuControl::Off, opts(true, CoreChoice::All, false))];
        m.tick(&os, &c, START);
        m.tick(&os, &c, AFTER_GRACE);
        publish_cpu_state(&m);
        assert!(cpu_control_owns_eco(10));
        assert!(!cpu_control_owns_eco(11));
        m.release_all(&os);
        publish_cpu_state(&m);
        assert!(!cpu_control_owns_eco(10));
    }

    #[test]
    fn the_new_console_lines_say_what_happened() {
        let line = |n: CpuNotice| cpu_console_line(&n, 8).render();
        assert_eq!(line(CpuNotice::EcoOn { user_id: 1 }), "Efficiency mode on");
        assert_eq!(line(CpuNotice::EcoOff { user_id: 1 }), "Efficiency mode off");
        assert_eq!(line(CpuNotice::Cores { user_id: 1, choice: CoreChoice::Efficiency }), "CPU kept on the efficiency cores");
        assert_eq!(line(CpuNotice::Cores { user_id: 1, choice: CoreChoice::Performance }), "CPU kept on the performance cores");
        assert_eq!(line(CpuNotice::CoresRestored { user_id: 1 }), "CPU back on every core");
    }

    #[test]
    fn the_info_tells_the_screen_about_the_cores() {
        let info = serde_json::to_value(CpuControlInfo {
            logical_threads: 28,
            hybrid: true,
            performance_threads: 16,
            efficiency_threads: 12,
        })
        .unwrap();
        assert_eq!(info["hybrid"], true);
        assert_eq!(info["performanceThreads"], 16);
        assert_eq!(info["efficiencyThreads"], 12);
        let view = serde_json::to_value(ClientCpuView {
            applied: true,
            pending: false,
            failed: false,
            eco: true,
            cores: Some("efficiency".into()),
            lifted: false,
        })
        .unwrap();
        assert_eq!(view["eco"], true);
        assert_eq!(view["cores"], "efficiency");
        assert_eq!(view["lifted"], false);
    }
}
