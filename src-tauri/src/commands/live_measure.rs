// "Medir ao vivo" (lote de referência, item 3; grátis nas duas builds,
// decisão do dono de 06/12/2026). Ver docs/features/performance.md ("Medir ao vivo").
//
// Com as contas rodando, mede o uso real de cada cliente (o mesmo medidor do
// `process_usage.rs`) por 4 s, e testa uma por vez, por 3 s, as otimizações que
// ainda não estão ligadas e que valem sem reabrir o cliente: prioridade baixa e
// teto de ½ núcleo (o Job do controle de CPU), modo de eficiência, só os E-cores
// (PC híbrido) e um corte de memória. FastFlags, limite de FPS e qualidade
// gráfica o cliente só lê ao abrir: viram sugestão "vale ao reabrir a conta",
// nunca teste, e nada aqui reabre cliente.
//
// Regras (spec, "Restrições"):
// - **Nunca muda configuração.** O teste mexe só no processo/Job do cliente; o
//   `RAMSettings.ini` e as contas nem são abertos para escrita. Gravar uma
//   sugestão é da tela, depois de a pessoa confirmar.
// - **Sempre devolve.** Cada teste volta antes do próximo começar; parar devolve
//   na hora; fechar o app devolve no gancho de saída (`on_app_exit`). Devolver =
//   o que o controle de CPU mantém **agora** naquele cliente (`cpu_control_held`)
//   ou, se ele nunca mexeu, o que o cliente tinha antes do teste.
// - **Nunca fecha nem relança cliente.** Cliente que fechou (ou foi reaberto pelo
//   Auto Rejoin com outro PID) no meio sai do teste; o PID novo nunca recebe nada.
// - Só testa cliente que o app abriu, fora da janela em uso e passada a carência
//   de 30 s (a do teto de memória). O aberto pelo site é medido, nunca mexido.
// - Não entra no caminho do launch (regra nº 1): roda num laço próprio, a cada
//   1 s, só enquanto a pessoa pediu a medição.
// - **Tudo em até 20 s** (dono, 07/12/2026: eram 60 s de base e 45 s por teste,
//   até 5 min). Cada fase acaba numa hora marcada a partir do começo (o atraso
//   de uma passada não se soma ao da seguinte), teste que não cabe antes do teto
//   não começa e, passou de 20 s, a medição fecha com o que já mediu. O preço:
//   2 a 3 leituras de CPU por teste em vez de ~17, e o corte de memória medido
//   1 a 3 s depois (a memória ainda não voltou a subir: a economia dele sai
//   otimista).

/// Medição de base (sem nada novo ligado).
const LIVE_BASELINE_MS: i64 = 4_000;
/// Cada teste (o corte de memória também: é de uma vez, nada a devolver).
const LIVE_TRIAL_MS: i64 = 3_000;
/// O começo de cada teste não conta: o cliente se ajusta à mudança.
const LIVE_SETTLE_MS: i64 = 1_000;
/// O teto da medição inteira: passou disto, fecha com o que já mediu.
const LIVE_MAX_TOTAL_MS: i64 = 20_000;
/// Carência de cliente recém-aberto (a mesma do teto de memória).
const LIVE_STARTUP_GRACE_SECS: u64 = 30;
/// O teto de CPU testado, em núcleos (o "½ núcleo" do controle de CPU).
const LIVE_CPU_CAP_CORES: f64 = 0.5;
/// Intervalo do laço: o mínimo do medidor de CPU (`PROCESS_USAGE_MIN_INTERVAL_MS`).
const LIVE_TICK_MS: u64 = 1_000;

/// Um teste que vale sem reabrir o cliente.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Trial {
    /// Prioridade baixa (peso 1 no Job).
    Priority,
    /// Teto de ½ núcleo no Job.
    CpuCap,
    /// Modo de eficiência (EcoQoS).
    Efficiency,
    /// Só os E-cores (PC híbrido).
    Affinity,
    /// Um corte de memória (o mesmo do teto).
    Trim,
}

const LIVE_TRIAL_ORDER: [Trial; 5] = [Trial::Priority, Trial::CpuCap, Trial::Efficiency, Trial::Affinity, Trial::Trim];

impl Trial {
    fn code(self) -> &'static str {
        match self {
            Trial::Priority => "priority",
            Trial::CpuCap => "cpuCap",
            Trial::Efficiency => "efficiency",
            Trial::Affinity => "affinity",
            Trial::Trim => "trim",
        }
    }

    fn from_code(code: &str) -> Option<Self> {
        LIVE_TRIAL_ORDER.into_iter().find(|t| t.code() == code)
    }
}

/// O que já está ligado (o padrão de todas as contas, em Settings). Só leitura.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct ActiveOptimizations {
    priority: bool,
    cpu_cap: bool,
    efficiency: bool,
    affinity: bool,
    memory_limit: bool,
    fast_flags: bool,
    fps_cap: bool,
    graphics: bool,
    /// PC com P-cores e E-cores: só assim "só os E-cores" existe.
    hybrid: bool,
}

/// Os testes que faltam, na ordem em que rodam (o corte de memória por último:
/// ele mexe na memória dos outros números).
fn live_testable(active: &ActiveOptimizations) -> Vec<Trial> {
    LIVE_TRIAL_ORDER
        .into_iter()
        .filter(|trial| match trial {
            Trial::Priority => !active.priority,
            Trial::CpuCap => !active.cpu_cap,
            Trial::Efficiency => !active.efficiency,
            Trial::Affinity => active.hybrid && !active.affinity,
            Trial::Trim => !active.memory_limit,
        })
        .collect()
}

/// O que só vale ao reabrir a conta (o cliente lê ao abrir): vira sugestão,
/// nunca teste.
fn live_needs_relaunch(active: &ActiveOptimizations) -> Vec<String> {
    [("fastFlags", active.fast_flags), ("fpsCap", active.fps_cap), ("graphics", active.graphics)]
        .into_iter()
        .filter(|(_, on)| !on)
        .map(|(code, _)| code.to_string())
        .collect()
}

/// Lê do INI o que já está ligado no padrão de todas as contas (perfil Normal).
/// Nunca escreve.
fn live_active_optimizations(settings: &SettingsStore, hybrid: bool) -> ActiveOptimizations {
    let get = |section: &str, key: &str| settings.get_string(section, key);
    ActiveOptimizations {
        priority: parse_cpu_priority(&get("Optimization", "CpuPriority")) == Some(CpuPriority::Low),
        cpu_cap: parse_cpu_cap_cores(&get("Optimization", CPU_DEFAULT_CAP_KEY)).is_some(),
        efficiency: parse_cpu_toggle(&get("Optimization", CPU_ECO_FIELD)) == Some(true),
        affinity: parse_core_choice(&get("Optimization", CPU_CORES_FIELD)) == Some(CoreChoice::Efficiency),
        memory_limit: parse_memory_limit(&get("Optimization", "MemoryLimit")).unwrap_or(0) > 0
            && parse_trim_every(&get("Optimization", "MemoryTrimEveryMinutes")) > 0,
        fast_flags: get("Optimization", "NormalEnableFastFlags").trim().eq_ignore_ascii_case("true"),
        fps_cap: get("General", "UnlockFPS").trim().eq_ignore_ascii_case("true"),
        graphics: get("General", "OverrideClientGraphics").trim().eq_ignore_ascii_case("true"),
        hybrid,
    }
}

/// O que um cliente tinha antes do teste (e para onde volta se o controle de
/// CPU nunca mexeu nele).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct SavedPolicy {
    job: CpuControl,
    eco: bool,
    /// A máscara de power throttling que o launch deu (base do EcoQoS).
    eco_base: u32,
    affinity: Option<u64>,
}

