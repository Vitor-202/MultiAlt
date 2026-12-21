//! O teto de tempo de toda chamada HTTP do app, num lugar só.
//!
//! Antes daqui cada chamada construía o seu `reqwest::Client::new()`, que **não
//! tem teto nenhum**: uma conexão pendurada (handshake que nunca fecha) ou um
//! endpoint do Roblox que aceita e não responde prendia a chamada pelo tempo da
//! pilha de rede, não do app. No caminho de launch isso é pior que lentidão: a
//! sequência de launch é reservada (um launch por vez, ver
//! `docs/features/multi-launch.md`), então **uma** conta em voo presa num
//! endpoint mudo faz o app recusar todo launch novo por tempo indeterminado.
//!
//! Os dois tetos são deliberadamente separados:
//!
//! * [`CONNECT_TIMEOUT`] fecha o caso "conexão pendurada" com bound próprio e
//!   mais curto. `timeout` sozinho também cobriria o handshake, mas só no fim do
//!   teto total — o que no cliente de download (3 min) significaria três minutos
//!   parado num socket que nunca falou TLS.
//! * [`REQUEST_TIMEOUT`] fecha a requisição inteira (conexão + resposta + corpo).
//!
//! O download de build do Roblox tem teto **próprio e maior**
//! ([`DOWNLOAD_REQUEST_TIMEOUT`]): ele é legitimamente longo (centenas de MB em
//! zips) e o valor de uma chamada de API o quebraria.
//!
//! A URL continua vindo de [`crate::api::endpoints`]: este módulo só configura o
//! cliente, nunca monta endereço. Trocar o cliente compartilhado não pode mudar
//! isso, senão os testes mockados deixam de valer.

use std::time::Duration;

/// Teto do handshake (DNS + TCP + TLS).
///
/// Um handshake frio com uma borda do Roblox fecha em bem menos de 1 s; 10 s é
/// ~20x isso, o que aguenta DNS lento, VPN ou proxy no caminho sem recusar um
/// launch que ia funcionar. É o mesmo valor que `chromium/download.rs` já usava
/// para o mesmo problema.
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// Teto da requisição inteira de uma chamada de API (conexão, resposta e corpo).
///
/// As chamadas do caminho de launch (auth ticket, private join/VIP, listagem de
/// servidores) são JSON pequeno e respondem em centenas de milissegundos; 30 s é
/// ~30x a latência típica, com folga para um endpoint degradado que ainda
/// responde, e é o valor que `chromium/download.rs` já usa. Curto demais aqui transformaria launch que funcionava em launch que
/// falha — daí a folga grande.
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

/// Teto da requisição de download de build do Roblox.
///
/// É o valor que `platform/windows/versions.rs` já praticava, preservado de
/// propósito: cada zip de uma build pode passar de 100 MB e um teto de chamada
/// de API cortaria um download que estava indo bem. O que muda é o handshake,
/// que agora tem o [`CONNECT_TIMEOUT`] em vez de esperar estes 3 minutos.
pub const DOWNLOAD_REQUEST_TIMEOUT: Duration = Duration::from_secs(180);

/// O user agent de toda chamada do app: honesto e sempre igual (investigação
/// das contas trancadas, 06/12/2026). Antes as chamadas saíam sem nenhum, e o
/// cliente de autenticação fingia ser um Chrome 120. Quem precisa de outro (o
/// join, que fala como o player; o download de build) põe o seu por cima.
pub const APP_USER_AGENT: &str = concat!("MultiAlt/", env!("CARGO_PKG_VERSION"));

/// A versão do Chrome do agente de navegador, escrita **só aqui**: subir junto com o Chrome
/// estável (chromereleases.googleblog.com; 159 em 17/12/2026) e o mínimo do teste
/// `the_chrome_version_is_the_current_stable_and_lives_in_one_place`.
macro_rules! chrome_major {
    () => {
        "159"
    };
}

/// Um Chrome atual no Windows: o agente dos pedidos com o cookie da conta ao
/// Roblox (decisão do dono, 20/12/2026; antes valia só `MultiAlt/versão`, regra
/// de 06/12). Subir o número junto com o Chrome estável.
pub const ROBLOX_WEB_USER_AGENT: &str = concat!(
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/",
    chrome_major!(),
    ".0.0.0 Safari/537.36"
);

/// Builder com teto explícito. Quem tem motivo para um teto diferente (o
/// download, a consulta de canal) passa o seu; todo o resto usa [`builder`].
///
/// Sai sempre com o SChannel, mesmo com a reserva de TLS ligada: a reserva
/// vale só para os pedidos ao Roblox e entra no envio ([`execute`]).
pub fn builder_with(connect: Duration, total: Duration) -> reqwest::ClientBuilder {
    tls_builder(connect, total, false)
}

/// O builder de [`builder_with`] com o TLS escolhido: SChannel (`rustls =
/// false`, o caminho normal) ou o rustls do fallback.
fn tls_builder(connect: Duration, total: Duration, rustls: bool) -> reqwest::ClientBuilder {
    let (connect, total) = effective_timeouts(connect, total);
    // O nome passa pelo resolvedor do app: DNS do Windows, ou DNS seguro (DoH)
    // com a opção de Settings › App › Network ligada (`secure_dns`).
    let b = reqwest::Client::builder()
        .user_agent(APP_USER_AGENT)
        .connect_timeout(connect)
        .timeout(total)
        .dns_resolver(std::sync::Arc::new(crate::api::secure_dns::app_resolver()));
    #[cfg(feature = "rustls-pq")]
    let b = if rustls { b.use_preconfigured_tls(rustls_config()) } else { b };
    #[cfg(all(test, feature = "rustls-pq"))]
    let b = match (rustls, fallback_test_support::twin_proxy()) {
        (true, Some(proxy)) => b.proxy(reqwest::Proxy::all(proxy).expect("test proxy")),
        _ => b,
    };
    #[cfg(not(feature = "rustls-pq"))]
    let _ = rustls;
    b
}

/// Builder das chamadas de API do Roblox.
pub fn builder() -> reqwest::ClientBuilder {
    builder_with(CONNECT_TIMEOUT, REQUEST_TIMEOUT)
}

/// Builder do download de build (teto próprio e maior).
pub fn download_builder() -> reqwest::ClientBuilder {
    builder_with(CONNECT_TIMEOUT, DOWNLOAD_REQUEST_TIMEOUT)
}

/// O cliente das chamadas de API sem exigência própria de user agent ou
/// redirect — o substituto direto de `reqwest::Client::new()`.
///
/// `build()` só falha se o backend de TLS não inicializar, e nesse caso cair
/// para um cliente **sem teto** seria justamente o defeito que este módulo
/// existe para fechar; por isso aqui é `expect` e não um fallback silencioso.
pub fn client() -> reqwest::Client {
    builder().build().expect("TLS backend for the Roblox API client")
}

/// Transforma o erro de transporte do `reqwest` em frase que dá para mostrar.
///
/// Timeout é o caso que importa: o `Display` do `reqwest::Error` para um teto
/// estourado é `error sending request for url (…)`, e o "operation timed out"
/// fica escondido na cadeia de `source` — ou seja, o usuário lia um texto cru
/// que não dizia o que aconteceu. Os outros erros continuam com o mesmo
/// `Request failed: …` de antes, de propósito: só o timeout ganhou frase.
pub fn describe_error(err: &reqwest::Error) -> String {
    if err.is_timeout() {
        return if err.is_connect() {
            "Could not reach Roblox: the connection timed out. Check your internet \
             connection (VPN or proxy included) and try again."
                .to_string()
        } else {
            "Roblox took too long to answer and the request was cancelled. Check your \
             internet connection and try again."
                .to_string()
        };
    }
    format!("Request failed: {}", err)
}

/// Em produção o teto é o que o chamador pediu. Nos testes ele pode ser
/// encurtado (ver [`test_support`]) para provar que uma chamada pendurada é
/// cortada sem o teste levar 30 s.
#[cfg(not(test))]
fn effective_timeouts(connect: Duration, total: Duration) -> (Duration, Duration) {
    (connect, total)
}

#[cfg(test)]
fn effective_timeouts(connect: Duration, total: Duration) -> (Duration, Duration) {
    match test_support::override_in_effect() {
        Some((c, t)) => (c.unwrap_or(connect), t.unwrap_or(total)),
        None => (connect, total),
    }
}

// ---------------------------------------------------------------------------
// Fallback de TLS (ticket da Turquia, 08/12/2026)
// ---------------------------------------------------------------------------
//
// Em algumas redes o handshake do SChannel com o Roblox não fecha (o caminho
// normal falha na conexão), mas o mesmo pedido pelo rustls, com outro
// ClientHello (aws-lc-rs, chave híbrida X25519MLKEM768), passa. O SChannel
// continua sendo o caminho normal; o rustls só entra quando:
//
// 1. um pedido ao Roblox falha **na conexão** (`is_connect`: TCP, TLS, reset ou
//    teto do handshake). Nesse caso nenhum byte do pedido saiu, então repetir é
//    seguro até para POST. Status HTTP (403, 500...) nunca aciona o fallback,
//    nem certificado que o Windows recusou ([`CERTIFICATE_REJECTIONS`]);
// 2. o mesmo pedido, repetido por um cliente gêmeo com rustls, recebe qualquer
//    resposta HTTP. O gêmeo confere o certificado pelo verificador do Windows:
//    a confiança é a mesma do SChannel, só o ClientHello muda.
//
// Aí o fallback fica ligado até o app fechar, só para os pedidos ao Roblox que
// passam por [`execute`] (direto pelo gêmeo), e o Console ganha uma linha só.
// Os builders continuam no SChannel. Se o rustls também falhar, volta o erro
// original e nada muda.

/// Frase do Console quando o fallback liga (uma vez por sessão).
pub(crate) const TLS_FALLBACK_LOG: &str = "Network: secure connection fallback in use";

/// O interruptor do fallback. Um por processo ([`TLS_FALLBACK`]); os testes
/// montam o seu para não brigarem entre si.
pub(crate) struct TlsFallback {
    active: std::sync::atomic::AtomicBool,
}

impl TlsFallback {
    pub(crate) const fn new() -> Self {
        Self { active: std::sync::atomic::AtomicBool::new(false) }
    }

