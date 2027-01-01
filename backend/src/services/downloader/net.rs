//! HTTP for untrusted URLs: public addresses only, ports 80/443, every redirect checked.
use std::{
    future::Future,
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
    sync::OnceLock,
    time::Duration,
};

use reqwest::{
    dns::{Addrs, Name, Resolve, Resolving},
    header::{HeaderMap, AUTHORIZATION, LOCATION},
    Method, Response,
};
use url::{Host, Url};

use super::DownloadError;
use crate::services::engine::CancelToken;

const PRIVATE: &str = "Alamat privat atau jaringan internal tidak diizinkan.";

fn global_v4(ip: Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    !(a == 0
        || a == 10
        || a == 127
        || (a == 100 && (64..128).contains(&b))
        || (a == 169 && b == 254)
        || (a == 172 && (16..32).contains(&b))
        || (a == 192 && b == 0 && (c == 0 || c == 2))
        || (a == 192 && b == 88 && c == 99)
        || (a == 192 && b == 168)
        || (a == 198 && (b == 18 || b == 19))
        || (a == 198 && b == 51 && c == 100)
        || (a == 203 && b == 0 && c == 113)
        || a >= 224)
}

/// Only 2000::/3 without the special-purpose blocks; mapped, NAT64 and 6to4
/// addresses are refused because they can carry a private IPv4 address.
fn global_v6(ip: Ipv6Addr) -> bool {
    let s = ip.segments();
    (s[0] & 0xe000) == 0x2000
        && !(s[0] == 0x2001 && s[1] < 0x0200)
        && !(s[0] == 0x2001 && s[1] == 0x0db8)
        && s[0] != 0x2002
        && s[0] != 0x3fff
}

pub fn is_global(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => global_v4(ip),
        IpAddr::V6(ip) => global_v6(ip),
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Guard {
    /// Tests serve media from 127.0.0.1 on a random port.
    pub allow_local: bool,
}

impl Guard {
    pub fn public() -> Self {
        Self { allow_local: false }
    }

    /// Checks everything that can be known without resolving a host name.
    pub fn check(&self, url: &str) -> Result<Url, DownloadError> {
        let invalid = |message: &str| DownloadError::new("INVALID_URL", message);
        let url = Url::parse(url.trim()).map_err(|_| invalid("URL tidak valid."))?;
        if !matches!(url.scheme(), "http" | "https")
            || !url.username().is_empty()
            || url.password().is_some()
        {
            return Err(invalid("Gunakan URL HTTP/HTTPS publik tanpa kredensial."));
        }
        let literal = match url.host() {
            Some(Host::Ipv4(ip)) => Some(IpAddr::V4(ip)),
            Some(Host::Ipv6(ip)) => Some(IpAddr::V6(ip)),
            Some(Host::Domain(_)) => None,
            None => return Err(invalid("URL tidak valid.")),
        };
        if !self.allow_local {
            if !matches!(url.port_or_known_default(), Some(80 | 443)) {
                return Err(invalid("Port URL tidak diizinkan."));
            }
            if literal.is_some_and(|ip| !is_global(ip)) {
                return Err(invalid(PRIVATE));
            }
        }
        Ok(url)
    }
}

/// The addresses checked here are the ones connected to, so DNS rebinding cannot slip through.
struct PublicOnly(Guard);

impl Resolve for PublicOnly {
    fn resolve(&self, name: Name) -> Resolving {
        let guard = self.0;
        Box::pin(async move {
            let addresses: Vec<SocketAddr> =
                tokio::net::lookup_host((name.as_str(), 0)).await?.collect();
            if addresses.is_empty() {
                return Err("Host sumber tidak dapat ditemukan.".into());
            }
            if !guard.allow_local && addresses.iter().any(|a| !is_global(a.ip())) {
                return Err(PRIVATE.into());
            }
            Ok(Box::new(addresses.into_iter()) as Addrs)
        })
    }
}

/// Shared by all fetchers and never dropped, and never dropped from async code.
fn runtime() -> &'static tokio::runtime::Runtime {
    static RUNTIME: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
    RUNTIME.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("start download runtime")
    })
}

/// Blocking calls that stop within a fraction of a second when cancelled.
fn wait<T>(
    future: impl Future<Output = reqwest::Result<T>>,
    cancel: &CancelToken,
) -> Result<T, DownloadError> {
    runtime().block_on(async {
        tokio::pin!(future);
        loop {
            tokio::select! {
                result = &mut future => return result.map_err(describe),
                _ = tokio::time::sleep(Duration::from_millis(100)) => {
                    if cancel.is_cancelled() {
                        return Err(DownloadError::cancelled());
                    }
                }
            }
        }
    })
}

