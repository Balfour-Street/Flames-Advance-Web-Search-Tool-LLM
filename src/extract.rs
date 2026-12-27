use crate::web::canonical;
use anyhow::{Result, bail, ensure};
use scraper::{ElementRef, Html, Selector};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use url::Url;

#[derive(Default, Debug, Serialize, Deserialize, Clone)]
pub struct Page {
    pub title: String,
    pub published: Option<String>,
    pub modified: Option<String>,
    pub lang: Option<String>,
    pub passages: Vec<Passage>,
    pub links: Vec<Link>,
    pub warnings: Vec<String>,
}
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct Passage {
    pub locator: String,
    pub text: String,
    pub kind: String,
}
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct Link {
    pub url: String,
    pub label: String,
}
fn clean(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}
fn short(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}
fn text(e: ElementRef) -> String {
    let mut out = String::new();
    for t in e.descendants().filter(|n| n.value().is_text()) {
        if !t
            .ancestors()
            .take_while(|a| *a != *e)
            .filter_map(ElementRef::wrap)
            .any(hidden)
        {
            out.push_str(t.value().as_text().unwrap());
            out.push(' ');
        }
    }
    clean(&out)
}
fn hidden(e: ElementRef) -> bool {
    matches!(
        e.value().name(),
        "script"
            | "style"
            | "template"
            | "noscript"
            | "svg"
            | "nav"
            | "footer"
            | "ix:hidden"
            | "ix:header"
    ) || e.attr("hidden").is_some()
        || e.attr("aria-hidden")
            .is_some_and(|s| s.eq_ignore_ascii_case("true"))
        || e.attr("style").is_some_and(|v| {
            v.to_ascii_lowercase()
                .replace(char::is_whitespace, "")
                .split(';')
                .any(|rule| {
                    matches!(
                        rule.trim_end_matches("!important"),
                        "display:none"
                            | "visibility:hidden"
                            | "opacity:0"
                            | "font-size:0"
                            | "font-size:0px"
                    )
                })
        })
}
fn sel(s: &str) -> Selector {
    Selector::parse(s).unwrap()
}
#[test]
fn hidden_text_and_links_do_not_feed_discovery() {
    let p=html(r#"<p>Source <span style="visibility: hidden">concealed</span>facts</p><div style="opacity: 0"><a href="/hidden">concealed</a></div><a href="/visible">Visible</a>"#,
        &Url::parse("https://example.org/").unwrap()).unwrap();
    assert_eq!(p.passages[0].text, "Source facts");
    assert_eq!(p.links.len(), 1);
    assert_eq!(p.links[0].url, "https://example.org/visible");
}
impl Page {
    fn add(&mut self, kind: &str, loc: &str, s: &str) {
        let s = clean(s);
        if s.is_empty() {
            return;
        }
        if kind == "table_row" {
            if s.len() > 40000 {
                self.warn("oversize_table_row");
                return;
            }
            self.passages.push(Passage {
                kind: kind.into(),
                locator: short(loc, 400),
                text: s,
            });
            return;
        }
        let mut rest = s.as_str();
        while !rest.is_empty() {
            if self.passages.len() >= 20000 {
                self.warn("passage_limit");
                break;
            }
            let len = rest.char_indices().nth(1100).map_or(rest.len(), |i| i.0);
            let mut end = len;
            if len < rest.len() {
                end = rest[..len]
                    .rfind(". ")
                    .map(|x| x + 1)
                    .filter(|x| *x > len / 2)
                    .or_else(|| rest[..len].rfind(' '))
                    .filter(|x| *x > 0)
                    .unwrap_or(len);
            }
            self.passages.push(Passage {
                kind: kind.into(),
                locator: short(loc, 400),
                text: rest[..end].into(),
            });
            rest = rest[end..].trim_start();
        }
    }
    fn warn(&mut self, w: &str) {
        if !self.warnings.iter().any(|x| x == w) {
            self.warnings.push(w.into())
        }
    }
    fn link(&mut self, base: &Url, raw: &str, label: &str) {
        if raw.starts_with('#') || raw.is_empty() || self.links.len() >= 8000 {
            return;
        }
        let Ok(u) = base.join(raw) else { return };
        let Ok(u) = canonical(u) else { return };
        if u != *base {
            self.links.push(Link {
                url: u.into(),
                label: short(&clean(label), 250),
            })
        }
    }
}
fn html(raw: &str, base: &Url) -> Result<Page> {
    let doc = Html::parse_document(raw);
    let mut p = Page::default();
    p.lang = doc
        .select(&sel("html"))
        .next()
        .and_then(|e| e.attr("lang"))
        .map(str::to_owned);
    p.title = doc
        .select(&sel("title"))
        .next()
        .or_else(|| doc.select(&sel("h1")).next())
        .map(|e| short(&text(e), 300))
        .unwrap_or_default();
    let mut follow = true;
    for e in doc.select(&sel("meta")) {
        let key = e
            .attr("property")
            .or_else(|| e.attr("name"))
            .or_else(|| e.attr("itemprop"))
            .unwrap_or("")
            .to_lowercase();
        let v = e.attr("content").unwrap_or("");
        match key.as_str() {
            "robots" | "flames" => {
                let d = v.to_lowercase();
                ensure!(!super::web::noindex(&d), "noindex");
                if d.contains("nofollow") {
                    follow = false
                }
            }
            "article:published_time" | "datepublished" | "date" | "pubdate" => {
                p.published = Some(short(v, 80))
            }
            "article:modified_time" | "datemodified" => p.modified = Some(short(v, 80)),
            "description" | "og:description" => p.add("metadata", "Description", v),
            _ => {}
        }
    }
    let mut heading = "".to_owned();
    for e in doc.select(&sel(
        "h1,h2,h3,h4,h5,h6,p,li,dt,dd,pre,blockquote,figcaption,summary,div,article,section",
    )) {
        if p.passages.len() > 19999 {
            p.warn("passage_limit");
            break;
        }
        if e.ancestors()
            .filter_map(ElementRef::wrap)
            .any(|x| hidden(x) || matches!(x.value().name(), "table" | "pre"))
            || hidden(e)
        {
            continue;
        }
        let tag = e.value().name();
        if matches!(
            tag,
            "div" | "section" | "article" | "li" | "blockquote" | "dd"
        ) && e.child_elements().any(|x| {
            matches!(
                x.value().name(),
                "div"
                    | "section"
                    | "p"
                    | "table"
                    | "li"
                    | "ul"
                    | "ol"
                    | "h1"
                    | "h2"
                    | "h3"
                    | "article"
                    | "pre"
            )
        }) {
            continue;
        }
        let t = text(e);
        if t.is_empty() {
            continue;
        }
        if tag.starts_with('h') {
            heading = short(&t, 220);
        }
        let loc = match e.attr("id") {
            Some(id) => format!("{heading} #{id}"),
            None => heading.clone(),
        };
        p.add(
            if tag.starts_with('h') {
                "heading"
            } else {
                "paragraph"
            },
            &loc,
            &t,
        )
    }
    let tr = sel("tr");
    let caption = sel("caption");
    let mut table_bytes = 0;
    'tables: for (i, t) in doc.select(&sel("table")).enumerate() {
        if hidden(t) || t.ancestors().filter_map(ElementRef::wrap).any(hidden) {
            continue;
        }
        let cap = t.select(&caption).next().map(text).unwrap_or_default();
        let mut headers = Vec::new();
        for (j, row) in t.select(&tr).enumerate() {
            if hidden(row)
                || row
                    .ancestors()
                    .filter_map(ElementRef::wrap)
                    .find(|a| a.value().name() == "table")
                    != Some(t)
            {
                continue;
            }
            let cells: Vec<_> = row
                .child_elements()
                .filter(|c| matches!(c.value().name(), "td" | "th") && !hidden(*c))
                .collect();
            if cells.is_empty() {
                continue;
            }
            let mut values = cells
                .iter()
                .map(|c| {
                    let val = text(*c);
                    if val.is_empty() {
                        "—".to_owned()
                    } else {
                        val
                    }
                })
                .collect::<Vec<_>>();
            if values.iter().all(|v| v == "—") {
                continue;
            }
            let header = cells.iter().all(|c| c.value().name() == "th")
                || row
                    .ancestors()
                    .filter_map(ElementRef::wrap)
                    .any(|e| e.value().name() == "thead");
            if header && headers.len() < 6 {
                headers.push(short(&values.join(" | "), 500));
            }
            let mut line = values.drain(..).collect::<Vec<_>>().join(" | ");
            if !header && !headers.is_empty() {
                line = format!("{} / {line}", headers.join(" / "))
            }
            if !header && headers.is_empty() {
                p.warn("inspect_table_headers")
            }
            table_bytes += line.len();
            if table_bytes > 12_000_000 || p.passages.len() >= 20000 {
                p.warn("table_limit");
                break 'tables;
            }
            p.add(
                "table_row",
                &format!("Table {} {} row {}", i + 1, short(&cap, 120), j + 1),
                &line,
            );
        }
    }
    if follow {
        for a in doc.select(&sel("a[href],link[href]")) {
            if hidden(a) || a.ancestors().filter_map(ElementRef::wrap).any(hidden) {
                continue;
            }
            let rel = a.attr("rel").unwrap_or("").to_lowercase();
            if rel.contains("nofollow") || rel.contains("sponsored") {
                continue;
            }
            if a.value().name() == "link"
                && !(rel.contains("alternate") && a.attr("type").unwrap_or("").contains("xml"))
            {
                continue;
            }
            p.link(
                base,
                a.attr("href").unwrap_or(""),
                &format!("{} {}", text(a), a.attr("title").unwrap_or("")),
            );
        }
    }
    if p.passages.is_empty() {
        p.warn("no_extractable_text")
    }
    Ok(p)
}
fn xml(raw: &str, base: &Url) -> Result<Page> {
    let doc = roxmltree::Document::parse(raw)?;
    let mut p = Page::default();
    p.title = doc
        .descendants()
        .find(|e| e.has_tag_name("title"))
        .and_then(|e| e.text())
        .map(clean)
        .unwrap_or_default();
    for e in doc.descendants().filter(|e| e.is_element()) {
        let tag = e.tag_name().name();
        if matches!(tag, "item" | "entry" | "url" | "sitemap") {
            let mut line = Vec::new();
            let mut links = Vec::new();
            for c in e.children().filter(|n| n.is_element()) {
                let val = c.text().unwrap_or("");
                match c.tag_name().name() {
                    "title" | "published" | "pubDate" | "updated" | "lastmod" => {
                        line.push(clean(val))
                    }
                    "description" | "summary" => {
                        let el = Html::parse_fragment(val);
                        line.push(text(el.root_element()))
                    }
                    "link" | "loc" => links.push(c.attribute("href").unwrap_or(val)),
                    _ => {}
                }
            }
            let body = line.join(" · ");
            for link in &links {
                p.link(base, link.trim(), &body)
            }
            if matches!(tag, "entry" | "item") {
                p.add(
                    "feed_entry",
                    links.first().copied().unwrap_or("feed"),
                    &body,
                )
            }
        } else if tag == "link"
            && e.parent_element()
                .is_some_and(|x| x.has_tag_name("channel"))
        {
            p.link(base, e.text().unwrap_or(""), "publisher")
        }
    }
    Ok(p)
}
pub fn parse(data: &[u8], mime: &str, base: &Url) -> Result<Page> {
    let mut page = if data.starts_with(b"%PDF-") {
        let body = pdf_extract::extract_text_from_mem(data)
            .map_err(|e| anyhow::anyhow!("PDF extraction: {e}"))?;
        let mut p = Page::default();
        for (i, s) in body.split('\x0c').enumerate() {
            p.add("pdf_text", &format!("PDF text section {}", i + 1), s)
        }
        ensure!(!p.passages.is_empty(), "PDF has no extractable text");
        p
    } else {
        let raw = String::from_utf8_lossy(data);
        let raw = raw.trim_start_matches('\u{feff}').trim();
        if mime.contains("html") || raw.to_ascii_lowercase().starts_with("<!doctype html") {
            html(raw, base)?
        } else if mime.contains("xml") || raw.starts_with("<?xml") {
            xml(raw, base)?
        } else if mime.contains("json") {
            let mut p = Page::default();
            let root: serde_json::Value = serde_json::from_str(raw)?;
            let mut work = vec![(String::new(), &root)];
            while let Some((path, node)) = work.pop() {
                if p.passages.len() >= 20000 {
                    p.warn("passage_limit");
                    break;
                }
                match node {
                    serde_json::Value::Object(fields) => {
                        let mut facts = Vec::new();
                        for (k, v) in fields.iter().rev() {
                            if v.is_array() || v.is_object() {
                                work.push((format!("{}/{}", short(&path, 300), short(k, 100)), v))
                            } else {
                                if let Some(u) = v.as_str().filter(|u| u.starts_with("https://")) {
                                    p.link(base, u, k)
                                }
                                facts.push(format!("{k} = {v}"));
                            }
                        }
                        facts.reverse();
                        p.add("json_fields", &path, &facts.join(" | "));
                    }
                    serde_json::Value::Array(values) => {
                        if values.len() > 20000 {
                            p.warn("array_limit")
                        }
                        for (i, v) in values.iter().take(20000).enumerate().rev() {
                            work.push((format!("{}/{}", short(&path, 300), i), v))
                        }
                    }
                    v => p.add("json_value", &path, &v.to_string()),
                }
            }
            p
        } else if mime.contains("text/plain") {
            let mut p = Page::default();
            for (i, line) in raw.lines().take(20000).enumerate() {
                p.add("text", &format!("Line {}", i + 1), line)
            }
            p
        } else {
            bail!("unsupported_content_type {mime}")
        }
    };
    let mut seen = HashSet::new();
    page.links.retain(|l| seen.insert(l.url.clone()));
    seen.clear();
    page.passages.retain(|p| seen.insert(p.text.clone()));
    if page.title.is_empty() {
        page.title = base.as_str().to_string()
    }
    ensure!(
        !page.passages.is_empty() || !page.links.is_empty(),
        "no usable text or links"
    );
    Ok(page)
}
