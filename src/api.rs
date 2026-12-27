use crate::research::{App, Engine, Request};
use anyhow::{Context, Result, bail, ensure};
use axum::{
    Json, Router,
    extract::{Path as RoutePath, Query, Request as Http, State},
    http::StatusCode,
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use clap::{Parser, Subcommand};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};
use uuid::Uuid;

#[derive(Parser)]
#[command(
    version,
    about = "Flames • independent web research with local evidence",
    after_help = "Copyright © 2026 Balfour Street. Free for private, noncommercial personal use only. See LICENSE."
)]
struct Args {
    #[arg(
        long,
        global = true,
        help = "Directory for local settings, token and evidence"
    )]
    home: Option<PathBuf>,
    #[arg(long, global = true, default_value_t = 8765)]
    port: u16,
    #[arg(long, global = true)]
    offline: bool,
    /// Permit clients to request the optional Tor transport
    #[arg(long, global = true)]
    allow_tor: bool,
    #[command(subcommand)]
    cmd: Cmd,
}
#[derive(Subcommand)]
enum Cmd {
    /// Initialise local storage and credentials
    Init,
    /// Run the authenticated local API
    Serve,
    /// Serve MCP over standard input/output
    Mcp,
    /// Search and return dated evidence as JSON
    Search {
        query: String,
        #[arg(long, default_value = "live")]
        mode: String,
        #[arg(long = "url")]
        urls: Vec<String>,
        #[arg(long = "domain")]
        domains: Vec<String>,
        #[arg(long)]
        country: Option<String>,
        /// Use only the bundled Tor transport for this search
        #[arg(long, conflicts_with = "country")]
        tor: bool,
        #[arg(long, default_value_t = 5)]
        limit: usize,
        #[arg(long)]
        as_of: Option<String>,
        #[arg(long, default_value_t = 0)]
        max_age_seconds: u64,
    },
    /// Inspect a retained citation and adjacent passages
    Evidence { id: String },
    /// List enrolled VPN exits
    Regions,
    /// Save a consistent offline database copy at a new path
    Backup { file: PathBuf },
    /// Check the local evidence database
    Verify,
    /// Display recent resumable session IDs
    Sessions,
    /// Show evidence from an existing session
    Results { session_id: String },
}
fn credential(path: &Path) -> Result<String> {
    if !path.exists() {
        use std::io::Write;
        fs::File::create_new(path)?.write_all(
            format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple()).as_bytes(),
        )?;
    }
    let key = fs::read_to_string(path)?.trim().to_owned();
    ensure!(
        key.len() == 64 && key.chars().all(|c| c.is_ascii_hexdigit()),
        "invalid credential file"
    );
    Ok(key)
}
pub fn init(dir: &Path) -> Result<String> {
    fs::create_dir_all(dir)?;
    let path = dir.join("token");
    if !path.exists() {
        #[cfg(windows)]
        {
            let output = std::process::Command::new("whoami.exe")
                .args(["/user", "/fo", "csv", "/nh"])
                .output()?;
            let who = String::from_utf8_lossy(&output.stdout);
            let sid = who
                .trim()
                .rsplit(',')
                .next()
                .unwrap_or("")
                .trim_matches('"');
            ensure!(
                sid.starts_with("S-1-") && sid[2..].chars().all(|c| c.is_ascii_digit() || c == '-'),
                "cannot identify current user"
            );
            let ok = std::process::Command::new("icacls.exe")
                .arg(dir)
                .args([
                    "/inheritance:r",
                    "/grant:r",
                    &format!("*{sid}:(OI)(CI)F"),
                    "*S-1-5-18:(OI)(CI)F",
                ])
                .output()?;
            ensure!(ok.status.success(), "could not protect application folder");
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?
        }
    }
    credential(&dir.join("read-token"))?;
    credential(&path)
}
#[derive(Clone)]
pub struct Remote {
    pub base: String,
    pub token: String,
    pub client: reqwest::Client,
}
impl Remote {
    pub async fn call(&self, path: &str, data: Option<Value>) -> Result<Value> {
        let u = format!("{}{path}", self.base);
        let r = if let Some(data) = data {
            self.client.post(u).json(&data)
        } else {
            self.client.get(u)
        };
        let res = r.bearer_auth(&self.token).send().await?;
        let code = res.status();
        let body: Value = res.json().await?;
        ensure!(code.is_success(), "{}", body["error"]);
        Ok(body)
    }
}
#[derive(Clone)]
struct Auth {
    host: String,
    bearer: String,
    read: String,
}
async fn guard(State(auth): State<Arc<Auth>>, req: Http, next: Next) -> Response {
    let headers = req.headers();
    if headers.get("host").and_then(|h| h.to_str().ok()) != Some(auth.host.as_str())
        || headers.contains_key("origin")
    {
        return StatusCode::FORBIDDEN.into_response();
    }
    let key = headers.get("authorization").and_then(|h| h.to_str().ok());
    if key == Some(auth.read.as_str()) {
        if req.method() == axum::http::Method::GET {
            return next.run(req).await;
        }
        if req.uri().path() != "/v1/search" {
            return StatusCode::FORBIDDEN.into_response();
        }
        let (parts, body) = req.into_parts();
        let Ok(bytes) = axum::body::to_bytes(body, 2 * 1024 * 1024).await else {
            return StatusCode::PAYLOAD_TOO_LARGE.into_response();
        };
        match serde_json::from_slice::<Request>(&bytes) {
            Ok(r) if r.mode.as_deref() == Some("instant") && r.session_id.is_none() => {
                return next
                    .run(Http::from_parts(parts, axum::body::Body::from(bytes)))
                    .await;
            }
            _ => return StatusCode::FORBIDDEN.into_response(),
        }
    }
    if key != Some(auth.bearer.as_str()) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    next.run(req).await
}
fn reply(res: Result<Value>) -> Response {
    match res {
        Ok(v) => Json(crate::safety::protect(v)).into_response(),
        Err(e) => {
            let msg = e.to_string();
            let code = if msg.contains("unknown") {
                StatusCode::NOT_FOUND
            } else if msg.contains("history_unavailable") {
                StatusCode::GONE
            } else {
                StatusCode::BAD_REQUEST
            };
            (code, Json(json!({"error":msg}))).into_response()
        }
    }
}
async fn serve(app: App, host: String, token: String, read: String) -> Result<()> {
    let listener = tokio::net::TcpListener::bind(&host).await?;
    app.recover()?;
    let auth = Arc::new(Auth {
        host: host.clone(),
        bearer: format!("Bearer {token}"),
        read: format!("Bearer {read}"),
    });
    let router =
        Router::new()
            .route(
                "/v1/health",
                get(|State(a): State<App>| async move {
                    reply(a.db().health().map(|mut h| {
                        h["offline"] = json!(a.offline);
                        h
                    }))
                }),
            )
            .route(
                "/v1/search",
                post(|State(a): State<App>, Json(r): Json<Request>| async move {
                    reply(a.start(r).await)
                }),
            )
            .route(
                "/v1/evidence/{id}",
                get(
                    |State(a): State<App>, RoutePath(id): RoutePath<String>| async move {
                        reply(a.db().evidence(&id))
                    },
                ),
            )
            .route(
                "/v1/regions",
                get(|State(a): State<App>| async move { Json(a.regions.list()) }),
            )
            .route(
                "/v1/sessions/{sid}/control",
                post(
                    |State(a): State<App>,
                     RoutePath(s): RoutePath<String>,
                     Json(v): Json<Value>| async move {
                        reply(a.control(&s, v["action"].as_str().unwrap_or("")))
                    },
                ),
            )
            .route(
                "/v1/sessions/{sid}/events",
                get(
                    |State(a): State<App>,
                     RoutePath(s): RoutePath<String>,
                     Query(p): Query<HashMap<String, String>>| async move {
                        reply(
                            a.db().events(
                                &s,
                                p.get("after").and_then(|x| x.parse().ok()).unwrap_or(0),
                            ),
                        )
                    },
                ),
            )
            .route(
                "/v1/sessions/{sid}/coverage",
                get(
                    |State(a): State<App>, RoutePath(s): RoutePath<String>| async move {
                        reply(a.coverage(&s))
                    },
                ),
            )
            .route(
                "/v1/sessions/{sid}/results",
                get(
                    |State(a): State<App>,
                     RoutePath(s): RoutePath<String>,
                     Query(p): Query<HashMap<String, String>>| async move {
                        reply(a.result(
                            &s,
                            p.get("batch_id").map(String::as_str),
                            p.get("page_size").and_then(|x| x.parse().ok()).unwrap_or(5),
                            p.get("cursor").map(String::as_str),
                        ))
                    },
                ),
            )
            .layer(middleware::from_fn_with_state(auth, guard))
            .with_state(app);
    eprintln!("Flames listening at http://{host}");
    axum::serve(listener, router)
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await?;
    Ok(())
}
pub struct ConsoleService(tokio::task::JoinHandle<()>);
impl ConsoleService {
    pub async fn stop(mut self) {
        self.0.abort();
        let _ = (&mut self.0).await;
    }
}
impl Drop for ConsoleService {
    fn drop(&mut self) {
        self.0.abort()
    }
}
fn default_home() -> Option<PathBuf> {
    #[cfg(windows)]
    let base = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
    #[cfg(target_os = "macos")]
    let base = std::env::home_dir().map(|p| p.join("Library/Application Support"));
    #[cfg(all(unix, not(target_os = "macos")))]
    let base = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::home_dir().map(|p| p.join(".local/share")));
    base.map(|p| p.join("Flames"))
}
// Share one Tor process for successive console searches. Respect any
// existing service's owner permissions instead of opening another listener.
pub async fn tor_service() -> Result<Option<ConsoleService>> {
    let dir = default_home().context("Local application data directory unavailable")?;
    ensure!(
        !dir.exists() || dir.join("token").exists() || fs::read_dir(&dir)?.next().is_none(),
        "Expected a dedicated Flames data folder"
    );
    let token = init(&dir)?;
    let lock = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(dir.join("writer.lock"))?;
    if lock.try_lock().is_err() {
        return Ok(None);
    }
    let read = credential(&dir.join("read-token"))?;
    let app = Engine::open(&dir, false, true)?;
    let handle = tokio::spawn(async move {
        let _lock = lock;
        if let Err(e) = serve(app, "127.0.0.1:8765".into(), token, read).await {
            eprintln!("Could not keep Tor warm: {e}");
        }
    });
    tokio::time::sleep(Duration::from_millis(120)).await;
    Ok(Some(ConsoleService(handle)))
}
pub async fn launch() -> Result<()> {
    if std::env::args_os().len() == 1 {
        return crate::console::run().await;
    }
    let args = Args::parse();
    let dir = args
        .home
        .or_else(default_home)
        .context("Set --home to a dedicated Flames directory")?;
    ensure!(
        !dir.exists() || dir.join("token").exists() || fs::read_dir(&dir)?.next().is_none(),
        "use a new or empty dedicated Flames data directory"
    );
    let token = init(&dir)?;
    let read = credential(&dir.join("read-token"))?;
    let host = format!("127.0.0.1:{}", args.port);
    let remote = Remote {
        base: format!("http://{host}/v1"),
        token: token.clone(),
        client: reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(610))
            .build()?,
    };
    let lock = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(dir.join("writer.lock"))?;
    let busy = lock.try_lock().is_err();
    if matches!(args.cmd, Cmd::Mcp) {
        if busy {
            if args.offline {
                ensure!(
                    remote.call("/health", None).await?["offline"] == true,
                    "running service is online"
                );
            }
            return crate::mcp::serve(remote).await;
        }
        let engine = Engine::open(&dir, args.offline, args.allow_tor)?;
        tokio::select! {
            biased;
            started=serve(engine,host,token,read)=>return started,
            served=crate::mcp::serve(remote)=>return served,
        }
    }
    if busy
        && !matches!(
            args.cmd,
            Cmd::Search { .. } | Cmd::Results { .. } | Cmd::Evidence { .. } | Cmd::Regions
        )
    {
        bail!("Data directory is in use. Stop the running instance first.")
    }
    let app = if !busy {
        Some(Engine::open(
            &dir,
            args.offline,
            args.allow_tor || matches!(&args.cmd, Cmd::Search { tor: true, .. }),
        )?)
    } else {
        None
    };
    let output = match args.cmd {
        Cmd::Serve => return serve(app.unwrap(), host, token, read).await,
        Cmd::Backup { file } => {
            ensure!(!file.exists(), "choose a new backup path");
            let db = app.unwrap();
            db.db()
                .db
                .execute("VACUUM INTO ?1", [file.to_str().context("invalid path")?])?;
            let copy = rusqlite::Connection::open_with_flags(
                &file,
                rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
            )?;
            let check: String = copy.query_row("PRAGMA integrity_check", [], |row| row.get(0))?;
            ensure!(check == "ok", "backup check failed");
            json!({"path":file,"integrity":check})
        }
        Cmd::Init => json!({"home":dir,"server":remote.base,"token_file":dir.join("token")}),
        Cmd::Regions => {
            if let Some(a) = app {
                a.regions.list()
            } else {
                remote.call("/regions", None).await?
            }
        }
        Cmd::Verify => app.unwrap().db().verify()?,
        Cmd::Sessions => {
            let a = app.unwrap();
            let db = a.db();
            let mut query = db
                .db
                .prepare("SELECT id,state,created FROM sessions ORDER BY rowid DESC LIMIT 40")?;
            let list=query.query_map([],|row|Ok(json!({"session_id":row.get::<_,String>(0)?,"state":row.get::<_,String>(1)?,"created":row.get::<_,String>(2)?})))?.collect::<rusqlite::Result<Vec<Value>>>()?;
            json!(list)
        }
        Cmd::Results { session_id } => {
            if let Some(a) = app {
                a.result(&session_id, None, 5, None)?
            } else {
                remote
                    .call(&format!("/sessions/{session_id}/results"), None)
                    .await?
            }
        }
        Cmd::Evidence { id } => {
            if let Some(a) = app {
                a.db().evidence(&id)?
            } else {
                remote.call(&format!("/evidence/{id}"), None).await?
            }
        }
        Cmd::Search {
            query,
            mode,
            urls,
            domains,
            country,
            tor,
            limit,
            max_age_seconds,
            as_of,
        } => {
            let preview = query.starts_with("https://")
                && !query.contains(char::is_whitespace)
                && urls.is_empty();
            let (queries, urls) = if preview {
                (vec![], vec![query])
            } else {
                (vec![query], urls)
            };
            let r = Request {
                queries,
                mode: Some(if args.offline { "instant".into() } else { mode }),
                urls,
                domains,
                network: if tor {
                    Some(crate::regions::Network {
                        route: "tor".into(),
                        country: None,
                    })
                } else {
                    country.map(|c| crate::regions::Network {
                        route: "vpn".into(),
                        country: Some(c),
                    })
                },
                page_size: Some(limit),
                as_of,
                wait_ms: Some(200),
                max_age_seconds: Some(max_age_seconds),
                ..Default::default()
            };
            let mut resp = if let Some(a) = &app {
                a.start(r).await?
            } else {
                remote.call("/search", Some(json!(r))).await?
            };
            if preview {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&crate::safety::protect(resp))?
                );
                return Ok(());
            }
            let sid = resp["session_id"]
                .as_str()
                .context("missing ID")?
                .to_string();
            if resp["state"] == "running" {
                let mut after = 0;
                loop {
                    let events = if let Some(a) = &app {
                        a.db().events(&sid, after)?
                    } else {
                        remote
                            .call(&format!("/sessions/{sid}/events?after={after}"), None)
                            .await?
                    };
                    after = events["event_cursor"].as_i64().unwrap_or(after);
                    for e in events["events"].as_array().into_iter().flatten() {
                        if let Some(url) = e["url"].as_str() {
                            if let Some(kind) = e["kind"].as_str() {
                                eprintln!("{kind}  {url}")
                            }
                        }
                    }
                    if events["state"] != "running" {
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(150)).await;
                }
                resp = if let Some(a) = &app {
                    a.result(&sid, None, limit, None)?
                } else {
                    remote
                        .call(&format!("/sessions/{sid}/results?page_size={limit}"), None)
                        .await?
                };
            }
            resp
        }
        Cmd::Mcp => unreachable!(),
    };
    println!(
        "{}",
        serde_json::to_string_pretty(&crate::safety::protect(output))?
    );
    Ok(())
}
