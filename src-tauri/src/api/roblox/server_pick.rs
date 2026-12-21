// Escolha automática do servidor público de um lote.
//
// Antes só existia o `shuffleJob` (servidor aleatório). Agora o usuário escolhe
// uma preferência e ela vale para o **lote inteiro**: o servidor é resolvido
// UMA vez e todas as contas selecionadas entram nele — senão cada conta cairia
// num servidor diferente e o lote deixaria de jogar junto.
//
// A ordenação vem da própria API (confirmado contra ela):
// `sortOrder=Asc` devolve os servidores com MENOS jogadores primeiro e `Desc`
// com mais. `excludeFullGames=true` tira os lotados.

/// Folga deixada depois que o lote entra.
///
/// "Mais cheio que caiba" sem folga significa entrar num servidor que fica
/// lotado no instante seguinte — qualquer jogador que tente entrar depois
/// (inclusive uma conta que caiu e voltou) não consegue. Uma vaga de sobra
/// resolve isso sem esvaziar o servidor.
pub const FREE_SEAT_BUFFER: i32 = 1;

/// O que o usuário escolheu na UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServerPreference {
    /// Não escolhe nada: Job ID vazio e o Roblox decide (comportamento antigo).
    None,
    /// O mais cheio que ainda caiba o lote **com uma vaga de folga**. É o
    /// padrão: joga junto de outras pessoas sem arriscar deixar conta de fora.
    BestFit,
    /// Qualquer servidor com vaga (comportamento antigo do `shuffleJob`).
    Random,
    /// Menos jogadores primeiro.
    Emptiest,
    /// Mais jogadores primeiro (sem contar os lotados).
    Fullest,
    /// Menor ping primeiro (o `ping` que a lista de servidores traz). Sem
    /// ping nenhum na resposta vira [`ServerPreference::BestFit`]: nunca falha.
    LowestPing,
    /// Equilíbrio entre ping baixo e servidor vazio (soma das duas posições).
    /// Sem ping nenhum, também vira `BestFit`.
    PingEmptiest,
}

impl ServerPreference {
    /// `sortOrder` que a API deve usar para já vir na ordem certa.
    ///
    /// `BestFit` pede `Desc` porque a busca desce dos mais cheios até achar a
    /// faixa que cabe o lote; pedir `Asc` traria milhares de servidores vazios
    /// antes de chegar lá.
    pub fn sort_order(self) -> &'static str {
        match self {
            ServerPreference::Fullest | ServerPreference::BestFit | ServerPreference::LowestPing => "Desc",
            _ => "Asc",
        }
    }
}

/// Texto da UI → preferência. Desconhecido (e vazio) vira `BestFit`, que é o
/// padrão — nenhuma preferência inválida pode impedir o launch.
///
/// `"default"` era o nome antigo de "não escolhe nada" e hoje significa o
/// padrão novo; quem quer o comportamento antigo escolhe `"none"`.
pub fn parse_server_preference(value: &str) -> ServerPreference {
    match value.trim().to_ascii_lowercase().as_str() {
        "none" | "off" => ServerPreference::None,
        "random" | "shuffle" => ServerPreference::Random,
        "emptiest" | "empty" | "fewest" => ServerPreference::Emptiest,
        "fullest" | "full" | "most" => ServerPreference::Fullest,
        "lowestping" | "ping" | "lowest-ping" => ServerPreference::LowestPing,
        "pingemptiest" | "ping-emptiest" => ServerPreference::PingEmptiest,
        _ => ServerPreference::BestFit,
    }
}

/// Quantos jogadores um servidor pode ter para o lote caber com folga.
///
/// Nunca negativo: um servidor de 4 lugares com um lote de 8 daria `-5` e
/// qualquer comparação com isso viraria bug.
pub fn best_fit_cap(max_players: i32, accounts: usize) -> i32 {
    (max_players - accounts.max(1) as i32 - FREE_SEAT_BUFFER).max(0)
}

/// O servidor cabe o lote **e** deixa a folga?
pub fn fits_with_buffer(server: &ServerData, accounts: usize) -> bool {
    server.max_players > 0 && server.playing <= best_fit_cap(server.max_players, accounts)
}

/// Chave de ordenação do "melhor encaixe" — menor é melhor.
///
/// A folga ideal depois do lote entrar é **uma vaga** ([`FREE_SEAT_BUFFER`]):
/// entra num servidor com gente, sem lotá-lo no instante seguinte. A partir
/// daí a nota piora conforme a distância dessa folga, para os dois lados —
/// encher o servidor é ruim, e um servidor quase vazio também.
///
/// Empate vai para o mais cheio, que é o servidor mais vivo.
pub fn best_fit_score(server: &ServerData, accounts: usize) -> (i32, i32, i32) {
    if server.max_players <= 0 {
        return (i32::MAX, 0, 0);
    }
    let free = (server.max_players - server.playing).max(0);
    let slack = free - accounts.max(1) as i32;
    if slack >= 0 {
        // Cabe: distância da folga ideal, depois o mais cheio.
        (0, (slack - FREE_SEAT_BUFFER).abs(), slack)
    } else {
        // Não cabe: quem leva mais contas primeiro, depois o mais cheio.
        (1, -free, -server.playing)
    }
}

/// O ping que conta: só número positivo. A API manda `null` (ou 0) para
/// servidor que ainda não mediu.
fn usable_ping(server: &ServerData) -> Option<f64> {
    server.ping.filter(|p| p.is_finite() && *p > 0.0)
}

/// Algum servidor que cabe o lote inteiro tem ping? Sem isso as preferências
/// de ping viram `BestFit` (decisão: sem dado de ping, nunca falha o launch).
pub fn has_ping_data(servers: &[ServerData], accounts: usize) -> bool {
    let needed = accounts.max(1) as i32;
    servers
        .iter()
        .any(|s| s.max_players > 0 && s.playing + needed <= s.max_players && usable_ping(s).is_some())
}

/// Ordena por ping: quem tem ping primeiro (menor antes), empate pelo
/// encaixe; sem ping, pelo encaixe.
fn sort_by_ping(candidates: &mut [&ServerData], accounts: usize) {
    candidates.sort_by(|a, b| match (usable_ping(a), usable_ping(b)) {
        (Some(x), Some(y)) => x
            .total_cmp(&y)
            .then_with(|| best_fit_score(a, accounts).cmp(&best_fit_score(b, accounts))),
        (Some(_), None) => std::cmp::Ordering::Less,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        (None, None) => best_fit_score(a, accounts).cmp(&best_fit_score(b, accounts)),
    });
}

/// "Melhor ping + mais vazio": nota = ping normalizado (0 = o menor da lista,
/// 1 = o maior) + ocupação (`playing / maxPlayers`). Menor é melhor; empate vai
/// para o ping menor. Quem não tem ping vem depois, do mais vazio para o mais
/// cheio.
fn sort_by_ping_and_emptiness(candidates: &mut Vec<&ServerData>) {
    let (mut with_ping, mut without): (Vec<&ServerData>, Vec<&ServerData>) =
        candidates.iter().copied().partition(|s| usable_ping(s).is_some());
    let pings: Vec<f64> = with_ping.iter().filter_map(|s| usable_ping(s)).collect();
    let low = pings.iter().copied().fold(f64::INFINITY, f64::min);
    let high = pings.iter().copied().fold(0.0, f64::max);
    let span = (high - low).max(1.0);
    let score = |s: &ServerData| {
        let ping = (usable_ping(s).unwrap_or(high) - low) / span;
        let fill = f64::from(s.playing.max(0)) / f64::from(s.max_players.max(1));
        ping + fill
    };
    with_ping.sort_by(|a, b| {
        score(a)
            .total_cmp(&score(b))
            .then_with(|| usable_ping(a).unwrap_or(0.0).total_cmp(&usable_ping(b).unwrap_or(0.0)))
    });
    without.sort_by_key(|s| s.playing);
    with_ping.extend(without);
    *candidates = with_ping;
}

/// Servidores que cabem o lote inteiro, na ordem da preferência.
///
/// Regras:
/// - só entra servidor com vaga para **todas** as contas (`playing + contas <=
///   maxPlayers`) — mandar 8 contas para um servidor com 2 vagas deixaria 6 de
///   fora, cada uma num servidor aleatório;
/// - se nenhum couber inteiro, cai para os que têm **alguma** vaga, senão o
///   launch ficaria travado num jogo cheio;
/// - a ordenação é refeita aqui e não é assumida da API: a resposta vem
///   ordenada, mas paginação e cache do Roblox já devolveram listas fora de
///   ordem.
pub fn rank_servers(
    servers: &[ServerData],
    preference: ServerPreference,
    accounts: usize,
) -> Vec<&ServerData> {
    let needed = accounts.max(1) as i32;
    let fits_all: Vec<&ServerData> = servers
        .iter()
        .filter(|s| s.max_players > 0 && s.playing + needed <= s.max_players)
        .collect();

    if fits_all.is_empty() {
        // Nenhum servidor cabe o lote inteiro. Aqui "mais cheio" e "mais
        // vazio" não querem dizer nada: o que importa é **quantas contas
        // cabem**, então o topo é quem tem mais vagas. Sem isso a lista
        // mostrava primeiro os de 12/13 (uma vaga) e o usuário tinha que
        // descer a rolagem para achar os que levavam quatro contas.
        let mut partial: Vec<&ServerData> = servers
            .iter()
            .filter(|s| s.max_players > 0 && s.playing < s.max_players)
            .collect();
        partial.sort_by_key(|s| best_fit_score(s, accounts));
        return partial;
    }

    let mut candidates = fits_all;

    match preference {
        ServerPreference::Emptiest => candidates.sort_by_key(|s| s.playing),
        ServerPreference::Fullest => candidates.sort_by_key(|s| -s.playing),
        // Pontuação: a vaga de folga ideal é **uma**. Quanto mais longe disso
        // (encher o servidor ou entrar num quase vazio), pior; empate vai para
        // o mais cheio, que é o servidor mais vivo.
        ServerPreference::BestFit => candidates.sort_by_key(|s| best_fit_score(s, accounts)),
        // Ping: sem ping nenhum entre os que cabem, ordena como o Best fit.
        ServerPreference::LowestPing | ServerPreference::PingEmptiest
            if !candidates.iter().any(|s| usable_ping(s).is_some()) =>
        {
            candidates.sort_by_key(|s| best_fit_score(s, accounts))
        }
        ServerPreference::LowestPing => sort_by_ping(&mut candidates, accounts),
        ServerPreference::PingEmptiest => sort_by_ping_and_emptiness(&mut candidates),
        // Aleatório e "não escolhe" mantêm a ordem da API; quem sorteia é
        // `pick_from_list`.
        ServerPreference::Random | ServerPreference::None => {}
    }
    candidates
}

