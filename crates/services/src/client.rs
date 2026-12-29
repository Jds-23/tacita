use core::fmt;
use std::net::{IpAddr, SocketAddr};

use axum::http::HeaderMap;

use crate::web::setting;

const SETTING: &str = "TACITA_CLIENT_ADDRESS";
const PEER: &str = "peer";
const PROXY_HEADER: &str = "x-real-ip";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClientAddress {
    Peer,
    ProxyHeader,
}

#[derive(Debug)]
pub struct UnknownClientAddress;

impl fmt::Display for UnknownClientAddress {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{SETTING} must be {PEER} or {PROXY_HEADER}")
    }
}

impl std::error::Error for UnknownClientAddress {}

impl ClientAddress {
    pub fn from_environment() -> Result<Self, UnknownClientAddress> {
        match setting(SETTING, PEER).as_str() {
            PEER => Ok(Self::Peer),
            PROXY_HEADER => Ok(Self::ProxyHeader),
            _ => Err(UnknownClientAddress),
        }
    }

    pub fn of(self, peer: SocketAddr, headers: &HeaderMap) -> IpAddr {
        match self {
            Self::Peer => peer.ip(),
            Self::ProxyHeader => named_client(headers).unwrap_or(peer.ip()),
        }
    }
}

fn named_client(headers: &HeaderMap) -> Option<IpAddr> {
    let mut values = headers.get_all(PROXY_HEADER).iter();
    let value = values.next()?;
    if values.next().is_some() {
        return None;
    }
    value.to_str().ok()?.parse().ok()
}
