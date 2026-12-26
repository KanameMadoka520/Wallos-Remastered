//! Deployment proxies. User destinations are always resolved, validated,
//! and pinned before a CONNECT tunnel. The origin hostname remains the SNI.
use crate::*;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use std::net::{IpAddr, Ipv4Addr};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use url::Url;
fn bypass(to: &Url, list: &str) -> bool {
    let host = host_str(to).trim_end_matches('.');
    let ip = host.parse::<IpAddr>().ok();
    if host == "localhost" || ip.is_some_and(|ip| ip.is_loopback()) {
        return true;
    }
    for raw in list.split(',') {
        let pattern = raw.trim().to_ascii_lowercase();
        let p = pattern.as_str();
        if p == "*" {
            return true;
        }
        if let Some(ip) = ip
            && let Ok(net) = p.parse::<ipnet::IpNet>()
            && net.contains(&ip)
        {
            return true;
        }
        let domain = if let Some((key, port)) = parse_authority(p) {
            if to.port_or_known_default() != Some(port) {
                continue;
            }
            key
        } else {
            p.trim_matches(['[', ']']).to_owned()
        };
        let suffix = domain
            .trim_start_matches('*')
            .trim_start_matches('.')
            .trim_end_matches('.');
        if !suffix.is_empty()
            && (host == suffix && !domain.starts_with(['.', '*'])
                || host.ends_with(&format!(".{suffix}")))
        {
            return true;
        }
    }
    false
}
// Match the existing deployment contract. Uppercase variables are often
// injected by a host or CI and must not silently reroute account traffic.
pub fn proxy_for(to: &Url) -> Result<Option<Url>> {
    let mut value = env("http_proxy", &env("all_proxy", ""));
    if to.scheme() == "https" {
        value = env("https_proxy", &value)
    }
    if value.is_empty() {
        return Ok(None);
    }
    if !value.contains("://") {
        value.insert_str(0, "http://")
    }
    let via = Url::parse(&value).map_err(|_| denied())?;
    if via.host().is_none()
        || via.query().is_some()
        || via.fragment().is_some()
        || !matches!(via.path(), "" | "/")
        || via.port() == Some(0)
        || !matches!(
            via.scheme(),
            "http" | "https" | "socks4" | "socks4a" | "socks5" | "socks5h"
        )
    {
        return Err(denied());
    }
    if bypass(to, &env("no_proxy", "")) {
        return Ok(None);
    }
    Ok(Some(via))
}

pub fn service_dns(host: &str, port: u16, kind: &str) -> bool {
    port == 443
        && !matches!(kind, "socks4" | "socks5")
        && matches!(
            host,
            "raw.githubusercontent.com"
                | "api.github.com"
                | "cdn.jsdelivr.net"
                | "api.telegram.org"
                | "api.pushover.net"
                | "www.pushplus.plus"
                | "sctapi.ftqq.com"
                | "discord.com"
                | "ptb.discord.com"
                | "discordapp.com"
                | "canary.discord.com"
                | "api.openai.com"
                | "generativelanguage.googleapis.com"
                | "openrouter.ai"
                | "api.apilayer.com"
                | "data.fixer.io"
                | "api.frankfurter.dev"
                | "allratestoday.com"
                | "serpapi.com"
                | "duckduckgo.com"
                | "search.brave.com"
        )
}

fn byte_string(buf: &mut Vec<u8>, s: &str) -> Result<()> {
    buf.push(s.len().try_into().map_err(|_| denied())?);
    buf.extend_from_slice(s.as_bytes());
    Ok(())
}