#[cfg(test)]
/// Escolhe um servidor da lista. Puro (o `nanos` é a fonte de aleatoriedade),
/// para poder ser testado sem rede nem relógio.
pub fn pick_from_list(
    servers: &[ServerData],
    preference: ServerPreference,
    accounts: usize,
    nanos: u128,
) -> Option<String> {
    let ranked = rank_servers(servers, preference, accounts);
    let chosen = match preference {
        ServerPreference::Random => ranked.get((nanos as usize) % ranked.len().max(1))?,
        _ => ranked.first()?,
    };
    Some(chosen.id.clone())
}

/// A fonte do sorteio de servidor ("Random server" e o Random Job ID): o
/// gerador do sistema. Não o relógio: no Windows ele anda de 100 em 100 ns, e
/// `nanos % 100` (uma página cheia de servidores) dava sempre 0 — o mesmo
/// servidor a cada sorteio.
pub fn server_draw_entropy() -> u128 {
    u128::from(crate::data::random_timing::os_entropy())
}

/// O servidor escolhido, com o que a UI precisa dizer ao usuário.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PickedServer {
    pub job_id: String,
    pub playing: i32,
    pub max_players: i32,
    /// Preenchido só quando houve filtro de região.
    pub region: Option<ServerRegion>,
    /// `true` quando o filtro de região não achou ninguém e a escolha caiu no
    /// melhor servidor disponível. A UI pergunta antes de entrar.
    pub region_fallback: bool,
}

/// Quantos servidores a escolha com filtro de região pode consultar: o pedido
/// da tela, no máximo [`REGION_LOOKUP_MAX`] (cada um é um join com o cookie).
pub fn region_lookup_budget(max_lookups: usize) -> usize {
    max_lookups.min(REGION_LOOKUP_MAX).max(1)
}

fn picked_from(server: &ServerData, region: Option<ServerRegion>, fallback: bool) -> PickedServer {
    PickedServer {
        job_id: server.id.clone(),
        playing: server.playing,
        max_players: server.max_players,
        region,
        region_fallback: fallback,
    }
}

/// Escolhe o servidor do lote, opcionalmente exigindo um país.
///
/// Sem filtro de região é uma única chamada à lista de servidores. Com filtro,
/// percorre os candidatos **na ordem da preferência** resolvendo a região de um
/// por vez (cada um custa um `join-game-instance`) e para no primeiro que bate
/// — achar o servidor certo cedo é o caso comum, e o teto de `max_lookups`
/// impede que uma região inexistente vire uma varredura infinita.
pub async fn pick_server(
    security_token: &str,
    place_id: i64,
    preference: ServerPreference,
    accounts: usize,
    country_code: &str,
    region_template: &str,
    max_lookups: usize,
) -> Result<PickedServer, String> {
    // A lista pública funciona sem login: vai sem o cookie da conta (pedir o
    // mínimo à Roblox, 21/12/2026). Só a consulta de região, abaixo, é da conta.
    let servers = collect_servers_for(place_id, None, preference, accounts, BEST_FIT_MAX_PAGES).await?;
    let ranked = rank_servers(&servers, preference, accounts);
    if ranked.is_empty() {
        return Err("No public server with room was found".to_string());
    }

    let wanted = country_code.trim();
    if wanted.is_empty() {
        let nanos = server_draw_entropy();
        let chosen = match preference {
            ServerPreference::Random | ServerPreference::None => {
                ranked[(nanos as usize) % ranked.len()]
            }
            _ => ranked[0],
        };
        return Ok(picked_from(chosen, None, false));
    }

    let budget = region_lookup_budget(max_lookups).min(ranked.len());
    for (index, server) in ranked.iter().take(budget).enumerate() {
        let region =
            resolve_server_region(security_token, place_id, &server.id, region_template).await;
        if region_matches(&region, wanted) {
            return Ok(picked_from(server, Some(region), false));
        }
        // 1,5–2 s sorteados entre consultas; nenhuma pausa depois da última.
        if index + 1 < budget {
            tokio::time::sleep(region_lookup_pause(REGION_LOOKUP_DELAY_MS)).await;
        }
    }

    // Nada na região pedida dentro do teto: devolve o melhor disponível
    // marcado como fallback. Quem decide se entra assim é o usuário.
    Ok(picked_from(ranked[0], None, true))
}

// ---------------------------------------------------------------------------
// Servidor do lote durante a fila (relato de 04/12/2026)
// ---------------------------------------------------------------------------
//
// A escolha acima roda UMA vez, antes da fila. Um lote de 15 contas leva
// minutos para abrir (intervalo de espaçamento + espera de entrar no jogo), e
// nesse tempo estranhos entram no servidor: a partir da 6ª conta o cliente
// abria num servidor lotado e ficava na tela de carregamento. E quando nenhum
// servidor cabia o lote inteiro, todas iam para o que tinha mais vagas, mesmo
// sem caber.
//
// Agora a fila confere, antes de cada conta depois da primeira, se o servidor
// do lote ainda leva esta conta com a folga. A conta das vagas é dupla:
// - um **orçamento local** (vagas na hora da escolha menos as contas já
//   mandadas): a lista do Roblox demora a mostrar as nossas contas entrando,
//   então ela sozinha diria que ainda há vaga;
// - a **lista nova** só pode baixar esse orçamento (estranhos entraram), nunca
//   subir. Servidor que **comprovadamente** sumiu da lista (ela vem sem os
//   lotados) conta como cheio; "não apareceu nas páginas lidas" sem prova é
//   desconhecido e vale só o orçamento local (senão um lote que cabe era
//   dividido à toa: o servidor muda de página conforme as contas entram).
// Sem vaga, escolhe outro servidor para as contas que faltam, com a mesma
// preferência. Isso também divide o lote quando nada cabe inteiro: enche o
// melhor servidor até a folga e passa para outro.

/// Teto da leitura de conferência (todas as páginas juntas). Passou disso, a
/// conta entra sem Job ID e o Roblox escolhe: a conferência nunca segura o
/// launch (regra nº 1).
pub const BATCH_RECHECK_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(6);

/// Margem para gente que saiu do servidor: na lista `Desc`, só depois de
/// passar por servidores com menos jogadores do que o atual tinha (menos
/// esta margem) dá para dizer que ele não está na lista.
const ABSENCE_MARGIN: i32 = 2;

/// Páginas da conferência na ordem `Asc` (Emptiest, Random, Ping + mais
/// vazio): lá não há como provar que o servidor sumiu antes de a lista
/// acabar, então ler mais só serve para achá-lo. Na `Desc`, até
/// [`BEST_FIT_MAX_PAGES`].
const ASC_RECHECK_PAGES: usize = 2;

/// O servidor que um lote está usando e quantas contas ainda cabem nele
/// deixando a folga.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BatchServer {
    pub job_id: String,
    pub seats_left: i32,
    /// Jogadores que a escolha ou a lista mostraram por último (sem contar as
    /// contas que mandamos e a lista ainda não mostrou). 0 = desconhecido.
    pub seen_playing: i32,
}

impl BatchServer {
    /// Estado inicial a partir de um servidor escolhido. Nunca menos de uma
    /// vaga (quem escolheu o servidor já mandou ao menos uma conta para ele);
    /// sem tamanho conhecido, quem decide é a lista da próxima conferência.
    pub fn from_pick(job_id: &str, playing: i32, max_players: i32) -> Self {
        let seats_left = if max_players > 0 {
            (max_players - playing.max(0) - FREE_SEAT_BUFFER).max(1)
        } else {
            i32::MAX
        };
        Self { job_id: job_id.to_string(), seats_left, seen_playing: playing.max(0) }
    }

    /// Tamanho do servidor desconhecido (a escolha veio sem `max_players`):
    /// `seats_left` começa em `i32::MAX` e só desce de um em um, então não é
    /// uma conta de vagas de verdade.
    pub fn size_unknown(&self) -> bool {
        self.seats_left > i32::MAX / 2
    }

