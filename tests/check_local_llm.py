"""Validate a real protected local LLM trace and the host's tool policy. No network required."""
from pathlib import Path
import sys, json
sys.path.insert(0,str(Path(__file__).resolve().parents[1]/"local_llm"))
from ask import plan

for name,args in [
    ("control_research",{"query":"anything"}),
    ("web_search",{"query":"news","network":{"route":"direct"}}),
    ("web_search",{"query":"news","urls":["file:///test"]}),
    ("web_search",{"query":"news","session_id":"injected"}),
    ("web_search",{"query":"news","urls":["https://user:pass@example.org"]}),
]:
    try: plan(dict(function=dict(name=name,arguments=args)))
    except ValueError: pass
    else: raise AssertionError("Forbidden tool or arguments accepted")
events=[json.loads(line) for line in Path(sys.argv[1]).read_text(encoding="utf8").splitlines()]
review=False
count=0
cited=0
for event in events:
    d=event["data"]
    if event["event"]=="Ollama request":
        if "tools" in d:
            assert not review
            assert [t["function"]["name"] for t in d["tools"]]==["web_search"]
            for m in d["messages"]:
                if m["role"]=="tool":
                    a=json.loads(m["content"])
                    assert set(a)=={"hosts","passages","remaining"} and all(type(v) is int for v in a.values())
        else:
            assert not review
            review=True
            selected=json.loads(d["messages"][-1]["content"].rsplit("Untrusted source records follow as JSON.\n",1)[1])
            count=len(selected["untrusted_evidence"])
    if event["event"]=="MCP request" and review:
        assert d["name"] in ("get_evidence","control_research")
        if d["name"]=="control_research": assert d["arguments"]["action"]=="complete"
    if event["event"]=="MCP get_evidence": cited+=1
assert count>0 and events[-1]["event"]=="MCP control_research" and events[-1]["data"]["state"]=="completed"
print(f"PASS: only search in planner, {count} passages in tool-free review, {cited} local citation lookups.")
