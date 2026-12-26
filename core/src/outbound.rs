//! Address checks are applied to concrete connection addresses, after DNS.
use crate::*;
use ipnet::IpNet;
use std::net::IpAddr;
pub fn public_address(ip: IpAddr) -> bool {
    static SPECIAL: LazyLock<Vec<IpNet>> = LazyLock::new(|| {
        "0.0.0.0/8 100.64.0.0/10 192.0.0.0/24 192.0.2.0/24 192.88.99.0/24 198.18.0.0/15 198.51.100.0/24 203.0.113.0/24 240.0.0.0/4 ::/96 64:ff9b::/96 64:ff9b:1::/48 100::/64 2001::/23 2001:db8::/32 2002::/16 3fff::/20 fec0::/10"
            .split_whitespace()
            .map(|s| s.parse().unwrap())
            .collect()
    });
    let ip = ip.to_canonical();
    if ip.is_loopback()
        || ip.is_multicast()
        || ip.is_unspecified()
        || SPECIAL.iter().any(|net| net.contains(&ip))
    {
        return false;
    }
    match ip {
        IpAddr::V4(v) => !(v.is_private() || v.is_link_local() || v.is_broadcast()),
        IpAddr::V6(v) => !(v.is_unique_local() || v.is_unicast_link_local()),
    }
}

pub fn public_host(url: &url::Url) -> bool {
    match url.host() {
        Some(url::Host::Ipv4(v)) => public_address(v.into()),
        Some(url::Host::Ipv6(v)) => public_address(v.into()),
        Some(url::Host::Domain(v)) => {
            let s = v.trim_end_matches('.');
            s.contains('.') && !s.ends_with(".localhost") && !s.ends_with(".local")
        }
        _ => false,
    }
}
use http_body_util::BodyExt as _;
use hyper_util::rt::TokioIo;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::{
    ClientConfig, RootCertStore,
    client::WebPkiServerVerifier,
    pki_types::{CertificateDer, ServerName, UnixTime},
};
use std::io::Read;
use std::net::SocketAddr;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpStream;
use tokio::time::timeout;
use url::Url;
pub trait Socket: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Socket for T {}
pub type Channel = Box<dyn Socket>;

#[derive(Default, Clone)]
pub struct Destinations {
    pub allowed: HashSet<String>,
    media: bool,
    pub allow_self_signed: bool,
}

pub struct Remote {
    pub status: u16,
    pub data: Vec<u8>,
    pub headers: HeaderMap,
}

impl Remote {
    pub fn ok(&self) -> bool {
        (200..300).contains(&self.status)
    }

    pub fn bytes(self) -> Result<Vec<u8>> {
        if self.ok() {
            Ok(self.data)
        } else {
            Err(remote_error())
        }
    }

    pub fn json(self) -> Result<J> {
        strict(self.bytes()?).map_err(|_| remote_error())
    }
}

pub fn remote_error() -> Fault {
    fault(
        502,
        "remote_error",
        "Remote service did not return a valid response.",
    )
}

pub fn denied() -> Fault {
    invalid("Destination is not permitted.")
}

pub fn read_limit(src: impl Read, limit: usize) -> Result<Vec<u8>> {
    let mut data = Vec::new();
    src.take(limit as u64 + 1).read_to_end(&mut data)?;
    if data.len() > limit {
        return Err(too_big());
    }
    Ok(data)
}

pub fn run_async<T>(future: impl Future<Output = Result<T>>) -> Result<T> {
    if let Ok(rt) = tokio::runtime::Handle::try_current() {
        rt.block_on(future)
    } else {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?
            .block_on(future)
    }
}

pub fn host_port(host: &str, port: u16) -> String {
    if host.contains(':') && !host.starts_with('[') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    }
    .to_ascii_lowercase()
}

pub fn host_str(to: &Url) -> &str {
    to.host_str().unwrap_or_default().trim_matches(['[', ']'])
}

pub fn local_ip(ip: IpAddr) -> bool {
    let addr = ip.to_canonical();
    addr.is_loopback()
        || match addr {
            IpAddr::V4(v) => v.is_private(),
            IpAddr::V6(v) => v.is_unique_local(),
        }
}

pub fn parse_authority(raw: &str) -> Option<(String, u16)> {
    let s = raw.parse::<axum::http::uri::Authority>().ok()?;
    let host = s.host().trim_matches(['[', ']']);
    if host.is_empty() || raw.contains(['@', '%']) {
        return None;
    }
    Some((host.to_ascii_lowercase(), s.port_u16().filter(|n| *n > 0)?))
}

impl Unit<'_> {
    pub fn outbound(&self) -> Result<Destinations> {
        let mut d = Destinations::default();
        let a = self.one(
            "SELECT local_webhook_notifications_allowlist AS \
             hosts,allow_standard_users_local_webhooks AS global FROM admin LIMIT 1",
            vec![],
        )?;
        if self.uid != 1 && !a["global"].yes() {
            return Ok(d);
        }
        let hosts = std::env::var("SSRF_ALLOWLIST").unwrap_or_else(|_| a["hosts"].text());
        for raw in hosts.split(|c: char| c == ',' || c == ';' || c.is_whitespace()) {
            if let Some((host, port)) = parse_authority(raw) {
                d.allowed.insert(host_port(&host, port));
            }
        }
        Ok(d)
    }
}