    /// Uma conta foi mandada para este servidor.
    pub fn take_seat(&mut self) {
        self.seats_left = self.seats_left.saturating_sub(1);
    }
}

/// Vagas que a lista mostra para um servidor, já descontada a folga.
fn listed_seats(server: &ServerData) -> i32 {
    if server.max_players <= 0 {
        return 0;
    }
    server.max_players - server.playing.max(0) - FREE_SEAT_BUFFER
}

/// O que a conferência leu: os servidores e se a lista acabou (sem próxima
/// página), o que prova que quem não apareceu está lotado.
#[derive(Debug, Clone, Default)]
pub struct RecheckRead {
    pub servers: Vec<ServerData>,
    pub exhausted: bool,
}

/// O servidor atual não está na lista **e** a leitura prova isso: a lista
/// acabou, ou (na ordem `Desc`) ela já passou por servidores com menos
/// jogadores do que ele tinha.
fn absence_proven(servers: &[ServerData], exhausted: bool, current: &BatchServer, preference: ServerPreference) -> bool {
    if servers.iter().any(|s| s.id == current.job_id) {
        return false;
    }
    if exhausted {
        return true;
    }
    preference.sort_order() == "Desc"
        && current.seen_playing > 0
        && servers.iter().any(|s| s.max_players > 0 && s.playing < current.seen_playing - ABSENCE_MARGIN)
}

/// O que fazer com a próxima conta do lote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BatchServerStep {
    /// O servidor ainda leva esta conta; vem o estado atualizado (orçamento
    /// antes de a conta entrar).
    Keep(BatchServer),
    /// Sem vaga: este é o servidor novo para as contas que faltam.
    Repick(BatchServer),
    /// Nenhum servidor com vaga e folga na lista: a conta entra sem Job ID.
    NoRoom,
}

/// Decide o servidor da próxima conta a partir da lista recém-lida. Puro.
///
/// `remaining` conta esta conta e as do lote que ainda esperam a vez: é para
/// elas que o servidor novo é escolhido. `used` são os servidores que o lote
/// já encheu: a lista atrasada ainda os mostra com vaga, e voltar para eles
/// lotaria o servidor (achado pelo teste de 15 contas).
pub fn next_batch_server(
    current: &BatchServer,
    read: &RecheckRead,
    preference: ServerPreference,
    remaining: usize,
    used: &[String],
    nanos: u128,
) -> BatchServerStep {
    let fresh = &read.servers;
    let mut updated = current.clone();
    match fresh.iter().find(|s| s.id == current.job_id) {
        Some(listed) => {
            updated.seats_left = current.seats_left.min(listed_seats(listed));
            updated.seen_playing = current.seen_playing.max(listed.playing);
        }
        // Comprovadamente fora da lista (que vem sem os lotados): cheio.
        None if absence_proven(fresh, read.exhausted, current, preference) => updated.seats_left = 0,
        // Não apareceu nas páginas lidas, sem prova: vale o orçamento local.
        None => {}
    }
    if updated.seats_left >= 1 {
        return BatchServerStep::Keep(updated);
    }

    // Servidor novo: só quem leva ao menos uma conta deixando a folga. Um
    // servidor com uma vaga só lotaria na hora; aí é melhor o Roblox escolher.
    let candidates: Vec<ServerData> = fresh
        .iter()
        .filter(|s| {
            s.id != current.job_id && !used.contains(&s.id) && !s.id.trim().is_empty() && listed_seats(s) >= 1
        })
        .cloned()
        .collect();
    let ranked = rank_servers(&candidates, preference, remaining.max(1));
    if ranked.is_empty() {
        return BatchServerStep::NoRoom;
    }
    let chosen = match preference {
        ServerPreference::Random | ServerPreference::None => ranked[(nanos as usize) % ranked.len()],
        _ => ranked[0],
    };
    BatchServerStep::Repick(BatchServer::from_pick(&chosen.id, chosen.playing, chosen.max_players))
}

/// A lista lida até aqui já basta para decidir? Para quando o servidor atual
/// aparece e ainda leva a conta, ou quando ele está cheio (visto cheio, sem
/// orçamento, ou comprovadamente fora da lista) e já há outro que cabe as
/// contas que faltam.
pub fn recheck_list_is_enough(
    servers: &[ServerData],
    current: &BatchServer,
    remaining: usize,
    preference: ServerPreference,
) -> bool {
    let listed = servers.iter().find(|s| s.id == current.job_id);
    if listed.is_some_and(|s| current.seats_left.min(listed_seats(s)) >= 1) {
        return true;
    }
    let full = listed.is_some() || current.seats_left < 1 || absence_proven(servers, false, current, preference);
    full && servers
        .iter()
        .any(|s| s.id != current.job_id && fits_with_buffer(s, remaining.max(1)))
}

/// Lê a lista pública para conferir o servidor do lote (sem refresh de
/// sessão: é leitura opcional). Pagina na ordem da preferência até
/// [`recheck_list_is_enough`] ou o limite de páginas da ordem.
pub async fn fetch_batch_recheck(
    place_id: i64,
    security_token: Option<&str>,
    preference: ServerPreference,
    current: &BatchServer,
    remaining: usize,
) -> Result<RecheckRead, String> {
    let max_pages = if preference.sort_order() == "Desc" { BEST_FIT_MAX_PAGES } else { ASC_RECHECK_PAGES };
    let mut read = RecheckRead::default();
    let mut cursor: Option<String> = None;
    for _ in 0..max_pages {
        let page = get_servers_page(
            place_id,
            "Public",
            cursor.as_deref(),
            security_token,
            preference.sort_order(),
            true,
        )
        .await?;
        let next = page.next_page_cursor.clone();
        for server in page.data {
            if !server.id.trim().is_empty() && !read.servers.iter().any(|s| s.id == server.id) {
                read.servers.push(server);
            }
        }
        match next {
            Some(c) if !c.trim().is_empty() => cursor = Some(c),
            _ => {
                read.exhausted = true;
                break;
            }
        }
        if recheck_list_is_enough(&read.servers, current, remaining, preference) {
            break;
        }
    }
    Ok(read)
}

/// Conferência completa com teto de tempo: lê a lista e decide. Erro (rede,
/// 429, teto estourado) volta como `Err` e quem chama entra sem Job ID.
pub async fn recheck_batch_server(
    place_id: i64,
    security_token: Option<&str>,
    preference: ServerPreference,
    current: &BatchServer,
    remaining: usize,
    used: &[String],
    timeout: std::time::Duration,
) -> Result<BatchServerStep, String> {
    let read = fetch_batch_recheck(place_id, security_token, preference, current, remaining);
    let read = match tokio::time::timeout(timeout, read).await {
        Ok(result) => result?,
        Err(_) => return Err(format!("no answer in {} s", timeout.as_secs().max(1))),
    };
    Ok(next_batch_server(current, &read, preference, remaining, used, server_draw_entropy()))
}

/// Páginas que a busca do "melhor encaixe" percorre antes de desistir.
pub const BEST_FIT_MAX_PAGES: usize = 6;

/// Junta servidores até achar os que cabem o lote com folga.
///
/// Com `Desc` a primeira página traz os mais cheios, e num jogo popular eles
/// estão todos com uma ou duas vagas. Descer as páginas chega na faixa em que o
/// lote cabe. Sem isso, "melhor encaixe" nunca via um servidor utilizável num
/// jogo grande — e cair no `Asc` traria os servidores vazios, que é justamente
/// o que o usuário não quer.
///
/// As outras preferências pedem uma página só: a ordem da API já entrega o que
/// elas querem no topo.
pub async fn collect_servers_for(
    place_id: i64,
    security_token: Option<&str>,
    preference: ServerPreference,
    accounts: usize,
    max_pages: usize,
) -> Result<Vec<ServerData>, String> {
    let all = collect_pages(place_id, security_token, preference, accounts, max_pages).await?;
    // "Ping + mais vazio" pede a lista `Asc` (uma página). Sem ping nela, a
    // escolha vira Best fit — e o Best fit precisa da coleta dele (`Desc`,
    // várias páginas), senão ranquearia os servidores errados.
    if preference == ServerPreference::PingEmptiest && !has_ping_data(&all, accounts) {
        return collect_pages(place_id, security_token, ServerPreference::BestFit, accounts, max_pages).await;
    }
    Ok(all)
}

/// Coleta paginada: o Best fit e o menor ping descem as páginas até achar
/// onde o lote cabe com folga; as outras pedem uma página só.
async fn collect_pages(
    place_id: i64,
    security_token: Option<&str>,
    preference: ServerPreference,
    accounts: usize,
    max_pages: usize,
) -> Result<Vec<ServerData>, String> {
    let paged = matches!(preference, ServerPreference::BestFit | ServerPreference::LowestPing);
    let pages = if paged { max_pages.clamp(1, BEST_FIT_MAX_PAGES) } else { 1 };

    let mut all: Vec<ServerData> = Vec::new();
    let mut cursor: Option<String> = None;

    for _ in 0..pages {
        let page = get_servers_page(
            place_id,
            "Public",
            cursor.as_deref(),
            security_token,
            preference.sort_order(),
            true,
        )
        .await?;
        let next = page.next_page_cursor.clone();
        // A lista do Roblox se mexe entre páginas: o mesmo Job ID volta, e sem
        // filtrar ele contaria duas vezes na escolha do servidor.
        for server in page.data {
            if !server.id.trim().is_empty() && !all.iter().any(|s| s.id == server.id) {
                all.push(server);
            }
        }

        if !paged {
            break;
        }
        if all.iter().any(|s| fits_with_buffer(s, accounts)) {
            break;
        }
        match next {
            Some(c) if !c.trim().is_empty() => cursor = Some(c),
            _ => break,
        }
    }

    Ok(all)
}