/// Uma leitura do medidor.
#[derive(Debug, Clone, Copy, PartialEq)]
struct LiveUsage {
    cpu_percent: Option<f64>,
    ram_mb: u64,
    uptime_secs: u64,
}

/// O que o "medir ao vivo" precisa do sistema (dublê nos testes). Não tem
/// método de fechar nem de abrir cliente: não existe esse caminho aqui.
trait MeasureOs {
    fn usage(&self, pid: u32) -> Option<LiveUsage>;
    fn foreground_pid(&self) -> Option<u32>;
    /// Lê o estado do cliente antes do teste. `None` = não deu para ler (não testa).
    fn snapshot(&self, pid: u32) -> Option<SavedPolicy>;
    fn apply(&self, pid: u32, trial: Trial) -> bool;
    /// Para onde devolver agora: o que o controle de CPU mantém neste cliente
    /// (a escolha gravada agora), ou o de antes do teste.
    fn current_policy(&self, pid: u32, before: &SavedPolicy) -> SavedPolicy;
    fn revert(&self, pid: u32, trial: Trial, to: &SavedPolicy) -> bool;
}

/// Um cliente rastreado nesta passada.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct MeasureClient {
    user_id: i64,
    pid: u32,
    adopted: bool,
}

#[derive(Debug, Clone, Default)]
struct Samples {
    cpu: Vec<f64>,
    ram: Vec<u64>,
}

impl Samples {
    fn push(&mut self, usage: &LiveUsage) {
        if let Some(cpu) = usage.cpu_percent {
            self.cpu.push(cpu);
        }
        self.ram.push(usage.ram_mb);
    }
    fn cpu_avg(&self) -> Option<f64> {
        (!self.cpu.is_empty()).then(|| self.cpu.iter().sum::<f64>() / self.cpu.len() as f64)
    }
    fn ram_avg(&self) -> Option<f64> {
        (!self.ram.is_empty()).then(|| self.ram.iter().sum::<u64>() as f64 / self.ram.len() as f64)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MeasurePhase {
    Baseline,
    Trying(Trial),
    Done,
    Cancelled,
}

/// Um teste em andamento.
#[derive(Debug, Clone)]
struct RunningTrial {
    trial: Trial,
    started_ms: i64,
    /// Os clientes que receberam o teste: PID e o de antes.
    clients: HashMap<i64, (u32, SavedPolicy)>,
    samples: HashMap<i64, Samples>,
}

/// O resultado de um teste: soma dos clientes que ficaram até o fim.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct TrialResult {
    trial: &'static str,
    cpu_before: f64,
    cpu_after: f64,
    ram_before: f64,
    ram_after: f64,
    clients: u32,
    /// A maior memória média de um cliente na base (para o limite sugerido).
    ram_peak_mb: f64,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct ClientMeasure {
    user_id: i64,
    pid: u32,
    cpu_percent: Option<f64>,
    ram_mb: Option<u64>,
    adopted: bool,
}

/// Uma linha da lista de passos da tela: a base e cada teste, na ordem.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct MeasureStep {
    /// `baseline` ou o código do teste.
    id: &'static str,
    /// `pending`, `running`, `done` ou `skipped` (nenhuma janela para testar,
    /// ou não coube antes do teto de 20 s).
    state: &'static str,
}

/// O que a tela recebe (`live_measure_status` e o evento `live-measure-changed`).
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct LiveMeasureView {
    /// `idle`, `baseline`, `trying`, `done` ou `cancelled`.
    phase: &'static str,
    trial: Option<&'static str>,
    /// Os testes desta medição, na ordem.
    planned: Vec<&'static str>,
    /// Segundos até a fase atual acabar.
    phase_ends_in_secs: u64,
    /// Segundos desde o começo da medição (o contador da tela; para no fim).
    elapsed_secs: u64,
    /// A base e cada teste, com o estado de cada um.
    steps: Vec<MeasureStep>,
    clients: Vec<ClientMeasure>,
    results: Vec<TrialResult>,
    needs_relaunch: Vec<String>,
}

/// Uma medição. Pura: relógio e sistema entram de fora.
#[derive(Debug, Clone)]
struct MeasureRun {
    phase: MeasurePhase,
    phase_started_ms: i64,
    /// Começo da medição (o teto de 20 s conta daqui).
    started_ms: i64,
    /// Quando acabou (o contador da tela para aqui).
    ended_ms: Option<i64>,
    /// Testes que não rodaram: nenhuma janela para testar, ou não cabiam.
    skipped: Vec<Trial>,
    trials: Vec<Trial>,
    next_trial: usize,
    baseline: HashMap<i64, (u32, Samples)>,
    running: Option<RunningTrial>,
    results: Vec<TrialResult>,
    needs_relaunch: Vec<String>,
    last: HashMap<i64, (u32, Option<LiveUsage>, bool)>,
    /// Devoluções que o Windows recusou: tentadas de novo a cada passada (e na
    /// saída do app) até darem certo ou o processo ir embora.
    pending: Vec<(u32, Trial, SavedPolicy)>,
    /// Quantas devoluções já falharam (a passada avisa no Debug quando sobe).
    revert_failures: u32,
}

impl MeasureRun {
    fn new(trials: Vec<Trial>, needs_relaunch: Vec<String>, now_ms: i64) -> Self {
        Self {
            phase: MeasurePhase::Baseline,
            phase_started_ms: now_ms,
            started_ms: now_ms,
            ended_ms: None,
            skipped: Vec::new(),
            trials,
            next_trial: 0,
            baseline: HashMap::new(),
            running: None,
            results: Vec::new(),
            needs_relaunch,
            last: HashMap::new(),
            pending: Vec::new(),
            revert_failures: 0,
        }
    }

    fn finished(&self) -> bool {
        matches!(self.phase, MeasurePhase::Done | MeasurePhase::Cancelled)
    }

    /// A passada continua enquanto mede ou ainda tem o que devolver.
    fn needs_ticks(&self) -> bool {
        !self.finished() || !self.pending.is_empty()
    }

    /// Guarda as devoluções que falharam.
    fn keep_failed(&mut self, failed: Vec<(u32, Trial, SavedPolicy)>) {
        self.revert_failures += failed.len() as u32;
        self.pending.extend(failed);
    }

    /// Tenta de novo cada devolução recusada; processo que já foi embora sai
    /// da lista (o Job e a afinidade foram com ele).
    fn retry_pending(&mut self, os: &impl MeasureOs) {
        self.pending.retain(|(pid, trial, before)| {
            if os.usage(*pid).is_none() {
                return false;
            }
            let to = os.current_policy(*pid, before);
            !os.revert(*pid, *trial, &to)
        });
    }

