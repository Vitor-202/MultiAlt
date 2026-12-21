// Região de um servidor do Roblox.
//
// A lista de servidores (`games/v1/games/{place}/servers/Public`) **não** traz
// região — nunca trouxe. O único caminho que funciona (o mesmo usado pelas
// extensões de navegador) é indireto:
//
// 1. `POST gamejoin/v1/join-game-instance` para aquele Job ID devolve o
//    endereço do servidor: o público do proxy UDMUX
//    (`joinScript.UdmuxEndpoints[].Address`) quando há um, senão o
//    `joinScript.MachineAddress` — que atrás do UDMUX é um IP interno `10.x`;
// 2. esse IP é geolocalizado por um serviço externo (só se for público).
//
// Isso custa **uma** chamada de join por servidor, e o `join-game-instance` tem
// rate limit. Por isso nada aqui resolve região sozinho: quem chama decide
// quantos servidores quer resolver, com pausa entre eles, e todo IP já visto
// sai do cache (memória + disco) sem nova consulta.

/// Região de um servidor, já resolvida a partir do IP da máquina.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IpRegion {
    pub ip: String,
    pub city: String,
    /// Estado/província, quando o serviço informa.
    pub region: String,
    pub country: String,
    pub country_code: String,
}

impl IpRegion {
    /// Só com o IP: é o que sobra quando a geolocalização falha. Mostrar o IP
    /// cru é melhor que mostrar "erro" — ainda dá para comparar servidores.
    fn unknown(ip: &str) -> Self {
        Self {
            ip: ip.to_string(),
            city: String::new(),
            region: String::new(),
            country: String::new(),
            country_code: String::new(),
        }
    }
}

/// Um servidor com a região resolvida (ou o motivo de não ter sido).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerRegion {
    pub job_id: String,
    pub region: Option<IpRegion>,
    /// Texto já formatado pelo template de `General.ServerRegionFormat`.
    pub label: String,
    pub error: Option<String>,
    /// O Roblox recusou o join **por falta de permissão** (`status` 12, o erro
    /// 524 do cliente) para a conta que fez a consulta. Vem da mesma chamada da
    /// região: marcar não custa nada a mais.
    #[serde(default)]
    pub denied: bool,
}

/// `status` do `join-game-instance` para "Unauthorized": o cliente mostra "You
/// do not have permission to join this experience" (erro 524). É pelo código,
/// não pelo texto, porque a mensagem vem no idioma da conta.
const JOIN_STATUS_UNAUTHORIZED: i64 = 12;

/// O join de um servidor foi recusado: a mensagem do Roblox e o `status`,
/// quando a resposta trouxe um.
#[derive(Debug, Clone, PartialEq)]
pub struct JoinRefusal {
    pub message: String,
    pub status: Option<i64>,
}

impl JoinRefusal {
    /// Recusa por falta de permissão (o erro 524), e não por servidor cheio,
    /// sumido ou falha de rede.
    pub fn denied(&self) -> bool {
        self.status == Some(JOIN_STATUS_UNAUTHORIZED)
    }
}

/// Progresso de `resolve_server_regions`, para a UI não ficar parada.
#[derive(Clone, Copy, Debug, Serialize)]
pub struct ServerRegionProgress {
    pub done: usize,
    pub total: usize,
}

/// Pausa mínima entre chamadas de `join-game-instance`. O endpoint é o mesmo
/// que o cliente usa para entrar no jogo; disparar em rajada toma 429 e, pior,
/// marca a conta. Desde 21/12/2026 a pausa é sorteada entre este mínimo e
/// [`REGION_LOOKUP_DELAY_MAX_MS`] (era 900 ms fixos): pedir o mínimo à Roblox.
pub const REGION_LOOKUP_DELAY_MS: u64 = 1_500;
/// Topo da pausa sorteada entre consultas de região.
pub const REGION_LOOKUP_DELAY_MAX_MS: u64 = 2_000;

/// Teto de servidores por pedido. Resolver 100 servidores levaria minutos e
/// não é o que o usuário quer — ele quer achar UM servidor na região dele.
/// 12 desde 21/12/2026 (era 40): cada consulta é um join com o cookie.
pub const REGION_LOOKUP_MAX: usize = 12;