fn describe(error: reqwest::Error) -> DownloadError {
    // A refused address arrives as the source of a connect error.
    let mut source: Option<&dyn std::error::Error> = Some(&error);
    while let Some(inner) = source {
        if inner.to_string() == PRIVATE {
            return DownloadError::new("INVALID_URL", PRIVATE);
        }
        source = inner.source();
    }
    DownloadError::failed("Tidak dapat terhubung ke sumber video.")
}

#[derive(Clone)]
pub struct Fetcher {
    guard: Guard,
    client: reqwest::Client,
}

pub struct Fetched {
    response: Response,
    pub url: Url,
}

impl Fetcher {
    pub fn new(guard: Guard) -> Self {
        let client = reqwest::Client::builder()
            .user_agent("VideoToTranscript/1.0 (local downloader)")
            .redirect(reqwest::redirect::Policy::none())
            // A system proxy would resolve names itself and bypass the address check.
            .no_proxy()
            .dns_resolver(std::sync::Arc::new(PublicOnly(guard)))
            .connect_timeout(Duration::from_secs(20))
            .read_timeout(Duration::from_secs(30))
            .build()
            .expect("build HTTP client");
        Self { guard, client }
    }

    pub fn guard(&self) -> Guard {
        self.guard
    }

    pub fn open(
        &self,
        method: Method,
        url: &str,
        headers: HeaderMap,
        cancel: &CancelToken,
    ) -> Result<Fetched, DownloadError> {
        self.send(method, url, headers, None, cancel)
    }

    /// Redirects are followed by hand; credentials never follow to another host.
    pub fn send(
        &self,
        method: Method,
        url: &str,
        mut headers: HeaderMap,
        form: Option<&[(&str, &str)]>,
        cancel: &CancelToken,
    ) -> Result<Fetched, DownloadError> {
        let mut current = self.guard.check(url)?;
        for _ in 0..6 {
            if cancel.is_cancelled() {
                return Err(DownloadError::cancelled());
            }
            let mut request = self
                .client
                .request(method.clone(), current.clone())
                .headers(headers.clone());
            if let Some(form) = form {
                let body = url::form_urlencoded::Serializer::new(String::new())
                    .extend_pairs(form)
                    .finish();
                request = request
                    .header(
                        reqwest::header::CONTENT_TYPE,
                        "application/x-www-form-urlencoded",
                    )
                    .body(body);
            }
            // `send` creates its timers at once, so it needs the runtime already.
            let sending = {
                let _runtime = runtime().enter();
                request.send()
            };
            let response = wait(sending, cancel)?;
            if !matches!(response.status().as_u16(), 301 | 302 | 303 | 307 | 308) {
                return Ok(Fetched {
                    response,
                    url: current,
                });
            }
            let location = response
                .headers()
                .get(LOCATION)
                .and_then(|v| v.to_str().ok())
                .ok_or_else(|| DownloadError::failed("Sumber mengirim redirect tanpa tujuan."))?;
            let next = current
                .join(location)
                .map_err(|_| DownloadError::failed("Sumber mengirim redirect tanpa tujuan."))?;
            let next = self.guard.check(next.as_str())?;
            if next.host_str() != current.host_str() {
                headers.remove(AUTHORIZATION);
                headers.remove("client-id");
            }
            current = next;
        }
        Err(DownloadError::failed(
            "Terlalu banyak redirect saat mengakses sumber.",
        ))
    }
}

impl Fetched {
    pub fn status(&self) -> u16 {
        self.response.status().as_u16()
    }

    pub fn header(&self, name: &str) -> Option<String> {
        let value = self.response.headers().get(name)?;
        Some(String::from_utf8_lossy(value.as_bytes()).into_owned())
    }

    /// `None` once the body is complete.
    pub fn chunk(&mut self, cancel: &CancelToken) -> Result<Option<Vec<u8>>, DownloadError> {
        if cancel.is_cancelled() {
            return Err(DownloadError::cancelled());
        }
        Ok(wait(self.response.chunk(), cancel)?.map(|b| b.to_vec()))
    }

    /// The whole body, refused when larger than `limit`.
    pub fn body(mut self, limit: usize, cancel: &CancelToken) -> Result<Vec<u8>, DownloadError> {
        let mut data = Vec::new();
        while let Some(chunk) = self.chunk(cancel)? {
            if data.len() + chunk.len() > limit {
                return Err(DownloadError::failed(
                    "Respons sumber melebihi batas ukuran pemeriksaan.",
                ));
            }
            data.extend_from_slice(&chunk);
        }
        Ok(data)
    }
}