    /// Uma passada: mede, tira quem fechou, e troca de fase quando vence.
    fn tick(&mut self, os: &impl MeasureOs, clients: &[MeasureClient], now_ms: i64) {
        self.retry_pending(os);
        if self.finished() {
            return;
        }
        let pid_of: HashMap<i64, u32> = clients.iter().map(|c| (c.user_id, c.pid)).collect();
        // Fechou ou voltou com outro PID: sai do teste e da base. O processo
        // velho pode seguir vivo (o rastreador trocou a conta de PID sem ele
        // fechar): é devolvido antes de sair. O novo nunca recebe nada.
        let mut failed = Vec::new();
        if let Some(running) = self.running.as_mut() {
            let trial = running.trial;
            running.clients.retain(|uid, (pid, before)| {
                if pid_of.get(uid) == Some(pid) {
                    return true;
                }
                if trial != Trial::Trim && os.usage(*pid).is_some() {
                    let to = os.current_policy(*pid, before);
                    if !os.revert(*pid, trial, &to) {
                        failed.push((*pid, trial, *before));
                    }
                }
                false
            });
            running.samples.retain(|uid, _| running.clients.contains_key(uid));
        }
        self.keep_failed(failed);
        self.baseline.retain(|uid, (pid, _)| pid_of.get(uid) == Some(pid));

        self.last.clear();
        for client in clients {
            let usage = os.usage(client.pid);
            self.last.insert(client.user_id, (client.pid, usage, client.adopted));
            let Some(usage) = usage else { continue };
            match self.phase {
                MeasurePhase::Baseline => {
                    let entry = self.baseline.entry(client.user_id).or_insert_with(|| (client.pid, Samples::default()));
                    entry.1.push(&usage);
                }
                MeasurePhase::Trying(_) => {
                    let Some(running) = self.running.as_mut() else { continue };
                    if !running.clients.contains_key(&client.user_id) {
                        continue;
                    }
                    if now_ms - running.started_ms >= LIVE_SETTLE_MS {
                        running.samples.entry(client.user_id).or_default().push(&usage);
                    }
                }
                _ => {}
            }
        }

        // A fase acaba na hora marcada, não na da passada: o atraso de uma
        // passada não empurra as seguintes.
        let elapsed = now_ms - self.phase_started_ms;
        match self.phase {
            MeasurePhase::Baseline if elapsed >= LIVE_BASELINE_MS => {
                let at = self.phase_started_ms + LIVE_BASELINE_MS;
                self.start_next(os, clients, at);
            }
            MeasurePhase::Trying(_) if elapsed >= LIVE_TRIAL_MS => {
                let at = self.phase_started_ms + LIVE_TRIAL_MS;
                self.finish_running(os);
                self.start_next(os, clients, at);
            }
            _ => {}
        }
        // O teto: com 20 s, fecha com o que já mediu (o teste em andamento entra
        // se já tem leitura) e o que faltou fica "não rodou".
        if !self.finished() && now_ms - self.started_ms >= LIVE_MAX_TOTAL_MS {
            self.finish_running(os);
            self.skip_the_rest();
            self.running = None;
            self.phase = MeasurePhase::Done;
            self.phase_started_ms = now_ms;
            self.ended_ms = Some(now_ms);
        }
    }

    /// Os testes que ainda não começaram ficam "não rodou".
    fn skip_the_rest(&mut self) {
        while self.next_trial < self.trials.len() {
            self.skipped.push(self.trials[self.next_trial]);
            self.next_trial += 1;
        }
    }

    /// Começa o próximo teste que tiver cliente para testar (ou termina).
    fn start_next(&mut self, os: &impl MeasureOs, clients: &[MeasureClient], now_ms: i64) {
        let foreground = os.foreground_pid();
        // Teste que não cabe antes do teto não começa: sairia cortado.
        if now_ms + LIVE_TRIAL_MS > self.started_ms + LIVE_MAX_TOTAL_MS {
            self.skip_the_rest();
        }
        while self.next_trial < self.trials.len() {
            let trial = self.trials[self.next_trial];
            self.next_trial += 1;
            let mut chosen = HashMap::new();
            for client in clients {
                if client.adopted || Some(client.pid) == foreground || !self.baseline.contains_key(&client.user_id) {
                    continue;
                }
                let warmed = self
                    .last
                    .get(&client.user_id)
                    .and_then(|(_, usage, _)| *usage)
                    .is_some_and(|u| u.uptime_secs >= LIVE_STARTUP_GRACE_SECS);
                if !warmed {
                    continue;
                }
                let Some(before) = os.snapshot(client.pid) else { continue };
                if os.apply(client.pid, trial) {
                    chosen.insert(client.user_id, (client.pid, before));
                }
            }
            if chosen.is_empty() {
                self.skipped.push(trial);
                continue;
            }
            self.running = Some(RunningTrial { trial, started_ms: now_ms, clients: chosen, samples: HashMap::new() });
            self.phase = MeasurePhase::Trying(trial);
            self.phase_started_ms = now_ms;
            return;
        }
        self.running = None;
        self.phase = MeasurePhase::Done;
        self.phase_started_ms = now_ms;
        self.ended_ms = Some(now_ms);
    }

    /// Devolve os clientes do teste em andamento e guarda o resultado.
    fn finish_running(&mut self, os: &impl MeasureOs) {
        let Some(running) = self.running.take() else { return };
        let failed = revert_trial(os, &running);
        self.keep_failed(failed);
        let mut result = TrialResult {
            trial: running.trial.code(),
            cpu_before: 0.0,
            cpu_after: 0.0,
            ram_before: 0.0,
            ram_after: 0.0,
            clients: 0,
            ram_peak_mb: 0.0,
        };
        for (uid, after) in &running.samples {
            let Some((_, before)) = self.baseline.get(uid) else { continue };
            let (Some(cb), Some(ca), Some(rb), Some(ra)) = (before.cpu_avg(), after.cpu_avg(), before.ram_avg(), after.ram_avg())
            else {
                continue;
            };
            result.cpu_before += cb;
            result.cpu_after += ca;
            result.ram_before += rb;
            result.ram_after += ra;
            result.ram_peak_mb = result.ram_peak_mb.max(rb);
            result.clients += 1;
        }
        if result.clients > 0 {
            self.results.push(result);
        }
    }

    /// Parar (botão, outra medição, app fechando): devolve na hora.
    fn cancel(&mut self, os: &impl MeasureOs, now_ms: i64) {
        self.retry_pending(os);
        if self.finished() {
            return;
        }
        if let Some(running) = self.running.take() {
            let failed = revert_trial(os, &running);
            self.keep_failed(failed);
        }
        self.phase = MeasurePhase::Cancelled;
        self.phase_started_ms = now_ms;
        self.ended_ms = Some(now_ms);
    }

    /// A base e cada teste, com o estado de cada um (a lista da tela).
    fn steps(&self) -> Vec<MeasureStep> {
        let running = match self.phase {
            MeasurePhase::Trying(t) => Some(t),
            _ => None,
        };
        let baseline = match self.phase {
            MeasurePhase::Baseline => "running",
            MeasurePhase::Cancelled if self.next_trial == 0 => "skipped",
            _ => "done",
        };
        let mut steps = vec![MeasureStep { id: "baseline", state: baseline }];
        for (i, trial) in self.trials.iter().enumerate() {
            let state = if Some(*trial) == running {
                "running"
            } else if self.skipped.contains(trial) {
                "skipped"
            } else if i < self.next_trial {
                "done"
            } else {
                "pending"
            };
            steps.push(MeasureStep { id: trial.code(), state });
        }
        steps
    }