/// A pausa antes da próxima consulta de região: `base_ms` mais um sorteio de
/// até a largura da faixa padrão (1,5–2 s com o padrão). `0` = sem pausa (os
/// testes do lote).
pub fn region_lookup_pause(base_ms: u64) -> std::time::Duration {
    if base_ms == 0 {
        return std::time::Duration::ZERO;
    }
    let spread = REGION_LOOKUP_DELAY_MAX_MS - REGION_LOOKUP_DELAY_MS;
    let span = crate::data::random_timing::Span::new(base_ms, Some(base_ms + spread));
    std::time::Duration::from_millis(span.pick())
}

/// Aplica o template de `General.ServerRegionFormat`.
///
/// Placeholders: `<city>`, `<region>`, `<country>`, `<countryCode>`, `<ip>`.
/// Um template que não resolve nada (ou uma região sem dados) cai no IP, para
/// a coluna nunca ficar vazia.
pub fn format_region(region: &IpRegion, template: &str) -> String {
    let filled = template
        .replace("<city>", &region.city)
        .replace("<region>", &region.region)
        .replace("<countryCode>", &region.country_code)
        .replace("<country>", &region.country)
        .replace("<ip>", &region.ip);

    // Sobrou só pontuação do template (ex.: ", " quando cidade e país vieram
    // vazios)? Então não há nada de útil para mostrar.
    let has_content = filled.chars().any(|c| c.is_alphanumeric());
    if has_content {
        filled.trim().trim_matches(',').trim().to_string()
    } else {
        region.ip.clone()
    }
}

// ---------------------------------------------------------------------------
// Cache de IP → região
// ---------------------------------------------------------------------------
//
// Os datacenters do Roblox são poucos e os IPs se repetem entre servidores e
// entre sessões. O cache em disco é um arquivo à parte, **fora** de
// `DATA_FILES`: é cache descartável, não entra em backup nem em migração.

#[cfg_attr(test, allow(dead_code))]
fn region_cache_path() -> std::path::PathBuf {
    crate::data::settings::get_runtime_data_dir().join("ServerRegionCache.json")
}

static REGION_CACHE: std::sync::OnceLock<
    std::sync::Mutex<std::collections::HashMap<String, IpRegion>>,
> = std::sync::OnceLock::new();

fn region_cache() -> &'static std::sync::Mutex<std::collections::HashMap<String, IpRegion>> {
    REGION_CACHE.get_or_init(|| std::sync::Mutex::new(load_region_cache()))
}