async fn socks5(
    conn: &mut Channel,
    user: &str,
    password: &str,
    host: &str,
    port: u16,
) -> Result<()> {
    let auth = !user.is_empty() || !password.is_empty();
    let hello: &[u8] = if auth { &[5, 2, 0, 2] } else { &[5, 1, 0] };
    conn.write_all(hello).await?;
    let mut reply = [0; 2];
    conn.read_exact(&mut reply).await?;
    match reply {
        [5, 0] => {}
        [5, 2] if auth => {
            let mut cred = vec![1];
            byte_string(&mut cred, user)?;
            byte_string(&mut cred, password)?;
            conn.write_all(&cred).await?;
            conn.read_exact(&mut reply).await?;
            if reply != [1, 0] {
                return Err(denied());
            }
        }
        _ => return Err(denied()),
    }
    let mut request = vec![5, 1, 0];
    match host.parse::<IpAddr>() {
        Ok(IpAddr::V4(ip)) => {
            request.push(1);
            request.extend(ip.octets())
        }
        Ok(IpAddr::V6(ip)) => {
            request.push(4);
            request.extend(ip.octets())
        }
        _ => {
            request.push(3);
            byte_string(&mut request, host)?
        }
    }
    request.extend(port.to_be_bytes());
    conn.write_all(&request).await?;
    let mut head = [0; 4];
    conn.read_exact(&mut head).await?;
    if head[..3] != [5, 0, 0] {
        return Err(denied());
    }
    let n = match head[3] {
        1 => 4,
        4 => 16,
        3 => usize::from(conn.read_u8().await?),
        _ => return Err(denied()),
    };
    conn.read_exact(&mut vec![0; n + 2]).await?;
    Ok(())
}

async fn socks4(conn: &mut Channel, user: &str, remote: bool, host: &str, port: u16) -> Result<()> {
    let ip = host.parse::<Ipv4Addr>().ok();
    if user.len() > 255
        || user.contains('\0')
        || ip.is_none() && (!remote || host.len() > 253 || host.contains([':', '\0']))
    {
        return Err(denied());
    }
    let mut req = vec![4, 1];
    req.extend(port.to_be_bytes());
    req.extend(ip.map(|ip| ip.octets()).unwrap_or([0, 0, 0, 1]));
    req.extend(user.as_bytes());
    req.push(0);
    if ip.is_none() {
        req.extend(host.as_bytes());
        req.push(0)
    }
    conn.write_all(&req).await?;
    let mut reply = [0; 8];
    conn.read_exact(&mut reply).await?;
    if reply[..2] != [0, 90] {
        return Err(denied());
    }
    Ok(())
}

