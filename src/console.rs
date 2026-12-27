use anyhow::Result;
use serde_json::Value;
use std::io::{self, Write};
use std::process::Stdio;

fn plain(s: &Value) -> String {
    s.as_str()
        .unwrap_or("")
        .chars()
        .filter(|c| !c.is_control())
        .collect()
}
fn show(e: &Value, i: usize) {
    println!("\n  {i}. {}", plain(&e["title"]));
    println!("     {}", plain(&e["url"]));
    let loc = plain(&e["locator"]);
    println!(
        "     Checked {}   {}   {}",
        plain(&e["checked_at"]),
        plain(&e["freshness"]),
        plain(&e["route"])
    );
    if let Some(date) = e["published_at"].as_str() {
        println!(
            "     Published {}",
            date.chars().filter(|x| !x.is_control()).collect::<String>()
        );
    }
    if !loc.is_empty() && loc.len() < 85 && !plain(&e["text"]).starts_with(&loc) {
        println!("     {loc}");
    }
    let body = plain(&e["text"]);
    let mut line = "     ".to_owned();
    for word in body.split_whitespace() {
        if line.len() + word.len() > 90 {
            println!("{line}");
            line = "     ".to_owned();
        }
        line.push_str(word);
        line.push(' ');
    }
    println!("{line}");
}