    pub(crate) fn is_active(&self) -> bool {
        self.active.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// Liga o fallback. Só quem de fato ligou (`true`) escreve no Console,
    /// então dois pedidos que caem juntos não duplicam a linha.
    #[cfg_attr(not(feature = "rustls-pq"), allow(dead_code))]
    fn switch_on(&self) -> bool {
        use std::sync::atomic::Ordering::SeqCst;
        let first = self.active.compare_exchange(false, true, SeqCst, SeqCst).is_ok();
        if first {
            crate::log_msg::record_launch_log(
                None,
                "info",
                "network",
                &crate::log_msg::LogMsg::new("Network: secure connection fallback in use"),
            );
        }
        first
    }
}

/// O fallback desta sessão do app.
pub(crate) static TLS_FALLBACK: TlsFallback = TlsFallback::new();

/// Códigos do Windows (HRESULT) de certificado recusado. O reqwest entrega a
/// recusa do SChannel como erro de conexão (`is_connect`), porque o handshake
/// roda dentro do conector; sem este filtro, um certificado que o Windows
/// recusou (CA desautorizada, revogado, nome errado) acionaria a reserva, e a
/// reserva nunca pode afrouxar a confiança (auditoria T1, 08/12/2026).
pub(crate) const CERTIFICATE_REJECTIONS: [u32; 27] = [
    0x8009_0325, // SEC_E_UNTRUSTED_ROOT
    0x8009_0327, // SEC_E_CERT_UNKNOWN
    0x8009_0328, // SEC_E_CERT_EXPIRED
    0x8009_0322, // SEC_E_WRONG_PRINCIPAL
    0x8009_0349, // SEC_E_CERT_WRONG_USAGE
    0x8009_0352, // SEC_E_ISSUING_CA_UNTRUSTED
    0x8009_2010, // CRYPT_E_REVOKED
    0x8009_2012, // CRYPT_E_NO_REVOCATION_CHECK
    0x8009_2013, // CRYPT_E_REVOCATION_OFFLINE
    0x8009_6004, // TRUST_E_CERT_SIGNATURE
    0x8009_6019, // TRUST_E_BASIC_CONSTRAINTS
    0x800B_0101, // CERT_E_EXPIRED
    0x800B_0102, // CERT_E_VALIDITYPERIODNESTING
    0x800B_0104, // CERT_E_PATHLENCONST
    0x800B_0105, // CERT_E_CRITICAL
    0x800B_0106, // CERT_E_PURPOSE
    0x800B_0107, // CERT_E_ISSUERCHAINING
    0x800B_0108, // CERT_E_MALFORMED
    0x800B_0109, // CERT_E_UNTRUSTEDROOT
    0x800B_010A, // CERT_E_CHAINING
    0x800B_010C, // CERT_E_REVOKED
    0x800B_010D, // CERT_E_UNTRUSTEDTESTROOT
    0x800B_010E, // CERT_E_REVOCATION_FAILURE
    0x800B_010F, // CERT_E_CN_NO_MATCH
    0x800B_0110, // CERT_E_WRONG_USAGE
    0x800B_0111, // TRUST_E_EXPLICIT_DISTRUST
    0x800B_0112, // CERT_E_UNTRUSTEDCA
];

/// Se a cadeia de `source` do erro leva a um código de certificado recusado.
/// O `io::Error` dá o código direto; o `native_tls::Error` pula o `io::Error`
/// na cadeia e só o texto ("... (os error -2146893019)") mostra o código.
#[cfg_attr(not(feature = "rustls-pq"), allow(dead_code))]
fn is_certificate_rejection(err: &(dyn std::error::Error + 'static)) -> bool {
    let refused = |code: i32| CERTIFICATE_REJECTIONS.contains(&(code as u32));
    let mut cur: Option<&(dyn std::error::Error + 'static)> = Some(err);
    while let Some(e) = cur {
        if let Some(code) = e.downcast_ref::<std::io::Error>().and_then(std::io::Error::raw_os_error) {
            if refused(code) {
                return true;
            }
        }
        let text = e.to_string();
        let mut rest = text.as_str();
        while let Some(at) = rest.find("os error ") {
            rest = &rest[at + "os error ".len()..];
            let digits: String = rest.chars().take_while(|c| *c == '-' || c.is_ascii_digit()).collect();
            if digits.parse::<i64>().map(|n| refused(n as i32)).unwrap_or(false) {
                return true;
            }
        }
        cur = e.source();
    }
    false
}

/// Decide e faz a repetição pelo gêmeo depois do primeiro envio (`first`).
/// Repete só falha de conexão (`is_connect`) que **não** seja certificado
/// recusado, e só se houver cópia do pedido e gêmeo. Genérico no erro para os
/// testes simularem a cadeia do SChannel.
#[cfg_attr(not(feature = "rustls-pq"), allow(dead_code))]
pub(crate) async fn finish_with_fallback<E: std::error::Error + 'static>(
    first: Result<reqwest::Response, E>,
    is_connect: impl Fn(&E) -> bool,
    spare: Option<reqwest::Request>,
    state: &TlsFallback,
    twin: impl FnOnce() -> Option<reqwest::Client>,
) -> Result<reqwest::Response, E> {
    let err = match first {
        Ok(response) => return Ok(response),
        Err(err) => err,
    };
    if !is_connect(&err) || is_certificate_rejection(&err) {
        return Err(err);
    }
    let Some(spare) = spare else { return Err(err) };
    let Some(twin) = twin() else { return Err(err) };
    match twin.execute(spare).await {
        Ok(response) => {
            state.switch_on();
            Ok(response)
        }
        Err(_) => Err(err),
    }
}

/// Envia `request` por `client` e, numa falha de conexão, repete pelo gêmeo
/// com rustls que `twin` monta. O estado e o gêmeo vêm de fora para os testes.
#[cfg_attr(not(feature = "rustls-pq"), allow(dead_code))]
pub(crate) async fn execute_with_fallback(
    client: &reqwest::Client,
    request: reqwest::Request,
    state: &TlsFallback,
    twin: impl FnOnce() -> Option<reqwest::Client>,
) -> Result<reqwest::Response, reqwest::Error> {
    // A cópia para repetir sai antes do envio (o pedido vai embora nele).
    // Corpo em stream não se copia: esse pedido fica sem repetição.
    let spare = request.try_clone();
    let first = client.execute(request).await;
    finish_with_fallback(first, reqwest::Error::is_connect, spare, state, twin).await
}

/// Por onde vai um pedido: só pedido ao Roblox usa a reserva. Desligada, o
/// SChannel primeiro (e o gêmeo numa falha de conexão); ligada, direto pelo
/// gêmeo rustls do mesmo molde, sem esperar o SChannel falhar de novo. Pedido
/// a outro host (licença, Discord...) vai sempre pelo cliente original.
#[cfg_attr(not(feature = "rustls-pq"), allow(dead_code))]
pub(crate) async fn execute_routed(
    client: &reqwest::Client,
    request: reqwest::Request,
    state: &TlsFallback,
    twin: impl FnOnce() -> Option<reqwest::Client>,
) -> Result<reqwest::Response, reqwest::Error> {
    if !is_roblox_url(request.url()) {
        return client.execute(request).await;
    }
    if state.is_active() {
        return match twin() {
            Some(twin) => twin.execute(request).await,
            None => client.execute(request).await,
        };
    }
    execute_with_fallback(client, request, state, twin).await
}

/// O agente do download de build (`platform/windows/versions.rs`).
pub const BUILD_DOWNLOAD_USER_AGENT: &str = "RobloxAccountManager/4";

/// O agente com que as chamadas de join falam com o Roblox: o do player.
pub const PLAYER_USER_AGENT: &str = "Roblox/WinInet";
/// O host que só o player chama: ali o pedido não ganha a cara do navegador (achado 3, 21/12/2026).
const PLAYER_ONLY_HOST: &str = "gamejoin.roblox.com";

/// Os moldes de cliente do app. O gêmeo rustls de um pedido sai do mesmo molde
/// do cliente que falhou, senão o join perderia o agente do player e o login
/// passaria a seguir redirect.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum ClientKind {
    /// [`builder`]: as chamadas de API.
    Api,
    /// [`download_builder`]: o download de build.
    Download,
    /// O cliente do join (agente do player).
    PlayerAgent,
    /// Quem lê o 3xx em vez de segui-lo (login, links de compartilhamento).
    NoRedirect,
    /// O download de build do Roblox (teto do download e agente próprio).
    BuildDownload,
}

impl ClientKind {
    #[cfg_attr(not(feature = "rustls-pq"), allow(dead_code))]
    pub(crate) const ALL: [ClientKind; 5] = [
        ClientKind::Api,
        ClientKind::Download,
        ClientKind::PlayerAgent,
        ClientKind::NoRedirect,
        ClientKind::BuildDownload,
    ];
}

/// O builder de um molde, com o TLS escolhido.
fn kind_builder(kind: ClientKind, rustls: bool) -> reqwest::ClientBuilder {
    match kind {
        ClientKind::Api => tls_builder(CONNECT_TIMEOUT, REQUEST_TIMEOUT, rustls),
        ClientKind::Download => tls_builder(CONNECT_TIMEOUT, DOWNLOAD_REQUEST_TIMEOUT, rustls),
        ClientKind::PlayerAgent => {
            tls_builder(CONNECT_TIMEOUT, REQUEST_TIMEOUT, rustls).user_agent(PLAYER_USER_AGENT)
        }
        ClientKind::NoRedirect => tls_builder(CONNECT_TIMEOUT, REQUEST_TIMEOUT, rustls)
            .redirect(reqwest::redirect::Policy::none()),
        ClientKind::BuildDownload => {
            tls_builder(CONNECT_TIMEOUT, DOWNLOAD_REQUEST_TIMEOUT, rustls).user_agent(BUILD_DOWNLOAD_USER_AGENT)
        }
    }
}

/// O builder de um molde (sempre SChannel; o gêmeo rustls sai no envio).
pub(crate) fn builder_for(kind: ClientKind) -> reqwest::ClientBuilder {
    kind_builder(kind, false)
}

/// O molde de que `client` saiu, ou `None` se ele foi montado de outro jeito.
///
/// O `reqwest` não devolve a configuração de um cliente pronto; o `Debug`
/// dele lista o que difere do padrão (agente, redirect, tetos), então dois
/// clientes do mesmo molde se descrevem igual. Cliente de molde desconhecido
/// fica sem gêmeo (sem fallback naquele pedido), nunca com um gêmeo errado.
#[cfg_attr(not(feature = "rustls-pq"), allow(dead_code))]
fn kind_of(client: &reqwest::Client) -> Option<ClientKind> {
    let seen = format!("{client:?}");
    let describe = |kind: ClientKind| kind_builder(kind, false).build().ok().map(|c| format!("{c:?}"));
    if test_hooks_active() {
        return ClientKind::ALL.into_iter().find(|kind| describe(*kind).as_deref() == Some(seen.as_str()));
    }
    // A descrição de cada molde, montada uma vez (antes eram cinco clientes
    // montados a cada pedido só para descobrir o molde).
    static SIGNATURES: std::sync::OnceLock<Vec<(ClientKind, Option<String>)>> = std::sync::OnceLock::new();
    SIGNATURES
        .get_or_init(|| ClientKind::ALL.into_iter().map(|kind| (kind, describe(kind))).collect())
        .iter()
        .find(|(_, signature)| signature.as_deref() == Some(seen.as_str()))
        .map(|(kind, _)| *kind)
}

/// O gêmeo rustls de `client`: o mesmo molde, com o TLS do fallback.
#[cfg(feature = "rustls-pq")]
fn twin_of(client: &reqwest::Client) -> Option<reqwest::Client> {
    let kind = kind_of(client)?;
    shared_twin(TwinKey::Kind(kind), || kind_builder(kind, true))
}

/// De que molde é um gêmeo compartilhado: um molde do app, ou os tetos de um
/// cliente montado por `builder_with` (consulta de canal, sondas, FastFlags).
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(not(feature = "rustls-pq"), allow(dead_code))]
enum TwinKey {
    Kind(ClientKind),
    Timeouts(Duration, Duration),
}