    fn view(&self, now_ms: i64) -> LiveMeasureView {
        let (phase, trial, ends) = match self.phase {
            MeasurePhase::Baseline => ("baseline", None, LIVE_BASELINE_MS),
            MeasurePhase::Trying(t) => ("trying", Some(t.code()), LIVE_TRIAL_MS),
            MeasurePhase::Done => ("done", None, 0),
            MeasurePhase::Cancelled => ("cancelled", None, 0),
        };
        let left = (self.phase_started_ms + ends - now_ms).max(0);
        let mut clients: Vec<ClientMeasure> = self
            .last
            .iter()
            .map(|(uid, (pid, usage, adopted))| ClientMeasure {
                user_id: *uid,
                pid: *pid,
                cpu_percent: usage.and_then(|u| u.cpu_percent),
                ram_mb: usage.map(|u| u.ram_mb),
                adopted: *adopted,
            })
            .collect();
        clients.sort_by_key(|c| c.user_id);
        LiveMeasureView {
            phase,
            trial,
            planned: self.trials.iter().map(|t| t.code()).collect(),
            phase_ends_in_secs: ((left + 999) / 1000) as u64,
            elapsed_secs: ((self.ended_ms.unwrap_or(now_ms) - self.started_ms).max(0) / 1000) as u64,
            steps: self.steps(),
            clients,
            results: self.results.clone(),
            needs_relaunch: self.needs_relaunch.clone(),
        }
    }
}

/// Devolve cada cliente do teste para o que vale agora. Uma falha não impede
/// os outros e volta na lista (para tentar de novo). O corte de memória não
/// tem o que devolver: as páginas voltam sozinhas quando o cliente as usa.
fn revert_trial(os: &impl MeasureOs, running: &RunningTrial) -> Vec<(u32, Trial, SavedPolicy)> {
    if running.trial == Trial::Trim {
        return Vec::new();
    }
    let mut failed = Vec::new();
    for (pid, before) in running.clients.values() {
        let to = os.current_policy(*pid, before);
        if !os.revert(*pid, running.trial, &to) {
            failed.push((*pid, running.trial, *before));
        }
    }
    failed
}

/// Nada medindo: a prévia do que uma medição testaria agora (o que falta) e do
/// que só vale reabrindo. A tela mostra isto antes do "Start measuring".
fn idle_live_view(active: &ActiveOptimizations) -> LiveMeasureView {
    LiveMeasureView {
        phase: "idle",
        trial: None,
        planned: live_testable(active).into_iter().map(Trial::code).collect(),
        phase_ends_in_secs: 0,
        elapsed_secs: 0,
        steps: Vec::new(),
        clients: Vec::new(),
        results: Vec::new(),
        needs_relaunch: live_needs_relaunch(active),
    }
}

/// Começa uma medição (pura): recusa a segunda e a sem clientes.
fn begin_live_measure(
    slot: &mut Option<MeasureRun>,
    requested: &[String],
    active: &ActiveOptimizations,
    clients: usize,
    now_ms: i64,
) -> Result<(), String> {
    if slot.as_ref().is_some_and(|run| !run.finished()) {
        return Err("already_running".to_string());
    }
    if clients == 0 {
        return Err("no_clients".to_string());
    }
    // Só o que falta: o pedido da tela é conferido de novo aqui.
    let allowed = live_testable(active);
    let asked: Vec<Trial> = requested.iter().filter_map(|code| Trial::from_code(code)).collect();
    let trials: Vec<Trial> = allowed.into_iter().filter(|t| asked.contains(t)).collect();
    let mut run = MeasureRun::new(trials, live_needs_relaunch(active), now_ms);
    // O que a medição anterior ainda não devolveu continua sendo tentado.
    if let Some(old) = slot.take() {
        run.pending = old.pending;
    }
    *slot = Some(run);
    Ok(())
}

static LIVE_MEASURE: LazyLock<Mutex<Option<MeasureRun>>> = LazyLock::new(|| Mutex::new(None));

/// O de antes do teste de um PID com teste em andamento (o controle de CPU lê
/// isto no lugar do Job, que agora tem o teste).
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn live_measure_saved_of(pid: u32) -> Option<SavedPolicy> {
    let guard = LIVE_MEASURE.lock().ok()?;
    let running = guard.as_ref()?.running.as_ref()?;
    running.clients.values().find(|(p, _)| *p == pid).map(|(_, saved)| *saved)
}

#[cfg(target_os = "windows")]
struct WindowsMeasureOs<'a> {
    settings: &'a SettingsStore,
    masks: CoreMasks,
    threads: u32,
}

#[cfg(target_os = "windows")]
static LIVE_MEASURE_SAMPLER: LazyLock<Mutex<UsageSampler>> = LazyLock::new(|| Mutex::new(UsageSampler::default()));

#[cfg(target_os = "windows")]
impl MeasureOs for WindowsMeasureOs<'_> {
    fn usage(&self, pid: u32) -> Option<LiveUsage> {
        let reading = platform::windows::process_cpu_time(pid).and_then(|(cpu_100ns, created_ms)| {
            platform::windows::process_memory_detail_mb(pid).map(|(ram_mb, _)| ProcessReading { cpu_100ns, created_ms, ram_mb })
        });
        let threads = usage_logical_threads();
        let usage = LIVE_MEASURE_SAMPLER.lock().ok()?.sample(pid, reading, now_ms(), threads)?;
        Some(LiveUsage { cpu_percent: usage.cpu_percent, ram_mb: usage.ram_mb, uptime_secs: usage.uptime_secs })
    }
    fn foreground_pid(&self) -> Option<u32> {
        platform::windows::foreground_window_pid()
    }
    fn snapshot(&self, pid: u32) -> Option<SavedPolicy> {
        if !platform::windows::get_roblox_pids().contains(&pid) {
            return None;
        }
        let held = cpu_control_held(pid);
        let job = match held.and_then(|h| h.job) {
            Some(job) => job,
            None if !platform::windows::client_has_job(pid) => CpuControl::Off,
            None => match platform::windows::launch_job_cpu_cap_percent(self.settings, pid) {
                Some(percent) => CpuControl::Cap(percent.clamp(5, 100) * 100),
                None => CpuControl::Off,
            },
        };
        Some(SavedPolicy {
            job,
            eco: held.is_some_and(|h| h.eco),
            eco_base: platform::windows::launch_power_throttling_mask(self.settings, pid),
            affinity: platform::windows::client_affinity(pid).map(|(own, _)| own),
        })
    }
    fn apply(&self, pid: u32, trial: Trial) -> bool {
        use platform::windows::JobCpuRate;
        match trial {
            Trial::Priority => {
                platform::windows::set_client_job_cpu_rate(pid, JobCpuRate::Weight(CPU_WEIGHT_LOW)).is_ok()
            }
            Trial::CpuCap => match cpu_rate_for_cores(LIVE_CPU_CAP_CORES, self.threads) {
                Some(rate) => platform::windows::set_client_job_cpu_rate(pid, JobCpuRate::HardCap(rate)).is_ok(),
                None => false,
            },
            Trial::Efficiency => {
                let base = platform::windows::launch_power_throttling_mask(self.settings, pid);
                platform::windows::set_client_eco_qos(pid, true, base).is_ok()
            }
            Trial::Affinity => match affinity_for(CoreChoice::Efficiency, self.masks) {
                Some(mask) => platform::windows::set_client_affinity(pid, mask).is_ok(),
                None => false,
            },
            Trial::Trim => platform::windows::trim_working_set(pid),
        }
    }
    fn current_policy(&self, pid: u32, before: &SavedPolicy) -> SavedPolicy {
        match cpu_control_held(pid) {
            Some(held) => SavedPolicy {
                job: held.job.unwrap_or(before.job),
                eco: held.eco,
                eco_base: before.eco_base,
                affinity: held.cores.or(before.affinity),
            },
            None => *before,
        }
    }
    fn revert(&self, pid: u32, trial: Trial, to: &SavedPolicy) -> bool {
        use platform::windows::JobCpuRate;
        match trial {
            Trial::Priority | Trial::CpuCap => {
                let rate = match to.job {
                    CpuControl::Off => JobCpuRate::Off,
                    CpuControl::Weight(w) => JobCpuRate::Weight(w),
                    CpuControl::Cap(r) => JobCpuRate::HardCap(r),
                };
                platform::windows::set_client_job_cpu_rate(pid, rate).is_ok()
            }
            Trial::Efficiency => platform::windows::set_client_eco_qos(pid, to.eco, to.eco_base).is_ok(),
            Trial::Affinity => match to.affinity {
                Some(mask) => platform::windows::set_client_affinity(pid, mask).is_ok(),
                None => false,
            },
            Trial::Trim => true,
        }
    }
}

