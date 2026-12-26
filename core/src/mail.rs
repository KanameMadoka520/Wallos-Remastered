//! Validate all SMTP destinations once, then connect to the vetted addresses.
//! Keep the configured domain for TLS verification. Extra recipients use Bcc.
use crate::*;
use lettre::{
    Message,
    message::{Mailbox, header::ContentTransferEncoding},
    transport::smtp::{
        authentication::{Credentials, Mechanism},
        client::{SmtpConnection, TlsParameters},
        extension::ClientId,
    },
};
pub const SMTP_FIELDS: &str =
    "smtp_address smtp_port smtp_username smtp_password encryption from_email";
pub fn split_emails(raw: &str) -> Vec<String> {
    raw.split(|c: char| c == ',' || c == ';' || c.is_whitespace())
        .filter(|s| !s.is_empty())
        .map(String::from)
        .collect()
}

fn smtp_address(cfg: &J) -> Option<(&str, u16)> {
    let host = cfg["smtp_address"].s().trim().trim_matches(['[', ']']);
    let port = u16::try_from(cfg["smtp_port"].i()).ok()?;
    if port == 0
        || host.is_empty()
        || host.len() > 253
        || host
            .chars()
            .any(|c| c.is_control() || c.is_whitespace() || "\\/@%?#[]".contains(c))
        || host.contains(':') && host.parse::<std::net::IpAddr>().is_err()
    {
        return None;
    }
    Some((host, port))
}

pub fn valid_smtp(cfg: &J, d: &Destinations) -> bool {
    let Some((host, port)) = smtp_address(cfg) else {
        return false;
    };
    if !d.permits(&format!("https://{}", host_port(host, port)))
        || !valid_email(cfg["from_email"].s())
        || !matches!(cfg["encryption"].s(), "ssl" | "tls" | "none")
    {
        return false;
    }
    if !simple_value(&cfg["smtp_username"].s().into(), 512)
        || !simple_value(&cfg["smtp_password"].s().into(), 8192)
    {
        return false;
    }
    let extra = split_emails(cfg["other_emails"].s());
    extra.len() <= 20 && extra.iter().all(|s| valid_email(s))
}

pub fn send_mail(
    d: &Destinations,
    cfg: &J,
    to: &[String],
    subject: &str,
    message: &str,
) -> Result<()> {
    if !valid_smtp(cfg, d)
        || to.is_empty()
        || to.len() > 30
        || !to.iter().all(|s| valid_email(s))
        || subject.len() > 512
        || subject.chars().any(char::is_control)
    {
        return Err(denied());
    }
    let (host, port) = smtp_address(cfg).ok_or_else(denied)?;
    let user = cfg["smtp_username"].s();
    let encryption = cfg["encryption"].s();
    if !user.is_empty() && encryption == "none" {
        return Err(denied());
    }
    let addr = |s: &str| s.parse::<lettre::Address>().map_err(|_| denied());
    let mut msg = Message::builder()
        .from(Mailbox::new(
            Some("Wallos".into()),
            addr(cfg["from_email"].s())?,
        ))
        .to(Mailbox::new(None, addr(&to[0])?))
        .subject(subject)
        .message_id(Some(format!("<{}@wallos.local>", random(16))))
        .header(lettre::message::header::ContentType::TEXT_PLAIN)
        .header(ContentTransferEncoding::Base64);
    for email in &to[1..] {
        msg = msg.bcc(Mailbox::new(None, addr(email)?))
    }
    let msg = msg
        .body(message.to_owned())
        .map_err(|_| invalid("Invalid mail message."))?;
    let addrs = run_async(async {
        tokio::time::timeout(Duration::from_secs(8), d.addresses(host, port))
            .await
            .map_err(|_| remote_error())?
    })?;
    let hello = ClientId::Domain("wallos.local".into());
    let tls = if encryption != "none" {
        Some(TlsParameters::new(host.into()).map_err(|_| remote_error())?)
    } else {
        None
    };
    let mut client = SmtpConnection::connect(
        &addrs[..],
        Some(Duration::from_secs(15)),
        &hello,
        if encryption == "ssl" {
            tls.as_ref()
        } else {
            None
        },
        None,
    )
    .map_err(|_| remote_error())?;
    if encryption == "tls" {
        client
            .starttls(tls.as_ref().ok_or_else(denied)?, &hello)
            .map_err(|_| remote_error())?
    }
    if !user.is_empty() {
        let login = Credentials::new(user.into(), cfg["smtp_password"].text());
        client
            .auth(&[Mechanism::Plain, Mechanism::Login], &login)
            .map_err(|_| remote_error())?;
    }
    client
        .send(msg.envelope(), &msg.formatted())
        .map_err(|_| remote_error())?;
    let _ = client.quit();
    Ok(())
}