#[cfg(test)]
/// Atalho para a lista pública já ordenada e sem servidores lotados.
pub async fn get_servers_sorted(
    place_id: i64,
    sort_order: &str,
    security_token: Option<&str>,
) -> Result<ServersResponse, String> {
    get_servers_page(place_id, "Public", None, security_token, sort_order, true).await
}

#[cfg(test)]
mod server_preference_tests {
    use super::*;

    fn server(id: &str, playing: i32, max_players: i32) -> ServerData {
        ServerData {
            id: id.to_string(),
            max_players,
            playing,
            player_tokens: Vec::new(),
            fps: 60.0,
            ping: None,
            name: None,
            vip_server_id: None,
            access_code: None,
        }
    }

    #[test]
    fn the_preference_is_parsed_from_the_ui_text() {
        assert_eq!(parse_server_preference("emptiest"), ServerPreference::Emptiest);
        assert_eq!(parse_server_preference("  Fullest "), ServerPreference::Fullest);
        assert_eq!(parse_server_preference("random"), ServerPreference::Random);
        assert_eq!(parse_server_preference("none"), ServerPreference::None);
        // Desconhecido, vazio e o nome antigo caem no padrão novo.
        assert_eq!(parse_server_preference(""), ServerPreference::BestFit);
        assert_eq!(parse_server_preference("default"), ServerPreference::BestFit);
        assert_eq!(parse_server_preference("qualquer coisa"), ServerPreference::BestFit);
    }

    #[test]
    fn the_sort_order_follows_the_preference() {
        assert_eq!(ServerPreference::Emptiest.sort_order(), "Asc");
        assert_eq!(ServerPreference::Fullest.sort_order(), "Desc");
        assert_eq!(ServerPreference::Random.sort_order(), "Asc");
        // "Melhor encaixe" desce dos mais cheios até a faixa que cabe o lote.
        assert_eq!(ServerPreference::BestFit.sort_order(), "Desc");
    }

    /// O pedido do usuário: 4 contas num servidor de 12 devem cair num de 7,
    /// não num de 1 nem num de 8 (que ficaria lotado no instante seguinte).
    #[test]
    fn best_fit_takes_the_fullest_server_that_still_leaves_a_free_seat() {
        let servers = vec![
            server("lotado", 11, 12),
            server("sem-folga", 8, 12),
            server("ideal", 7, 12),
            server("ok", 5, 12),
            server("vazio", 1, 12),
        ];
        assert_eq!(
            pick_from_list(&servers, ServerPreference::BestFit, 4, 0).as_deref(),
            Some("ideal")
        );
    }

    /// A pontuação do "melhor encaixe", como o usuário descreveu: a folga
    /// ideal é **uma vaga**, e a nota piora conforme se afasta dela para
    /// qualquer lado.
    #[test]
    fn the_best_fit_score_prefers_exactly_one_spare_seat() {
        let servers = vec![
            server("lota", 6, 12),      // folga 0
            server("ideal", 5, 12),     // folga 1
            server("sobra-2", 4, 12),   // folga 2
            server("vazio", 0, 12),     // folga 6
            server("nao-cabe", 8, 12),  // faltam 2 vagas
        ];
        let ids: Vec<&str> = rank_servers(&servers, ServerPreference::BestFit, 6)
            .iter()
            .map(|s| s.id.as_str())
            .collect();
        assert_eq!(ids, vec!["ideal", "lota", "sobra-2", "vazio"]);
        assert!(!ids.contains(&"nao-cabe"), "quem não cabe some quando há quem caiba");
    }

    /// Empate na distância da folga ideal vai para o mais cheio: `lota` (folga
    /// 0) antes de `sobra-2` (folga 2).
    #[test]
    fn a_score_tie_goes_to_the_busier_server() {
        let lota = server("lota", 6, 12);
        let sobra = server("sobra", 4, 12);
        assert!(best_fit_score(&lota, 6) < best_fit_score(&sobra, 6));
    }

    /// Quem não cabe nunca pode pontuar melhor que quem cabe.
    #[test]
    fn a_server_that_fits_always_scores_better_than_one_that_does_not() {
        let cabe = server("cabe", 0, 12);
        let quase = server("quase", 7, 12);
        assert!(best_fit_score(&cabe, 6) < best_fit_score(&quase, 6));
    }

    /// Servidor sem `maxPlayers` não pode ganhar a corrida por acidente.
    #[test]
    fn a_server_without_a_size_scores_last() {
        let sem_tamanho = server("sem", 0, 0);
        let qualquer = server("qualquer", 11, 12);
        assert!(best_fit_score(&sem_tamanho, 6) > best_fit_score(&qualquer, 6));
    }

    #[test]
    fn the_cap_is_never_negative() {
        // Lote maior que o servidor inteiro: o teto vira 0, não -5.
        assert_eq!(best_fit_cap(4, 8), 0);
        assert_eq!(best_fit_cap(12, 4), 7);
        assert_eq!(best_fit_cap(13, 4), 8);
        assert_eq!(best_fit_cap(0, 1), 0);
    }

    /// A folga é preferência, não regra: sem nenhum servidor com folga, o lote
    /// entra no que couber em vez de não entrar em nada.
    #[test]
    fn best_fit_falls_back_to_an_exact_fit_when_no_server_has_a_spare_seat() {
        let servers = vec![server("justo", 8, 12), server("lotado", 12, 12)];
        assert_eq!(
            pick_from_list(&servers, ServerPreference::BestFit, 4, 0).as_deref(),
            Some("justo")
        );
    }

    #[test]
    fn best_fit_orders_from_the_fullest_that_fits_downwards() {
        let servers = vec![server("a", 2, 12), server("b", 7, 12), server("c", 5, 12)];
        let ids: Vec<&str> = rank_servers(&servers, ServerPreference::BestFit, 4)
            .iter()
            .map(|s| s.id.as_str())
            .collect();
        assert_eq!(ids, vec!["b", "c", "a"]);
    }

    #[test]
    fn the_emptiest_server_is_the_one_with_fewest_players() {
        let servers = vec![server("a", 10, 30), server("b", 2, 30), server("c", 25, 30)];
        assert_eq!(
            pick_from_list(&servers, ServerPreference::Emptiest, 1, 0).as_deref(),
            Some("b")
        );
    }

    #[test]
    fn the_fullest_server_is_the_one_with_most_players_that_still_fits() {
        let servers = vec![server("a", 10, 30), server("b", 2, 30), server("c", 25, 30)];
        assert_eq!(
            pick_from_list(&servers, ServerPreference::Fullest, 1, 0).as_deref(),
            Some("c")
        );
    }

    /// A regra que o lote depende: o servidor tem que caber TODAS as contas.
    #[test]
    fn a_server_without_room_for_the_whole_batch_is_skipped() {
        let servers = vec![server("quase-cheio", 28, 30), server("vazio", 1, 30)];
        assert_eq!(
            pick_from_list(&servers, ServerPreference::Fullest, 8, 0).as_deref(),
            Some("vazio"),
            "o mais cheio não cabe 8 contas"
        );
        // Com uma conta só, o mais cheio volta a ser válido.
        assert_eq!(
            pick_from_list(&servers, ServerPreference::Fullest, 1, 0).as_deref(),
            Some("quase-cheio")
        );
    }

    /// Nenhum servidor cabe o lote inteiro: em vez de falhar, usa os que têm
    /// alguma vaga.
    #[test]
    fn when_nothing_fits_the_batch_the_servers_with_any_room_are_used() {
        let servers = vec![server("a", 29, 30), server("b", 28, 30)];
        assert_eq!(
            pick_from_list(&servers, ServerPreference::Emptiest, 16, 0).as_deref(),
            Some("b")
        );
    }

    /// Sem ninguém que caiba o lote, o topo é quem cabe MAIS contas — não o
    /// mais cheio. Antes a lista abria com os de uma vaga só e os que levavam
    /// quatro contas ficavam lá embaixo.
    #[test]
    fn without_a_perfect_fit_the_best_partial_fits_come_first() {
        let servers = vec![
            server("uma-vaga", 12, 13),
            server("quatro-vagas", 9, 13),
            server("duas-vagas", 11, 13),
        ];
        for preference in [
            ServerPreference::BestFit,
            ServerPreference::Fullest,
            ServerPreference::Emptiest,
        ] {
            let ids: Vec<&str> = rank_servers(&servers, preference, 6)
                .iter()
                .map(|s| s.id.as_str())
                .collect();
            assert_eq!(
                ids,
                vec!["quatro-vagas", "duas-vagas", "uma-vaga"],
                "preferência {:?}",
                preference
            );
        }
    }

    /// Com o mesmo número de vagas, o mais cheio vem primeiro: servidor vivo
    /// vale mais que servidor vazio do mesmo tamanho.
    #[test]
    fn partial_fits_with_the_same_room_prefer_the_busier_server() {
        let servers = vec![server("pequeno", 1, 3), server("grande", 20, 22)];
        let ids: Vec<&str> = rank_servers(&servers, ServerPreference::BestFit, 6)
            .iter()
            .map(|s| s.id.as_str())
            .collect();
        assert_eq!(ids, vec!["grande", "pequeno"]);
    }