#[cfg(target_os = "windows")]
fn live_measure_clients() -> Vec<MeasureClient> {
    platform::windows::tracker()
        .get_all()
        .into_iter()
        .map(|p| MeasureClient { user_id: p.user_id, pid: p.pid, adopted: p.adopted })
        .collect()
}

#[cfg(target_os = "windows")]
fn live_measure_pass(app: &tauri::AppHandle) -> Option<(LiveMeasureView, bool)> {
    let settings = app.state::<SettingsStore>();
    let os = WindowsMeasureOs { settings: settings.inner(), masks: this_pc_core_masks(), threads: logical_threads() };
    let clients = live_measure_clients();
    let now = now_ms();
    let (view, keep_going, new_failures) = {
        let mut guard = LIVE_MEASURE.lock().ok()?;
        let run = guard.as_mut()?;
        let failures_before = run.revert_failures;
        run.tick(&os, &clients, now);
        (run.view(now), run.needs_ticks(), run.revert_failures - failures_before)
    };
    if new_failures > 0 {
        emit_session_log(
            app,
            "warn",
            "measure",
            log_msg!("Measure live: Windows refused to put a test back on {{windows}} window(s); trying again", windows = new_failures),
        );
    }
    Some((view, keep_going))
}

/// Começa a medição com os testes que a tela mostrou (conferidos de novo).
#[tauri::command]
fn live_measure_start(app: tauri::AppHandle, trials: Vec<String>) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        let settings = app.state::<SettingsStore>();
        let active = live_active_optimizations(settings.inner(), this_pc_core_masks().split);
        let clients = live_measure_clients();
        {
            let mut guard = LIVE_MEASURE.lock().map_err(|e| e.to_string())?;
            begin_live_measure(&mut guard, &trials, &active, clients.len(), now_ms())?;
        }
        let handle = app.clone();
        tauri::async_runtime::spawn(async move {
            // Ritmo fixo (não "espera 1 s depois da passada"): passada lenta não
            // atrasa a medição inteira.
            let mut every = tokio::time::interval(std::time::Duration::from_millis(LIVE_TICK_MS));
            every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                every.tick().await;
                let pass_handle = handle.clone();
                let pass = tokio::task::spawn_blocking(move || live_measure_pass(&pass_handle)).await.ok().flatten();
                let Some((view, keep_going)) = pass else { break };
                let _ = handle.emit("live-measure-changed", &view);
                // Acabou a medição, mas sobrou devolução recusada: segue tentando.
                if !keep_going {
                    break;
                }
            }
        });
        Ok(())
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (app, trials);
        Err("unsupported".to_string())
    }
}

/// O estado da medição (a última, se já acabou).
#[tauri::command]
fn live_measure_status(app: tauri::AppHandle) -> Result<LiveMeasureView, String> {
    let guard = LIVE_MEASURE.lock().map_err(|e| e.to_string())?;
    if let Some(run) = guard.as_ref() {
        return Ok(run.view(now_ms()));
    }
    drop(guard);
    let settings = app.state::<SettingsStore>();
    Ok(idle_live_view(&live_active_optimizations(settings.inner(), this_pc_core_masks().split)))
}

/// Para a medição e devolve o teste em andamento na hora.
#[tauri::command]
fn live_measure_cancel(app: tauri::AppHandle) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        live_measure_release(&app);
        if let Ok(guard) = LIVE_MEASURE.lock() {
            if let Some(run) = guard.as_ref() {
                let _ = app.emit("live-measure-changed", run.view(now_ms()));
            }
        }
    }
    #[cfg(not(target_os = "windows"))]
    let _ = app;
    Ok(())
}

#[cfg(target_os = "windows")]
fn live_measure_release(app: &tauri::AppHandle) -> usize {
    let settings = app.state::<SettingsStore>();
    let os = WindowsMeasureOs { settings: settings.inner(), masks: this_pc_core_masks(), threads: logical_threads() };
    if let Ok(mut guard) = LIVE_MEASURE.lock() {
        return release_live_run(&mut guard, &os, now_ms());
    }
    0
}

/// Parar uma medição que ainda corre (pura, para o teste do gancho de saída).
/// Devolve 1 se havia uma medição por terminar (o registro de saída conta).
fn release_live_run(slot: &mut Option<MeasureRun>, os: &impl MeasureOs, now_ms: i64) -> usize {
    match slot.as_mut() {
        Some(run) => {
            let unfinished = !run.finished();
            run.cancel(os, now_ms);
            usize::from(unfinished)
        }
        None => 0,
    }
}

/// Ao fechar o app: o Job continua com o processo depois que o app sai, então
/// o teste em andamento é devolvido antes.
#[cfg(target_os = "windows")]
pub(crate) fn live_measure_release_on_exit(app: &tauri::AppHandle) -> usize {
    live_measure_release(app)
}

#[cfg(test)]
mod live_measure_tests {
    use super::*;
    use std::cell::RefCell;

    const T0: i64 = 10_000_000;

    /// Antes de começar, a tela já mostra o que vai testar e o que só vale reabrindo.
    #[test]
    fn the_idle_view_previews_what_would_be_tested() {
        let active = ActiveOptimizations { priority: true, fps_cap: true, hybrid: false, ..Default::default() };
        let view = idle_live_view(&active);
        assert_eq!(view.phase, "idle");
        assert_eq!(view.planned, vec!["cpuCap", "efficiency", "trim"]);
        assert_eq!(view.needs_relaunch, vec!["fastFlags".to_string(), "graphics".to_string()]);
        assert!(view.results.is_empty());
    }

    const NORMAL: SavedPolicy = SavedPolicy { job: CpuControl::Off, eco: false, eco_base: 0, affinity: Some(0xFF) };

    #[derive(Default)]
    struct FakeOs {
        usage: RefCell<HashMap<u32, LiveUsage>>,
        foreground: Option<u32>,
        /// Política "gravada agora" por PID (o controle de CPU mudou no meio).
        current: RefCell<HashMap<u32, SavedPolicy>>,
        applied: RefCell<Vec<(u32, Trial)>>,
        reverted: RefCell<Vec<(u32, Trial, SavedPolicy)>>,
        refuse_revert: RefCell<Vec<u32>>,
    }

    impl FakeOs {
        fn with(pids: &[(u32, f64, u64)]) -> Self {
            let os = FakeOs::default();
            for &(pid, cpu, ram) in pids {
                os.usage
                    .borrow_mut()
                    .insert(pid, LiveUsage { cpu_percent: Some(cpu), ram_mb: ram, uptime_secs: 600 });
            }
            os
        }
        fn set(&self, pid: u32, cpu: f64, ram: u64) {
            self.usage.borrow_mut().insert(pid, LiveUsage { cpu_percent: Some(cpu), ram_mb: ram, uptime_secs: 600 });
        }
        /// Clientes com um teste aplicado e ainda não devolvido.
        fn outstanding(&self) -> Vec<(u32, Trial)> {
            let mut open: Vec<(u32, Trial)> = self.applied.borrow().iter().copied().filter(|(_, t)| *t != Trial::Trim).collect();
            for (pid, trial, _) in self.reverted.borrow().iter() {
                if let Some(i) = open.iter().position(|(p, t)| p == pid && t == trial) {
                    open.remove(i);
                }
            }
            open
        }
    }

    impl MeasureOs for FakeOs {
        fn usage(&self, pid: u32) -> Option<LiveUsage> {
            self.usage.borrow().get(&pid).copied()
        }
        fn foreground_pid(&self) -> Option<u32> {
            self.foreground
        }
        fn snapshot(&self, pid: u32) -> Option<SavedPolicy> {
            self.usage.borrow().contains_key(&pid).then_some(NORMAL)
        }
        fn apply(&self, pid: u32, trial: Trial) -> bool {
            self.applied.borrow_mut().push((pid, trial));
            true
        }
        fn current_policy(&self, pid: u32, before: &SavedPolicy) -> SavedPolicy {
            self.current.borrow().get(&pid).copied().unwrap_or(*before)
        }
        fn revert(&self, pid: u32, trial: Trial, to: &SavedPolicy) -> bool {
            self.reverted.borrow_mut().push((pid, trial, *to));
            !self.refuse_revert.borrow().contains(&pid)
        }
    }