/// Os gêmeos rustls, um por [`TwinKey`], montados na primeira vez que fazem
/// falta e reaproveitados (o `reqwest::Client` é um `Arc`: clonar reusa as
/// conexões abertas). Montar um por pedido refazia o pool e a configuração TLS
/// a cada pacote do download de build.
#[cfg_attr(not(feature = "rustls-pq"), allow(dead_code))]
fn shared_twin(key: TwinKey, builder: impl FnOnce() -> reqwest::ClientBuilder) -> Option<reqwest::Client> {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};
    static TWINS: OnceLock<Mutex<HashMap<TwinKey, reqwest::Client>>> = OnceLock::new();
    // Teste com proxy ou teto encurtado só na sua thread: gêmeo próprio, fora
    // do cache, para não vazar para os outros testes.
    if test_hooks_active() {
        return build_twin(builder());
    }
    let twins = TWINS.get_or_init(Default::default);
    if let Some(twin) = twins.lock().ok().and_then(|t| t.get(&key).cloned()) {
        return Some(twin);
    }
    let twin = build_twin(builder())?;
    match twins.lock() {
        Ok(mut t) => Some(t.entry(key).or_insert(twin).clone()),
        Err(_) => Some(twin),
    }
}

/// Algum gancho de teste desta thread muda o cliente montado.
#[cfg_attr(not(feature = "rustls-pq"), allow(dead_code))]
fn test_hooks_active() -> bool {
    #[cfg(all(test, feature = "rustls-pq"))]
    if fallback_test_support::twin_proxy().is_some() {
        return true;
    }
    #[cfg(test)]
    if test_support::override_in_effect().is_some() {
        return true;
    }
    false
}

/// Monta um gêmeo (contado nos testes, para ver se ele é reaproveitado).
#[cfg_attr(not(feature = "rustls-pq"), allow(dead_code))]
fn build_twin(builder: reqwest::ClientBuilder) -> Option<reqwest::Client> {
    #[cfg(all(test, feature = "rustls-pq"))]
    fallback_test_support::count_twin_build();
    builder.build().ok()
}

/// O gêmeo rustls de um cliente de tetos próprios (`builder_with(connect,
/// total)`), para [`send_with_twin`].
pub(crate) fn shared_twin_with(connect: Duration, total: Duration) -> Option<reqwest::Client> {
    shared_twin(TwinKey::Timeouts(connect, total), || twin_builder_with(connect, total))
}

/// A configuração rustls do fallback: provedor aws-lc-rs (põe a troca híbrida
/// X25519MLKEM768 primeiro) e o verificador do **próprio Windows**
/// (`rustls-platform-verifier`: `CertGetCertificateChain` com revogação, o
/// repositório Disallowed e a política da máquina). A reserva troca só o
/// ClientHello; a confiança continua exatamente a do SChannel. Montada uma vez.
#[cfg(feature = "rustls-pq")]
fn rustls_config() -> rustls_pq::ClientConfig {
    use rustls_platform_verifier::BuilderVerifierExt;
    static CONFIG: std::sync::OnceLock<rustls_pq::ClientConfig> = std::sync::OnceLock::new();
    CONFIG
        .get_or_init(|| {
            let provider = std::sync::Arc::new(rustls_pq::crypto::aws_lc_rs::default_provider());
            let mut config = rustls_pq::ClientConfig::builder_with_provider(provider)
                .with_safe_default_protocol_versions()
                .expect("rustls protocol versions")
                .with_platform_verifier()
                .expect("Windows certificate verifier")
                .with_no_client_auth();
            config.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
            config
        })
        .clone()
}

/// Só pedido ao Roblox (`roblox.com` e subdomínios, CDN `rbxcdn.com`) aciona
/// o fallback; o servidor de licenças, o Discord e o resto seguem como estão.
#[cfg_attr(not(feature = "rustls-pq"), allow(dead_code))]
fn is_roblox_url(url: &reqwest::Url) -> bool {
    let Some(host) = url.host_str() else { return false };
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    host == "roblox.com" || host.ends_with(".roblox.com") || host == "rbxcdn.com" || host.ends_with(".rbxcdn.com")
}

/// Pedido ao Roblox com o cookie da conta (`roblox.com` e subdomínios; o CDN
/// do download de build fica de fora) sai com a cara do site no Chrome: agente
/// de navegador, `Accept`, `Origin` e `Referer` de `www.roblox.com`. O que o
/// chamador já pôs fica como está. Pedido sem cookie, ou a outro host
/// (licenças, GitHub, Discord), segue com o agente do app.
pub(crate) fn apply_roblox_web_identity(request: &mut reqwest::Request) {
    use reqwest::header::{HeaderValue, ACCEPT, COOKIE, ORIGIN, REFERER, USER_AGENT};
    let Some(host) = request.url().host_str() else { return };
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    if !(host == "roblox.com" || host.ends_with(".roblox.com")) || !request.headers().contains_key(COOKIE) {
        return;
    }
    // O join responde ao player do Roblox (`Roblox/WinInet`, que o cliente do join põe): fica como está.
    if host == PLAYER_ONLY_HOST {
        return;
    }
    let headers = request.headers_mut();
    headers.insert(USER_AGENT, HeaderValue::from_static(ROBLOX_WEB_USER_AGENT));
    for (name, value) in [
        (ACCEPT, "application/json, text/plain, */*"),
        (ORIGIN, "https://www.roblox.com"),
        (REFERER, "https://www.roblox.com/"),
    ] {
        if !headers.contains_key(&name) {
            headers.insert(name, HeaderValue::from_static(value));
        }
    }
}

/// Envia um pedido pronto por `client`. É o envio das chamadas do Roblox
/// (`cookie_rotation::send`): numa falha de conexão com o Roblox, tenta o
/// fallback de TLS.
pub(crate) async fn execute(client: &reqwest::Client, mut request: reqwest::Request) -> Result<reqwest::Response, reqwest::Error> {
    apply_roblox_web_identity(&mut request);
    #[cfg(feature = "rustls-pq")]
    {
        return execute_routed(client, request, fallback_state(), || twin_of(client)).await;
    }
    #[cfg(not(feature = "rustls-pq"))]
    client.execute(request).await
}

/// `builder.send()` com a reserva de TLS: o envio direto de toda chamada ao
/// Roblox que não passa por `cookie_rotation::send`. O gêmeo sai do molde do
/// cliente ([`ClientKind`]); cliente de outro molde usa [`send_with_twin`].
pub(crate) async fn send(builder: reqwest::RequestBuilder) -> Result<reqwest::Response, reqwest::Error> {
    let (client, request) = builder.build_split();
    execute(&client, request?).await
}

/// [`send`] para cliente de molde próprio (teto curto da consulta de canal, da
/// sonda de internet): `twin` monta o mesmo cliente com o rustls, em geral por
/// [`twin_builder_with`] com os mesmos tetos.
pub(crate) async fn send_with_twin(
    builder: reqwest::RequestBuilder,
    twin: impl FnOnce() -> Option<reqwest::Client>,
) -> Result<reqwest::Response, reqwest::Error> {
    let (client, request) = builder.build_split();
    let mut request = request?;
    apply_roblox_web_identity(&mut request);
    #[cfg(feature = "rustls-pq")]
    {
        return execute_routed(&client, request, fallback_state(), twin).await;
    }
    #[cfg(not(feature = "rustls-pq"))]
    {
        let _ = twin;
        client.execute(request).await
    }
}

/// Se a reserva de TLS entrou nesta build (feature `rustls-pq`).
pub(crate) const FALLBACK_COMPILED: bool = cfg!(feature = "rustls-pq");

/// O erro do caminho normal é um certificado que o Windows recusou (a reserva
/// nunca é tentada por cima disso; ver [`CERTIFICATE_REJECTIONS`]).
pub(crate) fn refused_certificate(err: &reqwest::Error) -> bool {
    is_certificate_rejection(err)
}

/// O gêmeo rustls respondeu onde o caminho normal falhou: liga a reserva para
/// os pedidos ao Roblox desta sessão (uma linha no Console na primeira vez).
pub(crate) fn note_fallback_works() {
    fallback_state().switch_on();
}

/// O [`builder_with`] do gêmeo: os mesmos tetos, com o rustls da reserva.
pub(crate) fn twin_builder_with(connect: Duration, total: Duration) -> reqwest::ClientBuilder {
    tls_builder(connect, total, true)
}

