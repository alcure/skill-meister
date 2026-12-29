//! Durable metadata only. Rebuilding the search index must preserve first receipt times.
use super::{Store, StoreError};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use sm_core::model::now_rfc3339;

/// Observed skill revision and its per-machine acknowledgements.
#[derive(Serialize)]
pub struct Delivery {
    /// Skill slug.
    pub skill: String,
    /// Revision number.
    pub revision: u64,
    /// Machine recorded in the revision.
    pub source: String,
    /// Time recorded at the origin.
    pub changed: String,
    /// Server observation time.
    pub seen: String,
    /// Original catalog snapshot.
    pub baseline: bool,
    /// Delivery policy.
    pub mode: String,
    /// Machine name and first acknowledgement in UTC.
    pub machines: Vec<(String, Option<String>)>,
}

/// Post-application inventory, never skill bodies or paths.
#[derive(Serialize, Deserialize)]
pub struct Receipts {
    /// Machine identified by the sync heartbeat.
    pub machine_id: String,
    /// Slug, revision, verified content hash, effective delivery and source timestamp.
    pub skills: Vec<(String, u64, String, String, String)>,
}

impl Store {
    /// Accept known revisions from registered machines only, idempotently.
    pub fn record_receipts(&self, report: &Receipts) -> Result<usize, StoreError> {
        let mut db = self.conn.lock().expect("store lock poisoned");
        let tx = db.transaction()?;
        let now = now_rfc3339();
        let mut count = 0;
        {
            let mut insert = tx.prepare(
                "INSERT OR IGNORE INTO skill_receipts(event,machine,received)
                SELECT e.seq,m.machine_id,?5 FROM skill_history e JOIN machines m ON m.machine_id=?1
                WHERE e.skill=?2 AND e.rev=?3 AND e.digest=?4 AND e.mode=?6
                AND (e.stamp=?7 OR e.baseline=1)",
            )?;
            for (id, rev, hash, mode, stamp) in &report.skills {
                count +=
                    insert.execute(params![report.machine_id, id, rev, hash, now, mode, stamp])?;
            }
        }
        tx.commit()?;
        Ok(count)
    }

    /// Newest observations first. An empty machine timestamp is not proof of failure.
    pub fn delivery_log(&self, filter: &str, offset: u32) -> Result<Vec<Delivery>, StoreError> {
        let db = self.conn.lock().expect("store lock poisoned");
        let mut stmt = db.prepare(
            "SELECT seq,skill,rev,source,seen,baseline,mode,stamp FROM skill_history
            WHERE instr(lower(skill),lower(?1))>0 ORDER BY seq DESC LIMIT 101 OFFSET ?2",
        )?;
        let mut machines = db.prepare(
            "SELECT m.machine_name,r.received FROM machines m LEFT JOIN skill_receipts r
            ON r.machine=m.machine_id AND r.event=? ORDER BY m.machine_name",
        )?;
        let mut rows = stmt.query(params![filter, offset])?;
        let mut log = Vec::new();
        while let Some(r) = rows.next()? {
            let names = machines
                .query_map([r.get::<_, i64>(0)?], |m| Ok((m.get(0)?, m.get(1)?)))?
                .collect::<Result<Vec<_>, _>>()?;
            log.push(Delivery {
                skill: r.get(1)?,
                revision: r.get(2)?,
                source: r.get(3)?,
                seen: r.get(4)?,
                baseline: r.get(5)?,
                mode: r.get(6)?,
                changed: r.get(7)?,
                machines: names,
            });
        }
        Ok(log)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn receipt_requires_exact_policy_and_survives_reindex() {
        let db = Store::open_in_memory().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let vault = sm_vault::Vault::open_or_init(dir.path()).unwrap();
        let meta = vault.ensure_builtin_skill().unwrap();
        db.rebuild_from_vault(&vault).unwrap();
        let mut report = Receipts {
            machine_id: "test".into(),
            skills: vec![(
                meta.id.clone(),
                meta.revision,
                meta.content_hash.clone(),
                "disabled".into(),
                meta.updated_at.clone(),
            )],
        };
        db.upsert_machine(&sm_core::model::MachineInfo {
            machine_id: "test".into(),
            machine_name: "test".into(),
            os: sm_core::model::OsTarget::current(),
            harnesses: vec![],
            catalog_revision: 1,
            last_seen_at: now_rfc3339(),
            version: String::new(),
        })
        .unwrap();
        assert_eq!(db.record_receipts(&report).unwrap(), 0);
        report.skills[0].3 = "native".into();
        assert_eq!(db.record_receipts(&report).unwrap(), 1);
        db.rebuild_from_vault(&vault).unwrap();
        assert_eq!(db.record_receipts(&report).unwrap(), 0);
        let log = db.delivery_log("", 0).unwrap();
        assert_eq!(log.len(), 1);
        assert!(log[0].machines[0].1.is_some());
    }
}