    fn client(user_id: i64, pid: u32) -> MeasureClient {
        MeasureClient { user_id, pid, adopted: false }
    }

    const TICK: i64 = LIVE_TICK_MS as i64;

    /// Roda a medição até acabar (ou até `until`), uma passada por tique.
    fn run_until(run: &mut MeasureRun, os: &FakeOs, clients: &[MeasureClient], from: i64, until: i64) -> i64 {
        let mut t = from;
        while t <= until && !run.finished() {
            run.tick(os, clients, t);
            t += TICK;
        }
        t
    }

    fn new_run(trials: &[Trial]) -> MeasureRun {
        MeasureRun::new(trials.to_vec(), Vec::new(), T0)
    }

    #[test]
    fn only_missing_optimizations_are_offered() {
        let active = ActiveOptimizations { efficiency: true, hybrid: true, ..Default::default() };
        let offered = live_testable(&active);
        assert!(!offered.contains(&Trial::Efficiency));
        assert_eq!(offered, vec![Trial::Priority, Trial::CpuCap, Trial::Affinity, Trial::Trim]);
        let everything = ActiveOptimizations {
            priority: true,
            cpu_cap: true,
            efficiency: true,
            affinity: true,
            memory_limit: true,
            hybrid: true,
            ..Default::default()
        };
        assert!(live_testable(&everything).is_empty());
        // Sem núcleos híbridos, "só os E-cores" não existe.
        assert!(!live_testable(&ActiveOptimizations::default()).contains(&Trial::Affinity));
    }

    #[test]
    fn fast_flags_fps_and_graphics_are_reported_as_needing_a_relaunch_never_tried() {
        let active = ActiveOptimizations { fps_cap: true, ..Default::default() };
        assert_eq!(live_needs_relaunch(&active), vec!["fastFlags".to_string(), "graphics".to_string()]);
        // Não existe teste para eles: nada que precise reabrir é tentado ao vivo.
        assert!(LIVE_TRIAL_ORDER.iter().all(|t| !["fastFlags", "fpsCap", "graphics"].contains(&t.code())));
        let mut slot = None;
        begin_live_measure(&mut slot, &["fastFlags".into(), "fpsCap".into(), "graphics".into()], &active, 1, T0).unwrap();
        assert!(slot.unwrap().trials.is_empty());
    }

    #[test]
    fn the_foreground_client_and_clients_in_startup_grace_are_never_tried() {
        let os = FakeOs { foreground: Some(10), ..FakeOs::with(&[(10, 5.0, 900), (20, 5.0, 900), (30, 5.0, 900)]) };
        os.usage.borrow_mut().insert(30, LiveUsage { cpu_percent: Some(5.0), ram_mb: 900, uptime_secs: 10 });
        let clients = [client(1, 10), client(2, 20), client(3, 30)];
        let mut run = new_run(&[Trial::Priority]);
        run_until(&mut run, &os, &clients, T0, T0 + LIVE_BASELINE_MS);
        let tried: Vec<u32> = os.applied.borrow().iter().map(|(p, _)| *p).collect();
        assert_eq!(tried, vec![20]);
    }

    #[test]
    fn adopted_clients_are_measured_but_never_changed() {
        let os = FakeOs::with(&[(10, 5.0, 900), (20, 7.0, 1200)]);
        let clients = [client(1, 10), MeasureClient { user_id: 2, pid: 20, adopted: true }];
        let mut run = new_run(&[Trial::Priority, Trial::Efficiency]);
        run_until(&mut run, &os, &clients, T0, T0 + 10 * 60_000);
        assert!(os.applied.borrow().iter().all(|(p, _)| *p == 10));
        let view = run.view(T0);
        assert!(view.clients.iter().any(|c| c.user_id == 2 && c.adopted && c.ram_mb == Some(1200)));
    }

    #[test]
    fn each_trial_is_reverted_before_the_next_one_starts() {
        let os = FakeOs::with(&[(10, 8.0, 900)]);
        let clients = [client(1, 10)];
        let mut run = new_run(&[Trial::Priority, Trial::CpuCap, Trial::Efficiency]);
        let mut t = T0;
        while !run.finished() {
            let before = os.applied.borrow().len();
            run.tick(&os, &clients, t);
            if os.applied.borrow().len() > before {
                // Um teste novo começou: nada do anterior pode estar aplicado.
                let open = os.outstanding();
                assert_eq!(open.len(), 1, "more than one trial applied at once: {open:?}");
            }
            t += TICK;
        }
        assert!(os.outstanding().is_empty());
        assert_eq!(run.results.len(), 3);
    }

    #[test]
    fn cancel_reverts_at_once() {
        let os = FakeOs::with(&[(10, 8.0, 900), (20, 8.0, 900)]);
        let clients = [client(1, 10), client(2, 20)];
        let mut run = new_run(&[Trial::Priority, Trial::CpuCap]);
        run_until(&mut run, &os, &clients, T0, T0 + LIVE_BASELINE_MS + 1_000);
        assert_eq!(os.outstanding().len(), 2);
        run.cancel(&os, T0 + LIVE_BASELINE_MS + 1_500);
        assert!(os.outstanding().is_empty());
        assert_eq!(run.phase, MeasurePhase::Cancelled);
        // Depois de parar, nada mais é aplicado.
        run_until(&mut run, &os, &clients, T0 + LIVE_BASELINE_MS + 2_000, T0 + 10 * 60_000);
        assert_eq!(os.applied.borrow().len(), 2);
    }

    #[test]
    fn a_client_that_closes_mid_run_is_dropped_and_the_rest_reverts() {
        let os = FakeOs::with(&[(10, 8.0, 900), (20, 8.0, 900)]);
        let both = [client(1, 10), client(2, 20)];
        let mut run = new_run(&[Trial::Priority]);
        let t = run_until(&mut run, &os, &both, T0, T0 + LIVE_BASELINE_MS + 1_000);
        // A conta 2 fechou no meio do teste (e o revert dela falharia).
        os.usage.borrow_mut().remove(&20);
        os.refuse_revert.borrow_mut().push(20);
        let only_one = [client(1, 10)];
        run_until(&mut run, &os, &only_one, t, T0 + 10 * 60_000);
        assert!(run.finished());
        let reverted: Vec<u32> = os.reverted.borrow().iter().map(|(p, _, _)| *p).collect();
        assert!(reverted.contains(&10), "{reverted:?}");
        assert_eq!(run.results[0].clients, 1);
        // O processo 20 já foi embora: nada fica esperando devolução.
        run.tick(&os, &only_one, T0 + 11 * 60_000);
        assert!(run.pending.is_empty());
        assert!(!run.needs_ticks());
    }

    /// Windows recusou devolver: fica guardado e é tentado de novo a cada
    /// passada, mesmo depois de a medição acabar, até dar certo.
    #[test]
    fn a_refused_revert_is_retried_until_it_works() {
        let os = FakeOs::with(&[(10, 8.0, 900)]);
        os.refuse_revert.borrow_mut().push(10);
        let one = [client(1, 10)];
        let mut run = new_run(&[Trial::Priority]);
        run_until(&mut run, &os, &one, T0, T0 + 10 * 60_000);
        assert!(run.finished());
        assert_eq!(run.pending.len(), 1);
        assert!(run.needs_ticks());
        assert_eq!(run.revert_failures, 1);
        run.tick(&os, &one, T0 + 11 * 60_000);
        assert_eq!(run.pending.len(), 1, "still refused");
        os.refuse_revert.borrow_mut().clear();
        run.tick(&os, &one, T0 + 12 * 60_000);
        assert!(run.pending.is_empty());
        assert!(!run.needs_ticks());
    }