/// O estado da reserva que o envio consulta: o do app ([`TLS_FALLBACK`]), ou,
/// num teste, o que ele ligou só para a sua thread.
#[cfg_attr(not(feature = "rustls-pq"), allow(dead_code))]
fn fallback_state() -> &'static TlsFallback {
    #[cfg(all(test, feature = "rustls-pq"))]
    if let Some(state) = fallback_test_support::state() {
        return state;
    }
    &TLS_FALLBACK
}

/// Ganchos de teste da reserva, por thread como o teto encurtado: a reserva
/// ligada só para o teste e o gêmeo levado a um servidor local por proxy (nada
/// sai do PC). O estado global do app nunca é tocado.
#[cfg(all(test, feature = "rustls-pq"))]
pub(crate) mod fallback_test_support {
    use super::TlsFallback;
    use std::cell::{Cell, RefCell};

    thread_local! {
        static STATE: Cell<Option<&'static TlsFallback>> = const { Cell::new(None) };
        static TWIN_PROXY: RefCell<Option<String>> = const { RefCell::new(None) };
    }

    pub(crate) fn state() -> Option<&'static TlsFallback> {
        STATE.with(Cell::get)
    }

    pub(crate) fn twin_proxy() -> Option<String> {
        TWIN_PROXY.with(|p| p.borrow().clone())
    }

    thread_local! {
        static TWIN_BUILDS: Cell<usize> = const { Cell::new(0) };
    }

    pub(crate) fn count_twin_build() {
        TWIN_BUILDS.with(|n| n.set(n.get() + 1));
    }

    /// Quantos gêmeos esta thread montou desde a última chamada (e zera).
    pub(crate) fn take_twin_builds() -> usize {
        TWIN_BUILDS.with(|n| n.replace(0))
    }

    /// Desfaz os ganchos ao sair de escopo, mesmo se o teste falhar.
    pub(crate) struct FallbackOn;

    impl Drop for FallbackOn {
        fn drop(&mut self) {
            STATE.with(|s| s.set(None));
            TWIN_PROXY.with(|p| *p.borrow_mut() = None);
        }
    }

    /// Uma reserva **desligada** só desta thread, para o teste ver se algo a liga.
    pub(crate) fn fresh_off() -> (&'static TlsFallback, FallbackOn) {
        let state: &'static TlsFallback = Box::leak(Box::new(TlsFallback::new()));
        STATE.with(|s| s.set(Some(state)));
        (state, FallbackOn)
    }

    /// Liga a reserva para esta thread e manda o gêmeo ao proxy `proxy`.
    pub(crate) fn fallback_on_via(proxy: &str) -> FallbackOn {
        let state: &'static TlsFallback = Box::leak(Box::new(TlsFallback::new()));
        state.switch_on();
        STATE.with(|s| s.set(Some(state)));
        TWIN_PROXY.with(|p| *p.borrow_mut() = Some(proxy.to_string()));
        FallbackOn
    }
}

/// Encurtamento do teto para os testes, e o lock que os serializa.
///
/// O override é **por thread** (15/11/2026): até aqui era do processo inteiro, e
/// os testes de outros módulos que rodavam ao mesmo tempo herdavam o teto de
/// 400 ms — com a máquina carregada, o `wiremock` passava disso e um teste
/// qualquer do cache de imagens falhava. [`gate`] continua serializando os
/// testes de timeout entre si (eles dividem o mesmo `wiremock`).
#[cfg(test)]
pub mod test_support {
    use super::Duration;
    use std::cell::Cell;

    type Override = Option<(Option<Duration>, Option<Duration>)>;

    thread_local! {
        /// Por thread: o `#[tokio::test]` roda num runtime de uma thread só, então
        /// o cliente montado pelo teste (e pelas tarefas que ele dispara) vê o
        /// teto curto, e os testes das outras threads não.
        static OVERRIDE: Cell<Override> = const { Cell::new(None) };
    }
    static GATE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

    /// Serializa os testes que mexem no override.
    pub async fn gate() -> tokio::sync::MutexGuard<'static, ()> {
        GATE.lock().await
    }

    pub(super) fn override_in_effect() -> Override {
        OVERRIDE.with(Cell::get)
    }

    /// Restaura o teto anterior quando sai de escopo — inclusive se o teste
    /// falhar no meio, senão um `assert!` deixaria o override ligado para o
    /// resto do binário.
    pub struct TimeoutOverride;

    impl Drop for TimeoutOverride {
        fn drop(&mut self) {
            OVERRIDE.with(|slot| slot.set(None));
        }
    }

    /// Encurta o teto dos clientes construídos daqui para a frente. `None` em um
    /// dos campos mantém o valor que o chamador de produção pediu.
    pub fn shorten(connect: Option<Duration>, total: Option<Duration>) -> TimeoutOverride {
        OVERRIDE.with(|slot| slot.set(Some((connect, total))));
        TimeoutOverride
    }
}

/// Prova que o teto corta de verdade: uma resposta pendurada, uma conexão
/// pendurada, e o mesmo teto valendo no caminho de launch (auth ticket).
///
/// Todos pegam [`test_support::gate`] porque dividem o mesmo `wiremock`; o
/// encurtamento do teto vale só para a thread de cada um.
#[cfg(test)]
mod http_timeout_override_scope_tests {
    use super::*;

    /// Regressão (15/11/2026): o encurtamento do teto era do processo inteiro, e
    /// testes de outros módulos rodando ao mesmo tempo herdavam os 400 ms —
    /// com a máquina carregada, o `wiremock` passava disso e o teste falhava
    /// "do nada" (`image_cache_tests`, um diferente a cada rodada). O
    /// encurtamento tem de valer só para a thread do teste que o pediu.
    #[test]
    fn shortening_the_ceiling_does_not_leak_to_other_threads() {
        let _short = test_support::shorten(None, Some(Duration::from_millis(400)));
        assert_eq!(
            effective_timeouts(CONNECT_TIMEOUT, REQUEST_TIMEOUT).1,
            Duration::from_millis(400),
            "a thread que encurtou vê o teto curto"
        );
        let other = std::thread::spawn(|| effective_timeouts(CONNECT_TIMEOUT, REQUEST_TIMEOUT))
            .join()
            .unwrap();
        assert_eq!(other, (CONNECT_TIMEOUT, REQUEST_TIMEOUT), "outra thread não pode herdar o teto curto");
    }
}

#[cfg(test)]
mod http_timeout_tests {
    use super::*;
    use crate::api::endpoints;
    use crate::api::endpoints::test_support::{cookie_of, mock_path, mock_server};
    use std::time::Instant;
    use wiremock::matchers::{header, method, path};
    use wiremock::{Mock, ResponseTemplate};

    /// Um endpoint que aceita a requisição e demora **mais** que o teto: o
    /// cliente tem de desistir, e a mensagem tem de ser frase, não texto cru da
    /// biblioteca.
    #[tokio::test]
    async fn a_hung_response_is_cut_by_the_request_ceiling() {
        let _gate = test_support::gate().await;
        let server = mock_server().await;
        Mock::given(method("GET"))
            .and(path(mock_path("apis", "/test/hung-response")))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_string("late")
                    .set_delay(Duration::from_secs(10)),
            )
            .mount(server)
            .await;

        let client = builder_with(CONNECT_TIMEOUT, Duration::from_millis(400))
            .build()
            .expect("client");

        let started = Instant::now();
        let err = client
            .get(format!("{}/test/hung-response", endpoints::host("apis")))
            .send()
            .await
            .expect_err("the ceiling must cut the hung response");

        assert!(err.is_timeout(), "expected a timeout, got: {}", err);
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "the call waited {:?}, so no ceiling cut it",
            started.elapsed()
        );
        let message = describe_error(&err);
        assert_eq!(
            message,
            "Roblox took too long to answer and the request was cancelled. Check your \
             internet connection and try again."
        );
        assert!(
            !message.contains("error sending request"),
            "raw reqwest text leaked to the user: {}",
            message
        );
    }

    /// Handshake que nunca completa: o socket aceita a conexão TCP e nunca fala
    /// TLS. `connect_timeout` é quem fecha esse caso com bound próprio — o teto
    /// total aqui é 10 s e a chamada não pode esperar por ele.
    #[tokio::test]
    async fn a_hung_handshake_is_cut_by_the_connect_ceiling() {
        let _gate = test_support::gate().await;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("listener");
        let port = listener.local_addr().expect("addr").port();
        // Aceita e nunca responde: o cliente fica preso no TLS.
        let silent = tokio::spawn(async move {
            let mut held = Vec::new();
            while let Ok((socket, _)) = listener.accept().await {
                held.push(socket);
            }
        });

        let client = builder_with(Duration::from_millis(400), Duration::from_secs(10))
            .build()
            .expect("client");

        let started = Instant::now();
        let err = client
            .get(format!("https://127.0.0.1:{}/never-answers", port))
            .send()
            .await
            .expect_err("the connect ceiling must cut the hung handshake");

        silent.abort();
        assert!(err.is_timeout(), "expected a timeout, got: {}", err);
        assert!(err.is_connect(), "expected a connect error, got: {}", err);
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "the handshake waited {:?}, so connect_timeout did not cut it",
            started.elapsed()
        );
        assert_eq!(
            describe_error(&err),
            "Could not reach Roblox: the connection timed out. Check your internet \
             connection (VPN or proxy included) and try again."
        );
    }

    /// O teste que pega a regressão de verdade: o pedido de **auth ticket** — a
    /// primeira chamada de rede de todo launch — tem de herdar o teto do
    /// builder compartilhado. Tirar o `.timeout()` de `api::auth::build_client`
    /// faz este teste esperar o mock inteiro e reprovar.
    #[tokio::test]
    async fn the_auth_ticket_request_inherits_the_ceiling() {
        let _gate = test_support::gate().await;
        let server = mock_server().await;
        let _short = test_support::shorten(None, Some(Duration::from_millis(400)));

        Mock::given(method("POST"))
            .and(path(mock_path("auth", "/v1/authentication-ticket/")))
            .and(header("cookie", cookie_of("hung-ticket-account")))
            .respond_with(
                ResponseTemplate::new(403)
                    .insert_header("x-csrf-token", "csrf-never-arrives")
                    .set_delay(Duration::from_secs(10)),
            )
            .mount(server)
            .await;

        let started = Instant::now();
        let err = crate::api::auth::get_auth_ticket("hung-ticket-account")
            .await
            .expect_err("a hung auth ticket must fail, not hold the launch queue");

        assert!(
            started.elapsed() < Duration::from_secs(5),
            "the auth ticket waited {:?}: the launch path has no ceiling",
            started.elapsed()
        );
        assert_eq!(
            err,
            "Roblox took too long to answer and the request was cancelled. Check your \
             internet connection and try again."
        );
    }

    /// O download de build não pode herdar o teto de uma chamada de API — ele é
    /// legitimamente longo. Mas também não pode ficar sem teto.
    #[test]
    fn the_build_download_has_its_own_larger_ceiling() {
        assert!(
            DOWNLOAD_REQUEST_TIMEOUT > REQUEST_TIMEOUT,
            "a build download cut by the API ceiling would never finish"
        );
    }
}