    #[test]
    fn full_servers_are_never_picked() {
        let servers = vec![server("cheio", 30, 30), server("outro-cheio", 31, 30)];
        assert!(pick_from_list(&servers, ServerPreference::Emptiest, 1, 0).is_none());
        assert!(pick_from_list(&servers, ServerPreference::Random, 1, 7).is_none());
    }

    #[test]
    fn a_server_without_max_players_is_ignored() {
        let servers = vec![server("sem-limite", 0, 0), server("bom", 5, 30)];
        assert_eq!(
            pick_from_list(&servers, ServerPreference::Emptiest, 1, 0).as_deref(),
            Some("bom")
        );
    }

    /// Aleatório percorre a lista conforme a semente, sem sair dos candidatos.
    #[test]
    fn random_stays_inside_the_candidates() {
        let servers = vec![server("a", 1, 30), server("b", 2, 30), server("cheio", 30, 30)];
        for nanos in 0..6u128 {
            let picked = pick_from_list(&servers, ServerPreference::Random, 1, nanos)
                .expect("algum servidor");
            assert!(picked == "a" || picked == "b", "escolheu {}", picked);
        }
    }

    /// O sorteio de servidor (o "Random server" e o Random Job ID) tem de variar
    /// nos dígitos baixos: é deles que sai o índice numa página de 100.
    #[test]
    fn the_server_draw_varies_in_its_low_digits() {
        let indexes: std::collections::HashSet<usize> =
            (0..200).map(|_| (server_draw_entropy() as usize) % 100).collect();
        assert!(indexes.len() >= 20, "200 sorteios deram só {} índices: {:?}", indexes.len(), indexes);
    }

    /// Reprodução do relato: jogo grande, servidores de 13 lugares, a maioria
    /// com 9–12 jogadores e um punhado com vaga para o lote de 6.
    #[test]
    fn a_big_game_puts_the_servers_that_fit_the_batch_on_top() {
        let mut servers = Vec::new();
        for i in 0..1800 {
            let playing = match i % 10 {
                0..=6 => 10,
                7 => 9,
                8 => 7,
                _ => 5,
            };
            servers.push(server(&format!("s{}", i), playing, 13));
        }

        let ranked = rank_servers(&servers, ServerPreference::BestFit, 6);
        assert!(!ranked.is_empty());
        assert!(
            ranked[0].playing <= 7,
            "o topo tinha que caber as 6 contas, veio {}",
            ranked[0].playing
        );
        // Nenhum servidor sem vaga para o lote pode aparecer antes de um com.
        assert!(
            ranked.iter().all(|s| s.playing + 6 <= s.max_players),
            "entrou servidor que não cabe o lote"
        );
    }

    #[test]
    fn an_empty_list_picks_nothing() {
        assert!(pick_from_list(&[], ServerPreference::Emptiest, 1, 0).is_none());
        assert!(rank_servers(&[], ServerPreference::Random, 4).is_empty());
    }

    /// `rank_servers` devolve a ordem completa — é ela que a busca por região
    /// percorre, então a ordem precisa estar certa e não só o primeiro.
    #[test]
    fn the_ranking_is_ordered_for_the_region_search() {
        let servers = vec![server("a", 10, 30), server("b", 2, 30), server("c", 25, 30)];
        let ids: Vec<&str> = rank_servers(&servers, ServerPreference::Emptiest, 1)
            .iter()
            .map(|s| s.id.as_str())
            .collect();
        assert_eq!(ids, vec!["b", "a", "c"]);

        let ids: Vec<&str> = rank_servers(&servers, ServerPreference::Fullest, 1)
            .iter()
            .map(|s| s.id.as_str())
            .collect();
        assert_eq!(ids, vec!["c", "a", "b"]);
    }

    fn pinged(id: &str, playing: i32, max_players: i32, ping: f64) -> ServerData {
        ServerData { ping: Some(ping), ..server(id, playing, max_players) }
    }

    #[test]
    fn the_ping_preferences_are_parsed_from_the_ui_text() {
        assert_eq!(parse_server_preference("lowestping"), ServerPreference::LowestPing);
        assert_eq!(parse_server_preference("ping"), ServerPreference::LowestPing);
        assert_eq!(parse_server_preference("pingemptiest"), ServerPreference::PingEmptiest);
    }

    #[test]
    fn lowest_ping_puts_the_fastest_server_that_fits_on_top() {
        let servers = vec![
            pinged("lento", 10, 30, 180.0),
            pinged("rapido", 20, 30, 40.0),
            pinged("rapido-cheio", 29, 30, 10.0),
            pinged("medio", 5, 30, 90.0),
        ];
        let ids: Vec<&str> = rank_servers(&servers, ServerPreference::LowestPing, 2)
            .into_iter()
            .map(|s| s.id.as_str())
            .collect();
        // O de 10 ms não cabe as 2 contas: fica de fora (a regra de vaga vale).
        assert_eq!(ids, vec!["rapido", "medio", "lento"]);
    }

    #[test]
    fn a_server_without_ping_goes_after_the_ones_with_ping() {
        let servers = vec![server("sem-ping", 10, 30), pinged("com-ping", 10, 30, 300.0)];
        let ids: Vec<&str> = rank_servers(&servers, ServerPreference::LowestPing, 1)
            .into_iter()
            .map(|s| s.id.as_str())
            .collect();
        assert_eq!(ids, vec!["com-ping", "sem-ping"]);
    }

    #[test]
    fn without_any_ping_the_ping_preferences_rank_like_best_fit() {
        let servers = vec![server("a", 2, 30), server("b", 26, 30), server("c", 15, 30)];
        let best: Vec<&str> =
            rank_servers(&servers, ServerPreference::BestFit, 3).into_iter().map(|s| s.id.as_str()).collect();
        for pref in [ServerPreference::LowestPing, ServerPreference::PingEmptiest] {
            let ids: Vec<&str> = rank_servers(&servers, pref, 3).into_iter().map(|s| s.id.as_str()).collect();
            assert_eq!(ids, best, "{pref:?}");
            assert!(!has_ping_data(&servers, 3));
        }
    }

    #[test]
    fn a_zero_ping_is_no_ping_data() {
        let servers = vec![pinged("zero", 3, 30, 0.0)];
        assert!(!has_ping_data(&servers, 1));
        assert!(has_ping_data(&[pinged("ok", 3, 30, 50.0)], 1));
    }

    #[test]
    fn best_ping_plus_emptiest_balances_both() {
        let servers = vec![
            // Mais vazio, mas o ping é o pior.
            pinged("vazio-lento", 1, 30, 400.0),
            // Ping ótimo, mas cheio.
            pinged("cheio-rapido", 26, 30, 20.0),
            // Segundo em ping e segundo em vazio: o melhor equilíbrio.
            pinged("equilibrado", 4, 30, 35.0),
        ];
        let ranked = rank_servers(&servers, ServerPreference::PingEmptiest, 1);
        assert_eq!(ranked[0].id, "equilibrado");
    }

    #[test]
    fn ping_preferences_never_leave_the_batch_without_room() {
        // Nenhum cabe as 6 contas: vale o ramo de "alguma vaga", como antes.
        let servers = vec![pinged("a", 27, 30, 10.0), pinged("b", 25, 30, 300.0)];
        let ranked = rank_servers(&servers, ServerPreference::LowestPing, 6);
        assert_eq!(ranked[0].id, "b", "quem leva mais contas vem primeiro");
    }
}

/// Servidor do lote durante a fila: orçamento de vagas, troca de servidor
/// quando enche e divisão do lote quando nada cabe inteiro (relato de
/// 04/12/2026: "a partir da 6ª conta o jogo não carrega").
#[cfg(test)]
mod batch_server_tests {
    use super::*;

    fn server(id: &str, playing: i32, max_players: i32) -> ServerData {
        ServerData {
            id: id.to_string(),
            max_players,
            playing,
            player_tokens: Vec::new(),
            fps: 60.0,
            ping: None,
            name: None,
            vip_server_id: None,
            access_code: None,
        }
    }

    fn batch(job: &str, seats_left: i32, seen_playing: i32) -> BatchServer {
        BatchServer { job_id: job.into(), seats_left, seen_playing }
    }

    /// Lista lida até o fim (sem próxima página).
    fn whole(servers: Vec<ServerData>) -> RecheckRead {
        RecheckRead { servers, exhausted: true }
    }

    /// Só parte da lista (há mais páginas que não foram lidas).
    fn partial(servers: Vec<ServerData>) -> RecheckRead {
        RecheckRead { servers, exhausted: false }
    }

    /// Roda um lote de `size` contas como a fila faz: a primeira vai para o
    /// servidor escolhido, as outras passam pela conferência com `fresh_for`
    /// (a lista que o Roblox devolveria antes da conta `i`). Devolve o Job ID
    /// de cada conta ("" = sem Job ID).
    fn run_batch(
        size: usize,
        first: &ServerData,
        preference: ServerPreference,
        fresh_for: impl Fn(usize) -> RecheckRead,
    ) -> Vec<String> {
        let mut current = BatchServer::from_pick(&first.id, first.playing, first.max_players);
        current.take_seat();
        let mut jobs = vec![first.id.clone()];
        let mut used: Vec<String> = Vec::new();
        for i in 1..size {
            let remaining = size - i;
            match next_batch_server(&current, &fresh_for(i), preference, remaining, &used, 0) {
                BatchServerStep::Keep(kept) => {
                    current = kept;
                    current.take_seat();
                    jobs.push(current.job_id.clone());
                }
                BatchServerStep::Repick(next) => {
                    used.push(current.job_id.clone());
                    current = next;
                    current.take_seat();
                    jobs.push(current.job_id.clone());
                }
                BatchServerStep::NoRoom => jobs.push(String::new()),
            }
        }
        jobs
    }

