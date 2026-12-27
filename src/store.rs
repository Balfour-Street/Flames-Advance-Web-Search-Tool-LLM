use crate::{
    extract::Page,
    index::{Document, Index, Scope},
    web::Validators,
};
use anyhow::{Context, Result, ensure};
use chrono::Utc;
use flate2::{Compression, read::GzDecoder, write::GzEncoder};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{path::Path, sync::Arc};
pub fn now() -> String {
    Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}
pub struct Store {
    pub db: Connection,
    pub index: Index,
}
pub struct Cached {
    pub doc: Document,
    pub check: String,
    pub tags: Validators,
}
impl Store {
    pub fn open(dir: &Path) -> Result<Self> {
        std::fs::create_dir_all(dir)?;
        let db = Connection::open(dir.join("flames.db"))?;
        db.busy_timeout(std::time::Duration::from_secs(10))?;
        db.execute_batch("
 PRAGMA journal_mode=WAL; PRAGMA synchronous=FULL; PRAGMA foreign_keys=ON;
 PRAGMA max_page_count=3932160;
 CREATE TABLE IF NOT EXISTS versions(id TEXT PRIMARY KEY,url TEXT NOT NULL,route TEXT NOT NULL,body BLOB NOT NULL, born TEXT NOT NULL);
 CREATE TABLE IF NOT EXISTS checks(seq INTEGER PRIMARY KEY,url TEXT NOT NULL,route TEXT NOT NULL,version TEXT REFERENCES versions(id),checked TEXT NOT NULL,etag TEXT,lm TEXT);
 CREATE INDEX IF NOT EXISTS by_url ON checks(url,route,seq);
 CREATE INDEX IF NOT EXISTS by_ver ON checks(version);
 CREATE TABLE IF NOT EXISTS sessions(id TEXT PRIMARY KEY,state TEXT NOT NULL,created TEXT NOT NULL);
 CREATE TABLE IF NOT EXISTS jobs(id TEXT PRIMARY KEY,sid TEXT REFERENCES sessions(id),request TEXT NOT NULL,state TEXT NOT NULL,created TEXT NOT NULL);
 CREATE TABLE IF NOT EXISTS events(seq INTEGER PRIMARY KEY,sid TEXT REFERENCES sessions(id),job TEXT,body TEXT NOT NULL);
 CREATE INDEX IF NOT EXISTS events_sid ON events(sid,seq);
 CREATE TABLE IF NOT EXISTS hits(job TEXT REFERENCES jobs(id),version TEXT REFERENCES versions(id),checked TEXT,PRIMARY KEY(job,version));
 CREATE TABLE IF NOT EXISTS snapshots(id TEXT PRIMARY KEY, sid TEXT, body BLOB);
 ")?;
        let mut index = Index::default();
        {
            let mut q = db.prepare("SELECT id,url,route,body FROM versions ORDER BY rowid")?;
            let mut rows = q.query([])?;
            while let Some(r) = rows.next()? {
                let bytes: Vec<u8> = r.get(3)?;
                let page: Page = serde_json::from_reader(GzDecoder::new(&bytes[..]))?;
                index.add(Document {
                    id: r.get(0)?,
                    url: r.get(1)?,
                    route: r.get(2)?,
                    page: Arc::new(page),
                });
            }
        }
        Ok(Self { db, index })
    }
    pub fn point(&self, url: &str, route: &str) -> Result<Option<Cached>> {
        let row:Option<(String,String,Validators)>=self.db.query_row("SELECT version,checked,etag,lm FROM checks WHERE url=? AND route=? ORDER BY seq DESC LIMIT 1",params![url,route],|r| Ok((r.get(0)?,r.get(1)?,Validators{etag:r.get(2)?,lm:r.get(3)?}))).optional()?;
        let Some((id, check, tags)) = row else {
            return Ok(None);
        };
        Ok(self.index.get(&id).map(|d| Cached {
            doc: d.clone(),
            check,
            tags,
        }))
    }
    pub fn save(
        &mut self,
        url: &str,
        route: &str,
        bytes: &[u8],
        page: Page,
        tags: &Validators,
    ) -> Result<Cached> {
        let mut digest = Sha256::new();
        digest.update(b"flames-v1\0");
        digest.update(route);
        digest.update([0]);
        digest.update(url);
        digest.update([0]);
        digest.update(bytes);
        let id = format!("{:x}", digest.finalize());
        let mut enc = GzEncoder::new(Vec::new(), Compression::fast());
        serde_json::to_writer(&mut enc, &page)?;
        let body = enc.finish()?;
        let checked = now();
        let tx = self.db.transaction()?;
        tx.execute(
            "INSERT OR IGNORE INTO versions VALUES(?,?,?,?,?)",
            params![id, url, route, body, checked],
        )?;
        tx.execute(
            "INSERT INTO checks(url,route,version,checked,etag,lm) VALUES(?,?,?,?,?,?)",
            params![url, route, id, checked, tags.etag, tags.lm],
        )?;
        tx.commit()?;
        let doc = Document {
            id,
            url: url.to_string(),
            route: route.into(),
            page: Arc::new(page),
        };
        self.index.add(doc.clone());
        Ok(Cached {
            doc,
            check: checked,
            tags: tags.clone(),
        })
    }
    pub fn revalidate(&self, mut c: Cached) -> Result<Cached> {
        c.check = now();
        self.db.execute(
            "INSERT INTO checks(url,route,version,checked,etag,lm) VALUES(?,?,?,?,?,?)",
            params![
                c.doc.url,
                c.doc.route,
                c.doc.id,
                c.check,
                c.tags.etag,
                c.tags.lm
            ],
        )?;
        Ok(c)
    }
    pub fn scope(&self, as_of: Option<&str>, route: &str) -> Result<Scope> {
        let t = as_of.unwrap_or("9999");
        let mut s=self.db.prepare("SELECT version,checked FROM checks WHERE seq IN (SELECT max(seq) FROM checks WHERE checked<=? AND route=? GROUP BY url)")?;
        let scope = s
            .query_map(params![t, route], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<Scope>>()?;
        ensure!(as_of.is_none() || !scope.is_empty(), "history_unavailable");
        Ok(scope)
    }
    pub fn evidence(&self, id: &str) -> Result<Value> {
        let (v, ord) = id.rsplit_once(':').context("invalid evidence id")?;
        let i: usize = ord.parse()?;
        let d = self.index.get(v).context("evidence_unknown")?;
        let parts = &d.page.passages;
        ensure!(i < parts.len(), "evidence_unknown");
        let check: String = self.db.query_row(
            "SELECT max(checked) FROM checks WHERE version=?",
            [v],
            |r| r.get(0),
        )?;
        let mut e = self.index.evidence(d, i, &check);
        e["previous"] = json!(i.checked_sub(1).and_then(|j| parts.get(j)));
        e["next"] = json!(parts.get(i + 1));
        e["latest_version"] = json!(
            self.point(&d.url, &d.route)?
                .is_some_and(|x| x.doc.id == d.id)
        );
        Ok(e)
    }
    pub fn event(&self, sid: &str, job: &str, body: Value) -> Result<()> {
        self.db.execute(
            "INSERT INTO events(sid,job,body) VALUES(?,?,?)",
            params![sid, job, body.to_string()],
        )?;
        Ok(())
    }
    pub fn state(&self, sid: &str) -> Result<String> {
        self.db
            .query_row("SELECT state FROM sessions WHERE id=?", [sid], |r| r.get(0))
            .context("session_unknown")
    }
    pub fn events(&self, sid: &str, after: i64) -> Result<Value> {
        let state = self.state(sid)?;
        let mut q = self.db.prepare(
            "SELECT seq,job,body FROM events WHERE sid=? AND seq>? ORDER BY seq LIMIT 50",
        )?;
        let mut rows = q.query(params![sid, after])?;
        let mut list = Vec::new();
        let mut cursor = after;
        while let Some(r) = rows.next()? {
            cursor = r.get(0)?;
            let line: String = r.get(2)?;
            let mut v: Value = serde_json::from_str(&line)?;
            v["cursor"] = json!(cursor);
            v["batch_id"] = json!(r.get::<_, String>(1)?);
            list.push(v)
        }
        Ok(json!({"session_id":sid,"state":state,"event_cursor":cursor,"events":list}))
    }
    pub fn job_scope(&self, sid: &str, batch: Option<&str>) -> Result<Scope> {
        let mut q=self.db.prepare("SELECT h.version,h.checked FROM hits h JOIN jobs j ON h.job=j.id WHERE j.sid=? AND (? IS NULL OR j.id=?) ORDER BY h.checked")?;
        let scope = q
            .query_map(params![sid, batch, batch], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<Scope>>()?;
        let mut last = std::collections::HashMap::new();
        for (id, checked) in &scope {
            if let Some(d) = self.index.get(id) {
                let t = last.entry((&d.url, &d.route)).or_insert(checked);
                if *t < checked {
                    *t = checked
                }
            }
        }
        Ok(scope
            .iter()
            .filter(|(id, t)| {
                self.index
                    .get(id)
                    .is_some_and(|d| last.get(&(&d.url, &d.route)) == Some(t))
            })
            .map(|(k, t)| (k.clone(), t.clone()))
            .collect())
    }
    pub fn health(&self) -> Result<Value> {
        let n: i64 = self
            .db
            .query_row("SELECT count(*) FROM versions", [], |r| r.get(0))?;
        let checks: i64 = self
            .db
            .query_row("SELECT count(*) FROM checks", [], |r| r.get(0))?;
        Ok(
            json!({"versions":n,"passages":self.index.len(),"checks":checks,"version":env!("CARGO_PKG_VERSION")}),
        )
    }
    pub fn verify(&self) -> Result<Value> {
        let res: String = self
            .db
            .query_row("PRAGMA integrity_check", [], |r| r.get(0))?;
        ensure!(res == "ok", "integrity: {res}");
        let mut h = self.health()?;
        h["integrity"] = json!(res);
        Ok(h)
    }
}