pub async fn tunnel(via: &Url, host: &str, port: u16) -> Result<Channel> {
    let proxy = host_str(via);
    let port_proxy = via.port_or_known_default().unwrap_or(1080);
    let mut conn: Channel = Box::new(
        tokio::net::TcpStream::connect((proxy, port_proxy))
            .await
            .map_err(|_| remote_error())?,
    );
    if via.scheme() == "https" {
        conn = tls_channel(conn, proxy, false).await?
    }
    let user = urlencoding::decode(via.username()).map_err(|_| denied())?;
    let pass = urlencoding::decode(via.password().unwrap_or_default()).map_err(|_| denied())?;
    match via.scheme() {
        "socks5" | "socks5h" => socks5(&mut conn, &user, &pass, host, port).await?,
        "socks4" | "socks4a" => {
            socks4(&mut conn, &user, via.scheme() == "socks4a", host, port).await?
        }
        "http" | "https" => {
            let target = host_port(host, port);
            let mut req = format!("CONNECT {target} HTTP/1.1\r\nHost: {target}\r\n");
            if !user.is_empty() || via.password().is_some() {
                req.push_str(&format!(
                    "Proxy-Authorization: Basic {}\r\n",
                    STANDARD.encode(format!("{user}:{pass}"))
                ))
            }
            req.push_str("\r\n");
            conn.write_all(req.as_bytes()).await?;
            let mut response = vec![];
            while response.len() < 32 << 10 {
                response.push(conn.read_u8().await?);
                if response.ends_with(b"\r\n\r\n") {
                    break;
                }
            }
            let status = response.split(|b| *b == b'\r').next().unwrap_or_default();
            let mut fields = status.split(|b| *b == b' ');
            if !response.ends_with(b"\r\n\r\n")
                || !matches!(fields.next(), Some(b"HTTP/1.1" | b"HTTP/1.0"))
                || fields.next() != Some(&b"200"[..])
            {
                return Err(denied());
            }
        }
        _ => return Err(denied()),
    }
    Ok(conn)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scope() {
        let endpoint = Url::parse("https://cdn.example.net/").unwrap();
        assert!(bypass(&endpoint, ".example.net"));
        assert!(bypass(&endpoint, "example.net:443"));
        assert!(!bypass(&endpoint, "example.net:8080,ample.net"));
        assert!(service_dns("api.github.com", 443, "socks5h"));
        assert!(!service_dns("test.invalid", 443, "socks5h"));
        assert!(!service_dns("api.github.com", 80, "socks5h"));
    }

    #[test]
    fn loopback_requires_explicit_host_and_port() {
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = server.local_addr().unwrap();
        let target = format!("http://{addr}/test");
        assert!(Destinations::default().fetch(&target, 10).is_err());
        let mut d = Destinations::default();
        d.allowed.insert(addr.to_string());
        let task = std::thread::spawn(move || {
            use std::io::{Read, Write};
            let (mut socket, _) = server.accept().unwrap();
            let mut buf = [0; 1024];
            let len = socket.read(&mut buf).unwrap();
            assert!(buf[..len].starts_with(b"GET /test HTTP/1.1"));
            socket
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok")
                .unwrap();
        });
        assert_eq!(d.fetch(&target, 10).unwrap(), b"ok");
        task.join().unwrap()
    }

    // Preload only the bytes the proxy would send. Both endpoints are
    // in memory and no destination is contacted.
    async fn pair(reply: &[u8]) -> (Channel, tokio::io::DuplexStream) {
        let (client, mut proxy) = tokio::io::duplex(1024);
        proxy.write_all(reply).await.unwrap();
        proxy.shutdown().await.unwrap();
        (Box::new(client), proxy)
    }

    #[tokio::test]
    async fn socks4a_keeps_target_and_port() {
        let ok = [0, 90, 0, 0, 0, 0, 0, 0];
        let (mut client, mut proxy) = pair(&ok).await;
        socks4(&mut client, "demo", true, "example.test", 443)
            .await
            .unwrap();
        drop(client);
        let mut request = Vec::new();
        proxy.read_to_end(&mut request).await.unwrap();
        assert_eq!(
            request,
            b"\x04\x01\x01\xbb\x00\x00\x00\x01demo\0example.test\0"
        );
        let (mut client, _) = pair(&ok).await;
        assert!(
            socks4(&mut client, "", false, "example.test", 443)
                .await
                .is_err()
        );
        assert!(socks4(&mut client, "", true, "::1", 80).await.is_err());
    }

    #[tokio::test]
    async fn socks5_authentication_and_pinned_target() {
        let (mut client, mut proxy) =
            pair(&[5, 2, 1, 0, 5, 0, 0, 3, 2, b'o', b'k', 0, 0, 77]).await;
        socks5(&mut client, "u", "p", "192.0.2.1", 443)
            .await
            .unwrap();
        // Leave the first byte of the tunneled protocol for its consumer.
        assert_eq!(client.read_u8().await.unwrap(), 77);
        drop(client);
        let mut request = Vec::new();
        proxy.read_to_end(&mut request).await.unwrap();
        assert_eq!(
            request,
            [
                5, 2, 0, 2, 1, 1, b'u', 1, b'p', 5, 1, 0, 1, 192, 0, 2, 1, 1, 187
            ]
        );
        for invalid in [
            &[5, 2, 1, 1][..],
            &[5, 255],
            &[5, 0, 5, 1, 0, 1],
            &[5, 0, 5, 0, 0, 0],
        ] {
            let (mut client, _proxy) = pair(invalid).await;
            assert!(
                socks5(&mut client, "u", "p", "example.test", 443)
                    .await
                    .is_err()
            );
        }
    }

    #[tokio::test]
    async fn connect_tunnel_forwards_only_transport_auth() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let proxy = Url::parse(&format!("http://u:p@{}", listener.local_addr().unwrap())).unwrap();
        let peer = tokio::spawn(async move {
            let (mut s, _) = listener.accept().await.unwrap();
            let mut request = Vec::new();
            while !request.ends_with(b"\r\n\r\n") && request.len() < 512 {
                request.push(s.read_u8().await.unwrap());
            }
            s.write_all(b"HTTP/1.1 200\r\n\r\nready").await.unwrap();
            request
        });
        let mut chan = tunnel(&proxy, "2001:db8::1", 443).await.unwrap();
        let mut first = [0; 5];
        chan.read_exact(&mut first).await.unwrap();
        assert_eq!(first, *b"ready");
        assert_eq!(peer.await.unwrap(), b"CONNECT [2001:db8::1]:443 HTTP/1.1\r\nHost: [2001:db8::1]:443\r\nProxy-Authorization: Basic dTpw\r\n\r\n");
    }
}