    fn count(jobs: &[String], id: &str) -> usize {
        jobs.iter().filter(|j| j.as_str() == id).count()
    }

    /// O caso do relato: 15 contas, servidores de 20 com 15 a 19 jogadores. O
    /// melhor tem 5 vagas. Antes as 15 iam para ele (10 ficavam carregando);
    /// agora ele leva 4 (as 5 vagas menos a folga) e o resto vai para outros.
    #[test]
    fn a_batch_that_fits_nowhere_is_split_instead_of_overfilling_one_server() {
        let servers: Vec<ServerData> =
            (0..600).map(|i| server(&format!("s{i}"), 15 + (i % 5) as i32, 20)).collect();
        let ranked = rank_servers(&servers, ServerPreference::BestFit, 15);
        let first = ranked[0].clone();
        assert_eq!(first.max_players - first.playing, 5, "a escolha de hoje: o de mais vagas");

        let jobs = run_batch(15, &first, ServerPreference::BestFit, |_| whole(servers.clone()));
        assert_eq!(jobs.len(), 15);
        assert!(jobs.iter().all(|j| !j.is_empty()), "há vaga de sobra no jogo: {jobs:?}");
        for job in jobs.iter().collect::<std::collections::HashSet<_>>() {
            let s = servers.iter().find(|s| &s.id == job).unwrap();
            let free = (s.max_players - s.playing) as usize;
            assert!(
                count(&jobs, job) < free,
                "{job} tinha {free} vagas e recebeu {} contas: sem a folga",
                count(&jobs, job)
            );
        }
    }

    /// A lista do Roblox demora a mostrar as nossas contas entrando: a lista
    /// velha diz que ainda há vaga, mas o orçamento local sabe que não há.
    #[test]
    fn a_stale_list_never_raises_the_seat_budget() {
        let picked = server("a", 10, 15); // 5 vagas, 4 com a folga
        let other = server("b", 5, 15);
        let jobs = run_batch(6, &picked, ServerPreference::BestFit, |_| whole(vec![picked.clone(), other.clone()]));
        assert_eq!(count(&jobs, "a"), 4, "{jobs:?}");
        assert_eq!(count(&jobs, "b"), 2, "{jobs:?}");
    }

    /// Um lote que cabe fica junto mesmo quando a conferência não acha o
    /// servidor nas páginas lidas (ele muda de página conforme as contas
    /// entram): sem prova de que sumiu, vale o orçamento local.
    #[test]
    fn a_batch_that_fits_stays_together_when_the_server_is_off_the_pages_read() {
        let picked = server("alvo", 8, 20); // 12 vagas, 11 com a folga
        let jobs = run_batch(10, &picked, ServerPreference::BestFit, |_| {
            partial(vec![server("cheio-1", 19, 20), server("cheio-2", 18, 20), server("cabe", 9, 20)])
        });
        assert!(jobs.iter().all(|j| j == "alvo"), "{jobs:?}");
        let emptiest = run_batch(5, &server("vazio", 1, 20), ServerPreference::Emptiest, |_| {
            partial(vec![server("v0", 0, 20), server("v1", 0, 20)])
        });
        assert!(emptiest.iter().all(|j| j == "vazio"), "{emptiest:?}");
    }

    /// Um servidor que o lote já encheu não volta: a lista atrasada ainda o
    /// mostra com vaga.
    #[test]
    fn a_server_the_batch_already_filled_is_not_picked_again() {
        let current = batch("b", 0, 10);
        let fresh = whole(vec![server("a", 10, 15), server("b", 10, 15), server("c", 2, 15)]);
        assert!(matches!(
            next_batch_server(&current, &fresh, ServerPreference::BestFit, 3, &["a".to_string()], 0),
            BatchServerStep::Repick(next) if next.job_id == "c"
        ));
    }

    /// Estranhos enchem o servidor durante a fila: a lista mostra menos vagas
    /// e a próxima conta vai para outro servidor.
    #[test]
    fn strangers_filling_the_server_move_the_rest_of_the_batch() {
        let current = batch("a", 3, 10);
        let fresh = partial(vec![server("a", 14, 15), server("b", 2, 15)]);
        match next_batch_server(&current, &fresh, ServerPreference::BestFit, 3, &[], 0) {
            BatchServerStep::Repick(next) => {
                assert_eq!(next.job_id, "b");
                assert_eq!(next.seats_left, 12);
            }
            other => panic!("esperava troca, veio {other:?}"),
        }
    }

    /// A lista vem sem os lotados (`excludeFullGames`): sumiu **com prova**
    /// = cheio. Prova: a lista acabou, ou (Desc) ela já desceu abaixo dos
    /// jogadores que o servidor tinha.
    #[test]
    fn a_server_proven_missing_from_the_list_counts_as_full() {
        let current = batch("a", 5, 12);
        let ended = whole(vec![server("b", 3, 15)]);
        assert!(matches!(
            next_batch_server(&current, &ended, ServerPreference::BestFit, 2, &[], 0),
            BatchServerStep::Repick(next) if next.job_id == "b"
        ));
        // Desc já passou por um servidor com 3 jogadores (o atual tinha 12).
        let passed = partial(vec![server("x", 14, 15), server("b", 3, 15)]);
        assert!(matches!(
            next_batch_server(&current, &passed, ServerPreference::BestFit, 2, &[], 0),
            BatchServerStep::Repick(next) if next.job_id == "b"
        ));
        // Desc ainda não chegou na faixa dele: desconhecido, fica.
        let above = partial(vec![server("x", 14, 15), server("y", 13, 15)]);
        assert!(matches!(
            next_batch_server(&current, &above, ServerPreference::BestFit, 2, &[], 0),
            BatchServerStep::Keep(kept) if kept.job_id == "a" && kept.seats_left == 5
        ));
        // Asc nunca prova sumiço antes de a lista acabar.
        let asc = partial(vec![server("v", 0, 15)]);
        assert!(matches!(
            next_batch_server(&current, &asc, ServerPreference::Emptiest, 2, &[], 0),
            BatchServerStep::Keep(_)
        ));
    }

    #[test]
    fn a_server_with_room_is_kept_with_the_lower_budget() {
        let current = batch("a", 5, 10);
        // A lista mostra 3 vagas (2 com a folga): o orçamento cai para 2.
        let fresh = partial(vec![server("a", 12, 15)]);
        assert_eq!(
            next_batch_server(&current, &fresh, ServerPreference::BestFit, 4, &[], 0),
            BatchServerStep::Keep(batch("a", 2, 12))
        );
    }

    /// Nenhum outro servidor leva uma conta com a folga: a conta entra sem
    /// Job ID (o Roblox escolhe), nunca num servidor que lota na hora.
    #[test]
    fn no_server_with_a_spare_seat_means_no_job_id() {
        let current = batch("a", 0, 14);
        let fresh = whole(vec![server("a", 14, 15), server("b", 14, 15), server("c", 15, 15)]);
        assert_eq!(
            next_batch_server(&current, &fresh, ServerPreference::BestFit, 3, &[], 0),
            BatchServerStep::NoRoom
        );
        assert_eq!(
            next_batch_server(&current, &whole(Vec::new()), ServerPreference::BestFit, 3, &[], 0),
            BatchServerStep::NoRoom
        );
    }

    /// O servidor novo segue a mesma preferência, para as contas que faltam.
    #[test]
    fn the_new_server_follows_the_same_preference() {
        let current = batch("a", 0, 14);
        let fresh = whole(vec![server("a", 14, 15), server("cheio", 10, 15), server("vazio", 1, 15)]);
        let pick = |p| match next_batch_server(&current, &fresh, p, 3, &[], 0) {
            BatchServerStep::Repick(next) => next.job_id,
            other => panic!("{other:?}"),
        };
        assert_eq!(pick(ServerPreference::Emptiest), "vazio");
        assert_eq!(pick(ServerPreference::BestFit), "cheio");
    }

    #[test]
    fn the_first_pick_always_takes_at_least_one_account() {
        assert_eq!(BatchServer::from_pick("a", 14, 15).seats_left, 1);
        assert_eq!(BatchServer::from_pick("a", 10, 15), batch("a", 4, 10));
        // Sem tamanho: quem decide é a lista da próxima conferência.
        let unknown = BatchServer::from_pick("a", 0, 0);
        assert_eq!(unknown.seats_left, i32::MAX);
        let fresh = partial(vec![server("a", 13, 15)]);
        assert!(matches!(
            next_batch_server(&unknown, &fresh, ServerPreference::BestFit, 2, &[], 0),
            BatchServerStep::Keep(kept) if kept.seats_left == 1
        ));
    }