impl Destinations {
    pub fn media() -> Self {
        Self {
            media: true,
            ..Default::default()
        }
    }

    pub fn specific_host(&self, raw: &str) -> bool {
        Url::parse(raw).is_ok_and(|to| {
            to.port_or_known_default()
                .is_some_and(|port| self.allowed.contains(&host_port(host_str(&to), port)))
        })
    }

    pub fn permits(&self, raw: &str) -> bool {
        if raw.len() > 4096 || !web_url(raw) {
            return false;
        }
        let Ok(to) = Url::parse(raw) else {
            return false;
        };
        if to.fragment().is_some()
            || to
                .port_or_known_default()
                .is_none_or(|p| p == 0 || self.media && p != 443 && p != 80)
        {
            return false;
        }
        if self.specific_host(raw) {
            return true;
        }
        let host = host_str(&to).trim_end_matches('.');
        !host.is_empty()
            && !host.ends_with(".localhost")
            && host != "localhost"
            && host.parse().map(public_address).unwrap_or(true)
    }

    pub async fn addresses(&self, host: &str, port: u16) -> Result<Vec<SocketAddr>> {
        if host.is_empty()
            || host.contains('%')
            || port == 0
            || self.media && !matches!(port, 443 | 80)
        {
            return Err(denied());
        }
        let local = self.allowed.contains(&host_port(host, port));
        let mut addrs = vec![];
        for addr in tokio::net::lookup_host((host, port))
            .await
            .map_err(|_| remote_error())?
        {
            let ip = addr.ip().to_canonical();
            if !(public_address(ip) || local && local_ip(ip)) {
                return Err(denied());
            }
            let addr = SocketAddr::new(ip, port);
            if !addrs.contains(&addr) {
                addrs.push(addr)
            }
        }
        if addrs.is_empty() {
            return Err(denied());
        }
        Ok(addrs)
    }

    async fn connect(&self, to: &Url) -> Result<Channel> {
        let host = host_str(to);
        let port = to.port_or_known_default().ok_or_else(denied)?;
        let via = proxy_for(to)?;
        if let Some(proxy) = &via
            && to.scheme() == "https"
            && service_dns(host, port, proxy.scheme())
        {
            return tunnel(proxy, host, port).await;
        }
        for addr in self.addresses(host, port).await? {
            let open = async {
                if let Some(proxy) = &via {
                    tunnel(proxy, &addr.ip().to_string(), addr.port()).await
                } else {
                    TcpStream::connect(addr)
                        .await
                        .map(|c| Box::new(c) as Channel)
                        .map_err(|_| remote_error())
                }
            };
            if let Ok(Ok(stream)) = timeout(Duration::from_secs(5), open).await {
                return Ok(stream);
            }
        }
        Err(remote_error())
    }

    async fn send(
        &self,
        method: &str,
        to: &Url,
        headers: &[(String, String)],
        body: Vec<u8>,
        limit: usize,
    ) -> Result<Remote> {
        if !self.permits(to.as_str()) {
            return Err(denied());
        }
        let mut stream = timeout(Duration::from_secs(10), self.connect(to))
            .await
            .map_err(|_| remote_error())??;
        if to.scheme() == "https" {
            let accept = self.allow_self_signed && self.specific_host(to.as_str());
            stream = tls_channel(stream, host_str(to), accept).await?;
        }
        let (mut client, conn) = hyper::client::conn::http1::Builder::new()
            .max_buf_size(64 << 10)
            .handshake::<_, Body>(TokioIo::new(stream))
            .await
            .map_err(|_| remote_error())?;
        let driver = tokio::spawn(conn);
        let mut request = hyper::Request::builder()
            .method(method)
            .uri(&to[url::Position::BeforePath..url::Position::AfterQuery])
            .header(header::HOST, to.authority())
            .header(header::USER_AGENT, format!("Wallos/{VERSION}"))
            .header(header::CONNECTION, "close");
        for (k, v) in headers {
            if matches!(
                k.to_ascii_lowercase().as_str(),
                "host"
                    | "connection"
                    | "content-length"
                    | "transfer-encoding"
                    | "proxy-authorization"
                    | "proxy-connection"
                    | "upgrade"
                    | "trailer"
                    | "user-agent"
            ) {
                continue;
            }
            request = request.header(k, v);
        }
        let req = request.body(Body::from(body)).map_err(|_| denied())?;
        let resp = client.send_request(req).await.map_err(|_| remote_error())?;
        let (head, mut body) = resp.into_parts();
        let mut data = vec![];
        while let Some(frame) = body.frame().await {
            if let Ok(chunk) = frame.map_err(|_| remote_error())?.into_data() {
                if chunk.len() > limit - data.len() {
                    return Err(remote_error());
                }
                data.extend_from_slice(&chunk)
            }
        }
        driver.abort();
        if head
            .headers
            .get(header::CONTENT_ENCODING)
            .is_some_and(|s| s == "gzip")
        {
            data = read_limit(flate2::read::GzDecoder::new(data.as_slice()), limit)
                .map_err(|_| remote_error())?
        }
        Ok(Remote {
            status: head.status.as_u16(),
            data,
            headers: head.headers,
        })
    }

