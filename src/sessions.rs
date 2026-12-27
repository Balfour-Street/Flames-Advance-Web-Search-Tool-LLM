use crate::research::{App, Engine, Request};
use crate::store::now;
use anyhow::{Result, bail, ensure};
use rusqlite::params;
use serde_json::{Value, json};
use std::collections::HashSet;
use uuid::Uuid;
impl Engine {
    pub fn recover(&self) -> Result<()> {
        self.db().db.execute_batch("BEGIN; UPDATE sessions SET state='paused' WHERE state='running'; UPDATE jobs SET state='interrupted' WHERE state='running'; COMMIT;")?;
        Ok(())
    }
    pub fn control(self: &App, sid: &str, action: &str) -> Result<Value> {
        let state = self.db().state(sid)?;
        ensure!(
            !matches!(state.as_str(), "completed" | "cancelled"),
            "session closed"
        );
        let next = match action {
            "pause" if state == "running" => "paused",
            "cancel" => "cancelled",
            "complete" => "completed",
            "resume" if state == "paused" => {
                ensure!(!self.offline, "offline");
                let interrupted = {
                    let db = self.db();
                    let mut q = db.db.prepare(
                        "SELECT id,request FROM jobs WHERE sid=? AND state='interrupted'",
                    )?;
                    q.query_map([sid], |r| {
                        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
                    })?
                    .collect::<rusqlite::Result<Vec<_>>>()?
                };
                let mut launches = Vec::new();
                for (job, j) in interrupted {
                    let r: Request = serde_json::from_str(&j)?;
                    let route = self.regions.select(&r.network)?;
                    let seeds = self.seeds(&r, &route)?;
                    launches.push((job, r, seeds, route));
                }
                self.db().db.execute(
                    "UPDATE jobs SET state='running' WHERE sid=? AND state='interrupted'",
                    [sid],
                )?;
                for (job, r, seeds, route) in launches {
                    self.launch(sid.into(), job, r, seeds, route, now())
                }
                "running"
            }
            _ => bail!("invalid transition"),
        };
        let st = self.db();
        st.db
            .execute("UPDATE sessions SET state=? WHERE id=?", params![next, sid])?;
        if next == "cancelled" || next == "completed" {
            st.db.execute(
                "UPDATE jobs SET state=? WHERE sid=? AND state IN ('running','interrupted')",
                params![next, sid],
            )?;
        }
        Ok(json!({"session_id":sid,"state":next}))
    }
    pub fn result(
        &self,
        sid: &str,
        job: Option<&str>,
        size: usize,
        cursor: Option<&str>,
    ) -> Result<Value> {
        let st = self.db();
        let state = st.state(sid)?;
        let size = size.clamp(1, 100);
        if let Some(c) = cursor {
            let (snapshot, n) = c
                .split_once(':')
                .ok_or_else(|| anyhow::anyhow!("bad cursor"))?;
            let offset = n.parse::<usize>()?;
            let s: String = st.db.query_row(
                "SELECT body FROM snapshots WHERE id=? AND sid=?",
                params![snapshot, sid],
                |row| row.get(0),
            )?;
            let mut results: Vec<Value> = serde_json::from_str(&s)?;
            ensure!(offset < results.len(), "cursor out of range");
            let end = (offset + size).min(results.len());
            for hit in &mut results[offset..end] {
                *hit = st
                    .index
                    .expand_hit(hit.take())
                    .ok_or_else(|| anyhow::anyhow!("evidence_unknown"))?;
            }
            return Ok(
                json!({"session_id":sid,"state":state,"results":results[offset..end],"next_cursor":(end<results.len()).then(||format!("{snapshot}:{end}"))}),
            );
        }
        let scope = st.job_scope(sid, job)?;
        let mut q=st.db.prepare("SELECT id,request,state FROM jobs WHERE sid=? AND (? IS NULL OR id=?) ORDER BY rowid DESC")?;
        let mut rows = q.query(params![sid, job, job])?;
        let mut results = Vec::new();
        let mut ids = HashSet::new();
        let mut missing = Vec::new();
        let mut jobs = 0;
        let mut running = false;
        while let Some(r) = rows.next()? {
            jobs += 1;
            let batch: String = r.get(0)?;
            let request: Request = serde_json::from_str(&r.get::<_, String>(1)?)?;
            running |= r.get::<_, String>(2)? == "running";
            let mut relevant = if job.is_some() {
                scope.clone()
            } else {
                st.job_scope(sid, Some(&batch))?
            };
            relevant.retain(|id, _| scope.contains_key(id));
            for (i, q) in request.queries.iter().enumerate() {
                let hits = st.index.ranked_keys(q, &relevant, usize::MAX);
                if hits.is_empty() {
                    missing.push(format!("{batch}:{i}"))
                }
                for (rank, mut hit) in hits.into_iter().enumerate() {
                    if !ids.insert(hit["evidence_id"].as_str().unwrap().to_owned()) {
                        continue;
                    }
                    hit["question_id"] = json!(format!("{batch}:{i}"));
                    hit["rank"] = json!(rank + 1);
                    hit["freshness"] = json!(if request.mode.as_deref() == Some("instant")
                        || self.offline
                    {
                        "stored"
                    } else {
                        "checked"
                    });
                    results.push(hit);
                }
            }
        }
        ensure!(jobs > 0, "unknown batch");
        results.sort_by_key(|h| h["rank"].as_u64());
        let mut warnings = Vec::new();
        let mut stmt = st
            .db
            .prepare("SELECT body FROM events WHERE sid=? AND (? IS NULL OR job=?) ORDER BY seq")?;
        let mut rs = stmt.query(params![sid, job, job])?;
        while let Some(row) = rs.next()? {
            let v: Value = serde_json::from_str(&row.get::<_, String>(0)?)?;
            if v["kind"] == "warning" {
                warnings.push(v);
            }
        }
        let status =
            if running || !warnings.is_empty() || !missing.is_empty() && !results.is_empty() {
                "partial"
            } else if results.is_empty() {
                "no_matches"
            } else {
                "matches"
            };
        let total = results.len();
        let next = if total > size {
            let id = Uuid::new_v4().to_string();
            st.db.execute(
                "INSERT INTO snapshots VALUES(?,?,?)",
                params![id, sid, serde_json::to_string(&results)?],
            )?;
            st.db.execute(
                "DELETE FROM snapshots WHERE rowid<(SELECT MAX(rowid)-100 FROM snapshots)",
                [],
            )?;
            Some(format!("{id}:{size}"))
        } else {
            None
        };
        results.truncate(size);
        for hit in &mut results {
            *hit = st
                .index
                .expand_hit(hit.take())
                .ok_or_else(|| anyhow::anyhow!("evidence_unknown"))?;
        }
        Ok(
            json!({"session_id":sid,"batch_id":job,"state":state,"coverage":status,"unmatched_questions":missing,"documents":scope.len(),"total_hits":total,"warnings":warnings,"next_cursor":next,"results":results}),
        )
    }
    pub fn coverage(&self, sid: &str) -> Result<Value> {
        let st = self.db();
        let state = st.state(sid)?;
        let mut stmt = st
            .db
            .prepare("SELECT body FROM events WHERE sid=? ORDER BY seq")?;
        let mut rs = stmt.query([sid])?;
        let mut out = Vec::new();
        while let Some(row) = rs.next()? {
            let mut v: Value = serde_json::from_str(&row.get::<_, String>(0)?)?;
            if let Some(o) = v.as_object_mut() {
                o.remove("passages");
                o.remove("leads");
                o.remove("results");
            }
            out.push(v);
        }
        Ok(json!({"session_id":sid,"state":state,"observations":out,"offline":self.offline}))
    }
}