#[cfg(test)]
pub(crate) mod http_user_agent_tests {
    use super::*;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, ResponseTemplate};

    /// The user agent the shared mock server saw on `GET <probe>`.
    pub(crate) async fn agent_seen(client: &reqwest::Client, probe: &str) -> Option<String> {
        let server = crate::api::endpoints::test_support::mock_server().await;
        Mock::given(method("GET"))
            .and(path(probe))
            .respond_with(ResponseTemplate::new(200))
            .mount(server)
            .await;
        client.get(format!("{}{probe}", server.uri())).send().await.ok()?;
        let requests = server.received_requests().await.unwrap_or_default();
        requests
            .iter()
            .rev()
            .find(|r| r.url.path() == probe)
            .and_then(|r| r.headers.get("user-agent"))
            .and_then(|v| v.to_str().ok())
            .map(str::to_string)
    }

    /// Investigação das contas trancadas (06/12/2026): as chamadas saíam sem
    /// user agent nenhum. Agora todas dizem quem são, sempre do mesmo jeito.
    #[test]
    fn the_app_agent_is_multialt_and_its_version() {
        assert_eq!(APP_USER_AGENT, format!("MultiAlt/{}", env!("CARGO_PKG_VERSION")));
    }

    #[tokio::test]
    async fn the_shared_client_says_it_is_multialt() {
        assert_eq!(agent_seen(&client(), "/ua-probe/shared").await.as_deref(), Some(APP_USER_AGENT));
        let download = download_builder().build().unwrap();
        assert_eq!(agent_seen(&download, "/ua-probe/download").await.as_deref(), Some(APP_USER_AGENT));
    }

    /// Quem escolhe o próprio agente (o cliente do join, o download de build)
    /// continua com o dele: o último `user_agent` vale.
    #[tokio::test]
    async fn a_client_that_sets_its_own_agent_keeps_it() {
        let own = builder().user_agent("Roblox/WinInet").build().unwrap();
        assert_eq!(agent_seen(&own, "/ua-probe/own").await.as_deref(), Some("Roblox/WinInet"));
    }
}

/// Fallback de TLS: falha de conexão repete pelo rustls e fica ligado na
/// sessão; status HTTP não aciona; rustls falhando devolve o erro original.
#[cfg(all(test, feature = "rustls-pq"))]
mod tls_fallback_tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    /// Uma porta local sem ninguém ouvindo: conectar nela é erro de conexão.
    fn closed_port() -> u16 {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.local_addr().unwrap().port()
    }

    /// Cliente cujo pedido nunca conecta: passa por um proxy numa porta fechada.
    fn unreachable_client() -> reqwest::Client {
        let proxy = reqwest::Proxy::all(format!("http://127.0.0.1:{}", closed_port())).unwrap();
        reqwest::Client::builder().proxy(proxy).build().unwrap()
    }

    fn direct_client() -> reqwest::Client {
        reqwest::Client::builder().no_proxy().build().unwrap()
    }

    async fn server_answering(status: u16, at: &str) -> MockServer {
        let server = MockServer::start().await;
        Mock::given(method("GET")).and(path(at)).respond_with(ResponseTemplate::new(status)).mount(&server).await;
        server
    }

    fn fallback_lines() -> usize {
        crate::log_msg::launch_log_since(None)
            .iter()
            .filter(|line| serde_json::to_string(line).unwrap_or_default().contains(TLS_FALLBACK_LOG))
            .count()
    }

    #[tokio::test]
    async fn a_connect_failure_retries_through_the_twin_and_stays_on() {
        let server = server_answering(200, "/fallback/ok").await;
        let state = TlsFallback::new();
        let url = format!("{}/fallback/ok", server.uri());
        let original = unreachable_client();
        let request = original.get(&url).build().unwrap();

        let response = execute_with_fallback(&original, request, &state, || Some(direct_client()))
            .await
            .expect("the twin answered, so the call succeeds");

        assert_eq!(response.status(), 200);
        assert!(state.is_active(), "a working twin turns the fallback on for the session");
    }

    #[tokio::test]
    async fn an_http_error_status_never_falls_back() {
        let server = server_answering(500, "/fallback/status").await;
        let state = TlsFallback::new();
        let client = direct_client();
        let request = client.get(format!("{}/fallback/status", server.uri())).build().unwrap();
        let twins = AtomicUsize::new(0);

        let response = execute_with_fallback(&client, request, &state, || {
            twins.fetch_add(1, Ordering::SeqCst);
            Some(direct_client())
        })
        .await
        .expect("a 500 is a response, not a transport error");

        assert_eq!(response.status(), 500);
        assert_eq!(twins.load(Ordering::SeqCst), 0, "a status error must not reach the twin");
        assert!(!state.is_active());
    }

    #[tokio::test]
    async fn when_the_twin_fails_too_the_original_error_comes_back() {
        let state = TlsFallback::new();
        let original = unreachable_client();
        let request = original.get("http://fallback.invalid/x").build().unwrap();

        let err = execute_with_fallback(&original, request, &state, || Some(unreachable_client()))
            .await
            .expect_err("both paths fail");

        assert!(err.is_connect(), "the original connect error comes back, got: {err}");
        assert!(!state.is_active(), "a failing twin must not switch the session over");
    }

    #[tokio::test]
    async fn without_a_twin_the_original_error_comes_back() {
        let state = TlsFallback::new();
        let original = unreachable_client();
        let request = original.get("http://fallback.invalid/y").build().unwrap();
        let err = execute_with_fallback(&original, request, &state, || None).await.expect_err("no twin");
        assert!(err.is_connect());
        assert!(!state.is_active());
    }

    /// Dois pedidos que ligam o fallback juntos escrevem uma linha só.
    #[test]
    fn switching_on_writes_one_console_line() {
        let state = TlsFallback::new();
        let before = fallback_lines();
        assert!(state.switch_on());
        assert!(!state.switch_on());
        assert_eq!(fallback_lines(), before + 1);
    }

    #[test]
    fn only_roblox_hosts_fall_back() {
        let yes = [
            "https://auth.roblox.com/v1/x",
            "https://roblox.com/",
            "https://setup.rbxcdn.com/v",
            "https://GAMEJOIN.ROBLOX.COM./a",
        ];
        let no = [
            "https://api.multialt.net/v1",
            "https://discord.com/api",
            "https://notroblox.com/",
            "https://roblox.com.evil.net/",
        ];
        for url in yes {
            assert!(is_roblox_url(&reqwest::Url::parse(url).unwrap()), "{url}");
        }
        for url in no {
            assert!(!is_roblox_url(&reqwest::Url::parse(url).unwrap()), "{url}");
        }
    }

    /// O gêmeo sai do mesmo molde do cliente original: o join continua
    /// dizendo `Roblox/WinInet`, e quem não segue redirect continua sem seguir.
    #[test]
    fn each_client_kind_is_recognised() {
        for kind in ClientKind::ALL {
            let client = kind_builder(kind, false).build().unwrap();
            assert_eq!(kind_of(&client), Some(kind));
        }
        let odd = builder_with(CONNECT_TIMEOUT, Duration::from_secs(3)).build().unwrap();
        assert_eq!(kind_of(&odd), None, "a client of no known kind gets no twin");
        assert_eq!(kind_of(&crate::api::auth::build_client()), Some(ClientKind::NoRedirect));
    }

    #[tokio::test]
    async fn the_twin_of_the_join_client_still_says_roblox_wininet() {
        let join = builder_for(ClientKind::PlayerAgent).build().unwrap();
        let twin = twin_of(&join).expect("a known kind has a twin");
        let seen = http_user_agent_tests::agent_seen(&twin, "/ua-probe/join-twin").await;
        assert_eq!(seen.as_deref(), Some(PLAYER_USER_AGENT));
    }

    #[tokio::test]
    async fn the_twin_of_a_no_redirect_client_does_not_follow() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/redirect/from"))
            .respond_with(ResponseTemplate::new(302).insert_header("location", "/redirect/to"))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/redirect/to"))
            .respond_with(ResponseTemplate::new(200))
            .mount(&server)
            .await;
        let twin = twin_of(&builder_for(ClientKind::NoRedirect).build().unwrap()).unwrap();
        let response = twin.get(format!("{}/redirect/from", server.uri())).send().await.unwrap();
        assert_eq!(response.status(), 302);
    }
}

/// O ClientHello de cada caminho, medido num socket local (nada sai do PC):
/// o rustls do fallback manda a chave X25519MLKEM768, e o caminho normal
/// continua sendo outro TLS (o SChannel).
#[cfg(all(test, feature = "rustls-pq"))]
mod tls_fallback_clienthello_tests {
    use super::*;

    /// O primeiro registro TLS que o cliente manda para `www.roblox.com`.
    async fn client_hello(client_builder: reqwest::ClientBuilder) -> Vec<u8> {
        use std::io::Read;
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let reader = std::thread::spawn(move || {
            let (mut sock, _) = listener.accept().unwrap();
            sock.set_read_timeout(Some(std::time::Duration::from_secs(5))).unwrap();
            let mut buf = Vec::new();
            let mut chunk = [0u8; 65536];
            loop {
                let n = sock.read(&mut chunk).unwrap_or(0);
                if n == 0 {
                    break;
                }
                buf.extend_from_slice(&chunk[..n]);
                if buf.len() >= 5 && buf.len() >= 5 + u16::from_be_bytes([buf[3], buf[4]]) as usize {
                    break;
                }
            }
            buf
        });
        let client = client_builder
            .no_proxy()
            .resolve("www.roblox.com", std::net::SocketAddr::from(([127, 0, 0, 1], port)))
            .build()
            .unwrap();
        let _ = client.get(format!("https://www.roblox.com:{port}/")).send().await;
        reader.join().unwrap()
    }

