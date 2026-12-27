//! The address of a person's own server (design integrations-1.2 Q4, DEC-776, review F-6).
//!
//! A member types it, so it goes through the same rule as every other outgoing request: a
//! public address works; a private one (`192.168.1.20`, `abs.lan`) only when the operator
//! lists the host in `outbound.allow_private_hosts`. Only that list counts here: the hosts the
//! configuration names for other features (connector base addresses, the mail server) do not
//! open a member's connection. The client of the connections follows no redirect and
//! resolves names again at connect time with the same rule; this check names the reason in
//! plain words before the first request, which the connect-time refusal cannot.

use std::net::IpAddr;

use async_trait::async_trait;
use domain::net::{PrivateAllow, is_private_ip};
use url::Url;

use super::Problem;

/// Name lookups (the system resolver in production, a table in tests).
#[async_trait]
pub trait Resolver: Send + Sync {
    /// The addresses of `host`; `None` when it cannot be resolved.
    async fn lookup(&self, host: &str, port: u16) -> Option<Vec<IpAddr>>;
}

/// The system resolver.
pub struct SystemResolver;

#[async_trait]
impl Resolver for SystemResolver {
    async fn lookup(&self, host: &str, port: u16) -> Option<Vec<IpAddr>> {
        tokio::net::lookup_host((host, port))
            .await
            .ok()
            .map(|a| a.map(|s| s.ip()).collect())
    }
}

/// The base address as stored: scheme, host, port and path, without a trailing slash, query,
/// fragment or credentials.
///
/// # Errors
/// [`Problem::AddressInvalid`] for anything but an `http` or `https` address with a host.
pub fn normalize(raw: &str) -> Result<Url, Problem> {
    let mut u = Url::parse(raw.trim()).map_err(|_| Problem::AddressInvalid)?;
    if !matches!(u.scheme(), "http" | "https") || u.host_str().is_none() {
        return Err(Problem::AddressInvalid);
    }
    if !u.username().is_empty() || u.password().is_some() {
        return Err(Problem::AddressInvalid);
    }
    u.set_query(None);
    u.set_fragment(None);
    let path = u.path().trim_end_matches('/').to_string();
    u.set_path(&path);
    Ok(u)
}

/// `host` or `host:port` as the operator would list it.
#[must_use]
pub fn host_entry(u: &Url) -> String {
    let host = u.host_str().unwrap_or_default();
    match u.port() {
        Some(p) => format!("{host}:{p}"),
        None => host.to_string(),
    }
}

/// May the connections call `u`? A host on the operator's list may be anywhere; any other
/// host must be, and resolve to, public addresses only.
///
/// # Errors
/// [`Problem::AddressPrivate`] (with the entry the operator would list) or
/// [`Problem::Unreachable`] when the name does not resolve.
pub async fn check(u: &Url, allow: &PrivateAllow, resolver: &dyn Resolver) -> Result<(), Problem> {
    let host = u.host_str().ok_or(Problem::AddressInvalid)?;
    if allow.host(host, u.port()) {
        return Ok(());
    }
    let bare = host.trim_start_matches('[').trim_end_matches(']');
    let addrs = match bare.parse::<IpAddr>() {
        Ok(ip) => vec![ip],
        Err(_) => resolver
            .lookup(bare, u.port_or_known_default().unwrap_or(443))
            .await
            .ok_or(Problem::Unreachable)?,
    };
    if addrs.is_empty() {
        return Err(Problem::Unreachable);
    }
    if addrs.iter().any(|ip| is_private_ip(*ip)) {
        return Err(Problem::AddressPrivate(host_entry(u)));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::Arc;

    use domain::net::PrivateHosts;

    use super::*;

    struct Table(HashMap<&'static str, Vec<IpAddr>>);

    #[async_trait]
    impl Resolver for Table {
        async fn lookup(&self, host: &str, _port: u16) -> Option<Vec<IpAddr>> {
            self.0.get(host).cloned()
        }
    }

    fn table() -> Table {
        Table(HashMap::from([
            ("abs.example.org", vec!["93.184.215.14".parse().unwrap()]),
            ("abs.lan", vec!["192.168.1.20".parse().unwrap()]),
            (
                "mixed.example.org",
                vec![
                    "93.184.215.14".parse().unwrap(),
                    "10.0.0.2".parse().unwrap(),
                ],
            ),
        ]))
    }

    #[test]
    fn addresses_are_stored_without_noise() {
        let u = normalize(" https://abs.example.org/abs/?x=1#y ").unwrap();
        assert_eq!(u.as_str(), "https://abs.example.org/abs");
        assert_eq!(
            normalize("http://abs.lan:13378/").unwrap().as_str(),
            "http://abs.lan:13378/"
        );
        for bad in [
            "abs.example.org",
            "ftp://abs.example.org",
            "https://user:pw@abs.example.org",
            "",
        ] {
            assert_eq!(normalize(bad), Err(Problem::AddressInvalid), "{bad}");
        }
    }

    /// DEC-776, review F-6: a private host only when the operator lists it; the operator's
    /// other hosts do not count, and an IP literal is checked without a resolver.
    #[tokio::test]
    async fn private_hosts_need_the_operators_list() {
        let none = PrivateAllow::new(Arc::new(|| false), PrivateHosts::default());
        let listed = PrivateAllow::new(Arc::new(|| false), PrivateHosts::new(["abs.lan:13378"]));
        let t = table();
        let public = normalize("https://abs.example.org").unwrap();
        assert_eq!(check(&public, &none, &t).await, Ok(()));
        let lan = normalize("http://abs.lan:13378").unwrap();
        assert_eq!(
            check(&lan, &none, &t).await,
            Err(Problem::AddressPrivate("abs.lan:13378".into()))
        );
        assert_eq!(check(&lan, &listed, &t).await, Ok(()));
        let other_port = normalize("http://abs.lan:8080").unwrap();
        assert!(check(&other_port, &listed, &t).await.is_err());
        for literal in [
            "http://192.168.1.20",
            "http://127.0.0.1:8080",
            "http://[::1]",
            "http://169.254.169.254",
        ] {
            let u = normalize(literal).unwrap();
            assert!(
                matches!(check(&u, &none, &t).await, Err(Problem::AddressPrivate(_))),
                "{literal}"
            );
        }
        let mixed = normalize("https://mixed.example.org").unwrap();
        assert!(matches!(
            check(&mixed, &none, &t).await,
            Err(Problem::AddressPrivate(_))
        ));
        let unknown = normalize("https://nowhere.example.org").unwrap();
        assert_eq!(check(&unknown, &none, &t).await, Err(Problem::Unreachable));
    }
}