    #[test]
    fn the_recheck_stops_reading_pages_as_soon_as_it_can_decide() {
        let bf = ServerPreference::BestFit;
        let current = batch("a", 3, 10);
        assert!(recheck_list_is_enough(&[server("a", 10, 15)], &current, 3, bf));
        // O atual cheio e outro que cabe: decide.
        assert!(recheck_list_is_enough(&[server("a", 14, 15), server("b", 5, 15)], &current, 3, bf));
        // O atual não apareceu e a lista Desc ainda não chegou na faixa dele:
        // segue lendo, mesmo havendo outro que cabe.
        assert!(!recheck_list_is_enough(&[server("x", 14, 15), server("b", 9, 15)], &current, 3, bf));
        // Já desceu abaixo dele (sumiu = cheio) e há outro que cabe: decide.
        assert!(recheck_list_is_enough(&[server("x", 14, 15), server("b", 5, 15)], &current, 3, bf));
        // Nada que caiba: segue lendo.
        assert!(!recheck_list_is_enough(&[server("a", 14, 15)], &current, 3, bf));
    }
}

/// `pick_server` contra o mock: ordenação vinda da API, filtro de região e o
/// fallback quando a região pedida não aparece.
#[cfg(test)]
mod server_pick_http_tests {
    use super::*;
    use crate::api::endpoints::test_support::{cookie_of, mock_path, mock_server, mount_csrf};
    use wiremock::matchers::{body_partial_json, header, method, path, query_param};
    use wiremock::{Mock, ResponseTemplate};

    const TEMPLATE: &str = "<city>, <countryCode>";

    fn server_json(id: &str, playing: i32, max_players: i32) -> serde_json::Value {
        serde_json::json!({ "id": id, "playing": playing, "maxPlayers": max_players })
    }