    fn has_mlkem_share(hello: &[u8]) -> bool {
        // grupo 0x11ec (X25519MLKEM768) com a chave de 1216 bytes (0x04c0)
        hello.windows(4).any(|w| w == [0x11, 0xec, 0x04, 0xc0])
    }

    #[tokio::test]
    async fn the_fallback_hello_differs_from_the_normal_one() {
        let normal = client_hello(tls_builder(CONNECT_TIMEOUT, REQUEST_TIMEOUT, false)).await;
        let fallback = client_hello(tls_builder(CONNECT_TIMEOUT, REQUEST_TIMEOUT, true)).await;
        assert!(!normal.is_empty() && !fallback.is_empty());
        assert!(has_mlkem_share(&fallback), "the rustls hello carries the hybrid key share");
        assert_ne!(normal, fallback, "the normal path is still the system TLS");
    }
}

/// Auditoria T1 (08/12/2026): certificado recusado pelo Windows nunca aciona a
/// reserva, e ligada a reserva só os pedidos ao Roblox passam pelo rustls.
#[cfg(all(test, feature = "rustls-pq"))]
mod tls_fallback_certificate_tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    /// Erro de envio com a causa embaixo, como o reqwest entrega o do SChannel.
    #[derive(Debug)]
    struct Wrapped(std::io::Error);

    impl std::fmt::Display for Wrapped {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("error sending request")
        }
    }

    impl std::error::Error for Wrapped {
        fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
            Some(&self.0)
        }
    }

    /// O `native_tls::Error` pula o `io::Error` na cadeia: só o texto mostra o código.
    #[derive(Debug)]
    struct Opaque(String);

    impl std::fmt::Display for Opaque {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str(&self.0)
        }
    }

    impl std::error::Error for Opaque {}

    fn os_error(code: u32) -> std::io::Error {
        std::io::Error::from_raw_os_error(code as i32)
    }

    fn direct_client() -> reqwest::Client {
        reqwest::Client::builder().no_proxy().build().unwrap()
    }

    fn unreachable_client() -> reqwest::Client {
        let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let proxy = reqwest::Proxy::all(format!("http://127.0.0.1:{port}")).unwrap();
        reqwest::Client::builder().proxy(proxy).build().unwrap()
    }

    /// Cliente que leva `http://www.roblox.com/...` até o mock local (nada sai do PC).
    fn roblox_via(server: &MockServer) -> reqwest::Client {
        reqwest::Client::builder().proxy(reqwest::Proxy::http(server.uri()).unwrap()).build().unwrap()
    }

    async fn server_answering(at: &str) -> MockServer {
        let server = MockServer::start().await;
        Mock::given(method("GET")).and(path(at)).respond_with(ResponseTemplate::new(200)).mount(&server).await;
        server
    }

    #[test]
    fn every_windows_certificate_rejection_is_recognised() {
        for code in CERTIFICATE_REJECTIONS {
            assert!(is_certificate_rejection(&Wrapped(os_error(code))), "{code:#x}");
            let text = format!("The certificate was refused. (os error {})", code as i32);
            assert!(is_certificate_rejection(&Opaque(text)), "{code:#x} in the text");
        }
        for code in [0x8009_0325u32, 0x800B_0109, 0x8009_2010, 0x800B_0101, 0x8009_0328, 0x800B_010F, 0x8009_0322, 0x8009_6004, 0x800B_010A] {
            assert!(CERTIFICATE_REJECTIONS.contains(&code), "{code:#x} from the audit note");
        }
        // Rede, não certificado: conexão derrubada, recusada, tempo esgotado.
        for code in [10054u32, 10061, 10060] {
            assert!(!is_certificate_rejection(&Wrapped(os_error(code))), "{code}");
        }
        assert!(!is_certificate_rejection(&Opaque("client error (Connect)".into())));
    }

    #[tokio::test]
    async fn a_refused_certificate_never_falls_back_and_never_sticks() {
        let server = server_answering("/t1/cert").await;
        let state = TlsFallback::new();
        let spare = direct_client().get(format!("{}/t1/cert", server.uri())).build().unwrap();
        let twins = AtomicUsize::new(0);
        let first: Result<reqwest::Response, Wrapped> = Err(Wrapped(os_error(0x8009_0325)));

        let err = finish_with_fallback(first, |_| true, Some(spare), &state, || {
            twins.fetch_add(1, Ordering::SeqCst);
            Some(direct_client())
        })
        .await
        .expect_err("a refused certificate comes back as is");

        assert_eq!(err.0.raw_os_error(), Some(0x8009_0325u32 as i32));
        assert_eq!(twins.load(Ordering::SeqCst), 0, "the twin must not even be built");
        assert!(!state.is_active(), "a refused certificate must not switch the session over");
    }

    #[tokio::test]
    async fn a_dropped_connection_still_falls_back() {
        let server = server_answering("/t1/reset").await;
        let state = TlsFallback::new();
        let spare = direct_client().get(format!("{}/t1/reset", server.uri())).build().unwrap();
        let first: Result<reqwest::Response, Wrapped> = Err(Wrapped(os_error(10054)));

        let response = finish_with_fallback(first, |_| true, Some(spare), &state, || Some(direct_client()))
            .await
            .expect("a reset is a network failure: the twin answers");

        assert_eq!(response.status(), 200);
        assert!(state.is_active());
    }

    #[tokio::test]
    async fn once_on_only_roblox_requests_go_through_the_twin() {
        let server = server_answering("/t1/route").await;
        let state = TlsFallback::new();
        assert!(state.switch_on());

        // Outro host: o cliente original, nunca o gêmeo.
        let twins = AtomicUsize::new(0);
        let other = direct_client();
        let request = other.get(format!("{}/t1/route", server.uri())).build().unwrap();
        let response = execute_routed(&other, request, &state, || {
            twins.fetch_add(1, Ordering::SeqCst);
            Some(direct_client())
        })
        .await
        .unwrap();
        assert_eq!(response.status(), 200);
        assert_eq!(twins.load(Ordering::SeqCst), 0, "a non-Roblox request stays on the normal TLS");

        // Roblox: direto pelo gêmeo, sem tentar o caminho normal de novo.
        let original = unreachable_client();
        let request = original.get("http://www.roblox.com/t1/route").build().unwrap();
        let response = execute_routed(&original, request, &state, || Some(roblox_via(&server)))
            .await
            .expect("the twin carries the Roblox request");
        assert_eq!(response.status(), 200);
    }
}

/// T1 de verdade: um servidor TLS local com certificado autoassinado para
/// `www.roblox.com` (raiz desconhecida do Windows). O SChannel recusa, a recusa
/// é reconhecida como certificado, e a reserva não liga. O gêmeo rustls (com o
/// verificador do Windows) também recusa. Nada sai do PC.
#[cfg(all(test, feature = "rustls-pq", target_os = "windows"))]
pub(crate) mod tls_fallback_untrusted_server_tests {
    use super::*;