    /// O rastreador passou a conta para outro PID, mas o processo velho segue
    /// vivo: ele é devolvido antes de sair do teste.
    #[test]
    fn a_client_re_keyed_by_the_tracker_is_reverted_before_it_is_dropped() {
        let os = FakeOs::with(&[(10, 8.0, 900), (20, 8.0, 900)]);
        let mut run = new_run(&[Trial::CpuCap]);
        let t = run_until(&mut run, &os, &[client(1, 10), client(2, 20)], T0, T0 + LIVE_BASELINE_MS + 1_000);
        assert!(os.applied.borrow().iter().any(|(p, _)| *p == 20));
        os.set(21, 8.0, 900);
        run.tick(&os, &[client(1, 10), client(2, 21)], t);
        let reverted: Vec<u32> = os.reverted.borrow().iter().map(|(p, _, _)| *p).collect();
        assert_eq!(reverted, vec![20]);
    }

    /// Cancelar devolve; o que ficou recusado é tentado de novo na saída.
    #[test]
    fn release_retries_what_is_still_pending() {
        let os = FakeOs::with(&[(10, 8.0, 900)]);
        os.refuse_revert.borrow_mut().push(10);
        let mut slot = Some(new_run(&[Trial::Priority]));
        let t = run_until(slot.as_mut().unwrap(), &os, &[client(1, 10)], T0, T0 + LIVE_BASELINE_MS + 1_000);
        release_live_run(&mut slot, &os, t);
        assert_eq!(slot.as_ref().unwrap().pending.len(), 1);
        os.refuse_revert.borrow_mut().clear();
        release_live_run(&mut slot, &os, t);
        assert!(slot.as_ref().unwrap().pending.is_empty());
    }

    /// Uma medição nova herda o que a anterior ainda não devolveu.
    #[test]
    fn a_new_run_keeps_the_previous_pending_reverts() {
        let os = FakeOs::with(&[(10, 8.0, 900)]);
        os.refuse_revert.borrow_mut().push(10);
        let mut slot = Some(new_run(&[Trial::Priority]));
        run_until(slot.as_mut().unwrap(), &os, &[client(1, 10)], T0, T0 + 10 * 60_000);
        assert_eq!(slot.as_ref().unwrap().pending.len(), 1);
        let active = ActiveOptimizations::default();
        begin_live_measure(&mut slot, &["cpuCap".to_string()], &active, 1, T0 + 11 * 60_000).unwrap();
        assert_eq!(slot.as_ref().unwrap().pending.len(), 1);
    }

    #[test]
    fn a_relaunched_account_with_a_new_pid_never_gets_the_trial() {
        let os = FakeOs::with(&[(10, 8.0, 900), (20, 8.0, 900)]);
        let mut run = new_run(&[Trial::Priority, Trial::CpuCap]);
        let t = run_until(&mut run, &os, &[client(1, 10), client(2, 20)], T0, T0 + LIVE_BASELINE_MS + 1_000);
        // O Auto Rejoin reabriu a conta 2 com outro PID.
        os.usage.borrow_mut().remove(&20);
        os.set(21, 8.0, 900);
        run_until(&mut run, &os, &[client(1, 10), client(2, 21)], t, T0 + 10 * 60_000);
        assert!(os.applied.borrow().iter().all(|(p, _)| *p != 21), "{:?}", os.applied.borrow());
    }

    #[test]
    fn revert_restores_the_current_saved_policy_not_the_snapshot() {
        let os = FakeOs::with(&[(10, 8.0, 900)]);
        let mut run = new_run(&[Trial::Priority]);
        let t = run_until(&mut run, &os, &[client(1, 10)], T0, T0 + LIVE_BASELINE_MS + 1_000);
        // No meio do teste a pessoa escolheu prioridade alta para a conta.
        let now_saved = SavedPolicy { job: CpuControl::Weight(9), ..NORMAL };
        os.current.borrow_mut().insert(10, now_saved);
        run_until(&mut run, &os, &[client(1, 10)], t, T0 + 10 * 60_000);
        assert_eq!(os.reverted.borrow().as_slice(), &[(10, Trial::Priority, now_saved)]);
    }

    #[test]
    fn the_exit_hook_reverts_an_unfinished_run() {
        let os = FakeOs::with(&[(10, 8.0, 900)]);
        let mut slot = Some(new_run(&[Trial::Efficiency]));
        run_until(slot.as_mut().unwrap(), &os, &[client(1, 10)], T0, T0 + LIVE_BASELINE_MS + 1_000);
        assert_eq!(os.outstanding().len(), 1);
        release_live_run(&mut slot, &os, T0 + LIVE_BASELINE_MS + 1_500);
        assert!(os.outstanding().is_empty());
        // E o gancho está ligado na saída do app.
        let lib = include_str!("../lib.rs");
        let exit = &lib[lib.find("fn on_app_exit").unwrap()..];
        let exit = &exit[..exit.find("\n}\n").unwrap()];
        assert!(exit.contains("live_measure_release_on_exit(app)"), "{exit}");
    }

