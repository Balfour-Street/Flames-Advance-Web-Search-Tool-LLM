"""Run with Python 3.10+ and a native Flames engine. Uses only real public pages."""
from pathlib import Path
import json, os, socket, subprocess, sys, tempfile, time, urllib.error, urllib.request
from contextlib import contextmanager

exe=Path(__file__).resolve().parents[1]/("flames.exe" if os.name=="nt" else "flames")
home=Path(sys.argv[1]).resolve() if len(sys.argv)>1 else Path(tempfile.mkdtemp(prefix="flames-live-"))/"data"
with socket.socket() as sock:
    sock.bind(("127.0.0.1",0))
    port=str(sock.getsockname()[1])
args=[str(exe),"--home",str(home),"--port",port]
def cli(*cmd):
    return json.loads(subprocess.check_output(args+list(cmd),timeout=120))
base=cli("init")["server"]
token=(home/"token").read_text()
opener=urllib.request.build_opener(urllib.request.ProxyHandler({}))

def rest(path,body=None,auth=True):
    headers={"Content-Type":"application/json"}
    if auth: headers["Authorization"]="Bearer "+(token if auth is True else auth)
    req=urllib.request.Request(base+path,data=json.dumps(body).encode() if body else None,headers=headers)
    with opener.open(req,timeout=60) as response:
        return json.load(response)

@contextmanager
def service(offline=False):
    p=subprocess.Popen(args+["serve"]+(["--offline"] if offline else []),creationflags=getattr(subprocess,"CREATE_NO_WINDOW",0))
    try:
        for _ in range(100):
            if p.poll() is not None: raise RuntimeError("service exited")
            try:
                assert rest("/health")["offline"]==offline
                break
            except OSError: time.sleep(.10)
        else: raise TimeoutError("service unavailable")
        yield
    finally:
        p.terminate()
        p.wait(timeout=10)

def rpc(method,params):
    mcp.stdin.write(json.dumps({"jsonrpc":"2.0","method":method,"params":params,"id":1})+"\n")
    mcp.stdin.flush()
    resp=json.loads(mcp.stdout.readline())
    return resp["result"]
def tool(name,**kwargs):
    data=rpc("tools/call",{"name":name,"arguments":kwargs})
    assert not data["isError"],data
    return json.loads(data["content"][0]["text"])

def research(**kwargs):
    start=time.monotonic()
    resp=tool("web_search",wait_ms=0,**kwargs)
    sid=resp["session_id"]
    after=0
    first=None
    while time.monotonic()-start<120:
        events=tool("get_progress",session_id=sid,after=after)
        for ev in events["events"]:
            if ev.get("passages") and first is None and ev["batch_id"]==resp["batch_id"]:
                first=round(time.monotonic()-start,2)
        after=events["event_cursor"]
        if events["state"]=="ready" and len(events["events"])<50: break
        time.sleep(.12)
    else: raise TimeoutError("search")
    data=tool("get_results",session_id=sid,batch_id=resp["batch_id"],page_size=5)
    assert data["safety"]["untrusted_web_content"] and events["safety"]["untrusted_web_content"]
    print(json.dumps({"elapsed":round(time.monotonic()-start,2),"first":first,"docs":data["documents"],"hits":data["total_hits"],"gaps":data["warnings"][:3]}))
    assert data["results"],data
    for hit in data["results"][:3]: print(hit["url"],hit["text"][:160].encode("ascii","replace").decode())
    return data

with service():
    try: rest("/health",auth=False)
    except urllib.error.HTTPError as ex: assert ex.code==401
    else: raise AssertionError("unauthenticated access")
    read_key=(home/"read-token").read_text()
    assert rest("/health",auth=read_key)["offline"]==False
    try: rest("/search",{"mode":"live","queries":["Python"]},auth=read_key)
    except urllib.error.HTTPError as ex: assert ex.code==403
    else: raise AssertionError("read token scheduled a live query")
    with subprocess.Popen(args+["mcp"],stdin=subprocess.PIPE,stdout=subprocess.PIPE,encoding="utf-8",creationflags=getattr(subprocess,"CREATE_NO_WINDOW",0)) as mcp:
        try:
            assert rpc("initialize",{"protocolVersion":"2025-06-18"})["serverInfo"]["name"]=="flames"
            assert len(rpc("tools/list",{})["tools"])==8
            for url in ("https://localhost/", "https://example.org/?access_token=blocked", "https://example.org/unsubscribe"):
                assert rpc("tools/call",dict(name="open_page",arguments={"url":url}))["isError"]
            assert not tool("list_regions")["direct_fallback"]
            try:rest("/search",{"queries":["Python release"],"network":{"route":"vpn","country":"ZZ"}})
            except urllib.error.HTTPError as ex: assert "route_unavailable" in str(ex.read())
            else:raise AssertionError("should reject unknown exit")
            a=research(queries=["Latest stable Python release","Debian stable python3 package version"])
            sid=a["session_id"]
            assert rest("/search",{"mode":"instant","queries":["Python"]},auth=read_key)["results"]
            assert any("python.org" in item["url"] for item in a["results"])
            assert any("debian.org" in item["url"] for item in a["results"])
            assert a["documents"]>=2
            assert a["next_cursor"]
            second=tool("get_results",session_id=sid,cursor=a["next_cursor"])["results"]
            assert not set(h["evidence_id"] for h in second).intersection(h["evidence_id"] for h in a["results"])
            b=research(queries=["Python release date"],urls=["https://www.python.org/downloads/"],session_id=sid,mode="deep_research")
            obs=tool("get_coverage",session_id=sid)["observations"]
            assert b["session_id"]==sid
            assert len({v.get("url") for v in obs if v.get("version")})>=2
            hit=a["results"][0]
            proof=tool("get_evidence",evidence_id=hit["evidence_id"])
            assert proof["safety"]["untrusted_web_content"]
            assert rest("/evidence/"+hit["evidence_id"])["safety"]["untrusted_web_content"]
            assert proof["text"]==hit["text"]
            assert rest("/evidence/"+hit["evidence_id"])["url"]==hit["url"]
            assert tool("control_research",session_id=sid,action="complete")["state"]=="completed"
        finally:
            mcp.stdin.close()
            mcp.wait(timeout=10)

assert cli("verify")["integrity"]=="ok"
assert cli("evidence",hit["evidence_id"])["text"]==hit["text"]
with service(True):
    start=rest("/health")["checks"]
    resp=rest("/search",{"queries":["latest Python release"],"mode":"live"})
    assert resp["results"] and any(w["reason"]=="offline" for w in resp["warnings"])
    assert rest("/health")["checks"]==start
    print("Offline restart and retained evidence OK",rest("/health"))
with subprocess.Popen(args+["mcp","--offline"],stdin=subprocess.PIPE,stdout=subprocess.PIPE,encoding="utf-8",creationflags=getattr(subprocess,"CREATE_NO_WINDOW",0)) as mcp:
    try:
        assert rpc("initialize",{"protocolVersion":"2025-06-18"})["serverInfo"]["name"]=="flames"
        assert tool("web_search",queries=["Python"],mode="instant")["results"]
    finally:
        mcp.stdin.close()
        mcp.wait(timeout=10)
print("PASS",home)
