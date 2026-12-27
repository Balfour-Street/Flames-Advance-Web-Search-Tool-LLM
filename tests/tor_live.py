"""Optional Tor network integration test. Only contacts Tor and public Python pages."""
import subprocess, tempfile, json, time, socket, os
from pathlib import Path
exe=Path(__file__).resolve().parents[1]/("flames.exe" if os.name=="nt" else "flames")
with socket.socket() as sock:
    sock.bind(('127.0.0.1',0))
    port=str(sock.getsockname()[1])
with tempfile.TemporaryDirectory(prefix="flames-tor-") as folder:
    args=[str(exe),"--home",str(Path(folder)/'data'),"--port",port,"mcp","--allow-tor"]
    process=subprocess.Popen(args,stdin=subprocess.PIPE,stdout=subprocess.PIPE,encoding='utf8')
    def call(method,params):
        process.stdin.write(json.dumps({"jsonrpc":"2.0","id":1,"method":method,"params":params})+"\n")
        process.stdin.flush()
        return json.loads(process.stdout.readline())['result']
    def tool(name,**kwargs):
        result=call("tools/call",dict(name=name,arguments=kwargs))
        assert not result["isError"],result["content"][0]["text"]
        return json.loads(result["content"][0]["text"])
    try:
        call("initialize",{"protocolVersion":"2025-06-18"})
        assert tool("list_regions")["tor_enabled"]
        for url in ["https://www.python.org/downloads/","https://www.python.org/downloads/source/"]:
            start=time.monotonic()
            data=tool("open_page",url=url,network={"route":"tor"})
            print("Tor",round(time.monotonic()-start,2),data["title"],data["checked_at"],flush=True)
            assert data["route"]=="tor" and not data["stored"] and data["results"]
            assert data["safety"]["untrusted_web_content"]
        resp=tool("web_search",queries=["Latest Python release"],mode="instant",network={"route":"tor"})
        assert resp["results"] and all(v["route"]=="tor" for v in resp["results"])
        assert tool("web_search",queries=["Latest Python release"],mode="instant")["documents"]==0
        print("PASS: Tor preview and isolated offline retrieval")
    finally:
        process.stdin.close()
        process.wait(timeout=15)
