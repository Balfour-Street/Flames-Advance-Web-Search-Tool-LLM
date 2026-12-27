"""HTTPS CONNECT relay for a private, operator-managed Linux WireGuard peer."""
import argparse
import asyncio
import ipaddress
import socket
from contextlib import suppress

async def pump(reader, writer):
    while data := await asyncio.wait_for(reader.read(65536), timeout=35):
        writer.write(data)
        await writer.drain()
    if writer.can_write_eof():
        writer.write_eof()

async def relay(client, reply):
    remote = None
    try:
        if reply.get_extra_info("peername")[0] not in peers:
            return
        async with slots:
            async with asyncio.timeout(45):
                head = await asyncio.wait_for(client.readuntil(b"\r\n\r\n"), 5)
                method, authority, version = head.split(b"\r\n", 1)[0].decode("ascii").split()
                name, port = authority.rsplit(":", 1)
                if method != "CONNECT" or port != "443" or version != "HTTP/1.1":
                    raise ValueError("CONNECT required")
                if len(name)>253 or "." not in name or not all(ch.isalnum() or ch in ".-" for ch in name):
                    raise ValueError("hostname required")
                answers = await asyncio.get_running_loop().getaddrinfo(name,443,type=socket.SOCK_STREAM, family=socket.AF_INET)
                for record in answers:
                    ip = ipaddress.ip_address(record[4][0])
                    if not ip.is_global or ip.is_multicast or str(ip) == "168.63.129.16":
                        raise ValueError("nonpublic address")
                upstream, remote = await asyncio.open_connection(answers[0][4][0],443)
                reply.write(b"HTTP/1.1 200 Connection Established\r\n\r\n")
                await reply.drain()
                async with asyncio.TaskGroup() as group:
                    group.create_task(pump(client,remote))
                    group.create_task(pump(upstream,reply))
    except Exception:
        if remote is None:
            with suppress(OSError):
                reply.write(b"HTTP/1.1 502 Bad Gateway\r\nConnection: close\r\n\r\n")
    finally:
        if remote:
            remote.close()
        reply.close()

async def run():
    with socket.socket(socket.AF_INET,socket.SOCK_STREAM) as listener:
        listener.setsockopt(socket.SOL_SOCKET,socket.SO_BINDTODEVICE,args.interface.encode()+b"\0")
        listener.bind((args.bind, args.port))
        listener.listen(32)
        listener.setblocking(False)
        async with await asyncio.start_server(relay,sock=listener,limit=8192) as server:
            await server.serve_forever()

if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--interface",required=True)
    parser.add_argument("--bind",required=True)
    parser.add_argument("--peer",action="append",required=True)
    parser.add_argument("--port",type=int,default=8128)
    args=parser.parse_args()
    peers=set(args.peer)
    private=[ipaddress.ip_network(n) for n in ("10.0.0.0/8","172.16.0.0/12","192.168.0.0/16")]
    for addr in [args.bind,*peers]:
        if not any(ipaddress.IPv4Address(addr) in n for n in private):
            parser.error("only private WireGuard addresses are allowed")
    with open("/sys/class/net/"+args.interface+"/type", encoding="ascii") as f:
        if f.read().strip()!="65534":
            parser.error("expected a point-to-point tunnel")
    slots=asyncio.Semaphore(24)
    asyncio.run(run())