/// O cache em disco fica desligado nos testes: `get_runtime_data_dir` aponta
/// para a pasta real do usuário, e uma suíte de testes não escreve lá.
#[cfg(not(test))]
fn load_region_cache() -> std::collections::HashMap<String, IpRegion> {
    std::fs::read_to_string(region_cache_path())
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

#[cfg(test)]
fn load_region_cache() -> std::collections::HashMap<String, IpRegion> {
    std::collections::HashMap::new()
}

#[cfg(not(test))]
fn persist_region_cache(map: &std::collections::HashMap<String, IpRegion>) {
    if let Ok(text) = serde_json::to_string(map) {
        let _ = std::fs::write(region_cache_path(), text);
    }
}

#[cfg(test)]
fn persist_region_cache(_map: &std::collections::HashMap<String, IpRegion>) {}

fn cached_region(ip: &str) -> Option<IpRegion> {
    region_cache().lock().ok()?.get(ip).cloned()
}

/// Guarda o IP resolvido. A escrita em disco é best-effort: perder o cache só
/// custa uma consulta a mais depois.
fn cache_region(region: &IpRegion) {
    let Ok(mut map) = region_cache().lock() else {
        return;
    };
    map.insert(region.ip.clone(), region.clone());
    persist_region_cache(&map);
}

// ---------------------------------------------------------------------------
// Geolocalização
// ---------------------------------------------------------------------------

/// `ipwho.is` — gratuito, HTTPS, sem chave.
fn parse_ipwhois(ip: &str, body: &serde_json::Value) -> Option<IpRegion> {
    if body["success"].as_bool() == Some(false) {
        return None;
    }
    let country_code = body["country_code"].as_str().unwrap_or_default();
    let city = body["city"].as_str().unwrap_or_default();
    if country_code.is_empty() && city.is_empty() {
        return None;
    }
    Some(IpRegion {
        ip: ip.to_string(),
        city: city.to_string(),
        region: body["region"].as_str().unwrap_or_default().to_string(),
        country: body["country"].as_str().unwrap_or_default().to_string(),
        country_code: country_code.to_string(),
    })
}

async fn fetch_json(url: &str) -> Option<serde_json::Value> {
    let client = reqwest::ClientBuilder::new()
        .timeout(std::time::Duration::from_secs(10))
        .build()
        .ok()?;
    let response = client.get(url).send_noting().await.ok()?;
    if !response.status().is_success() {
        return None;
    }
    response.json().await.ok()
}

/// Geolocaliza um IP, com cache. Nunca falha por causa do serviço externo: sem
/// resposta, devolve a região "só IP".
pub async fn lookup_ip_region(ip: &str) -> IpRegion {
    let ip = ip.trim();
    if ip.is_empty() {
        return IpRegion::unknown("");
    }
    // IP privado/reservado não sai do aparelho (ver `is_public_ip`).
    if !is_public_ip(ip) {
        return IpRegion::unknown(ip);
    }
    if let Some(hit) = cached_region(ip) {
        return hit;
    }

    // Só o `ipwho.is` (HTTPS). O `ip-api.com` de reserva saiu em 02/12/2026 (correções jurídicas, item 5.6): o
    // grátis dele é só HTTP e não permite uso comercial. Sem resposta, a região sai como o IP cru.
    let resolved = fetch_json(&format!("{}/{}", endpoints::external_host("ipwhois"), ip))
        .await
        .and_then(|body| parse_ipwhois(ip, &body));

    match resolved {
        Some(region) => {
            cache_region(&region);
            region
        }
        // Não cacheia a falha: o serviço pode voltar.
        None => IpRegion::unknown(ip),
    }
}

/// O IP serve para geolocalizar? Faixa privada, CGNAT, loopback, link-local,
/// documentação e afins não dizem onde o servidor está — e mandar `10.x` para
/// um serviço externo só devolve "faixa reservada" ou a cidade de outra rede.
pub fn is_public_ip(ip: &str) -> bool {
    match ip.trim().parse::<std::net::IpAddr>() {
        Ok(std::net::IpAddr::V4(v4)) => {
            let [a, b, c, _] = v4.octets();
            !(v4.is_private()
                || v4.is_loopback()
                || v4.is_link_local()
                || v4.is_unspecified()
                || v4.is_broadcast()
                || v4.is_documentation()
                || v4.is_multicast()
                || a == 0
                || a >= 240
                // 100.64.0.0/10: CGNAT.
                || (a == 100 && (64..128).contains(&b))
                // 192.0.0.0/24: atribuições do IETF.
                || (a == 192 && b == 0 && c == 0)
                // 198.18.0.0/15: benchmark.
                || (a == 198 && (b == 18 || b == 19)))
        }
        Ok(std::net::IpAddr::V6(v6)) => {
            let first = v6.segments()[0];
            !(v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                // fc00::/7: endereço local único.
                || (first & 0xfe00) == 0xfc00
                // fe80::/10: link-local.
                || (first & 0xffc0) == 0xfe80
                // 2001:db8::/32: documentação.
                || (first == 0x2001 && v6.segments()[1] == 0x0db8))
        }
        Err(_) => false,
    }
}

/// Endereço do servidor no join script. Atrás do proxy UDMUX do Roblox (o caso
/// comum: todos os joins nos logs reais do dono em 14/10/2026) o
/// `MachineAddress` é o IP **interno** da máquina (`10.x`) e o público vem em
/// `UdmuxEndpoints[].Address` — o cliente registra os dois na linha
/// `UDMUX Address = … | RCC Server Address = …`. Prefere o primeiro endereço
/// público; sem nenhum, devolve o `MachineAddress` cru (a entrada foi aceita,
/// só a região é que fica desconhecida — `lookup_ip_region` não o consulta).
fn join_script_address(join_script: &serde_json::Value) -> Option<String> {
    let machine = join_script["MachineAddress"]
        .as_str()
        .map(str::trim)
        .filter(|a| !a.is_empty());
    let udmux = join_script["UdmuxEndpoints"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|endpoint| endpoint["Address"].as_str())
        .map(str::trim);

    udmux
        .chain(machine)
        .find(|address| is_public_ip(address))
        .or(machine)
        .map(str::to_string)
}

/// Endereço de um Job ID, lido do join script (ver `join_script_address`).
pub async fn server_machine_address(
    security_token: &str,
    place_id: i64,
    job_id: &str,
) -> Result<String, JoinRefusal> {
    let response = join_game_instance(security_token, place_id, job_id, false)
        .await
        .map_err(|message| JoinRefusal { message, status: None })?;

    if let Some(address) = join_script_address(&response["joinScript"]) {
        return Ok(address);
    }

    // O join responde 200 com um payload de erro quando o servidor encheu ou
    // sumiu; a mensagem dele é mais útil que "sem endereço".
    let status = response["status"].as_i64();
    let message = response["message"]
        .as_str()
        .filter(|m| !m.trim().is_empty())
        .map(|m| m.to_string())
        .unwrap_or_else(|| match status {
            Some(status) => format!("Join status {}", status),
            None => "Server address not returned".to_string(),
        });
    Err(JoinRefusal { message, status })
}

/// A conta pode entrar naquele servidor? É o mesmo pedido de entrada da
/// região, sem a geolocalização. `Err` com `denied()` = sem permissão.
pub async fn join_access(
    security_token: &str,
    place_id: i64,
    job_id: &str,
) -> Result<(), JoinRefusal> {
    server_machine_address(security_token, place_id, job_id)
        .await
        .map(|_| ())
}

/// Região de um servidor: join → IP → geolocalização.
pub async fn resolve_server_region(
    security_token: &str,
    place_id: i64,
    job_id: &str,
    template: &str,
) -> ServerRegion {
    match server_machine_address(security_token, place_id, job_id).await {
        Ok(ip) => {
            let region = lookup_ip_region(&ip).await;
            ServerRegion {
                job_id: job_id.to_string(),
                label: format_region(&region, template),
                region: Some(region),
                error: None,
                denied: false,
            }
        }
        Err(refusal) => ServerRegion {
            job_id: job_id.to_string(),
            region: None,
            label: String::new(),
            denied: refusal.denied(),
            error: Some(refusal.message),
        },
    }
}

/// Resolve vários servidores **em sequência**, com pausa entre eles, chamando
/// `on_progress(feitas, total)` a cada um. Servidores já em cache de IP ainda
/// custam o join (o IP vem do join), então o teto continua valendo.
pub async fn resolve_server_regions<F>(
    security_token: &str,
    place_id: i64,
    job_ids: &[String],
    template: &str,
    delay_ms: u64,
    mut on_progress: F,
) -> Vec<ServerRegion>
where
    F: FnMut(usize, usize),
{
    let wanted: Vec<&String> = job_ids
        .iter()
        .filter(|j| !j.trim().is_empty())
        .take(REGION_LOOKUP_MAX)
        .collect();
    let total = wanted.len();
    let mut out = Vec::with_capacity(total);

    on_progress(0, total);
    for (index, job_id) in wanted.iter().enumerate() {
        out.push(resolve_server_region(security_token, place_id, job_id, template).await);
        on_progress(index + 1, total);
        let delay = region_lookup_pause(delay_ms);
        if index + 1 < total && !delay.is_zero() {
            tokio::time::sleep(delay).await;
        }
    }
    out
}

/// O servidor está na região pedida? Compara pelo código de país (`BR`), que é
/// o que o usuário escolhe na UI.
pub fn region_matches(region: &ServerRegion, country_code: &str) -> bool {
    let wanted = country_code.trim();
    if wanted.is_empty() {
        return true;
    }
    region
        .region
        .as_ref()
        .map(|r| r.country_code.eq_ignore_ascii_case(wanted))
        .unwrap_or(false)
}

#[cfg(test)]
mod server_region_format_tests {
    use super::*;

    fn sample() -> IpRegion {
        IpRegion {
            ip: "128.116.0.1".to_string(),
            city: "São Paulo".to_string(),
            region: "Sao Paulo".to_string(),
            country: "Brazil".to_string(),
            country_code: "BR".to_string(),
        }
    }

    #[test]
    fn the_default_template_is_city_and_country_code() {
        assert_eq!(format_region(&sample(), "<city>, <countryCode>"), "São Paulo, BR");
    }

    #[test]
    fn every_placeholder_is_supported() {
        assert_eq!(format_region(&sample(), "<country>"), "Brazil");
        assert_eq!(format_region(&sample(), "<region>"), "Sao Paulo");
        assert_eq!(format_region(&sample(), "<ip>"), "128.116.0.1");
        assert_eq!(
            format_region(&sample(), "<city>/<region>/<country> (<ip>)"),
            "São Paulo/Sao Paulo/Brazil (128.116.0.1)"
        );
    }

    /// Sem dados de geolocalização o template vira pontuação solta; mostrar o
    /// IP é sempre melhor que mostrar uma célula vazia.
    #[test]
    fn a_region_without_data_falls_back_to_the_ip() {
        let unknown = IpRegion::unknown("10.0.0.7");
        assert_eq!(format_region(&unknown, "<city>, <countryCode>"), "10.0.0.7");
        assert_eq!(format_region(&unknown, ""), "10.0.0.7");
    }

    #[test]
    fn trailing_separators_are_trimmed() {
        let region = IpRegion {
            city: String::new(),
            ..sample()
        };
        assert_eq!(format_region(&region, "<city>, <countryCode>"), "BR");
    }

    #[test]
    fn the_region_filter_compares_the_country_code_case_insensitively() {
        let matching = ServerRegion {
            job_id: "job-1".to_string(),
            label: "São Paulo, BR".to_string(),
            region: Some(sample()),
            error: None,
            denied: false,
        };
        assert!(region_matches(&matching, "br"));
        assert!(region_matches(&matching, "BR"));
        assert!(!region_matches(&matching, "US"));
        // Filtro vazio aceita tudo.
        assert!(region_matches(&matching, "  "));

        let failed = ServerRegion {
            job_id: "job-2".to_string(),
            region: None,
            label: String::new(),
            error: Some("Join status 3".to_string()),
            denied: false,
        };
        assert!(!region_matches(&failed, "BR"));
        assert!(region_matches(&failed, ""));
    }
}

#[cfg(test)]
mod server_region_payload_tests {
    use super::*;

    #[test]
    fn ipwhois_payloads_are_read() {
        let body = serde_json::json!({
            "success": true,
            "city": "São Paulo",
            "region": "Sao Paulo",
            "country": "Brazil",
            "country_code": "BR"
        });
        let region = parse_ipwhois("1.2.3.4", &body).expect("region");
        assert_eq!(region.country_code, "BR");
        assert_eq!(region.city, "São Paulo");
        assert_eq!(region.ip, "1.2.3.4");
    }

    #[test]
    fn an_unsuccessful_ipwhois_payload_is_rejected() {
        let body = serde_json::json!({ "success": false, "message": "reserved range" });
        assert!(parse_ipwhois("10.0.0.1", &body).is_none());
        // Sucesso implícito mas sem nenhum dado também não serve.
        assert!(parse_ipwhois("10.0.0.1", &serde_json::json!({})).is_none());
    }

    #[test]
    fn only_public_ips_are_geolocatable() {
        for ip in ["128.116.86.33", "200.10.0.1", " 8.8.8.8 ", "2606:4700::1111"] {
            assert!(is_public_ip(ip), "{} é público", ip);
        }
        for ip in [
            "10.9.3.162",
            "172.16.0.1",
            "172.31.255.255",
            "192.168.0.10",
            "100.64.0.1",
            "100.127.255.254",
            "127.0.0.1",
            "169.254.1.1",
            "0.0.0.0",
            "255.255.255.255",
            "192.0.2.1",
            "198.18.0.1",
            "224.0.0.1",
            "240.0.0.1",
            "::1",
            "fd00::1",
            "fe80::1",
            "2001:db8::1",
            "",
            "roblox.com",
        ] {
            assert!(!is_public_ip(ip), "{} não é público", ip);
        }
    }

    #[test]
    fn the_join_script_prefers_the_public_udmux_endpoint() {
        let script = serde_json::json!({
            "MachineAddress": "10.33.5.69",
            "UdmuxEndpoints": [
                { "Address": "10.1.1.1", "Port": 1 },
                { "Address": "128.116.86.33", "Port": 52446 }
            ]
        });
        assert_eq!(join_script_address(&script).as_deref(), Some("128.116.86.33"));
    }

    #[test]
    fn without_udmux_a_public_machine_address_is_used() {
        let script = serde_json::json!({ "MachineAddress": " 200.10.0.1 ", "UdmuxEndpoints": [] });
        assert_eq!(join_script_address(&script).as_deref(), Some("200.10.0.1"));
    }

    /// Nenhum endereço público: devolve o interno (a entrada foi aceita), e
    /// quem geolocaliza o recusa.
    #[test]
    fn without_a_public_address_the_machine_address_is_returned_as_is() {
        let script = serde_json::json!({ "MachineAddress": "10.9.3.162" });
        assert_eq!(join_script_address(&script).as_deref(), Some("10.9.3.162"));
        assert_eq!(join_script_address(&serde_json::json!({})), None);
        assert_eq!(join_script_address(&serde_json::Value::Null), None);
    }
}

/// A resolução de região ponta a ponta contra o mock: join → IP →
/// geolocalização, com cache, reserva e degradação para "só o IP".
#[cfg(test)]
mod server_region_http_tests {
    use super::*;
    use crate::api::endpoints::test_support::{cookie_of, mock_path, mock_server, mount_csrf};
    use wiremock::matchers::{body_partial_json, header, method, path};
    use wiremock::{Mock, ResponseTemplate};

    const TEMPLATE: &str = "<city>, <countryCode>";

    /// O `join-game-instance` daquela conta devolvendo o IP da máquina.
    async fn mount_join(token: &str, job_id: &str, machine_address: &str) {
        mount_csrf(token, &format!("csrf-{}", token)).await;
        Mock::given(method("POST"))
            .and(path(mock_path("gamejoin", "/v1/join-game-instance")))
            .and(header("cookie", cookie_of(token)))
            .and(body_partial_json(serde_json::json!({ "gameId": job_id })))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "joinScript": { "MachineAddress": machine_address }
            })))
            .mount(mock_server().await)
            .await;
    }

    async fn mount_ipwhois(ip: &str, body: serde_json::Value) {
        Mock::given(method("GET"))
            .and(path(format!("/ipwhois/{}", ip)))
            .respond_with(ResponseTemplate::new(200).set_body_json(body))
            .mount(mock_server().await)
            .await;
    }

    #[tokio::test]
    async fn a_server_is_resolved_to_a_city_and_country() {
        mount_join("region-ok", "job-br", "200.10.0.1").await;
        mount_ipwhois(
            "200.10.0.1",
            serde_json::json!({
                "success": true,
                "city": "São Paulo",
                "region": "Sao Paulo",
                "country": "Brazil",
                "country_code": "BR"
            }),
        )
        .await;

        let resolved = resolve_server_region("region-ok", 606849621, "job-br", TEMPLATE).await;
        assert_eq!(resolved.job_id, "job-br");
        assert_eq!(resolved.label, "São Paulo, BR");
        assert_eq!(resolved.region.as_ref().unwrap().country_code, "BR");
        assert!(resolved.error.is_none());
        assert!(region_matches(&resolved, "BR"));
    }

    /// Cada IP é consultado uma vez só — é o que torna o filtro de região
    /// viável depois da primeira varredura.
    #[tokio::test]
    async fn an_ip_is_geolocated_only_once() {
        mount_ipwhois(
            "200.10.0.2",
            serde_json::json!({ "success": true, "city": "Rio", "country_code": "BR" }),
        )
        .await;

        let first = lookup_ip_region("200.10.0.2").await;
        let second = lookup_ip_region("200.10.0.2").await;
        assert_eq!(first, second);

        let calls = mock_server()
            .await
            .received_requests()
            .await
            .unwrap_or_default()
            .iter()
            .filter(|r| r.url.path() == "/ipwhois/200.10.0.2")
            .count();
        assert_eq!(calls, 1, "o segundo pedido tinha que sair do cache");
    }

    /// Com o `ipwho.is` fora, a região sai como o IP cru e nenhum outro serviço é
    /// consultado. O `ip-api.com` de reserva saiu (correções jurídicas de
    /// 02/12/2026, item 5.6): o plano grátis dele é só HTTP e não permite uso
    /// comercial, e a Política de Privacidade só cita o `ipwho.is`.
    #[tokio::test]
    async fn no_other_service_is_asked_when_ipwhois_fails() {
        Mock::given(method("GET"))
            .and(path("/ipwhois/200.10.0.3"))
            .respond_with(ResponseTemplate::new(403).set_body_string("challenge"))
            .mount(mock_server().await)
            .await;
        Mock::given(method("GET"))
            .and(path("/ipapi/json/200.10.0.3"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "status": "success",
                "city": "Ashburn",
                "regionName": "Virginia",
                "country": "United States",
                "countryCode": "US"
            })))
            .mount(mock_server().await)
            .await;

        let region = lookup_ip_region("200.10.0.3").await;
        assert_eq!(region.country_code, "");
        assert_eq!(format_region(&region, TEMPLATE), "200.10.0.3");
        let elsewhere = mock_server()
            .await
            .received_requests()
            .await
            .unwrap_or_default()
            .iter()
            .filter(|r| r.url.path().contains("200.10.0.3") && !r.url.path().starts_with("/ipwhois/"))
            .count();
        assert_eq!(elsewhere, 0, "só o ipwho.is pode ser consultado");
    }

    /// O serviço fora: mostra o IP, não um erro.
    #[tokio::test]
    async fn without_geolocation_the_ip_itself_is_the_region() {
        Mock::given(method("GET"))
            .and(path("/ipwhois/200.10.0.4"))
            .respond_with(ResponseTemplate::new(500))
            .mount(mock_server().await)
            .await;

        let region = lookup_ip_region("200.10.0.4").await;
        assert_eq!(region.country_code, "");
        assert_eq!(format_region(&region, TEMPLATE), "200.10.0.4");
    }

    /// Pedidos que chegaram ao serviço de geolocalização para aquele IP.
    async fn geolocation_requests_for(ip: &str) -> usize {
        mock_server()
            .await
            .received_requests()
            .await
            .unwrap_or_default()
            .iter()
            .filter(|r| {
                r.url.path() == format!("/ipwhois/{}", ip)
            })
            .count()
    }

    /// Servidor atrás do proxy UDMUX do Roblox (todos, nos logs reais do dono
    /// em 14/10/2026): o `MachineAddress` é o IP interno da máquina (10.x) e o
    /// IP público, o que diz onde o servidor está, vem em `UdmuxEndpoints`. O
    /// cliente registra os dois: `UDMUX Address = 128.116.86.33 | RCC Server
    /// Address = 10.33.5.69`.
    #[tokio::test]
    async fn a_udmux_server_is_located_by_its_public_endpoint() {
        let token = "region-udmux";
        mount_csrf(token, &format!("csrf-{}", token)).await;
        Mock::given(method("POST"))
            .and(path(mock_path("gamejoin", "/v1/join-game-instance")))
            .and(header("cookie", cookie_of(token)))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "status": 2,
                "joinScript": {
                    "MachineAddress": "10.33.5.69",
                    "ServerPort": 52446,
                    "UdmuxEndpoints": [{ "Address": "128.116.86.33", "Port": 52446 }]
                }
            })))
            .mount(mock_server().await)
            .await;
        mount_ipwhois(
            "128.116.86.33",
            serde_json::json!({ "success": true, "city": "Miami", "country_code": "US" }),
        )
        .await;

        let resolved = resolve_server_region(token, 1, "job-udmux", TEMPLATE).await;
        assert_eq!(resolved.label, "Miami, US");
        assert_eq!(resolved.region.as_ref().unwrap().ip, "128.116.86.33");
        assert_eq!(
            geolocation_requests_for("10.33.5.69").await,
            0,
            "o IP interno não pode ir para a geolocalização"
        );
    }

    /// Sem endereço público nenhum no join, a região fica desconhecida — e o
    /// IP privado não sai do aparelho: perguntar onde fica `10.x` só devolve
    /// "faixa reservada" (ou, pior, a cidade de outra rede com o mesmo IP).
    /// A entrada continua permitida: o join aceitou.
    #[tokio::test]
    async fn a_private_address_is_never_geolocated() {
        mount_join("region-private", "job-private", "10.9.3.162").await;

        let resolved = resolve_server_region("region-private", 1, "job-private", TEMPLATE).await;
        assert!(resolved.error.is_none());
        assert!(!resolved.denied);
        assert_eq!(resolved.region.as_ref().unwrap().country_code, "");
        assert!(!region_matches(&resolved, "BR"));
        assert_eq!(geolocation_requests_for("10.9.3.162").await, 0);

        assert!(join_access("region-private", 1, "job-private").await.is_ok());

        let direct = lookup_ip_region("192.168.0.10").await;
        assert_eq!(direct.country_code, "");
        assert_eq!(geolocation_requests_for("192.168.0.10").await, 0);
    }

    /// O `join-game-instance` recusando com um `status` e a mensagem do Roblox.
    async fn mount_join_refusal(token: &str, status: i64, message: &str) {
        mount_csrf(token, &format!("csrf-{}", token)).await;
        Mock::given(method("POST"))
            .and(path(mock_path("gamejoin", "/v1/join-game-instance")))
            .and(header("cookie", cookie_of(token)))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "status": status,
                "message": message
            })))
            .mount(mock_server().await)
            .await;
    }

    /// O join responde 200 com payload de erro quando o servidor encheu
    /// (`status` 6); a mensagem dele tem que chegar ao usuário — e servidor
    /// cheio **não** é falta de permissão.
    #[tokio::test]
    async fn a_join_without_an_address_reports_the_roblox_message() {
        mount_join_refusal("region-full", 6, "This game is full").await;

        let resolved = resolve_server_region("region-full", 1, "job-cheio", TEMPLATE).await;
        assert_eq!(resolved.error.as_deref(), Some("This game is full"));
        assert!(resolved.region.is_none());
        assert!(!region_matches(&resolved, "BR"));
        assert!(!resolved.denied, "servidor cheio marcado como sem permissão");
    }

    /// `status` 12 é o "Unauthorized" do Roblox — o cliente mostra "You do not
    /// have permission to join this experience" (erro 524). Relato do dono
    /// (28/09/2026): as alts só descobriam isso tentando entrar; a mesma
    /// chamada da região já traz a recusa, e agora ela vira um aviso na lista.
    #[tokio::test]
    async fn a_join_refused_for_permission_is_flagged_as_denied() {
        mount_join_refusal(
            "region-denied",
            12,
            "You do not have permission to join this experience.",
        )
        .await;

        let resolved = resolve_server_region("region-denied", 1, "job-negado", TEMPLATE).await;
        assert!(resolved.denied, "{resolved:?}");
        assert_eq!(
            resolved.error.as_deref(),
            Some("You do not have permission to join this experience.")
        );
        assert!(resolved.region.is_none());
    }

    /// O acesso de **cada conta** ao mesmo servidor. Pedido do dono
    /// (28/09/2026): a verificação dizia "sem permissão" só para a primeira
    /// conta, e ele queria saber se alguma das outras entra.
    #[tokio::test]
    async fn each_account_gets_its_own_answer_for_the_same_server() {
        mount_join("access-ok", "job-comum", "200.10.0.9").await;
        mount_join_refusal(
            "access-no",
            12,
            "You do not have permission to join this experience.",
        )
        .await;

        assert_eq!(join_access("access-ok", 1, "job-comum").await, Ok(()));
        let refusal = join_access("access-no", 1, "job-comum")
            .await
            .expect_err("sem permissão");
        assert!(refusal.denied(), "{refusal:?}");
    }

    /// A recusa é pelo **código**, não pelo texto: a mensagem vem no idioma da
    /// conta.
    #[tokio::test]
    async fn the_permission_refusal_is_read_from_the_status_not_the_text() {
        mount_join_refusal(
            "region-denied-pt",
            12,
            "Você não tem permissão para entrar nesta experiência.",
        )
        .await;

        let resolved = resolve_server_region("region-denied-pt", 1, "job-negado-pt", TEMPLATE).await;
        assert!(resolved.denied, "{resolved:?}");
    }

    /// O lote informa progresso e respeita o teto de servidores.
    #[tokio::test]
    async fn the_batch_reports_progress_and_caps_the_number_of_lookups() {
        mount_join("region-batch", "job-a", "200.10.0.5").await;
        mount_ipwhois(
            "200.10.0.5",
            serde_json::json!({ "success": true, "city": "Santiago", "country_code": "CL" }),
        )
        .await;

        let mut seen: Vec<(usize, usize)> = Vec::new();
        let jobs = vec!["job-a".to_string(), "  ".to_string()];
        let results = resolve_server_regions(
            "region-batch",
            1,
            &jobs,
            TEMPLATE,
            0,
            |done, total| seen.push((done, total)),
        )
        .await;

        assert_eq!(results.len(), 1, "o Job ID em branco é descartado");
        assert_eq!(results[0].label, "Santiago, CL");
        assert_eq!(seen, vec![(0, 1), (1, 1)]);
    }
}

/// Pedir o mínimo à Roblox (21/12/2026): cada consulta de região é um
/// `join-game-instance` com o cookie da conta, então o lote é curto e espaçado.
#[cfg(test)]
mod region_lookup_pacing_tests {
    use super::*;

    #[test]
    fn a_region_batch_looks_up_at_most_10_to_15_servers() {
        assert!((10..=15).contains(&REGION_LOOKUP_MAX), "teto = {REGION_LOOKUP_MAX}");
    }

    #[test]
    fn the_pause_between_region_lookups_is_1_5_to_2_seconds_and_varies() {
        let mut seen = std::collections::HashSet::new();
        for _ in 0..200 {
            let pause = region_lookup_pause(REGION_LOOKUP_DELAY_MS).as_millis() as u64;
            assert!((1_500..=2_000).contains(&pause), "pausa = {pause} ms");
            seen.insert(pause);
        }
        assert!(seen.len() > 1, "a pausa precisa variar: {seen:?}");
        // Zero continua zero (os testes do lote passam 0).
        assert_eq!(region_lookup_pause(0), std::time::Duration::ZERO);
    }
}
