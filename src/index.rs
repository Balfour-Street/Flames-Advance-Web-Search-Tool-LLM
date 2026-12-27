use crate::extract::Page;
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};
use unicode_normalization::UnicodeNormalization;

fn passage_date(page: &Page, p: &crate::extract::Passage) -> Option<chrono::DateTime<chrono::Utc>> {
    let date = if p.kind == "feed_entry" {
        p.text.split(" · ").find_map(|s| {
            chrono::DateTime::parse_from_rfc2822(s)
                .or_else(|_| chrono::DateTime::parse_from_rfc3339(s))
                .ok()
        })
    } else {
        page.published
            .as_deref()
            .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
    };
    date.map(|d| d.to_utc())
}
pub fn words(s: &str) -> Vec<String> {
    s.nfkc()
        .collect::<String>()
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|v| !v.is_empty() && v.len() <= 90)
        .map(str::to_string)
        .collect()
}
pub fn terms(q: &str) -> HashSet<String> {
    words(q)
        .into_iter()
        .filter(|s| {
            !matches!(
                s.as_str(),
                "the"
                    | "a"
                    | "an"
                    | "of"
                    | "to"
                    | "and"
                    | "for"
                    | "what"
                    | "was"
                    | "from"
                    | "in"
                    | "at"
                    | "on"
                    | "which"
                    | "is"
                    | "it"
                    | "its"
                    | "that"
                    | "are"
                    | "can"
                    | "do"
                    | "has"
                    | "have"
                    | "as"
                    | "when"
                    | "does"
                    | "by"
                    | "about"
                    | "with"
                    | "how"
                    | "where"
                    | "who"
                    | "i"
                    | "me"
                    | "find"
                    | "give"
                    | "show"
                    | "please"
            )
        })
        .collect()
}
#[derive(Clone)]
pub struct Document {
    pub id: String,
    pub url: String,
    pub route: String,
    pub page: Arc<Page>,
}
struct Record {
    doc: usize,
    ordinal: usize,
    len: f64,
}
#[derive(Default)]
pub struct Index {
    docs: Vec<Document>,
    ids: HashMap<String, usize>,
    record: Vec<Record>,
    postings: HashMap<String, Vec<(usize, u32)>>,
    lengths: Vec<usize>,
}
pub type Scope = HashMap<String, String>;
impl Index {
    pub fn add(&mut self, d: Document) {
        if self.ids.contains_key(&d.id) {
            return;
        }
        let doc = self.docs.len();
        self.ids.insert(d.id.clone(), doc);
        self.lengths.push(0);
        for (ordinal, p) in d.page.passages.iter().enumerate() {
            let row = self.record.len();
            let mut cnt = HashMap::new();
            let mut tokens = words(&p.text);
            if ordinal == 0 && p.kind == "metadata" {
                tokens.extend(words(&d.page.title));
                if let Ok(u) = url::Url::parse(&d.url) {
                    tokens.extend(words(u.host_str().unwrap_or("")));
                }
            }
            let len = tokens.len();
            self.lengths[doc] += len;
            for s in tokens {
                *cnt.entry(s).or_insert(0) += 1
            }
            for (t, n) in cnt {
                self.postings.entry(t).or_default().push((row, n))
            }
            self.record.push(Record {
                doc,
                ordinal,
                len: len as f64,
            });
        }
        self.docs.push(d)
    }
    pub fn get(&self, id: &str) -> Option<&Document> {
        self.ids.get(id).map(|i| &self.docs[*i])
    }
    pub fn len(&self) -> usize {
        self.record.len()
    }
    pub fn evidence(&self, d: &Document, i: usize, checked: &str) -> Value {
        let p = &d.page;
        let part = &p.passages[i];
        let published = passage_date(p, part)
            .map(|d| d.to_rfc3339())
            .or_else(|| p.published.clone());
        json!({"evidence_id":format!("{}:{i}",d.id),"title":p.title,"url":d.url,"version":d.id,"route":d.route.split(':').take(2).collect::<Vec<_>>().join(":"),"published_at":published,"modified_at":p.modified,"checked_at":checked,"language":p.lang,"locator":part.locator,"kind":part.kind,"text":part.text,"warnings":p.warnings})
    }
    pub fn expand_hit(&self, mut hit: Value) -> Option<Value> {
        let (id, ord) = hit["evidence_id"].as_str()?.split_once(':')?;
        let doc = self.get(id)?;
        let mut detail = self.evidence(doc, ord.parse().ok()?, hit["checked_at"].as_str()?);
        detail.as_object_mut()?.append(hit.as_object_mut()?);
        Some(detail)
    }
    pub fn rank(&self, query: &str, scope: &Scope, limit: usize) -> Vec<Value> {
        self.ranked_keys(query, scope, limit)
            .into_iter()
            .filter_map(|h| self.expand_hit(h))
            .collect()
    }
    pub fn ranked_keys(&self, query: &str, scope: &Scope, limit: usize) -> Vec<Value> {
        let mut ts: Vec<_> = terms(query).into_iter().collect();
        let topical_news = ts.iter().any(|t| {
            matches!(
                t.as_str(),
                "news" | "latest" | "recent" | "today" | "current" | "now"
            )
        });
        let oil = ts
            .iter()
            .any(|t| matches!(t.as_str(), "oil" | "crude" | "brent" | "wti" | "petroleum"))
            && !ts.iter().any(|t| {
                matches!(
                    t.as_str(),
                    "cooking"
                        | "olive"
                        | "vegetable"
                        | "motor"
                        | "essential"
                        | "palm"
                        | "sunflower"
                        | "seed"
                        | "paint"
                        | "painting"
                )
            });
        if oil
            && ts
                .iter()
                .any(|s| s == "price" || s == "prices" || s == "news")
        {
            for word in ["crude", "brent", "wti", "prices", "price"] {
                if !ts.iter().any(|x| x == word) {
                    ts.push(word.into())
                }
            }
        }
        ts.sort();
        let phrases: Vec<_> = query
            .split('"')
            .enumerate()
            .filter(|(i, _)| i % 2 == 1)
            .map(|(_, s)| s.to_lowercase())
            .collect();
        let eligible: HashSet<_> = scope
            .keys()
            .filter_map(|id| self.ids.get(id).copied())
            .collect();
        let n = eligible
            .iter()
            .map(|i| self.docs[*i].page.passages.len())
            .sum::<usize>() as f64;
        let avg = eligible.iter().map(|i| self.lengths[*i]).sum::<usize>() as f64 / n.max(1.);
        let version_intent = ts.iter().any(|t| {
            matches!(
                t.as_str(),
                "version" | "stable" | "release" | "releases" | "package"
            )
        });
        let focus: Vec<_> = ts
            .iter()
            .filter(|t| {
                !matches!(
                    t.as_str(),
                    "version"
                        | "latest"
                        | "stable"
                        | "current"
                        | "new"
                        | "news"
                        | "release"
                        | "releases"
                        | "today"
                        | "recent"
                        | "package"
                        | "now"
                        | "available"
                        | "update"
                )
            })
            .collect();
        let mut scores = HashMap::new();
        for word in &ts {
            if let Some(list) = self.postings.get(word) {
                let df = list
                    .iter()
                    .filter(|(i, _)| eligible.contains(&self.record[*i].doc))
                    .count() as f64;
                let idf = (1. + (n - df + 0.5) / (df + 0.5)).ln();
                for &(idx, f) in list {
                    let rec = &self.record[idx];
                    if !eligible.contains(&rec.doc) {
                        continue;
                    }
                    let tf = f as f64;
                    let entry = scores.entry(idx).or_insert((0., 0usize));
                    entry.0 += idf * tf * 2.2 / (tf + 1.2 * (0.25 + 0.75 * rec.len / avg.max(1.)));
                    entry.1 += 1;
                }
            }
        }
        let mut rows: Vec<_> = scores
            .into_iter()
            .filter_map(|(i, (mut score, m))| {
                let rec = &self.record[i];
                let doc = &self.docs[rec.doc];
                let p = &doc.page.passages[rec.ordinal];
                let body = p.text.to_lowercase();
                if !phrases.iter().all(|x| body.contains(x)) {
                    return None;
                }
                let ctx = terms(&format!(
                    "{} {} {}",
                    doc.page.title,
                    p.locator,
                    if p.kind == "metadata" {
                        doc.url.as_str()
                    } else {
                        ""
                    }
                ));
                let nc = ts.iter().filter(|w| ctx.contains(*w)).count();
                score *= 1.0 + (m as f64 + nc as f64 * 0.4) / (ts.len().max(1) as f64);
                if p.kind == "heading" || p.kind == "metadata" {
                    score *= 0.68
                }
                if body.chars().any(|c| c.is_numeric())
                    && ts.iter().any(|s| {
                        matches!(
                            s.as_str(),
                            "latest" | "release" | "version" | "price" | "sales" | "date" | "cost"
                        )
                    })
                {
                    score *= 1.18
                }
                let matched = focus
                    .iter()
                    .filter(|w| ctx.contains(w.as_str()) || body.contains(w.as_str()))
                    .count();
                let topical = matched > 0;
                if !focus.is_empty() {
                    score *= (matched as f64 / focus.len() as f64).powf(1.7);
                }
                if !focus.is_empty() && !topical {
                    return None;
                }
                if body.starts_with('/') || body.starts_with("skip to") {
                    score *= 0.14
                }
                if version_intent {
                    let version = body.split_whitespace().any(|s| {
                        let parts = s
                            .split('-')
                            .next()
                            .unwrap_or(s)
                            .trim_matches(|c: char| !c.is_ascii_digit())
                            .split('.')
                            .collect::<Vec<_>>();
                        parts.len() >= 2
                            && parts
                                .iter()
                                .all(|x| !x.is_empty() && x.chars().all(|c| c.is_ascii_digit()))
                    });
                    // Use publication order only as a tie breaker within release listings.
                    if version && topical {
                        score = (score + 2.5) * 2.25;
                        if p.kind == "heading" && body.starts_with("package:") {
                            score *= 3.0
                        }
                        if body.contains("latest") || body.contains("current stable") {
                            score *= 2.0
                        }
                        if body.split_whitespace().any(|w| {
                            w.trim_matches(|c: char| !c.is_ascii_digit())
                                .parse::<u16>()
                                .is_ok_and(|n| (1990..=2100).contains(&n))
                        }) {
                            score *= 1.9
                        }
                        if body.starts_with("dep:") || body.starts_with("sug:") {
                            score *= 0.45
                        }
                        if body.contains("release") || body.contains("version") {
                            score *= 1.30
                        }
                        if ts
                            .iter()
                            .any(|t| t == "latest" || t == "current" || t == "stable")
                        {
                            score *= 1.0 + 10. / (rec.ordinal as f64 + 12.);
                            if ["pre-release", "preview", "beta", "alpha", "candidate"]
                                .iter()
                                .any(|x| body.contains(x))
                            {
                                score *= 0.35
                            }
                        }
                    }
                }
                if oil {
                    let tokens = terms(&body);
                    if !["oil", "crude", "brent", "wti", "petroleum"]
                        .iter()
                        .any(|s| tokens.contains(*s))
                    {
                        return None;
                    }
                    if body.contains("oil price")
                        || body.contains("crude oil")
                        || tokens.contains("brent")
                        || tokens.contains("wti")
                    {
                        score *= 1.8
                    }
                    let quote = body.contains("usd")
                        || body
                            .as_bytes()
                            .windows(2)
                            .any(|pair| pair[0] == b'$' && pair[1].is_ascii_digit());
                    if quote && (body.contains("barrel") || body.contains("bbl")) {
                        score *= 2.6
                    }
                    if topical_news || ts.iter().any(|t| t == "price" || t == "prices") {
                        let movement = [
                            "rose",
                            "fell",
                            "gained",
                            "rises",
                            "falls",
                            "slips",
                            "rallied",
                            "climbed",
                            "dropped",
                            "slipped",
                            "declined",
                            "hovered",
                            "trading",
                            "traded",
                            "gains",
                            "losses",
                            "surged",
                            "tumbled",
                            "rising",
                            "lower",
                            "higher",
                            "rebounded",
                            "down",
                            "up",
                        ]
                        .iter()
                        .any(|word| tokens.contains(*word));
                        if movement && (quote || body.contains('%')) {
                            score *= 3.0
                        }
                        if !quote && !movement && p.kind != "feed_entry" {
                            score *= 0.12
                        }
                        if body.len() > 740 {
                            score *= 0.27
                        }
                        if [
                            "is a type",
                            "is one of",
                            "refers to",
                            "are the key drivers",
                            "what is ",
                            "faq",
                        ]
                        .iter()
                        .any(|s| body.contains(s))
                        {
                            score *= 0.08
                        }
                    }
                    if p.kind == "metadata" || p.text.len() < 45 {
                        score *= 0.24
                    }
                    if p.kind == "heading" && !quote {
                        score *= 0.35
                    }
                }
                if topical_news && !version_intent {
                    if p.kind == "feed_entry" {
                        score *= 1.6
                    }
                    if let Some(dt) = passage_date(&doc.page, p) {
                        let days = (chrono::Utc::now() - dt).num_days();
                        if days >= 0 {
                            score *= 1.8 / (1. + days as f64 / 5.)
                        }
                    }
                }
                Some((score, i))
            })
            .collect();
        rows.sort_by(|a, b| {
            b.0.total_cmp(&a.0).then_with(|| {
                let key = |i: usize| {
                    let r = &self.record[i];
                    (&self.docs[r.doc].id, r.ordinal)
                };
                key(a.1).cmp(&key(b.1))
            })
        });
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        let mut dup = HashSet::new();
        let top = rows.first().map_or(0., |p| p.0);
        let mut deferred = Vec::new();
        for (s, i) in rows {
            let rec = &self.record[i];
            let d = &self.docs[rec.doc];
            let p = &d.page.passages[rec.ordinal];
            let identity = p
                .text
                .split_whitespace()
                .take(24)
                .collect::<Vec<_>>()
                .join(" ")
                .to_lowercase();
            if !dup.insert((identity, &d.route)) {
                continue;
            }
            let host = url::Url::parse(&d.url)
                .unwrap()
                .host_str()
                .unwrap()
                .to_owned();
            if s < top * 0.40 || !seen.insert((host, &d.route)) {
                deferred.push((s, i));
                continue;
            }
            out.push((s, i));
            if out.len() >= limit {
                break;
            }
        }
        out.into_iter()
            .chain(deferred)
            .take(limit)
            .map(|(score, i)| {
                let r = &self.record[i];
                let d = &self.docs[r.doc];
                let mut e = json!({"evidence_id":format!("{}:{}",d.id,r.ordinal),"checked_at":scope[&d.id]});
                e["score"] = json!((score * 1000.).round() / 1000.);
                e
            })
            .collect()
    }
}
#[test]
fn normalises_unicode_and_preserves_numbers() {
    assert_eq!(words("Ｑ4 2025"), ["q4", "2025"]);
}
