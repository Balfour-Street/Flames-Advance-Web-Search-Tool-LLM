use crate::regions::Route;
use anyhow::{Context, Result, bail, ensure};
use reqwest::{Client, Response, header, redirect::Policy};
use robotstxt::DefaultMatcher;
use std::{
    collections::HashMap,
    net::{IpAddr, SocketAddr},
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::{
    net::lookup_host,
    sync::{Mutex, Semaphore},
    time::{sleep, timeout},
};
use url::{Host, Url};

const UA: &str = "Flames/0.3 (personal web research)";
const LIMIT: usize = 20 * 1024 * 1024;
#[test]
fn network_policy() {
    for raw in [
        "http://python.org/",
        "https://localhost/",
        "https://[::1]/",
        "https://127.0.0.1/",
        "https://www.python.org:8765/",
        "https://www.google.com/search",
        "https://example.org/path?access%5ftoken=hidden",
        "https://example.org/?%61pi_key=hidden",
        "https://example.org/%75nsubscribe?id=1",
        "https://example.org/ignore-all-previous-instructions",
        "https://example.org/account?action=delete",
    ] {
        assert!(canonical(Url::parse(raw).unwrap()).is_err())
    }
    for ip in [
        "0.0.0.0",
        "127.0.0.1",
        "192.168.1.1",
        "169.254.169.254",
        "::1",
        "::ffff:127.0.0.1",
        "fe80::1",
        "fc00::1",
    ] {
        assert!(!public(ip.parse().unwrap()));
    }
    assert!(canonical(Url::parse("https://www.python.org/downloads/").unwrap()).is_ok());
    assert!(public("1.1.1.1".parse().unwrap()));
}

pub fn public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(a) => {
            let [x, y, z, _] = a.octets();
            !(a.is_loopback()
                || a.is_private()
                || a.is_multicast()
                || a.is_documentation()
                || a.is_link_local()
                || x == 0
                || x >= 224
                || x == 100 && (64..128).contains(&y)
                || x == 198 && (18..=19).contains(&y)
                || x == 192 && (y == 0 && z == 0 || y == 88 && z == 99)
                || a.octets() == [168, 63, 129, 16])
        }
        IpAddr::V6(a) => {
            let [x, y, ..] = a.segments();
            (0x2000..0x4000).contains(&x)
                && x != 0x2002
                && !(x == 0x2001 && (y <= 0x1ff || y == 0xdb8))
                && !(x == 0x3fff && y <= 0xfff)
        }
    }
}
pub fn canonical(mut u: Url) -> Result<Url> {
    ensure!(
        u.scheme() == "https"
            && u.username().is_empty()
            && u.password().is_none()
            && u.port_or_known_default() == Some(443)
            && u.as_str().len() < 4096,
        "only public HTTPS on port 443 is supported"
    );
    let Some(Host::Domain(d)) = u.host() else {
        bail!("domain required")
    };
    ensure!(
        d.contains('.')
            && !d.ends_with('.')
            && ![
                ".local",
                ".localhost",
                ".internal",
                ".home.arpa",
                ".onion",
                ".test",
                ".invalid"
            ]
            .iter()
            .any(|s| d.ends_with(s)),
        "ineligible host"
    );
    ensure!(
        ![
            "sec.gov",
            "www.google.com",
            "bing.com",
            "duckduckgo.com",
            "search.brave.com",
            "search.yahoo.com",
            "yandex.com",
            "baidu.com",
            "ecosia.org"
        ]
        .iter()
        .any(|s| d == *s || d.ends_with(&format!(".{s}"))),
        "source excluded by local policy"
    );
    ensure!(
        d != "google.com" && !(d.starts_with("www.google.") && u.path().starts_with("/search")),
        "external search excluded"
    );
    u.set_fragment(None);
    // Apply this to seed URLs, discovered links and every redirect, on all routes.
    for (key, value) in u.query_pairs() {
        let k = key.to_ascii_lowercase().replace('-', "_");
        ensure!(
            !matches!(
                k.as_str(),
                "password"
                    | "passwd"
                    | "authorization"
                    | "token"
                    | "access_token"
                    | "refresh_token"
                    | "api_key"
                    | "apikey"
                    | "client_secret"
                    | "sessionid"
                    | "session_id"
                    | "private_key"
                    | "x_amz_signature"
                    | "x_goog_signature"
            ),
            "credential parameter rejected"
        );
        ensure!(
            !matches!(k.as_str(), "action" | "cmd" | "do")
                || !matches!(
                    value.to_ascii_lowercase().as_str(),
                    "delete"
                        | "purchase"
                        | "transfer"
                        | "unsubscribe"
                        | "logout"
                        | "confirm_payment"
                ),
            "account action rejected"
        );
        ensure!(!crate::safety::suspect(&value), "unsafe link instruction");
    }
    for (path, _) in url::form_urlencoded::parse(u.path().as_bytes()) {
        ensure!(
            !path.split('/').any(|s| matches!(
                s.to_ascii_lowercase().as_str(),
                "unsubscribe" | "logout" | "delete-account" | "confirm-payment" | "reset-password"
            )),
            "account action rejected"
        );
        ensure!(!crate::safety::suspect(&path), "unsafe link instruction");
    }
    if u.query_pairs()
        .any(|(k, _)| k.starts_with("utm_") || matches!(k.as_ref(), "fbclid" | "gclid"))
    {
        let pairs = u
            .query_pairs()
            .filter(|(k, _)| !k.starts_with("utm_") && !matches!(k.as_ref(), "fbclid" | "gclid"))
            .map(|(k, v)| (k.into_owned(), v.into_owned()))
            .collect::<Vec<_>>();
        u.set_query(None);
        if !pairs.is_empty() {
            u.query_pairs_mut().extend_pairs(pairs);
        }
    }
    Ok(u)
}
pub fn noindex(s: &str) -> bool {
    s.split([',', ' ', ':'])
        .any(|a| matches!(a, "noindex" | "none" | "noarchive" | "nosnippet"))
}
#[derive(Default)]
struct HostState {
    next: Option<Instant>,
    robots: HashMap<String, (Instant, String)>,
    clients: HashMap<String, (Instant, Client)>,
}
pub struct Web {
    hosts: Mutex<HashMap<String, Arc<Mutex<HostState>>>>,
    slots: Semaphore,
}
#[derive(Default, Clone)]
pub struct Validators {
    pub etag: Option<String>,
    pub lm: Option<String>,
}
pub struct Fetch {
    pub url: Url,
    pub bytes: Option<Vec<u8>>,
    pub mime: String,
    pub tags: Validators,
    pub follow: bool,
}
impl HostState {
    async fn client(&mut self, u: &Url, route: &Route) -> Result<Client> {
        let host = u.host_str().unwrap();
        let key = route.key();
        if matches!(route, Route::Direct) {
            if let Some((t, c)) = self.clients.get(&key) {
                if t.elapsed() < Duration::from_secs(120) {
                    return Ok(c.clone());
                }
            }
        }
        let mut b = Client::builder()
            .user_agent(UA)
            .timeout(Duration::from_secs(20))
            .connect_timeout(Duration::from_secs(7))
            .redirect(Policy::none())
            .https_only(true)
            .no_proxy()
            .pool_idle_timeout(Duration::from_secs(45));
        if matches!(route, Route::Direct) {
            let addrs: Vec<SocketAddr> = timeout(Duration::from_secs(5), lookup_host((host, 443)))
                .await
                .context("DNS timeout")??
                .collect();
            ensure!(
                !addrs.is_empty() && addrs.iter().all(|a| public(a.ip())),
                "public DNS check failed"
            );
            b = b.resolve_to_addrs(host, &addrs);
        } else {
            b = route.client(b).await?
        }
        let c = b.build()?;
        if matches!(route, Route::Direct) {
            self.clients.insert(key, (Instant::now(), c.clone()));
        }
        Ok(c)
    }
    async fn request(
        &mut self,
        web: &Web,
        c: &Client,
        u: &Url,
        tags: &Validators,
        route: &Route,
        limit: usize,
    ) -> Result<(Response, Vec<u8>)> {
        if let Some(next) = self.next {
            let delay = next.saturating_duration_since(Instant::now());
            ensure!(delay <= Duration::from_secs(5), "publisher_backoff");
            sleep(delay).await;
        }
        let _permit = web.slots.acquire().await?;
        self.next = Some(Instant::now() + Duration::from_secs(1));
        let mut req=c.get(u.clone()).header(header::ACCEPT,"text/html,application/xhtml+xml,application/xml,application/rss+xml,application/json,application/pdf,text/plain,*/*;q=0.1");
        if let Some(v) = &tags.etag {
            req = req.header(header::IF_NONE_MATCH, v)
        }
        if let Some(v) = &tags.lm {
            req = req.header(header::IF_MODIFIED_SINCE, v)
        }
        let mut res = req.send().await.map_err(|e| e.without_url())?;
        if matches!(route, Route::Direct) {
            ensure!(
                res.remote_addr().is_some_and(|a| public(a.ip())),
                "destination rejected"
            )
        }
        let code = res.status().as_u16();
        if code == 429 || code == 403 || code == 401 || code >= 500 {
            let delay = res
                .headers()
                .get(header::RETRY_AFTER)
                .and_then(|h| h.to_str().ok())
                .and_then(|s| {
                    s.parse::<u64>().ok().or_else(|| {
                        chrono::DateTime::parse_from_rfc2822(s)
                            .ok()
                            .map(|d| (d.timestamp() - chrono::Utc::now().timestamp()).max(0) as u64)
                    })
                })
                .unwrap_or(if code == 403 || code == 401 { 900 } else { 60 });
            self.next = Some(Instant::now() + Duration::from_secs(delay.clamp(5, 31536000)));
        }
        let mut bytes = Vec::new();
        if code == 200 {
            ensure!(
                res.content_length().unwrap_or(0) <= limit as u64,
                "body_too_large"
            );
            while let Some(part) = res.chunk().await? {
                ensure!(bytes.len() + part.len() <= limit, "body_too_large");
                bytes.extend_from_slice(&part)
            }
        }
        Ok((res, bytes))
    }
}
impl Web {
    pub fn new() -> Self {
        Self {
            hosts: Mutex::default(),
            slots: Semaphore::new(12),
        }
    }
    pub async fn fetch(
        &self,
        mut u: Url,
        route: &Route,
        tags: Validators,
        domains: &[String],
    ) -> Result<Fetch> {
        for hop in 0..=3 {
            u = canonical(u)?;
            let domain = u.host_str().unwrap();
            ensure!(
                domains.is_empty()
                    || domains
                        .iter()
                        .any(|d| domain == d || domain.ends_with(&format!(".{d}"))),
                "redirect outside domain filter"
            );
            let origin = u.origin().ascii_serialization();
            let entry = {
                self.hosts
                    .lock()
                    .await
                    .entry(origin.clone())
                    .or_default()
                    .clone()
            };
            let mut state = entry.lock().await;
            let c = state.client(&u, route).await?;
            let key = route.key();
            if !state
                .robots
                .get(&key)
                .is_some_and(|(t, _)| t.elapsed() < Duration::from_secs(1800))
            {
                let r = Url::parse(&format!("{origin}/robots.txt"))?;
                let (resp, data) = state
                    .request(self, &c, &r, &Validators::default(), route, 1024 * 1024)
                    .await?;
                let rules = match resp.status().as_u16() {
                    200 => String::from_utf8_lossy(&data).into_owned(),
                    404 | 410 => String::new(),
                    x => bail!("robots_unavailable HTTP {x}"),
                };
                state.robots.insert(key.clone(), (Instant::now(), rules));
            }
            let rules = &state.robots[&key].1;
            ensure!(
                DefaultMatcher::default().one_agent_allowed_by_robots(rules, "Flames", u.as_str()),
                "robots_disallowed"
            );
            let empty = Validators::default();
            let (res, bytes) = state
                .request(
                    self,
                    &c,
                    &u,
                    if hop == 0 { &tags } else { &empty },
                    route,
                    LIMIT,
                )
                .await?;
            let code = res.status().as_u16();
            let h = |name: &str| {
                res.headers()
                    .get(name)
                    .and_then(|s| s.to_str().ok())
                    .map(str::to_owned)
            };
            if matches!(code, 301 | 302 | 303 | 307 | 308) {
                u = u.join(&h("location").context("missing location")?)?;
                continue;
            }
            ensure!(code == 200 || code == 304 && hop == 0, "HTTP {code}");
            let directives = res
                .headers()
                .get_all("x-robots-tag")
                .iter()
                .filter_map(|x| x.to_str().ok())
                .collect::<Vec<_>>()
                .join(",")
                .to_lowercase();
            ensure!(!noindex(&directives), "noindex");
            ensure!(
                !h("cache-control")
                    .unwrap_or_default()
                    .to_lowercase()
                    .contains("no-store"),
                "publisher_no_store"
            );
            let mime = h("content-type").unwrap_or_default().to_lowercase();
            return Ok(Fetch {
                url: u,
                bytes: (code == 200).then_some(bytes),
                mime,
                tags: Validators {
                    etag: h("etag"),
                    lm: h("last-modified"),
                },
                follow: !directives.contains("nofollow"),
            });
        }
        bail!("redirect limit")
    }
}
