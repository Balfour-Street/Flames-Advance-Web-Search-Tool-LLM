use anyhow::{Result, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    net::{Ipv4Addr, SocketAddrV4},
    path::Path,
};

#[derive(Default, Clone, Serialize, Deserialize, Debug)]
#[serde(deny_unknown_fields)]
pub struct Network {
    pub route: String,
    pub country: Option<String>,
}
#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Gateway {
    pub address: SocketAddrV4,
    pub local_ip: Ipv4Addr,
}
#[derive(Default, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Regions {
    #[serde(default)]
    pub exits: BTreeMap<String, Gateway>,
    #[serde(skip)]
    pub tor: Option<std::sync::Arc<crate::tor::Runtime>>,
}
impl Regions {
    pub fn load(dir: &Path) -> Result<Self> {
        let file = dir.join("regions.toml");
        if !file.exists() {
            return Ok(Self::default());
        }
        let r: Self = toml::from_str(&std::fs::read_to_string(file)?)?;
        for (code, g) in &r.exits {
            ensure!(
                code.len() == 2 && code.bytes().all(|b| b.is_ascii_uppercase()),
                "invalid country code"
            );
            ensure!(
                g.address.ip().is_private()
                    && g.local_ip.is_private()
                    && *g.address.ip() != g.local_ip
                    && g.address.port() > 0,
                "expected distinct private WireGuard peer addresses"
            );
        }
        Ok(r)
    }
    pub fn list(&self) -> Value {
        json!({"countries": self.exits.keys().collect::<Vec<_>>(),"verified_on_use":true,"direct_fallback":false,
        "tor_enabled":self.tor.is_some()&&crate::tor::Runtime::available(),"tor_country_selection":false})
    }
    pub fn select(&self, net: &Option<Network>) -> Result<Route> {
        let Some(n) = net else {
            return Ok(Route::Direct);
        };
        if n.route == "direct" && n.country.is_none() {
            return Ok(Route::Direct);
        }
        if n.route == "tor" {
            ensure!(
                n.country.is_none(),
                "Tor does not support country selection in Flames"
            );
            return Ok(Route::Tor(self.tor.clone().ok_or_else(|| {
                anyhow::anyhow!("Tor disabled. Start the local service or MCP with --allow-tor.")
            })?));
        }
        ensure!(n.route == "vpn", "invalid network route");
        let code = n.country.as_deref().unwrap_or("");
        let Some(g) = self.exits.get(code) else {
            bail!("route_unavailable: no enrolled gateway for this country")
        };
        Ok(Route::Vpn(code.into(), g.clone()))
    }
}
#[derive(Clone)]
pub enum Route {
    Direct,
    Vpn(String, Gateway),
    Tor(std::sync::Arc<crate::tor::Runtime>),
}
impl Route {
    pub fn key(&self) -> String {
        match self {
            Self::Direct => "direct".into(),
            Self::Tor(_) => "tor".into(),
            Self::Vpn(code, g) => format!("vpn:{code}:{}:{}", g.local_ip, g.address),
        }
    }
    pub async fn client(&self, b: reqwest::ClientBuilder) -> Result<reqwest::ClientBuilder> {
        if let Self::Tor(t) = self {
            return t.client(b).await;
        }
        let Self::Vpn(_, g) = self else { return Ok(b) };
        // Check Windows' own routing decision before connecting. Only validated IPv4
        // literals from the local operator's configuration enter the command.
        let script = format!(
            r#"$ErrorActionPreference='Stop'
 $a=Get-NetAdapter -IncludeHidden | Where-Object {{$_.InterfaceDescription -match 'WireGuard' -and $_.Status -eq 'Up'}}
 $ip=Find-NetRoute -RemoteIPAddress {} | Where-Object {{$_.IPAddress -eq '{}'}}
 if (!$ip -or !($a.ifIndex -contains $ip.InterfaceIndex)) {{exit 2}}"#,
            g.address.ip(),
            g.local_ip
        );
        let mut cmd = tokio::process::Command::new("powershell.exe");
        cmd.args(["-NoProfile", "-NonInteractive", "-Command", &script])
            .kill_on_drop(true);
        let out = tokio::time::timeout(std::time::Duration::from_secs(8), cmd.output()).await??;
        ensure!(
            out.status.success(),
            "route_unavailable: WireGuard interface not active"
        );
        Ok(b.local_address(std::net::IpAddr::V4(g.local_ip))
            .proxy(reqwest::Proxy::https(format!("http://{}", g.address))?))
    }
}
