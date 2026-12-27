# Regional access · optional and unverified

Flames 0.4 and the local model launcher support an existing WireGuard tunnel and the included Linux forwarding service `exit.py`. Supply your own gateway and keys. No country-specific exit was available for a live test. Verify route isolation and disconnect behaviour before use.

The console service reads `%LOCALAPPDATA%\Flames\regions.toml`. The local LLM host reads `%LOCALAPPDATA%\Flames-Local-LLM\index\regions.toml` by default. Initialize the matching home before adding this file. For local LLM, launch once and quit at the question prompt. Use `.\local_llm\Run_Flames.cmd --country GB` for an enrolled GB exit.

On macOS and Linux use the platform data paths in the [main guide](../README.md), then put `regions.toml` inside the engine home or the local model host's `index`. Use `./flames regions` and `./local_llm/Run_Flames.sh --country GB`.

- Windows checks the active network adapter and route through PowerShell.
- Linux requires iproute2. The selected route must use an active kernel WireGuard interface with the enrolled source address.
- macOS checks the route using `/sbin/route` and `ifconfig`. The interface must appear as a WireGuard `utun` interface in `wg show interfaces`. Install wireguard-tools in a standard Homebrew location. Unverifiable configurations, including some app-managed tunnels, fail closed.

## Requirements

- An authorised Linux server in the chosen region with outbound internet access, Python 3.11 or newer and a working private WireGuard interface.
- A WireGuard adapter connected to that server, with a distinct private address per peer. Route only the server's tunnel address through this peer. Keep private keys under your control.
- A server firewall limiting access to the private relay port to enrolled peers on the WireGuard interface. Deny outbound access from the relay to internal, administrative and metadata destinations. The relay uses the peer's tunnel IP as its identity. Configure WireGuard peer address bindings accordingly. Never expose this relay on the public internet.

See the [WireGuard setup guide](https://www.wireguard.com/quickstart/) for the underlying tunnel. Register a country only when you control or have permission to use the corresponding exit. Use publisher-provided regional pages when possible. Respect geographic restrictions, terms, subscription requirements and rate limits.

## Start the private relay

On the gateway, set `WG_INTERFACE` to the WireGuard interface name, `WG_SERVER_IP` to its private IPv4 address and `WG_CLIENT_IP` to the client tunnel's private IPv4 address. Run the following from the folder containing `exit.py`.

```sh
python3 exit.py --interface "$WG_INTERFACE" --bind "$WG_SERVER_IP" --peer "$WG_CLIENT_IP" --port 8128
```

The relay binds to the supplied Linux interface and IP. It accepts HTTP CONNECT requests to public IPv4 destinations on port 443. It resolves destination names at the gateway. Flames handles the publisher's HTTPS connection locally. The relay is an additional trust boundary and can observe destination hosts. The server and its firewall must be maintained by the owner.

## Enrol the route

Run `flames.exe init` once on the client. Create `regions.toml` in the data directory named in its output. Use a table per country. The following PowerShell prints a configuration block using operator-supplied addresses. Add it to that file and restart Flames.

```powershell
$country = (Read-Host 'Two-letter country code').ToUpperInvariant()
$server = Read-Host 'Private IPv4 address of the server inside the tunnel'
$client = Read-Host 'Private IPv4 address of this computer inside the tunnel'
"[exits.$country]"
"address = `"${server}:8128`""
"local_ip = `"$client`""
```

Run `.\flames.exe regions`. The list reports configured countries only. Use `.\flames.exe search "Python release" --country $country --url https://www.python.org/downloads/` to request one. An LLM can call `list_regions` and supply `network.route` set to `vpn` and `network.country` set to an enrolled code on `web_search`.

Verify the public address independently on a server you control, compare regional responses and test loss of the tunnel with a non-sensitive query. The client checks local routing before opening a proxied connection. If the profile is missing or the route check fails, the request fails. There is no automatic direct retry. A country code is an owner-supplied label and does not prove how a publisher classifies the connection.

Stop Flames and remove the relevant profile from `regions.toml` to disable it. Shut down the separate WireGuard interface and private relay if no longer required.
