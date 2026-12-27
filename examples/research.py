"""Run with the Windows flames-search wheel installed. JSON on stdout."""
import argparse
import json
import sys

from flames_search import Flames

parser = argparse.ArgumentParser()
parser.add_argument("question", nargs="?", default="Latest stable Python release")
parser.add_argument("--url", action="append", default=[])
parser.add_argument("--home", help="Dedicated Flames data folder")
parser.add_argument("--offline", action="store_true")
args = parser.parse_args()
client = Flames(home=args.home)
page = client.search(args.question, urls=args.url, mode="instant" if args.offline else "live")
records = []
for hit in page["results"]:
    if {"text", "url"}.intersection(hit.get("withheld_fields", [])):
        continue
    proof = client.evidence(hit["evidence_id"])
    if any(proof[k] != hit[k] for k in ("url", "text", "evidence_id")):
        raise RuntimeError("The stored citation differs from the search result")
    records.append({k: hit.get(k) for k in ("title", "url", "locator", "text", "published_at",
                                            "checked_at", "evidence_id")})
sys.stdout.reconfigure(encoding="utf-8")
print(json.dumps({"coverage": page.get("coverage", "preview"),
                  "warnings": page.get("warnings", []), "untrusted_evidence": records},
                 ensure_ascii=False, indent=2))