pub async fn run() -> Result<()> {
    let mut mode = "live";
    let mut hits = Vec::<Value>::new();
    let mut urls = Vec::<String>::new();
    let mut tor = false;
    let mut service: Option<crate::api::ConsoleService> = None;
    let mut links: Vec<Value> = vec![];
    println!(
        "\n  FLAMES   /   Local web research    {}\n",
        env!("CARGO_PKG_VERSION")
    );
    println!(
        "  Copyright © 2026 Balfour Street. Free for private, noncommercial personal use only. See LICENSE."
    );
    println!(
        "  Type a question for source passages, or paste a public HTTPS address to preview it."
    );
    println!("  /live   /deep   /offline   /tor   /direct   /read 1   /open 1   /clear   /quit");
    println!("  This console retrieves evidence. An LLM can use Flames through MCP.");
    loop {
        let route = if tor { "tor" } else { "direct" };
        if !urls.is_empty() && mode != "instant" {
            println!(
                "\n  Next search starts from {} URL(s). /clear returns to general search.",
                urls.len()
            );
        }
        print!("\n  {mode} · {route} > ");
        io::stdout().flush()?;
        let mut line = String::new();
        if io::stdin().read_line(&mut line)? == 0 {
            break;
        }
        let line = line.trim();
        match line {
            "" => continue,
            "/quit" | "/exit" => break,
            "/live" => {
                mode = "live";
                continue;
            }
            "/deep" => {
                mode = "deep_research";
                continue;
            }
            "/offline" => {
                mode = "instant";
                if let Some(h) = service.take() {
                    h.stop().await;
                }
                continue;
            }
            "/tor" => {
                tor = true;
                urls.clear();
                links.clear();
                hits.clear();
                println!(
                    "  Tor selected. First connection starts on the next online request. No country selection or direct retry."
                );
                continue;
            }
            "/direct" => {
                tor = false;
                if let Some(h) = service.take() {
                    h.stop().await;
                }
                urls.clear();
                links.clear();
                hits.clear();
                println!("  Direct connection selected.");
                continue;
            }
            "/clear" => {
                links.clear();
                urls.clear();
                hits.clear();
                println!("  Cleared pending URLs and the displayed result list.");
                continue;
            }
            _ => {}
        }
        let linked;
        let line = if let Some(n) = line.strip_prefix("/open ") {
            let idx = n.trim().parse::<usize>().unwrap_or(0);
            if idx == 0 || idx > links.len() {
                println!("  Choose a link from the last page preview.");
                continue;
            }
            linked = plain(&links[idx - 1]["url"]);
            linked.as_str()
        } else {
            line
        };
        let preview = line.starts_with("https://") && !line.contains(char::is_whitespace);
        let mut cmd = tokio::process::Command::new(std::env::current_exe()?);
        let read = line.starts_with("/read ");
        if read {
            let n = line[6..].trim().parse::<usize>().unwrap_or(0);
            if n == 0 || n > hits.len() {
                println!("  Choose a result from the last search.");
                continue;
            }
            cmd.args(["evidence", hits[n - 1]["evidence_id"].as_str().unwrap()]);
        } else {
            cmd.args(["search", "--mode", mode]);
            if tor {
                if mode != "instant" && service.is_none() {
                    service = crate::api::tor_service().await?;
                }
                cmd.arg("--tor");
            }
            if mode != "instant" && !preview {
                for url in urls.drain(..) {
                    cmd.arg("--url").arg(url);
                }
            }
            cmd.arg("--").arg(line);
        }
        let output = cmd
            .stderr(Stdio::inherit())
            .kill_on_drop(true)
            .output()
            .await?;
        if !output.status.success() {
            continue;
        }
        let data: Value = serde_json::from_slice(&output.stdout)?;
        if let Some(n) = data["safety"]["withheld_fields"]
            .as_u64()
            .filter(|&n| n > 0)
        {
            println!("  Safety: withheld {n} suspect field(s). Other material remains available.");
        }
        if read {
            show(&data, 1);
            for label in ["previous", "next"] {
                if !data[label].is_null() {
                    println!("  {label}  {}", plain(&data[label]["text"]))
                }
            }
            println!("  Evidence ID  {}", plain(&data["evidence_id"]));
            continue;
        }
        hits = data["results"].as_array().cloned().unwrap_or_default();
        links.clear();
        if preview {
            println!(
                "\n  {}\n  {}\n  Last checked {}",
                plain(&data["title"]),
                plain(&data["url"]),
                plain(&data["checked_at"])
            );
            for (i, h) in hits.iter().enumerate() {
                println!(
                    "  [{}] {}",
                    i + 1,
                    plain(&h["text"]).chars().take(500).collect::<String>()
                );
            }
            if hits.iter().all(|h| h["kind"] == "metadata") {
                println!(
                    "  Only page metadata was readable. Interactive content may require a browser."
                )
            }
            links = data["links"].as_array().cloned().unwrap_or_default();
            if !links.is_empty() {
                println!("\n  Links   /open 1 opens the first link");
            }
            for (i, l) in links.iter().enumerate() {
                println!(
                    "  {:>2}  {}  {}",
                    i + 1,
                    plain(&l["label"]).chars().take(80).collect::<String>(),
                    plain(&l["url"]).chars().take(120).collect::<String>()
                );
            }
            if mode != "instant" && !urls.iter().any(|u| u == line) {
                urls.push(line.to_owned())
            }
            println!("  Ask a question about this page, paste another URL, or type /clear.");
            continue;
        }
        println!(
            "\n  {} documents   /   {} matches   /   {}",
            data["documents"],
            data["total_hits"],
            plain(&data["coverage"])
        );
        for (i, h) in hits.iter().enumerate() {
            show(h, i + 1)
        }
        if hits.is_empty() {
            println!("  No matching passages. Try another phrase or add a publisher URL.")
        }
        if let Some(gaps) = data["warnings"].as_array() {
            for g in gaps {
                let reason = plain(&g["reason"]);
                let explanation = match reason.as_str() {
                    "noindex" => "The publisher asks crawlers not to index this page.",
                    "robots_disallowed" => "Publisher rules exclude this page.",
                    "publisher_no_store" => "The publisher disallows storing this response.",
                    "no_new_leads" => "No further relevant pages were found.",
                    "offline" => "Offline. These are previously saved passages.",
                    _ => reason.as_str(),
                };
                println!("  {}   {}", explanation, plain(&g["url"]))
            }
        }
    }
    Ok(())
}