    // Certificado autoassinado só de teste (CN www.roblox.com, gerado para este
    // teste; nenhuma CA o conhece) e a chave dele, em DER.
    const UNTRUSTED_CERT: [u8; 424] = [
        0x30, 0x82, 0x01, 0xa4, 0x30, 0x82, 0x01, 0x4a, 0xa0, 0x03, 0x02, 0x01, 0x02, 0x02, 0x14, 0x2b, 0x9e, 0x24, 0x2c, 0xde,
        0x0e, 0x5f, 0x1b, 0x53, 0xc3, 0x5b, 0x75, 0x84, 0xc3, 0x74, 0x1e, 0x56, 0x58, 0xef, 0x96, 0x30, 0x0a, 0x06, 0x08, 0x2a,
        0x86, 0x48, 0xce, 0x3d, 0x04, 0x03, 0x02, 0x30, 0x19, 0x31, 0x17, 0x30, 0x15, 0x06, 0x03, 0x55, 0x04, 0x03, 0x0c, 0x0e,
        0x77, 0x77, 0x77, 0x2e, 0x72, 0x6f, 0x62, 0x6c, 0x6f, 0x78, 0x2e, 0x63, 0x6f, 0x6d, 0x30, 0x20, 0x17, 0x0d, 0x32, 0x36,
        0x31, 0x32, 0x30, 0x38, 0x31, 0x33, 0x35, 0x38, 0x35, 0x32, 0x5a, 0x18, 0x0f, 0x32, 0x31, 0x32, 0x36, 0x31, 0x31, 0x31,
        0x34, 0x31, 0x33, 0x35, 0x38, 0x35, 0x32, 0x5a, 0x30, 0x19, 0x31, 0x17, 0x30, 0x15, 0x06, 0x03, 0x55, 0x04, 0x03, 0x0c,
        0x0e, 0x77, 0x77, 0x77, 0x2e, 0x72, 0x6f, 0x62, 0x6c, 0x6f, 0x78, 0x2e, 0x63, 0x6f, 0x6d, 0x30, 0x59, 0x30, 0x13, 0x06,
        0x07, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01, 0x06, 0x08, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, 0x07, 0x03, 0x42,
        0x00, 0x04, 0x11, 0xe7, 0x89, 0x0b, 0xed, 0x2c, 0x0e, 0xf1, 0x7d, 0x45, 0xb1, 0x80, 0xaa, 0x48, 0xfa, 0x38, 0xf3, 0x0f,
        0x0c, 0xc9, 0x87, 0xfc, 0x2e, 0x7d, 0x70, 0x5d, 0x7f, 0xb1, 0x09, 0x59, 0x18, 0x1c, 0xc2, 0xce, 0x4a, 0xee, 0x96, 0xf1,
        0xc4, 0xca, 0x0f, 0x0a, 0x98, 0x82, 0xcd, 0xf7, 0x68, 0xb0, 0x2c, 0x9a, 0x80, 0xee, 0x03, 0x14, 0xb7, 0xbe, 0x47, 0xad,
        0xd3, 0x3e, 0x2b, 0xef, 0x65, 0xf5, 0xa3, 0x6e, 0x30, 0x6c, 0x30, 0x1d, 0x06, 0x03, 0x55, 0x1d, 0x0e, 0x04, 0x16, 0x04,
        0x14, 0x91, 0x1d, 0x36, 0x83, 0xa1, 0xd4, 0xc0, 0x79, 0x2f, 0xb5, 0xb7, 0xee, 0x6e, 0x52, 0x5d, 0x8e, 0x48, 0xd0, 0x03,
        0x46, 0x30, 0x1f, 0x06, 0x03, 0x55, 0x1d, 0x23, 0x04, 0x18, 0x30, 0x16, 0x80, 0x14, 0x91, 0x1d, 0x36, 0x83, 0xa1, 0xd4,
        0xc0, 0x79, 0x2f, 0xb5, 0xb7, 0xee, 0x6e, 0x52, 0x5d, 0x8e, 0x48, 0xd0, 0x03, 0x46, 0x30, 0x0f, 0x06, 0x03, 0x55, 0x1d,
        0x13, 0x01, 0x01, 0xff, 0x04, 0x05, 0x30, 0x03, 0x01, 0x01, 0xff, 0x30, 0x19, 0x06, 0x03, 0x55, 0x1d, 0x11, 0x04, 0x12,
        0x30, 0x10, 0x82, 0x0e, 0x77, 0x77, 0x77, 0x2e, 0x72, 0x6f, 0x62, 0x6c, 0x6f, 0x78, 0x2e, 0x63, 0x6f, 0x6d, 0x30, 0x0a,
        0x06, 0x08, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x04, 0x03, 0x02, 0x03, 0x48, 0x00, 0x30, 0x45, 0x02, 0x20, 0x31, 0x28, 0x62,
        0xc5, 0x60, 0x48, 0xc9, 0xa1, 0xa3, 0x6d, 0x66, 0xd5, 0x49, 0x59, 0xf5, 0x47, 0xf2, 0x35, 0x69, 0x59, 0xef, 0xbf, 0xfe,
        0x3c, 0xe1, 0xb1, 0x73, 0x12, 0x7a, 0x97, 0xdd, 0xb2, 0x02, 0x21, 0x00, 0x8c, 0xc2, 0x25, 0xaf, 0x8a, 0x30, 0xf3, 0xdf,
        0xdf, 0xcf, 0x56, 0xe8, 0x3e, 0x53, 0x8a, 0x7c, 0xfa, 0xe2, 0x89, 0x95, 0x34, 0x3d, 0xc2, 0x78, 0x41, 0x64, 0x1b, 0x13,
        0x8d, 0x44, 0xef, 0x82,
    ];
    const UNTRUSTED_KEY: [u8; 138] = [
        0x30, 0x81, 0x87, 0x02, 0x01, 0x00, 0x30, 0x13, 0x06, 0x07, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01, 0x06, 0x08, 0x2a,
        0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, 0x07, 0x04, 0x6d, 0x30, 0x6b, 0x02, 0x01, 0x01, 0x04, 0x20, 0x08, 0x70, 0x92, 0x48,
        0x9f, 0xb3, 0xaa, 0x15, 0xaa, 0x00, 0x41, 0x00, 0x4d, 0x43, 0x53, 0xb9, 0x4f, 0xed, 0x24, 0x46, 0x93, 0x9a, 0x1c, 0xb3,
        0xf9, 0xa9, 0xa4, 0x6f, 0x29, 0x66, 0x9d, 0x4f, 0xa1, 0x44, 0x03, 0x42, 0x00, 0x04, 0x11, 0xe7, 0x89, 0x0b, 0xed, 0x2c,
        0x0e, 0xf1, 0x7d, 0x45, 0xb1, 0x80, 0xaa, 0x48, 0xfa, 0x38, 0xf3, 0x0f, 0x0c, 0xc9, 0x87, 0xfc, 0x2e, 0x7d, 0x70, 0x5d,
        0x7f, 0xb1, 0x09, 0x59, 0x18, 0x1c, 0xc2, 0xce, 0x4a, 0xee, 0x96, 0xf1, 0xc4, 0xca, 0x0f, 0x0a, 0x98, 0x82, 0xcd, 0xf7,
        0x68, 0xb0, 0x2c, 0x9a, 0x80, 0xee, 0x03, 0x14, 0xb7, 0xbe, 0x47, 0xad, 0xd3, 0x3e, 0x2b, 0xef, 0x65, 0xf5,
    ];
    /// Sobe um servidor TLS que aceita conexões até o teste acabar.
    pub(crate) fn untrusted_server() -> u16 {
        use rustls_pq::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
        let provider = std::sync::Arc::new(rustls_pq::crypto::aws_lc_rs::default_provider());
        let config = rustls_pq::ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(
                vec![CertificateDer::from(UNTRUSTED_CERT.to_vec())],
                PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(UNTRUSTED_KEY.to_vec())),
            )
            .unwrap();
        let config = std::sync::Arc::new(config);
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let config = config.clone();
                std::thread::spawn(move || {
                    let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(5)));
                    let Ok(conn) = rustls_pq::ServerConnection::new(config) else { return };
                    let mut tls = rustls_pq::StreamOwned::new(conn, stream);
                    let mut buf = [0u8; 1024];
                    let _ = std::io::Read::read(&mut tls, &mut buf);
                });
            }
        });
        port
    }

    #[tokio::test]
    async fn an_untrusted_certificate_is_refused_and_the_fallback_stays_off() {
        let port = untrusted_server();
        let at = std::net::SocketAddr::from(([127, 0, 0, 1], port));
        let normal = tls_builder(CONNECT_TIMEOUT, REQUEST_TIMEOUT, false)
            .no_proxy()
            .resolve("www.roblox.com", at)
            .build()
            .unwrap();
        let url = format!("https://www.roblox.com:{port}/t1");

        let err = normal.get(&url).send().await.expect_err("SChannel must refuse an unknown root");
        assert!(err.is_connect(), "reqwest reports it as a connect error: {err:?}");
        assert!(is_certificate_rejection(&err), "the refusal is seen as a certificate: {err:?}");

        let state = TlsFallback::new();
        let twin = tls_builder(CONNECT_TIMEOUT, REQUEST_TIMEOUT, true).no_proxy().resolve("www.roblox.com", at).build().unwrap();
        let tries = std::sync::atomic::AtomicUsize::new(0);
        let request = normal.get(&url).build().unwrap();
        let result = execute_with_fallback(&normal, request, &state, || {
            tries.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Some(twin.clone())
        })
        .await;
        assert!(result.is_err());
        assert_eq!(tries.load(std::sync::atomic::Ordering::SeqCst), 0, "no twin for a refused certificate");
        assert!(!state.is_active());

        // O gêmeo, sozinho, também recusa: confia no mesmo que o Windows.
        let twin_err = twin.get(&url).send().await.expect_err("the platform verifier refuses it too");
        assert!(twin_err.is_connect(), "{twin_err:?}");
    }
}

/// Auditoria T1-c (08/12/2026): o gêmeo rustls é montado uma vez por molde (e
/// por par de tetos) e reaproveitado, não um por pedido — no download de build,
/// cada pacote montaria o seu.
#[cfg(all(test, feature = "rustls-pq"))]
mod tls_fallback_shared_twin_tests {
    use super::*;

    #[test]
    fn one_rustls_twin_per_kind_is_built_and_reused() {
        let _ = fallback_test_support::take_twin_builds();
        let download = builder_for(ClientKind::BuildDownload).build().unwrap();
        for _ in 0..3 {
            assert!(twin_of(&download).is_some());
        }
        for _ in 0..3 {
            assert!(shared_twin_with(Duration::from_secs(7), Duration::from_secs(13)).is_some());
        }
        assert!(
            fallback_test_support::take_twin_builds() <= 2,
            "the build download and the short-timeout client each build their twin once"
        );
    }

    #[test]
    fn the_shared_twin_keeps_the_settings_of_its_kind() {
        for kind in ClientKind::ALL {
            let client = builder_for(kind).build().unwrap();
            let twin = twin_of(&client).expect("every known kind has a twin");
            let fresh = kind_builder(kind, true).build().unwrap();
            assert_eq!(format!("{twin:?}"), format!("{fresh:?}"), "{kind:?}");
        }
        let twin = shared_twin_with(Duration::from_secs(7), Duration::from_secs(13)).unwrap();
        let fresh = twin_builder_with(Duration::from_secs(7), Duration::from_secs(13)).build().unwrap();
        assert_eq!(format!("{twin:?}"), format!("{fresh:?}"));
    }
}

/// Auditoria T1-c (08/12/2026): nenhum envio novo ao Roblox fica fora da
/// reserva de TLS. Varre o código de produção (`src/`, sem comentários nem
/// módulos de teste) atrás de envio cru — `.send()`, `.execute(` e
/// `reqwest::get(` — e exige que cada arquivo com envio cru esteja na lista
/// abaixo, com a contagem e o motivo. Envio ao Roblox entra por
/// `cookie_rotation::send`, [`send`], [`send_with_twin`] ou [`execute`], que
/// não são crus. A lista pega também o pedido cuja URL chega por parâmetro
/// (nenhum `roblox.com` no arquivo); o preço é que um envio novo a outro host
/// (Discord, licença) também para aqui, e entra com uma linha revisada.
#[cfg(test)]
mod roblox_send_guard_tests {
    /// (arquivo sob `src/`, envios crus, por que não é pedido ao Roblox ou por
    /// que fica fora da reserva de propósito).
    const RAW_SENDS: &[(&str, usize, &str)] = &[
        ("api/discord_status.rs", 2, "Discord: live status message (post and edit)"),
        ("api/discord_webhook.rs", 1, "Discord: webhook alerts"),
        ("api/http_client.rs", 7, "the fallback router itself (normal client, rustls twin, free build)"),
        ("api/roblox_status.rs", 1, "api.status.io (Roblox status page host), not a Roblox server"),
        ("api/secure_dns.rs", 1, "DNS over HTTPS providers"),
        ("chromium/cdp.rs", 1, "the local Chrome DevTools listing on 127.0.0.1"),
        ("chromium/download.rs", 2, "Chrome for Testing download (Google)"),
        ("commands/announcements.rs", 1, "MultiAlt's own announcements server"),
        (
            "commands/diagnostics.rs",
            2,
            "Reaching Roblox: the normal path on purpose (it is what the check measures) and the rustls twin itself",
        ),
        ("license/client.rs", 1, "MultiAlt licence server (stays on the system TLS)"),
        ("license/e2e_tests.rs", 1, "licence end-to-end test (ignored, private): the admin calls of the local test Worker, never a Roblox host"),
        ("phone_remote/relay.rs", 1, "the license server (TURN credentials for the phone remote), not Roblox"),
        ("phone_remote/push.rs", 1, "browser push services (Web Push) on a fixed list of hosts; not Roblox"),
        ("python/runs.rs", 1, "not HTTP: the Python run executor"),
        ("python/runtime.rs", 1, "portable Python download"),
    ];

