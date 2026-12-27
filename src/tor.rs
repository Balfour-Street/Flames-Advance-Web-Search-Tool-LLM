use anyhow::{Context, Result, bail, ensure};
use reqwest::{Client, Proxy, redirect::Policy};
#[cfg(windows)]
use sha2::{Digest, Sha256};
use std::{
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, BufReader},
    process::{Child, Command},
    sync::Mutex,
    time::{Instant, timeout},
};

#[cfg(windows)]
const PIN: &str = "67a4e82af0ff88e04d0cda06d185ce9f140001f182d485295f6e0442925abf43";
struct Running {
    process: Child,
    port: u16,
}
struct State {
    running: Option<Running>,
    failed: Option<Instant>,
}
pub struct Runtime {
    path: PathBuf,
    state: Mutex<State>,
}
#[cfg(unix)]
fn binary() -> Result<PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    let candidates = match std::env::var_os("FLAMES_TOR_BIN") {
        Some(s) => vec![PathBuf::from(s)],
        None => vec![
            PathBuf::from("/usr/bin/tor"),
            PathBuf::from("/opt/homebrew/bin/tor"),
            PathBuf::from("/usr/local/bin/tor"),
        ],
    };
    candidates
        .into_iter()
        .find(|p| {
            p.is_absolute()
                && p.metadata().is_ok_and(|m| {
                    m.is_file()
                        && m.permissions().mode() & 0o111 != 0
                        && m.permissions().mode() & 0o002 == 0
                })
        })
        .context("Install Tor from a trusted package or set FLAMES_TOR_BIN to its absolute path")
}
#[cfg(windows)]
fn binary() -> Result<PathBuf> {
    Ok(std::env::current_exe()?
        .parent()
        .context("unknown application directory")?
        .join("TorRuntime/tor/tor.exe"))
}
fn proxy(port: u16) -> Result<Proxy> {
    Ok(Proxy::all(format!("socks5h://127.0.0.1:{port}"))?)
}
impl Runtime {
    pub fn available() -> bool {
        binary().is_ok_and(|p| p.is_file())
    }
    pub fn new(home: &Path) -> Self {
        Self {
            path: home.join("tor-client"),
            state: Mutex::new(State {
                running: None,
                failed: None,
            }),
        }
    }
    pub async fn checked_port(&self) -> Result<u16> {
        let mut s = self.state.lock().await;
        if let Some(r) = s.running.as_mut() {
            if r.process.try_wait()?.is_none() {
                return Ok(r.port);
            }
            s.running = None;
        }
        if s.failed
            .is_some_and(|t| t.elapsed() < Duration::from_secs(30))
        {
            bail!("Tor connection unavailable. Try again in 30 seconds. No direct retry.")
        }
        let attempt = timeout(Duration::from_secs(80), self.launch())
            .await
            .context("Tor startup timed out")
            .and_then(|x| x);
        match attempt {
            Ok(r) => {
                let port = r.port;
                s.running = Some(r);
                s.failed = None;
                Ok(port)
            }
            Err(e) => {
                s.failed = Some(Instant::now());
                bail!("Tor unavailable. No direct retry. {e:#}")
            }
        }
    }
    pub async fn client(&self, b: reqwest::ClientBuilder) -> Result<reqwest::ClientBuilder> {
        let port = self.checked_port().await?;
        Ok(b.no_proxy()
            .proxy(proxy(port)?)
            .connect_timeout(Duration::from_secs(18))
            .timeout(Duration::from_secs(35)))
    }
    async fn launch(&self) -> Result<Running> {
        let exe = binary()?;
        #[cfg(windows)]
        {
            let data = tokio::fs::read(&exe)
                .await
                .context("Keep TorRuntime beside flames.exe")?;
            ensure!(
                format!("{:x}", Sha256::digest(data)) == PIN,
                "Bundled Tor checksum mismatch"
            );
        }
        tokio::fs::create_dir_all(&self.path).await?;
        let home = tokio::fs::canonicalize(&self.path).await?;
        #[cfg(windows)]
        let home = home
            .to_str()
            .context("Tor path encoding")?
            .trim_start_matches(r"\\?\");
        let rc = Path::new(&home).join("flames.torrc");
        tokio::fs::write(
            &rc,
            b"ClientOnly 1\nSafeSocks 1\nSocksPort auto\nLog notice stdout\n",
        )
        .await?;
        let mut cmd = Command::new(exe);
        #[cfg(windows)]
        cmd.creation_flags(0x08000000);
        let mut process = cmd
            .arg("-f")
            .arg(rc)
            .arg("--DataDirectory")
            .arg(home)
            .arg("--__OwningControllerProcess")
            .arg(std::process::id().to_string())
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()?;
        let mut lines = BufReader::new(process.stdout.take().context("Tor stdout")?).lines();
        eprintln!("Starting Tor and checking its exit. The first connection may take a minute.");
        let mut listen = None;
        let port = loop {
            let line = lines
                .next_line()
                .await?
                .context("Tor stopped during startup")?;
            if let Some((_, end)) =
                line.split_once("Opened Socks listener connection (ready) on 127.0.0.1:")
            {
                listen = end.trim().parse::<u16>().ok()
            }
            if line.contains("Bootstrapped 100%") {
                break listen.context("no local Tor listener")?;
            }
        };
        tokio::spawn(async move { while let Ok(Some(_)) = lines.next_line().await {} });
        let c = Client::builder()
            .no_proxy()
            .proxy(proxy(port)?)
            .redirect(Policy::none())
            .timeout(Duration::from_secs(20))
            .build()?;
        let status: serde_json::Value = c
            .get("https://check.torproject.org/api/ip")
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;
        ensure!(
            status["IsTor"] == true,
            "Tor Project could not verify this exit"
        );
        eprintln!("Tor exit verified.");
        Ok(Running { process, port })
    }
}
