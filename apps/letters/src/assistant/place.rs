//! Where the assistant is asked: the service the author chose, and its address.

use std::net::{Ipv4Addr, Ipv6Addr};

use letters_assist::Provider;
use letters_ui::Settings;
use ureq::http::Uri;

/// What an address may end in that belongs to a request and not to the service.
const ENDINGS: [&str; 5] = ["/messages", "/responses", "/chat/completions", "/models", "/v1"];

/// A service, at the address that its key and what its model can do are kept under.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    pub provider: Provider,
    pub address: String,
}

impl Place {
    /// The one that `settings` name. `None` while the author has yet to say where it answers.
    pub fn set(settings: &Settings) -> Option<Self> {
        Self::typed(settings.service, settings.address.as_deref().unwrap_or_default()).ok()
    }

    /// The service of `provider`, at the address as a person types it where that is not always the same.
    /// Else why it cannot be asked there, as a sentence.
    pub fn typed(provider: Provider, address: &str) -> Result<Self, String> {
        let address = provider.address().map_or_else(|| whole(address), |address| Ok(address.to_owned()))?;
        Ok(Self { provider, address })
    }
}

/// The address a person typed as the services' own are written, `https://example.org/api`. What is sent there
/// is only in the clear on this computer and the network it is on.
fn whole(typed: &str) -> Result<String, String> {
    const NONE: &str = "This is not a web address. One looks like http://localhost:11434.";
    let typed = typed.trim();
    let bare = !typed.contains("://");
    let uri: Uri = if bare { format!("http://{typed}") } else { typed.to_owned() }.parse().map_err(|_| NONE)?;
    let authority = uri.authority().filter(|authority| !authority.host().is_empty()).ok_or(NONE)?;
    // A name and a password in it would be kept in the settings, for anyone to read.
    if authority.as_str().contains('@') {
        return Err("This address holds a name or a password. Leave them out, and type a key below.".into());
    }
    let near = is_near(authority.host());
    let scheme = match uri.scheme_str() {
        Some("http") if bare && !near => "https",
        Some("http") if !near => {
            return Err("This address is on the internet, where your text has to go over https.".into());
        }
        Some(scheme @ ("http" | "https")) => scheme,
        _ => return Err(NONE.into()),
    };
    let mut path = uri.path().trim_end_matches('/');
    for ending in ENDINGS {
        path = path.strip_suffix(ending).unwrap_or(path);
    }
    Ok(format!("{scheme}://{authority}{path}"))
}

/// Whether a host is this computer, or is on a network of the author's own.
fn is_near(host: &str) -> bool {
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    if let Ok(ip) = host.parse::<Ipv4Addr>() {
        // The last is what a private network between a person's devices uses, such as Tailscale's.
        let [first, second, ..] = ip.octets();
        return ip.is_loopback() || ip.is_private() || ip.is_link_local() || first == 100 && second & 0xc0 == 64;
    }
    if let Some(ip) = host.strip_prefix('[').and_then(|host| host.strip_suffix(']')) {
        return ip
            .parse::<Ipv6Addr>()
            .is_ok_and(|ip| ip.is_loopback() || ip.is_unique_local() || ip.is_unicast_link_local());
    }
    // A name without a dot is one that only the network it is on knows.
    !host.contains('.') || [".localhost", ".local", ".home.arpa", ".internal"].iter().any(|end| host.ends_with(end))
}