    const PATTERNS: [&str; 3] = [".send()", ".execute(", "reqwest::get("];

    /// O código de produção: tira linhas de comentário e o item que segue um
    /// `#[cfg(test)]` / `#[cfg(all(test, ...))]` (contando chaves).
    fn production_code(source: &str) -> String {
        let mut out = String::new();
        let mut lines = source.lines();
        while let Some(line) = lines.next() {
            let trimmed = line.trim_start();
            if trimmed.starts_with("//") {
                continue;
            }
            let compact: String = trimmed.chars().filter(|c| !c.is_whitespace()).collect();
            if compact.starts_with("#[cfg(test)]") || compact.starts_with("#[cfg(all(test") {
                let mut depth = 0i32;
                let mut opened = false;
                for item in lines.by_ref() {
                    for c in item.chars() {
                        match c {
                            '{' => {
                                depth += 1;
                                opened = true;
                            }
                            '}' => depth -= 1,
                            _ => {}
                        }
                    }
                    let one_liner = !opened && item.trim_end().ends_with(';');
                    if (opened && depth <= 0) || one_liner {
                        break;
                    }
                }
                continue;
            }
            out.push_str(line);
            out.push('\n');
        }
        out
    }

    fn raw_sends() -> std::collections::BTreeMap<String, usize> {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut found = std::collections::BTreeMap::new();
        let mut stack = vec![root.clone()];
        while let Some(dir) = stack.pop() {
            for entry in std::fs::read_dir(&dir).unwrap().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    stack.push(path);
                    continue;
                }
                if path.extension().and_then(|e| e.to_str()) != Some("rs") {
                    continue;
                }
                let code = production_code(&std::fs::read_to_string(&path).unwrap());
                let count: usize = PATTERNS.iter().map(|p| code.matches(p).count()).sum();
                if count > 0 {
                    let rel = path.strip_prefix(&root).unwrap().to_string_lossy().replace(std::path::MAIN_SEPARATOR, "/");
                    found.insert(rel, count);
                }
            }
        }
        found
    }

    #[test]
    fn every_raw_send_is_on_the_reviewed_list() {
        let found = raw_sends();
        // Só os arquivos que existem nesta árvore: a exportação para o
        // repositório aberto tira os privados (Discord, Python), e a lista
        // revisada é a mesma nas duas (check:open, 08/12/2026).
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let allowed: std::collections::BTreeMap<String, usize> = RAW_SENDS
            .iter()
            .filter(|(file, _, _)| root.join(file).exists())
            .map(|(file, count, _)| (file.to_string(), *count))
            .collect();
        assert_eq!(
            found, allowed,
            "a raw send changed. A request to Roblox goes through cookie_rotation::send, http_client::send, \
             send_with_twin or execute (the TLS fallback); a request to another host is added to RAW_SENDS with its reason"
        );
    }

    #[test]
    fn the_scanner_skips_comments_and_test_modules() {
        let source = "fn a() { c.get(u).send(); }\n// x.send()\n#[cfg(test)]\nmod t {\n    fn b() { c.send(); }\n}\n#[cfg(all(test, feature = \"x\"))]\nuse y::send;\nfn d() { e.execute(r); }\n";
        let code = production_code(source);
        assert_eq!(code.matches(".send()").count(), 1, "{code}");
        assert_eq!(code.matches(".execute(").count(), 1, "{code}");
    }
}

/// Decisão do dono (20/12/2026): os pedidos do app ao Roblox com o cookie da
/// conta saem como os do navegador, para não se destacarem de quem joga pelo
/// site. A regra de 06/12 ("só `MultiAlt/versão`") valia para o resto.
#[cfg(test)]
mod roblox_web_identity_tests {
    use super::*;

    fn request(url: &str, cookie: bool) -> reqwest::Request {
        let mut builder = reqwest::Client::new().post(url);
        if cookie {
            builder = builder.header("cookie", ".ROBLOSECURITY=x");
        }
        builder.build().unwrap()
    }

    fn header<'a>(request: &'a reqwest::Request, name: &str) -> Option<&'a str> {
        request.headers().get(name).and_then(|v| v.to_str().ok())
    }

    #[test]
    fn a_request_with_the_cookie_to_roblox_looks_like_the_site_in_chrome() {
        for url in ["https://auth.roblox.com/v1/authentication-ticket/", "https://apis.roblox.com/x", "https://www.roblox.com/y"] {
            let mut req = request(url, true);
            apply_roblox_web_identity(&mut req);
            assert_eq!(header(&req, "user-agent"), Some(ROBLOX_WEB_USER_AGENT), "{url}");
            assert!(ROBLOX_WEB_USER_AGENT.contains("Chrome/") && ROBLOX_WEB_USER_AGENT.contains("Windows NT 10.0"), "a current Chrome on Windows");
            assert_eq!(header(&req, "origin"), Some("https://www.roblox.com"), "{url}");
            assert_eq!(header(&req, "referer"), Some("https://www.roblox.com/"), "{url}");
            assert_eq!(header(&req, "accept"), Some("application/json, text/plain, */*"), "{url}");
        }
    }

    /// Achado 3 da auditoria (21/12/2026): `gamejoin.roblox.com` responde ao player do
    /// Roblox (`Roblox/WinInet`, MUST na spec B09 §2.1 para os dois joins), e quem o chama
    /// pelo navegador destoa. O pedido vai sem agente de navegador, sem `Origin` e sem
    /// `Referer`: o cliente do join põe o dele.
    #[test]
    fn the_join_endpoint_is_left_to_the_player_agent() {
        for url in [
            "https://gamejoin.roblox.com/v1/join-game-instance",
            "https://gamejoin.roblox.com/v1/join-game",
            "https://GAMEJOIN.roblox.com./v1/join-game",
        ] {
            let mut req = request(url, true);
            apply_roblox_web_identity(&mut req);
            assert_eq!(header(&req, "user-agent"), None, "{url}");
            assert_eq!(header(&req, "origin"), None, "{url}");
            assert_eq!(header(&req, "referer"), None, "{url}");
            assert_eq!(header(&req, "accept"), None, "{url}");
        }
        // o cliente do join é o do player: é ele que põe `Roblox/WinInet` no envio
        assert_eq!(PLAYER_USER_AGENT, "Roblox/WinInet");
    }

    /// Achado 4 (21/12/2026): o número do Chrome mora num lugar só (`chrome_major!`) e acompanha
    /// o estável (159 em 17/12/2026, chromereleases.googleblog.com). Ao subir, troque o número lá
    /// e este mínimo.
    #[test]
    fn the_chrome_version_is_the_current_stable_and_lives_in_one_place() {
        const OLDEST_ACCEPTED: u32 = 159;
        let major: u32 = ROBLOX_WEB_USER_AGENT
            .split("Chrome/")
            .nth(1)
            .and_then(|rest| rest.split('.').next())
            .and_then(|n| n.parse().ok())
            .expect("a Chrome/<major> in the agent");
        assert!(major >= OLDEST_ACCEPTED, "Chrome/{major} is older than the stable of 17/12/2026");
        let source = include_str!("http_client.rs");
        let production = source.split("#[cfg(test)]").next().unwrap();
        assert_eq!(production.matches("Chrome/").count(), 1, "the version must be written once");
    }

    #[test]
    fn what_the_caller_already_set_is_kept() {
        let mut req = reqwest::Client::new()
            .post("https://auth.roblox.com/v1/x")
            .header("cookie", ".ROBLOSECURITY=x")
            .header("referer", "https://www.roblox.com/games/1/x")
            .header("accept", "text/html")
            .header("origin", "https://www.roblox.com")
            .build()
            .unwrap();
        apply_roblox_web_identity(&mut req);
        assert_eq!(header(&req, "referer"), Some("https://www.roblox.com/games/1/x"));
        assert_eq!(header(&req, "accept"), Some("text/html"));
        assert_eq!(req.headers().get_all("origin").iter().count(), 1);
    }

    #[test]
    fn the_rest_keeps_its_own_agent() {
        // sem cookie, outro host, o CDN do Roblox (download de build)
        for (url, cookie) in [
            ("https://auth.roblox.com/v1/x", false),
            ("https://api.multialt.net/v1/x", true),
            ("https://api.github.com/repos/x", true),
            ("https://setup.rbxcdn.com/x.zip", true),
            ("https://notroblox.com/x", true),
        ] {
            let mut req = request(url, cookie);
            apply_roblox_web_identity(&mut req);
            assert_eq!(header(&req, "user-agent"), None, "{url} cookie={cookie}");
            assert_eq!(header(&req, "origin"), None, "{url}");
            assert_eq!(header(&req, "referer"), None, "{url}");
        }
    }

    /// O funil: tudo que o app manda ao Roblox passa por `execute` ou
    /// `send_with_twin` (o teste de envios crus garante); os dois aplicam.
    #[test]
    fn both_sending_doors_apply_the_identity() {
        let source = include_str!("http_client.rs");
        let body_of = |name: &str| {
            let at = source.find(name).expect(name);
            let rest = &source[at..];
            let end = rest.find("\n}\n").unwrap();
            rest[..end].to_string()
        };
        assert!(body_of("pub(crate) async fn execute(").contains("apply_roblox_web_identity("));
        assert!(body_of("pub(crate) async fn send_with_twin(").contains("apply_roblox_web_identity("));
    }
}