    #[test]
    fn the_ini_is_byte_identical_after_a_run() {
        let nanos = crate::unix_nanos();
        let path = std::env::temp_dir().join(format!("ram-livemeasure-{nanos}.ini"));
        let settings = SettingsStore::new(path.clone());
        settings.set("Optimization", "CpuPriority", "normal").unwrap();
        settings.set("Optimization", "MemoryLimit", "0").unwrap();
        let before = std::fs::read(&path).unwrap();
        for cancel in [false, true] {
            let active = live_active_optimizations(&settings, true);
            let mut slot = None;
            let all: Vec<String> = LIVE_TRIAL_ORDER.iter().map(|t| t.code().to_string()).collect();
            begin_live_measure(&mut slot, &all, &active, 1, T0).unwrap();
            let os = FakeOs::with(&[(10, 8.0, 900)]);
            let run = slot.as_mut().unwrap();
            if cancel {
                run_until(run, &os, &[client(1, 10)], T0, T0 + LIVE_BASELINE_MS + 2_000);
                run.cancel(&os, T0 + LIVE_BASELINE_MS + 2_500);
            } else {
                run_until(run, &os, &[client(1, 10)], T0, T0 + 20 * 60_000);
            }
            assert!(run.finished());
            assert_eq!(std::fs::read(&path).unwrap(), before);
        }
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn nothing_is_ever_closed_or_relaunched() {
        let source = include_str!("live_measure.rs");
        let code = &source[..source.find("#[cfg(test)]\nmod live_measure_tests").unwrap()];
        let code: String = code
            .lines()
            .filter(|l| !l.trim_start().starts_with("//"))
            .collect::<Vec<_>>()
            .join("\n");
        for forbidden in [
            "close_unhealthy",
            "cmd_kill_roblox",
            "kill_for_user",
            "kill_process",
            "TerminateProcess",
            "launch_account",
            "launch_url",
            "cmd_launch",
            "SettingsStore::set",
            "settings.set(",
            "AccountStore",
            "run_with_session_retry",
        ] {
            assert!(!code.contains(forbidden), "live_measure.rs must not use {forbidden}");
        }
    }

    #[test]
    fn a_second_start_while_running_is_refused() {
        let active = ActiveOptimizations::default();
        let mut slot = None;
        begin_live_measure(&mut slot, &["priority".into()], &active, 2, T0).unwrap();
        assert_eq!(begin_live_measure(&mut slot, &["priority".into()], &active, 2, T0 + 1).unwrap_err(), "already_running");
        // Depois de acabar, pode medir de novo.
        let os = FakeOs::default();
        slot.as_mut().unwrap().cancel(&os, T0 + 2);
        assert!(begin_live_measure(&mut slot, &["priority".into()], &active, 2, T0 + 3).is_ok());
    }

    #[test]
    fn nothing_runs_without_clients() {
        let mut slot = None;
        assert_eq!(
            begin_live_measure(&mut slot, &["priority".into()], &ActiveOptimizations::default(), 0, T0).unwrap_err(),
            "no_clients"
        );
        assert!(slot.is_none());
    }

    #[test]
    fn the_result_carries_the_measured_numbers() {
        let os = FakeOs::with(&[(10, 10.0, 1000), (20, 6.0, 800)]);
        let clients = [client(1, 10), client(2, 20)];
        let mut run = new_run(&[Trial::CpuCap, Trial::Trim]);
        let mut t = T0;
        while !run.finished() {
            if let MeasurePhase::Trying(trial) = run.phase {
                match trial {
                    Trial::CpuCap => {
                        os.set(10, 4.0, 1000);
                        os.set(20, 3.0, 800);
                    }
                    Trial::Trim => {
                        os.set(10, 10.0, 600);
                        os.set(20, 6.0, 500);
                    }
                    _ => {}
                }
            }
            run.tick(&os, &clients, t);
            t += TICK;
        }
        let cap = &run.results[0];
        assert_eq!((cap.trial, cap.clients), ("cpuCap", 2));
        assert!((cap.cpu_before - 16.0).abs() < 1e-9, "{cap:?}");
        assert!((cap.cpu_after - 7.0).abs() < 1e-9, "{cap:?}");
        let trim = &run.results[1];
        assert_eq!(trim.trial, "trim");
        assert!((trim.ram_before - 1800.0).abs() < 1e-9 && (trim.ram_after - 1100.0).abs() < 1e-9, "{trim:?}");
        assert!((trim.ram_peak_mb - 1000.0).abs() < 1e-9);
        // O corte é de uma vez: nada para devolver.
        assert!(os.reverted.borrow().iter().all(|(_, t, _)| *t != Trial::Trim));
    }

    /// A devolução lê o que o controle de CPU mantém agora em cada cliente.
    #[test]
    fn the_cpu_control_hands_back_what_it_holds() {
        let mut watch = CpuWatch::new(10, 0);
        assert_eq!(cpu_held_of(&watch), CpuHeld { job: None, eco: false, cores: None });
        watch.restore_to = Some(CpuControl::Cap(500));
        assert_eq!(cpu_held_of(&watch).job, Some(CpuControl::Cap(500)));
        watch.applied = Some(CpuControl::Weight(9));
        watch.eco.applied = Some(());
        watch.cores_restore = Some(0xFF);
        assert_eq!(cpu_held_of(&watch), CpuHeld { job: Some(CpuControl::Weight(9)), eco: true, cores: Some(0xFF) });
        watch.cores.applied = Some(0x0F);
        assert_eq!(cpu_held_of(&watch).cores, Some(0x0F));
    }

    /// Dono, 07/12/2026: a medição inteira em até 20 s, com os cinco testes.
    #[test]
    fn the_whole_run_takes_at_most_20_seconds() {
        let os = FakeOs::with(&[(10, 8.0, 900), (20, 8.0, 900)]);
        let clients = [client(1, 10), client(2, 20)];
        let mut run = new_run(&LIVE_TRIAL_ORDER);
        let end = run_until(&mut run, &os, &clients, T0, T0 + 60_000);
        assert!(run.finished());
        assert!(end - T0 <= LIVE_MAX_TOTAL_MS + TICK, "took {} ms", end - T0);
        assert_eq!(run.results.len(), 5, "every trial ran: {:?}", run.results);
        assert!(run.view(end).elapsed_secs <= 20);
        // Com passadas atrasadas (PC ocupado), as fases não se empurram umas às outras.
        let os = FakeOs::with(&[(10, 8.0, 900)]);
        let mut run = new_run(&LIVE_TRIAL_ORDER);
        let mut t = T0;
        while !run.finished() {
            run.tick(&os, &[client(1, 10)], t);
            t += TICK + 300;
        }
        assert!(t - T0 <= LIVE_MAX_TOTAL_MS + 2 * TICK, "took {} ms", t - T0);
    }

    /// Passou do teto (passadas muito atrasadas): fecha com o que mediu e o
    /// resto fica "não rodou"; nada fica aplicado.
    #[test]
    fn the_20_second_ceiling_stops_the_run_and_puts_everything_back() {
        let os = FakeOs::with(&[(10, 8.0, 900)]);
        let mut run = new_run(&LIVE_TRIAL_ORDER);
        let mut t = T0;
        while !run.finished() {
            run.tick(&os, &[client(1, 10)], t);
            t += 2_500;
        }
        assert!(t - 2_500 - T0 <= LIVE_MAX_TOTAL_MS + 2_500);
        assert!(os.outstanding().is_empty());
        assert!(run.view(t).steps.iter().all(|s| s.state == "done" || s.state == "skipped"));
        assert!(run.view(t).elapsed_secs <= 22);
    }

    /// A lista da tela: a base, depois cada teste; o que não teve janela para
    /// testar fica "skipped".
    #[test]
    fn the_steps_show_pending_running_done_and_skipped() {
        let os = FakeOs { foreground: Some(10), ..FakeOs::with(&[(10, 8.0, 900)]) };
        let mut run = new_run(&[Trial::Priority, Trial::CpuCap]);
        let states = |run: &MeasureRun| run.view(T0).steps.iter().map(|s| (s.id, s.state)).collect::<Vec<_>>();
        run.tick(&os, &[client(1, 10)], T0);
        assert_eq!(states(&run), vec![("baseline", "running"), ("priority", "pending"), ("cpuCap", "pending")]);
        // A única janela está em uso: nada para testar.
        run_until(&mut run, &os, &[client(1, 10)], T0 + TICK, T0 + 60_000);
        assert_eq!(states(&run), vec![("baseline", "done"), ("priority", "skipped"), ("cpuCap", "skipped")]);

        let os = FakeOs::with(&[(10, 8.0, 900)]);
        let mut run = new_run(&[Trial::Priority, Trial::CpuCap]);
        run_until(&mut run, &os, &[client(1, 10)], T0, T0 + LIVE_BASELINE_MS + LIVE_TRIAL_MS + 1_000);
        assert_eq!(states(&run), vec![("baseline", "done"), ("priority", "done"), ("cpuCap", "running")]);
        let view = run.view(T0 + LIVE_BASELINE_MS + LIVE_TRIAL_MS + 1_000);
        assert_eq!(view.elapsed_secs, 8);
    }

    #[test]
    fn the_view_reaches_the_screen_in_camel_case() {
        let run = new_run(&[Trial::Priority]);
        let json = serde_json::to_value(run.view(T0 + 1_000)).unwrap();
        assert_eq!(json["phase"], "baseline");
        assert_eq!(json["planned"][0], "priority");
        assert_eq!(json["phaseEndsInSecs"], 3);
        assert_eq!(json["elapsedSecs"], 1);
        assert_eq!(json["steps"][0]["id"], "baseline");
        assert_eq!(json["steps"][0]["state"], "running");
        assert_eq!(json["steps"][1]["state"], "pending");
        assert!(json["needsRelaunch"].is_array());
        assert_eq!(serde_json::to_value(idle_live_view(&ActiveOptimizations::default())).unwrap()["phase"], "idle");
    }
}