    /// A lista de servidores daquele place, casada pelo `sortOrder` pedido.
    async fn mount_servers(place_id: i64, sort_order: &str, data: Vec<serde_json::Value>) {
        Mock::given(method("GET"))
            .and(path(mock_path(
                "games",
                &format!("/v1/games/{}/servers/Public", place_id),
            )))
            .and(query_param("sortOrder", sort_order))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "data": data,
                "nextPageCursor": null
            })))
            .mount(mock_server().await)
            .await;
    }

    async fn mount_region(token: &str, job_id: &str, ip: &str, country_code: &str) {
        Mock::given(method("POST"))
            .and(path(mock_path("gamejoin", "/v1/join-game-instance")))
            .and(header("cookie", cookie_of(token)))
            .and(body_partial_json(serde_json::json!({ "gameId": job_id })))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "joinScript": { "MachineAddress": ip }
            })))
            .mount(mock_server().await)
            .await;

        Mock::given(method("GET"))
            .and(path(format!("/ipwhois/{}", ip)))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "success": true,
                "city": "Cidade",
                "country_code": country_code
            })))
            .mount(mock_server().await)
            .await;
    }

    /// Relato da 3.0.0: "Random server", parar a fila e começar de novo caía no
    /// mesmo servidor. O sorteio era `nanos % servidores`, e o relógio do
    /// Windows anda de 100 em 100 ns: com a página cheia (100 servidores, ou 50,
    /// 25...) o índice dava sempre 0 — o servidor mais vazio, toda vez.
    #[tokio::test]
    async fn random_server_draws_a_new_server_on_every_launch() {
        mount_csrf("pick-random", "csrf-pick-random").await;
        let page: Vec<serde_json::Value> =
            (0..100).map(|i| server_json(&format!("srv-{i}"), 1 + i % 20, 30)).collect();
        mount_servers(7091, "Asc", page).await;

        let mut seen = std::collections::HashSet::new();
        for _ in 0..12 {
            let picked = pick_server("pick-random", 7091, ServerPreference::Random, 3, "", TEMPLATE, 10)
                .await
                .expect("servidor");
            seen.insert(picked.job_id);
        }
        assert!(seen.len() > 1, "12 sorteios deram sempre {:?}", seen);
    }

    #[tokio::test]
    async fn the_emptiest_preference_picks_the_server_with_fewest_players() {
        mount_csrf("pick-empty", "csrf-pick-empty").await;
        mount_servers(
            7001,
            "Asc",
            vec![server_json("cheio", 25, 30), server_json("vazio", 3, 30)],
        )
        .await;

        let picked = pick_server(
            "pick-empty",
            7001,
            ServerPreference::Emptiest,
            2,
            "",
            TEMPLATE,
            10,
        )
        .await
        .expect("servidor");
        assert_eq!(picked.job_id, "vazio");
        assert_eq!(picked.playing, 3);
        assert!(!picked.region_fallback);
        assert!(picked.region.is_none(), "sem filtro, nenhuma região é resolvida");
    }

    #[tokio::test]
    async fn the_fullest_preference_asks_the_api_for_the_descending_order() {
        mount_csrf("pick-full", "csrf-pick-full").await;
        mount_servers(
            7002,
            "Desc",
            vec![server_json("quase-cheio", 27, 30), server_json("vazio", 1, 30)],
        )
        .await;

        let picked = pick_server("pick-full", 7002, ServerPreference::Fullest, 1, "", TEMPLATE, 10)
            .await
            .expect("servidor");
        assert_eq!(picked.job_id, "quase-cheio");
    }

    /// O caso do usuário: garantir um servidor brasileiro. Percorre na ordem da
    /// preferência e para no primeiro BR.
    #[tokio::test]
    async fn the_region_filter_walks_the_list_until_it_matches() {
        mount_csrf("pick-br", "csrf-pick-br").await;
        mount_servers(
            7003,
            "Asc",
            vec![server_json("us", 1, 30), server_json("br", 4, 30)],
        )
        .await;
        mount_region("pick-br", "us", "1.0.0.1", "US").await;
        mount_region("pick-br", "br", "1.0.0.2", "BR").await;

        let picked = pick_server(
            "pick-br",
            7003,
            ServerPreference::Emptiest,
            1,
            "BR",
            TEMPLATE,
            10,
        )
        .await
        .expect("servidor");
        assert_eq!(picked.job_id, "br");
        assert_eq!(picked.region.as_ref().unwrap().region.as_ref().unwrap().country_code, "BR");
        assert!(!picked.region_fallback);
    }

    /// Nenhum servidor na região: devolve o melhor disponível marcado, para a
    /// UI perguntar em vez de entrar escondido no lugar errado.
    #[tokio::test]
    async fn no_server_in_the_region_comes_back_flagged_as_a_fallback() {
        mount_csrf("pick-nobr", "csrf-pick-nobr").await;
        mount_servers(7004, "Asc", vec![server_json("us-1", 2, 30)]).await;
        mount_region("pick-nobr", "us-1", "1.0.0.3", "US").await;

        let picked = pick_server(
            "pick-nobr",
            7004,
            ServerPreference::Emptiest,
            1,
            "BR",
            TEMPLATE,
            5,
        )
        .await
        .expect("servidor");
        assert_eq!(picked.job_id, "us-1");
        assert!(picked.region_fallback);
    }

    /// Num jogo popular a primeira página de `Desc` é toda de servidores quase
    /// lotados. O "melhor encaixe" tem que descer as páginas até a faixa que
    /// cabe o lote, em vez de desistir ou cair nos vazios.
    #[tokio::test]
    async fn best_fit_follows_the_cursor_until_a_server_fits_the_batch() {
        mount_csrf("pick-bestfit", "csrf-pick-bestfit").await;
        let server = mock_server().await;
        let route = mock_path("games", "/v1/games/7006/servers/Public");

        // Página 1: todos sem espaço para 4 contas com folga.
        Mock::given(method("GET"))
            .and(path(route.clone()))
            .and(query_param("sortOrder", "Desc"))
            .and(|req: &wiremock::Request| !req.url.query_pairs().any(|(k, _)| k == "cursor"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "data": [server_json("quase-cheio", 11, 12), server_json("sem-folga", 9, 12)],
                "nextPageCursor": "pagina-2"
            })))
            .mount(server)
            .await;

        // Página 2: o servidor com 7, que é o que o usuário quer.
        Mock::given(method("GET"))
            .and(path(route.clone()))
            .and(query_param("cursor", "pagina-2"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "data": [server_json("ideal", 7, 12), server_json("vazio", 1, 12)],
                "nextPageCursor": serde_json::Value::Null
            })))
            .mount(server)
            .await;

        let picked = pick_server(
            "pick-bestfit",
            7006,
            ServerPreference::BestFit,
            4,
            "",
            TEMPLATE,
            5,
        )
        .await
        .expect("servidor");
        assert_eq!(picked.job_id, "ideal");
        assert_eq!(picked.playing, 7);
    }

    /// Pedir o mínimo à Roblox (21/12/2026): a lista pública funciona sem
    /// login, então a escolha do servidor lê a lista **sem** o cookie da conta.
    /// Só a consulta de região (join) usa o cookie.
    #[tokio::test]
    async fn the_public_server_list_is_read_without_the_account_cookie() {
        mount_csrf("pick-anon", "csrf-pick-anon").await;
        Mock::given(method("GET"))
            .and(path(mock_path("games", "/v1/games/7401/servers/Public")))
            .and(|req: &wiremock::Request| !req.headers.contains_key("cookie"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "data": [server_json("anonimo", 3, 30)],
                "nextPageCursor": null
            })))
            .mount(mock_server().await)
            .await;

        let picked = pick_server("pick-anon", 7401, ServerPreference::Emptiest, 1, "", TEMPLATE, 10)
            .await
            .expect("a lista sem cookie basta");
        assert_eq!(picked.job_id, "anonimo");
    }

    #[test]
    fn the_region_lookups_of_a_pick_never_pass_the_cap() {
        assert_eq!(region_lookup_budget(100), REGION_LOOKUP_MAX);
        assert_eq!(region_lookup_budget(0), 1);
        assert_eq!(region_lookup_budget(3), 3);
    }

    /// Conferência do servidor do lote contra o mock: a lista mostra o atual
    /// cheio e a próxima conta vai para outro.
    #[tokio::test]
    async fn the_batch_recheck_moves_on_when_the_list_shows_the_server_full() {
        mount_servers(7301, "Desc", vec![server_json("atual", 14, 15), server_json("outro", 5, 15)]).await;
        let current = BatchServer { job_id: "atual".into(), seats_left: 3, seen_playing: 10 };
        let step = recheck_batch_server(
            7301,
            None,
            ServerPreference::BestFit,
            &current,
            3,
            &[],
            std::time::Duration::from_secs(5),
        )
        .await
        .expect("leitura");
        assert!(matches!(step, BatchServerStep::Repick(ref next) if next.job_id == "outro"), "{step:?}");
    }

    /// Lista paginada daquele place: `pages[0]` sem cursor, `pages[i]` com o
    /// cursor `p{i}`; a última página volta sem próximo cursor.
    async fn mount_pages(place_id: i64, sort_order: &str, pages: Vec<Vec<serde_json::Value>>) {
        let server = mock_server().await;
        let route = mock_path("games", &format!("/v1/games/{}/servers/Public", place_id));
        let total = pages.len();
        for (i, data) in pages.into_iter().enumerate() {
            let next = if i + 1 < total { serde_json::json!(format!("p{}", i + 1)) } else { serde_json::Value::Null };
            let body = serde_json::json!({ "data": data, "nextPageCursor": next });
            let mock = Mock::given(method("GET")).and(path(route.clone())).and(query_param("sortOrder", sort_order));
            if i == 0 {
                mock.and(|req: &wiremock::Request| !req.url.query_pairs().any(|(k, _)| k == "cursor"))
                    .respond_with(ResponseTemplate::new(200).set_body_json(body))
                    .mount(server)
                    .await;
            } else {
                mock.and(query_param("cursor", format!("p{i}").as_str()))
                    .respond_with(ResponseTemplate::new(200).set_body_json(body))
                    .mount(server)
                    .await;
            }
        }
    }

    async fn recheck(place_id: i64, preference: ServerPreference, current: &BatchServer, remaining: usize) -> BatchServerStep {
        recheck_batch_server(place_id, None, preference, current, remaining, &[], std::time::Duration::from_secs(5))
            .await
            .expect("leitura")
    }

    /// Best fit (Desc) num jogo popular: com uma conta a menos, um servidor
    /// que cabe aparece antes do nosso, na página 2. A leitura não pode parar
    /// ali e concluir que o nosso sumiu: ele está na página 3, com vaga.
    #[tokio::test]
    async fn a_desc_recheck_keeps_reading_until_it_finds_the_batch_server() {
        mount_pages(
            7311,
            "Desc",
            vec![
                vec![server_json("c1", 20, 21), server_json("c2", 19, 20)],
                vec![server_json("c3", 17, 20), server_json("cabe", 14, 20)],
                vec![server_json("atual", 13, 20), server_json("vazio", 2, 20)],
            ],
        )
        .await;
        let current = BatchServer { job_id: "atual".into(), seats_left: 4, seen_playing: 13 };
        let step = recheck(7311, ServerPreference::BestFit, &current, 4).await;
        assert!(matches!(step, BatchServerStep::Keep(ref kept) if kept.job_id == "atual"), "{step:?}");
    }

    /// Emptiest (Asc): conforme as contas entram, o nosso servidor desce para
    /// páginas depois das de servidores vazios. Não achar não prova que
    /// encheu: vale o orçamento local e o lote fica junto.
    #[tokio::test]
    async fn an_asc_recheck_that_does_not_find_the_server_keeps_the_batch_together() {
        mount_pages(
            7312,
            "Asc",
            vec![
                vec![server_json("v1", 0, 20), server_json("v2", 1, 20)],
                vec![server_json("v3", 1, 20), server_json("v4", 2, 20)],
                vec![server_json("atual", 6, 20)],
            ],
        )
        .await;
        let current = BatchServer { job_id: "atual".into(), seats_left: 10, seen_playing: 3 };
        let step = recheck(7312, ServerPreference::Emptiest, &current, 5).await;
        assert!(matches!(step, BatchServerStep::Keep(ref kept) if kept.job_id == "atual"), "{step:?}");
    }

    /// O caso de verdade de "encheu": na lista Desc o nosso servidor não
    /// aparece e ela já desceu para servidores com menos jogadores do que ele
    /// tinha. Lotado (a lista vem sem os lotados): troca.
    #[tokio::test]
    async fn a_desc_recheck_that_passed_the_server_moves_the_batch() {
        mount_pages(
            7313,
            "Desc",
            vec![
                vec![server_json("c1", 19, 20), server_json("c2", 18, 20)],
                vec![server_json("outro", 9, 20), server_json("vazio", 2, 20)],
                vec![server_json("v", 1, 20)],
            ],
        )
        .await;
        let current = BatchServer { job_id: "atual".into(), seats_left: 4, seen_playing: 15 };
        let step = recheck(7313, ServerPreference::BestFit, &current, 3).await;
        assert!(matches!(step, BatchServerStep::Repick(ref next) if next.job_id == "outro"), "{step:?}");
    }

    /// Erro da lista vira `Err` (quem chama entra sem Job ID), nunca pânico
    /// nem espera.
    #[tokio::test]
    async fn a_failed_batch_recheck_is_an_error_for_the_caller_to_skip() {
        Mock::given(method("GET"))
            .and(path(mock_path("games", "/v1/games/7302/servers/Public")))
            .respond_with(ResponseTemplate::new(500))
            .mount(mock_server().await)
            .await;
        let current = BatchServer { job_id: "atual".into(), seats_left: 3, seen_playing: 10 };
        let result =
            recheck_batch_server(7302, None, ServerPreference::BestFit, &current, 3, &[], std::time::Duration::from_secs(5))
                .await;
        assert!(result.is_err(), "{result:?}");
    }

    /// A conferência tem teto: resposta lenta não segura o launch.
    #[tokio::test]
    async fn a_slow_batch_recheck_gives_up_at_the_timeout() {
        Mock::given(method("GET"))
            .and(path(mock_path("games", "/v1/games/7303/servers/Public")))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(serde_json::json!({ "data": [server_json("atual", 1, 15)], "nextPageCursor": null }))
                    .set_delay(std::time::Duration::from_secs(5)),
            )
            .mount(mock_server().await)
            .await;
        let current = BatchServer { job_id: "atual".into(), seats_left: 3, seen_playing: 10 };
        let started = std::time::Instant::now();
        let result = recheck_batch_server(
            7303,
            None,
            ServerPreference::BestFit,
            &current,
            3,
            &[],
            std::time::Duration::from_millis(300),
        )
        .await;
        assert!(result.is_err(), "{result:?}");
        assert!(started.elapsed() < std::time::Duration::from_secs(3), "esperou {:?}", started.elapsed());
    }

    #[tokio::test]
    async fn a_place_without_room_is_an_error_instead_of_a_silent_launch() {
        mount_csrf("pick-vazio", "csrf-pick-vazio").await;
        mount_servers(7005, "Asc", vec![server_json("cheio", 30, 30)]).await;

        let err = pick_server("pick-vazio", 7005, ServerPreference::Emptiest, 1, "", TEMPLATE, 5)
            .await
            .unwrap_err();
        assert_eq!(err, "No public server with room was found");
    }

    fn pinged_json(id: &str, playing: i32, max_players: i32, ping: f64) -> serde_json::Value {
        serde_json::json!({ "id": id, "playing": playing, "maxPlayers": max_players, "ping": ping })
    }

    #[tokio::test]
    async fn lowest_ping_picks_the_fastest_server() {
        mount_csrf("pick-ping", "csrf-pick-ping").await;
        mount_servers(
            7201,
            "Desc",
            vec![pinged_json("lento", 20, 30, 200.0), pinged_json("rapido", 18, 30, 30.0)],
        )
        .await;
        let picked = pick_server("pick-ping", 7201, ServerPreference::LowestPing, 2, "", TEMPLATE, 10)
            .await
            .expect("servidor");
        assert_eq!(picked.job_id, "rapido");
    }

    /// Sem ping na resposta, cai no Best fit — com a coleta do Best fit
    /// (`Desc`), e nunca falha o launch.
    #[tokio::test]
    async fn without_ping_data_the_emptiest_ping_preference_falls_back_to_best_fit() {
        mount_csrf("pick-noping", "csrf-pick-noping").await;
        mount_servers(7202, "Asc", vec![server_json("vazio", 1, 30), server_json("vazio2", 2, 30)]).await;
        mount_servers(7202, "Desc", vec![server_json("encaixe", 26, 30), server_json("vazio", 1, 30)]).await;
        let picked = pick_server("pick-noping", 7202, ServerPreference::PingEmptiest, 2, "", TEMPLATE, 10)
            .await
            .expect("servidor");
        assert_eq!(picked.job_id, "encaixe", "o Best fit escolhe o mais cheio que cabe com folga");
    }
}
