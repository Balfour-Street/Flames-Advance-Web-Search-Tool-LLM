# Flames with a local LLM

The launcher connects to your local Ollama service at `127.0.0.1:11434`. Start Ollama and install at least one chat model of your choice before running it. Flames never downloads a model. Run the commands below in the Flames folder with a native engine present.

## Windows PowerShell

```powershell
python -m venv .venv
.\.venv\Scripts\python.exe -m pip install -r .\local_llm\requirements.txt
.\local_llm\Run_Flames.cmd
```

After setup you can double-click **Run_Flames.cmd**. The launcher checks `FLAMES_VENV`, the local `.venv`, the currently activated environment and finally the first line of `local_llm/.venv-path`, in that order. The optional file holds the absolute path to your own virtual environment without quotes. Git ignores this machine-specific setting.

## Linux and macOS

```sh
python3 -m venv .venv
.venv/bin/python -m pip install -r local_llm/requirements.txt
./local_llm/Run_Flames.sh
```

The Unix launcher checks `FLAMES_VENV`, the local `.venv` and the activated environment. Set `FLAMES_EXE` to override the default sibling engine. Each platform can also run `python -u local_llm/ask.py` inside the selected environment.

## Choose a model

1. Select any listed model by number or full name. The list shows the model's size on disk. Actual memory requirements can be higher.
2. Enter a public research question. Watch the query, publisher checks, evidence and citation lookups. Only numbered records in the final review can be cited.
3. Enter `/model` at the question prompt to refresh the list and switch models. Press Enter at the menu to cancel the switch. Each question starts a new conversation. A blank question exits.

`--list-models` prints the menu without starting the search engine. For automation, pass `--model` followed by the exact installed name or set `FLAMES_MODEL`. The command-line option takes priority. Numeric selection is interactive only. No model name is hardcoded.

```powershell
.\local_llm\Run_Flames.cmd --list-models
$name = Read-Host 'Installed model name'
.\local_llm\Run_Flames.cmd --model "$name" --hits 3 "What changed in the latest Python release?"
```

The host checks installed model metadata. It excludes entries identified as remote and entries without chat completion. Tool-capable models can propose search terms, goals and additional searches. An answer-only model reviews one search for the original question. Keep credentials and private data out of questions. Model capabilities and reliability vary. Missing results and invalid tool calls are reported.

## Read the run

- **Search + answer** uses a search planner isolated from website text. The planner receives only counts. **Answer only** uses the question directly without a planner.
- **Flames** shows the MCP request, session and batch, page activity and warnings. The default is five passages per search and up to three search attempts. Use `--deep --rounds 6 --hits 4` to adjust the budget for tool-capable models.
- **Evidence sent to the model** shows the exact JSON for the separate tool-free reader. Excerpts have a 620-character limit. Large runs select a mix of passages within the review budget.
- **Citation check** reopens stored records for cited passages and compares URLs and text. Verify the model's interpretation yourself.

Direct HTTPS is the default. Use `--tor` or `--country GB` for a configured route. See [regional setup](../gateway/README.md). The selected route remains fixed across model changes.

Each run saves a local `transcript.txt` and `trace.jsonl` under the platform's `Flames-Local-LLM/runs` directory. The index lives in the sibling `index` directory. Pass `--data` to use a different parent, including an existing folder from a previous version. Protect these records. Use one launcher at a time per index. See [all commands and data paths](../README.md).
