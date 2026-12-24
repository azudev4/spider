//! Keeps the HTTP client away from addresses the caller refuses (private
//! networks, cloud metadata), whatever the site's DNS or redirects answer.

use crate::client::redirect::{Attempt, Policy};
use std::net::{IpAddr, SocketAddr};

/// True for an address that must never be connected to. The port is 0 for a
/// name being resolved: the resolver is not told which one will be used.
pub type AddressFilter = fn(SocketAddr) -> bool;

/// Carried by every refusal, so a caller can tell it from a network error.
pub const REFUSED_ADDRESS: &str = "refused by the address filter";

/// `policy`, refusing a redirect to a blocked IP literal: a literal never goes
/// through the resolver.
pub(crate) fn filtered_policy(policy: Policy, blocked: AddressFilter) -> Policy {
    Policy::custom(move |attempt: Attempt| {
        let url = attempt.url();
        let ip = match url.host() {
            Some(url::Host::Ipv4(ip)) => Some(IpAddr::V4(ip)),
            Some(url::Host::Ipv6(ip)) => Some(IpAddr::V6(ip)),
            _ => None,
        };
        let port = url.port_or_known_default().unwrap_or(80);
        match ip {
            Some(ip) if blocked(SocketAddr::new(ip, port)) => {
                attempt.error(format!("redirect to {ip}: {REFUSED_ADDRESS}"))
            }
            _ => policy.redirect(attempt),
        }
    })
}

/// Resolves names like the system does, without the blocked addresses. The
/// check and the connection use the same answer, so a name that changes its
/// address in between gains nothing.
#[cfg(feature = "wreq")]
pub(crate) struct FilteredResolver(pub(crate) AddressFilter);

#[cfg(feature = "wreq")]
impl wreq::dns::Resolve for FilteredResolver {
    fn resolve(&self, name: wreq::dns::Name) -> wreq::dns::Resolving {
        let blocked = self.0;
        Box::pin(async move {
            let found: Vec<SocketAddr> = tokio::net::lookup_host((name.as_str(), 0))
                .await?
                .collect();
            let allowed: Vec<SocketAddr> =
                found.iter().copied().filter(|a| !blocked(*a)).collect();
            if allowed.is_empty() && !found.is_empty() {
                return Err(format!("{}: {REFUSED_ADDRESS}", name.as_str()).into());
            }
            let addrs: wreq::dns::Addrs = Box::new(allowed.into_iter());
            Ok(addrs)
        })
    }
}
