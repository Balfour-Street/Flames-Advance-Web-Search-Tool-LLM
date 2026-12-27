# Bonsai + Flames 0.3

Open PowerShell in the extracted Flames folder. Start Ollama locally with `bonsai-2:9b` installed. To try another tool-capable local model, set `$env:FLAMES_MODEL` to its installed name. Compatibility with the chat and tool format can vary. The host uses `http://127.0.0.1:11434` and disables thinking output.

```powershell
python -m venv .venv
.\.venv\Scripts\python.exe -m pip install -r .\Bonsai\requirements.txt
.\Bonsai\Run_Bonsai.cmd --hits 3 "Compare the latest Python and Debian Python releases."
.\Bonsai\Run_Bonsai.cmd --deep --rounds 10 --hits 8
.\Bonsai\Run_Bonsai.cmd --tor
```

Double-click **Run_Bonsai.cmd** to use the default settings. Ask a public research question and press Enter. A blank line exits. Each question starts a new conversation. Use one window per index.

For an enrolled VPN region use `--country GB` instead of `--tor`. Configure `regions.toml` under the Bonsai index first. See [command reference](../README.md) and [regional setup](../gateway/README.md).

## Reading the terminal

- **Model tool call** shows the planner's actual search terms, goal, optional starting pages and extra queries. It sees only your question, its own plans and numeric feedback.
- **Flames** shows the MCP request, session, batch, page activity and gaps. A partial result can contain useful evidence. Suspect fields are withheld and collection continues.
- **Evidence sent to Bonsai** shows the exact JSON passed to a separate reader with tools disabled. Excerpts are capped at 620 characters. The default is five passages per search and three attempts per question. Large runs select a mix of records across searches to fit the review context. The trace retains other returned records.
- **Bonsai** streams the answer and a short evidence summary. No private reasoning is requested. The counter shows time spent waiting for the model.
- **Citation check** reopens the stored record for each presented reference used by the reader. It checks source identity. Verify the interpretation yourself.

The launcher selects `FLAMES_VENV`, the project's `.venv`, an existing Desktop Play environment or the activated environment, in that order. Set `FLAMES_VENV` to the environment directory if needed. Set `FLAMES_EXE` to override the engine path. Use Python 3.10+ with the packages in `requirements.txt`. If building from source, compile the engine first.

## Audit files

The default location is `%LOCALAPPDATA%\Flames-Bonsai\runs`. Each timestamped folder has a readable `transcript.txt` and a detailed `trace.jsonl` containing model requests, visible responses, timing, MCP arguments and results. The separate Flames index in `%LOCALAPPDATA%\Flames-Bonsai\index` holds the evidence. These files contain your questions and retrieved passages. Avoid sharing them without review. Never share the index credentials. Use `--data` to select another private test location.
