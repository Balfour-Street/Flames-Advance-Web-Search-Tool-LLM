use crate::{
    extract::{self, Link},
    index::{Scope, terms},
    regions::{Network, Regions, Route},
    store::{Cached, Store, now},
    web::{Web, canonical},
};
use anyhow::{Context, Result, ensure};
use chrono::{DateTime, Utc};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeSet, HashMap, HashSet},
    path::Path,
    sync::{Arc, Mutex, MutexGuard},
    time::Duration,
};
use tokio::task::JoinSet;
use url::Url;
use uuid::Uuid;

pub type App = Arc<Engine>;
pub struct Engine {
    store: Mutex<Store>,
    pub regions: Regions,
    web: Web,
    pub offline: bool,
    sources: String,
    locks: tokio::sync::Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    parse_slots: tokio::sync::Semaphore,
}
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    #[serde(default)]
    pub queries: Vec<String>,
    #[serde(default)]
    pub urls: Vec<String>,
    pub session_id: Option<String>,
    pub mode: Option<String>,
    pub page_size: Option<usize>,
    pub wait_ms: Option<u64>,
    pub network: Option<Network>,
    pub max_age_seconds: Option<u64>,
    pub as_of: Option<String>,
    #[serde(default)]
    pub domains: Vec<String>,
}
fn host(u: &Url) -> &str {
    u.host_str().unwrap_or("")
}
fn eligible(u: &Url, ds: &[String]) -> bool {
    ds.is_empty()
        || ds
            .iter()
            .any(|d| host(u) == d || host(u).ends_with(&format!(".{d}")))
}
fn target(raw: &str) -> Result<Url> {
    canonical(Url::parse(&if raw.contains("://") {
        raw.to_owned()
    } else {
        format!("https://{raw}")
    })?)
}
fn score(link: &Link, qs: &[HashSet<String>]) -> usize {
    if crate::safety::suspect(&link.label) {
        return 0;
    }
    let url = link.url.to_lowercase();
    if url.contains('?') && url.contains("search")
        || [
            ".jpg", ".jpeg", ".png", ".svg", ".zip", ".exe", ".gz", ".tar", ".mp4", ".mp3", ".msi",
            ".whl", ".dmg", ".ico", ".asc", ".sig", ".bz2", ".xz", ".tgz", ".pkg", ".sha256",
            ".deb", ".rpm", ".iso",
        ]
        .iter()
        .any(|s| url.ends_with(s))
        || [
            "/login",
            "/logout",
            "/sign-in",
            "/register",
            "/signup",
            "/privacy",
            "/cart/",
            "/share?",
        ]
        .iter()
        .any(|s| url.contains(s))
    {
        return 0;
    }
    let path = url
        .split_once("://")
        .and_then(|(_, s)| s.split_once('/'))
        .map(|(_, s)| s)
        .unwrap_or("");
    let lt = terms(&link.label);
    let pt = terms(path);
    let a = qs
        .iter()
        .map(|q| {
            let specific = q
                .iter()
                .filter(|s| {
                    !matches!(
                        s.as_str(),
                        "news" | "latest" | "recent" | "today" | "current"
                    )
                })
                .collect::<Vec<_>>();
            if !specific.is_empty()
                && !specific
                    .iter()
                    .any(|w| lt.contains(w.as_str()) || pt.contains(w.as_str()))
            {
                return 0;
            }
            q.intersection(&lt).count() * 4 + q.intersection(&pt).count() * 2
        })
        .max()
        .unwrap_or_default();
    if a > 0 {
        a + usize::from(path.contains("release") || path.contains("latest"))
    } else {
        0
    }
}
impl Engine {
    pub fn open(path: &Path, offline: bool, allow_tor: bool) -> Result<App> {
        let mut regions = Regions::load(path)?;
        if allow_tor {
            regions.tor = Some(Arc::new(crate::tor::Runtime::new(path)))
        }
        let st = Store::open(path)?;
        let mut sources = include_str!("../sources.tsv").to_string();
        let custom = path.join("sources.tsv");
        if custom.exists() {
            sources.push('\n');
            sources.push_str(&std::fs::read_to_string(custom)?)
        }
        Ok(Arc::new(Self {
            store: Mutex::new(st),
            web: Web::new(),
            regions,
            sources,
            offline,
            locks: Default::default(),
            parse_slots: tokio::sync::Semaphore::new(2),
        }))
    }
    pub fn db(&self) -> MutexGuard<'_, Store> {
        self.store.lock().unwrap_or_else(|e| e.into_inner())
    }
    pub(crate) fn seeds(&self, r: &Request, route: &Route) -> Result<Vec<String>> {
        let mut result = BTreeSet::new();
        for s in &r.urls {
            let u = target(s)?;
            ensure!(eligible(&u, &r.domains), "URL outside domain filter");
            result.insert(u.to_string());
        }
        for d in &r.domains {
            if r.urls.is_empty() {
                result.insert(target(d)?.to_string());
            }
        }
        let st = self.db();
        let scope = st.scope(None, &route.key())?;
        for q in &r.queries {
            for w in q.split_whitespace() {
                let w = w.trim_matches(|c: char| matches!(c, ',' | ';' | '(' | ')' | '?' | '"'));
                if w.starts_with("https://")
                    || (w
                        .split('/')
                        .next()
                        .unwrap_or("")
                        .split('.')
                        .next_back()
                        .is_some_and(|s| {
                            matches!(
                                s,
                                "com"
                                    | "org"
                                    | "net"
                                    | "edu"
                                    | "gov"
                                    | "uk"
                                    | "eu"
                                    | "dev"
                                    | "io"
                                    | "de"
                                    | "fr"
                                    | "jp"
                                    | "ca"
                                    | "au"
                            )
                        })
                        && w.contains('.')
                        && !w.contains('@'))
                {
                    if let Ok(u) = target(w) {
                        if eligible(&u, &r.domains) {
                            result.insert(u.to_string());
                        }
                    }
                }
            }
            if !r.urls.is_empty() {
                continue;
            }
            let t = terms(q);
            let mut seeds = Vec::new();
            for line in self.sources.lines() {
                if let Some((tags, url)) = line.split_once('\t') {
                    let matched = terms(tags);
                    let weight = matched
                        .intersection(&t)
                        .map(|s| {
                            if matches!(
                                s.as_str(),
                                "news" | "latest" | "recent" | "world" | "current"
                            ) {
                                1
                            } else {
                                4
                            }
                        })
                        .sum::<usize>();
                    if weight > 0 {
                        if let Ok(u) = target(url.trim()) {
                            if eligible(&u, &r.domains) {
                                seeds.push((weight, u.to_string()))
                            }
                        }
                    }
                }
            }
            // Reuse publicly linked targets found during previous research.
            let mut learned = Vec::new();
            for id in scope.keys() {
                if let Some(doc) = st.index.get(id) {
                    for link in &doc.page.links {
                        let lw = terms(&link.label);
                        let weight = lw.intersection(&t).count();
                        if weight >= 2
                            && score(link, std::slice::from_ref(&t)) > 0
                            && target(&link.url).is_ok_and(|u| eligible(&u, &r.domains))
                        {
                            learned.push((weight, link.url.clone()))
                        }
                    }
                }
            }
            learned.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
            result.extend(learned.into_iter().take(2).map(|(_, u)| u));
            if seeds.iter().any(|(w, _)| *w >= 4) {
                seeds.retain(|(w, _)| *w >= 4)
            }
            seeds.sort_by(|a, b| b.0.cmp(&a.0));
            result.extend(seeds.into_iter().take(5).map(|(_, u)| u));
            for hit in st.index.rank(q, &scope, 3) {
                let Ok(u) = target(hit["url"].as_str().unwrap()) else {
                    continue;
                };
                if eligible(&u, &r.domains)
                    && terms(&format!("{} {}", hit["title"], hit["text"]))
                        .intersection(&t)
                        .count()
                        >= t.len().min(2)
                {
                    result.insert(u.to_string());
                }
            }
        }
        if result.is_empty() && r.domains.is_empty() {
            for u in [
                "https://feeds.bbci.co.uk/news/world/rss.xml",
                "https://www.theguardian.com/world/rss",
            ] {
                result.insert(u.into());
            }
        }
        Ok(result.into_iter().collect())
    }
    async fn collect(
        &self,
        s: &str,
        route: &Route,
        since: &str,
        age: u64,
        domains: &[String],
    ) -> Result<(Cached, String)> {
        let key = route.key();
        let lk = {
            let mut all = self.locks.lock().await;
            all.retain(|_, v| Arc::strong_count(v) > 1);
            all.entry(format!("{key}|{s}")).or_default().clone()
        };
        let _g = lk.lock().await;
        let cached = self.db().point(s, &key)?;
        if let Some(c) = &cached {
            let secs = Utc::now().timestamp() - DateTime::parse_from_rfc3339(&c.check)?.timestamp();
            if c.check.as_str() >= since || age > 0 && secs >= 0 && secs as u64 <= age {
                return Ok((cached.unwrap(), "reused_check".into()));
            }
        }
        let tags = cached.as_ref().map(|c| c.tags.clone()).unwrap_or_default();
        let f = self.web.fetch(target(s)?, route, tags, domains).await?;
        if let Some(bytes) = f.bytes {
            let _p = self.parse_slots.acquire().await?;
            let u = f.url.clone();
            let follow = f.follow;
            let (mut page, bytes) = tokio::task::spawn_blocking(move || -> Result<_> {
                let p = extract::parse(&bytes, &f.mime, &u)?;
                Ok((p, bytes))
            })
            .await??;
            if !follow {
                page.links.clear()
            }
            Ok((
                self.db()
                    .save(f.url.as_str(), &key, &bytes, page, &f.tags)?,
                "fetched".into(),
            ))
        } else {
            Ok((
                self.db()
                    .revalidate(cached.context("304 missing stored representation")?)?,
                "revalidated".into(),
            ))
        }
    }
    async fn preview(&self, r: Request) -> Result<Value> {
        let u = target(&r.urls[0])?;
        ensure!(eligible(&u, &r.domains), "URL outside domain filter");
        let route = self.regions.select(&r.network)?;
        let mode = r.mode.as_deref().unwrap_or("live");
        ensure!(
            matches!(mode, "live" | "instant" | "deep_research") && r.as_of.is_none(),
            "invalid preview mode"
        );
        let local = self.offline || mode == "instant";
        let c = if local {
            self.db()
                .point(u.as_str(), &route.key())?
                .context("Page unavailable offline")?
        } else {
            self.collect(
                u.as_str(),
                &route,
                &now(),
                r.max_age_seconds.unwrap_or(0),
                &r.domains,
            )
            .await?
            .0
        };
        let d = c.doc;
        let s = self.db();
        let results: Vec<_> = (0..d.page.passages.len().min(3))
            .map(|i| s.index.evidence(&d, i, &c.check))
            .collect();
        Ok(
            json!({"preview":true,"title":d.page.title,"url":d.url,"checked_at":c.check,
        "stored":local,"route":route.key().split(':').next(),"links":d.page.links.iter().filter(|l|
            !l.label.is_empty()&&!l.url.contains("/login")&&!l.url.contains("/signup")
        ).take(12).collect::<Vec<_>>(),"results":results,"warnings":d.page.warnings}),
        )
    }
    pub async fn start(self: &App, mut r: Request) -> Result<Value> {
        if r.queries.is_empty() && r.urls.len() == 1 && r.session_id.is_none() {
            return self.preview(r).await;
        }
        ensure!(
            !r.queries.is_empty()
                && r.queries
                    .iter()
                    .all(|s| !s.trim().is_empty() && s.len() <= 4096),
            "provide nonempty queries up to 4096 bytes each"
        );
        let sid = r
            .session_id
            .clone()
            .unwrap_or_else(|| Uuid::new_v4().to_string());
        let job = Uuid::new_v4().to_string();
        if r.session_id.is_some() {
            let s = self.db();
            ensure!(
                matches!(s.state(&sid)?.as_str(), "ready" | "running"),
                "session is closed or paused"
            );
            let first: String = s.db.query_row(
                "SELECT request FROM jobs WHERE sid=? ORDER BY rowid DESC LIMIT 1",
                [&sid],
                |row| row.get(0),
            )?;
            let prev: Request = serde_json::from_str(&first)?;
            if r.network.is_none() {
                r.network = prev.network
            }
            if r.mode.is_none() {
                r.mode = prev.mode
            }
            if r.domains.is_empty() {
                r.domains = prev.domains
            }
            if r.max_age_seconds.is_none() {
                r.max_age_seconds = prev.max_age_seconds
            }
        }
        let mode = r.mode.get_or_insert("live".into()).clone();
        ensure!(
            matches!(mode.as_str(), "instant" | "live" | "deep_research"),
            "invalid mode"
        );
        ensure!(
            r.as_of.is_none() || mode == "instant",
            "as_of requires instant mode"
        );
        for d in &r.domains {
            ensure!(host(&target(d)?) == d, "expected a lowercase domain name")
        }
        for url in &r.urls {
            target(url)?;
        }
        let route = self.regions.select(&r.network)?;
        if let Some(t) = &r.as_of {
            r.as_of = Some(
                DateTime::parse_from_rfc3339(t)?
                    .with_timezone(&Utc)
                    .to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
            )
        }
        let local = mode == "instant" || self.offline;
        let seeds = if local {
            Vec::new()
        } else {
            self.seeds(&r, &route)?
        };
        let t = now();
        {
            let mut s = self.db();
            let mut scope = s.scope(r.as_of.as_deref(), &route.key())?;
            scope.retain(|id, _| {
                s.index
                    .get(id)
                    .is_some_and(|d| target(&d.url).is_ok_and(|u| eligible(&u, &r.domains)))
            });
            let tx = s.db.transaction()?;
            if r.session_id.is_none() {
                tx.execute(
                    "INSERT INTO sessions VALUES(?,'running',?)",
                    params![sid, t],
                )?;
            }
            tx.execute("UPDATE sessions SET state='running' WHERE id=?", [&sid])?;
            tx.execute(
                "INSERT INTO jobs VALUES(?,?,?,'running',?)",
                params![job, sid, serde_json::to_string(&r)?, t],
            )?;
            if local {
                for (v, c) in &scope {
                    tx.execute("INSERT INTO hits VALUES(?,?,?)", params![job, v, c])?;
                }
            }
            tx.commit()?;
            if !local {
                for q in &r.queries {
                    let preview = s.index.rank(q, &scope, 3);
                    if !preview.is_empty() {
                        s.event(
                            &sid,
                            &job,
                            json!({"kind":"pending_check","results":preview}),
                        )?;
                    }
                }
            } else if mode != "instant" {
                s.event(&sid, &job, json!({"kind":"warning","reason":"offline"}))?
            }
        }
        if local {
            self.finish(&sid, &job, None)?
        } else {
            self.launch(sid.clone(), job.clone(), r.clone(), seeds, route, t);
        }
        let wait = r.wait_ms.unwrap_or(500);
        let deadline = tokio::time::Instant::now() + Duration::from_millis(wait.min(600_000));
        while tokio::time::Instant::now() < deadline {
            if self
                .db()
                .db
                .query_row("SELECT state FROM jobs WHERE id=?", [&job], |row| {
                    row.get::<_, String>(0)
                })?
                != "running"
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        self.result(&sid, Some(&job), r.page_size.unwrap_or(5), None)
    }
    pub(crate) fn launch(
        self: &App,
        sid: String,
        job: String,
        r: Request,
        seeds: Vec<String>,
        route: Route,
        t: String,
    ) {
        let app = self.clone();
        tokio::spawn(async move {
            let res = app.run(&sid, &job, r, seeds, route, t).await;
            if let Err(e) = app.finish(&sid, &job, res.err().map(|e| e.to_string())) {
                eprintln!("Unable to finish batch: {e}")
            }
        });
    }
    fn finish(&self, sid: &str, job: &str, error: Option<String>) -> Result<()> {
        let s = self.db();
        if let Some(ref reason) = error {
            s.event(sid, job, json!({"kind":"warning","reason":reason}))?;
        }
        s.db.execute(
            "UPDATE jobs SET state=? WHERE id=? AND state='running'",
            params![
                if error.is_some() {
                    "failed"
                } else {
                    "completed"
                },
                job
            ],
        )?;
        s.db.execute("UPDATE sessions SET state='ready' WHERE id=? AND state='running' AND NOT EXISTS(SELECT 1 FROM jobs WHERE sid=? AND state='running')",params![sid,sid])?;
        Ok(())
    }
    async fn run(
        self: &App,
        sid: &str,
        job: &str,
        r: Request,
        seeds: Vec<String>,
        route: Route,
        t: String,
    ) -> Result<()> {
        if let Route::Tor(runtime) = &route {
            runtime.checked_port().await?;
        }
        let mut queue: std::collections::VecDeque<_> =
            seeds.into_iter().map(|u| (u, 0usize)).collect();
        let mut seen: HashSet<_> = queue.iter().map(|(s, _)| s.clone()).collect();
        let mut workers = JoinSet::new();
        let qs = r.queries.iter().map(|q| terms(q)).collect::<Vec<_>>();
        let deep = r.mode.as_deref() == Some("deep_research");
        let mut good = 0;
        loop {
            let state = self.db().state(sid)?;
            match state.as_str() {
                "cancelled" | "completed" => return Ok(()),
                "paused" => {
                    tokio::time::sleep(Duration::from_millis(200)).await;
                    continue;
                }
                _ => {}
            }
            while workers.len() < 12 {
                let Some((s, level)) = queue.pop_front() else {
                    break;
                };
                let app = self.clone();
                let route = route.clone();
                let t = t.clone();
                let domains = r.domains.clone();
                workers.spawn(async move {
                    let res = app
                        .collect(&s, &route, &t, r.max_age_seconds.unwrap_or(0), &domains)
                        .await;
                    (s, level, res)
                });
            }
            if workers.is_empty() {
                break;
            }
            let Some(res) = tokio::time::timeout(Duration::from_millis(250), workers.join_next())
                .await
                .ok()
                .flatten()
            else {
                continue;
            };
            let (s, level, result) = res?;
            let (c, kind) = match result {
                Ok(x) => x,
                Err(e) => {
                    self.db().event(
                        sid,
                        job,
                        json!({"kind":"warning","url":s,"reason":format!("{e:#}")}),
                    )?;
                    continue;
                }
            };
            let d = c.doc;
            seen.insert(d.url.clone());
            let mut options: Vec<_> = d
                .page
                .links
                .iter()
                .filter_map(|link| {
                    if seen.contains(&link.url) {
                        return None;
                    }
                    let u = target(&link.url).ok()?;
                    if !eligible(&u, &r.domains) {
                        return None;
                    }
                    let weight = score(link, &qs);
                    if weight == 0 {
                        return None;
                    }
                    let external = u.host_str() != target(&d.url).ok()?.host_str();
                    Some((weight + if external { 2 } else { 0 }, link))
                })
                .collect();
            options.sort_by(|a, b| b.0.cmp(&a.0));
            let mut leads = Vec::new();
            for (i, (weight, l)) in options.iter().take(12).enumerate() {
                let explore = if level == 0 {
                    i < (if deep { 4 } else { 2 })
                } else {
                    deep && i == 0 && *weight >= level * 5 + 3
                };
                if explore && seen.insert(l.url.clone()) {
                    queue.push_back((l.url.clone(), level + 1))
                }
                leads.push(json!({"url":l.url,"label":l.label,"queued":explore}));
            }
            let st = self.db();
            st.db.execute(
                "INSERT OR REPLACE INTO hits VALUES(?,?,?)",
                params![job, d.id, c.check],
            )?;
            let single = Scope::from([(d.id.clone(), c.check.clone())]);
            let passages = r
                .queries
                .iter()
                .flat_map(|q| st.index.rank(q, &single, 1))
                .take(3)
                .collect::<Vec<_>>();
            good += passages.len();
            st.event(sid,job,json!({"kind":kind,"requested":s,"url":d.url,"checked_at":c.check,"version":d.id,"passages":passages,"warnings":d.page.warnings,"leads":leads,"remaining":queue.len()+workers.len()}))?;
        }
        if good == 0 {
            self.db().event(sid,job,json!({"kind":"warning","reason":"no_new_leads","detail":"Supply more relevant URLs or alternate terms in this session."}))?
        }
        Ok(())
    }
}