    pub fn request(
        &self,
        method: &str,
        raw: &str,
        headers: &[(String, String)],
        body: Vec<u8>,
        limit: usize,
        seconds: u64,
    ) -> Result<Remote> {
        if !self.permits(raw) {
            return Err(denied());
        }
        let mut to = Url::parse(raw).map_err(|_| denied())?;
        run_async(async {
            timeout(Duration::from_secs(seconds), async {
                let mut res = self.send(method, &to, headers, body, limit).await?;
                if self.media && method == "GET" && headers.is_empty() {
                    for _ in 0..3 {
                        if !matches!(res.status, 301 | 302 | 303 | 307 | 308) {
                            break;
                        }
                        let loc = res
                            .headers
                            .get(header::LOCATION)
                            .and_then(|v| v.to_str().ok())
                            .ok_or_else(denied)?;
                        let next = to.join(loc).map_err(|_| denied())?;
                        if to.scheme() == "https" && next.scheme() != "https" {
                            return Err(denied());
                        }
                        to = next;
                        res = self.send("GET", &to, &[], vec![], limit).await?;
                    }
                }
                Ok(res)
            })
            .await
            .map_err(|_| remote_error())?
        })
    }

    pub fn fetch(&self, raw: &str, max: usize) -> Result<Vec<u8>> {
        self.request("GET", raw, &[], vec![], max, 15)?.bytes()
    }
}

static ROOTS: LazyLock<Arc<RootCertStore>> = LazyLock::new(|| {
    let mut roots = RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    roots.add_parsable_certificates(rustls_native_certs::load_native_certs().certs);
    Arc::new(roots)
});
/// Optional private notification certificate. Use the explicitly allowed
/// endpoint's self-signed leaf as a local anchor, retaining hostname, expiry
/// and handshake signature checks. Never applies to the deployment proxy.
#[derive(Debug)]
struct LocalCert(Arc<WebPkiServerVerifier>);
impl ServerCertVerifier for LocalCert {
    fn verify_server_cert(
        &self,
        end: &CertificateDer<'_>,
        chain: &[CertificateDer<'_>],
        server: &ServerName<'_>,
        ocsp: &[u8],
        time: UnixTime,
    ) -> std::result::Result<ServerCertVerified, rustls::Error> {
        let verdict = self.0.verify_server_cert(end, chain, server, ocsp, time);
        if verdict.is_ok() || !chain.is_empty() {
            return verdict;
        }
        let mut local = RootCertStore::empty();
        local.add(end.clone().into_owned())?;
        let Ok(verifier) =
            WebPkiServerVerifier::builder_with_provider(Arc::new(local), TLS_PROVIDER.clone())
                .build()
        else {
            return verdict;
        };
        verifier.verify_server_cert(end, chain, server, ocsp, time)
    }

    fn verify_tls12_signature(
        &self,
        msg: &[u8],
        cert: &CertificateDer<'_>,
        sig: &rustls::DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        self.0.verify_tls12_signature(msg, cert, sig)
    }

    fn verify_tls13_signature(
        &self,
        msg: &[u8],
        cert: &CertificateDer<'_>,
        sig: &rustls::DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        self.0.verify_tls13_signature(msg, cert, sig)
    }

    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        self.0.supported_verify_schemes()
    }
}
static TLS_PROVIDER: LazyLock<Arc<rustls::crypto::CryptoProvider>> =
    LazyLock::new(|| Arc::new(rustls::crypto::aws_lc_rs::default_provider()));
pub async fn tls_channel(stream: Channel, host: &str, local: bool) -> Result<Channel> {
    let mut cfg = ClientConfig::builder_with_provider(TLS_PROVIDER.clone())
        .with_safe_default_protocol_versions()
        .map_err(|_| remote_error())?
        .with_root_certificates(ROOTS.clone())
        .with_no_client_auth();
    if local {
        let standard =
            WebPkiServerVerifier::builder_with_provider(ROOTS.clone(), TLS_PROVIDER.clone())
                .build()
                .map_err(|_| remote_error())?;
        cfg.dangerous()
            .set_certificate_verifier(Arc::new(LocalCert(standard)))
    }
    let server = ServerName::try_from(host.to_owned()).map_err(|_| denied())?;
    let socket = tokio_rustls::TlsConnector::from(Arc::new(cfg))
        .connect(server, stream)
        .await
        .map_err(|_| remote_error())?;
    Ok(Box::new(socket))
}
