//! Admin recovery. The user keeps the random key that opens the TOTP seed.
//! A pending enrollment never replaces a working one until it is verified.

use super::{Store, StoreError, hash_token, mint_token};
use ring::aead::{AES_256_GCM, Aad, LessSafeKey, Nonce, UnboundKey};
use rusqlite::{OptionalExtension, TransactionBehavior, params};
use sm_core::model::now_rfc3339;
use totp_rs::{Builder, Totp};

/// One-time setup material. Never log or serialize it.
pub struct Enrollment {
    /// Offline key to keep separate from the authenticator.
    pub key: String,
    /// PNG encoded locally for the authenticator app.
    pub qr: String,
    /// Manual setup alternative for the same device.
    pub manual: String,
}

fn random<const N: usize>() -> Result<[u8; N], StoreError> {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).map_err(|e| StoreError::Random(e.to_string()))?;
    Ok(bytes)
}

fn cipher(key: &[u8]) -> Result<LessSafeKey, StoreError> {
    UnboundKey::new(&AES_256_GCM, key)
        .map(LessSafeKey::new)
        .map_err(|_| StoreError::Authenticator)
}

fn authenticator(seed: &[u8], id: &str) -> Result<Totp, StoreError> {
    Builder::new()
        .with_secret(seed.to_vec())
        .with_issuer(Some("Skill Meister"))
        .with_account_name(format!("admin-{}", id.chars().take(8).collect::<String>()))
        .build()
        .map_err(|_| StoreError::Authenticator)
}

fn now() -> i64 {
    jiff::Timestamp::now().as_second()
}

impl Store {
    /// Check whether the signed-in token already has a confirmed authenticator.
    pub fn has_recovery(&self, id: &str) -> Result<bool, StoreError> {
        let db = self.conn.lock().expect("store lock poisoned");
        Ok(db.query_row(
            "SELECT EXISTS(SELECT 1 FROM token_recovery WHERE token_id=? AND pending=0)",
            [id],
            |r| r.get(0),
        )?)
    }

    /// Remove enrollment by exact token UUID from the server CLI only.
    pub fn reset_recovery(&self, id: &str) -> Result<bool, StoreError> {
        let db = self.conn.lock().expect("store lock poisoned");
        Ok(db.execute("DELETE FROM token_recovery WHERE token_id=?", [id])? > 0)
    }

    /// Reauthenticate an administrator and prepare a ten-minute enrollment.
    pub fn begin_recovery(&self, id: &str, token: &str) -> Result<Option<Enrollment>, StoreError> {
        if !self
            .verify_token(token)?
            .is_some_and(|t| t.role == "admin" && t.id == id)
        {
            return Ok(None);
        }
        if self.has_recovery(id)? {
            return Ok(None);
        }
        let key = random::<32>()?;
        let seed = random::<20>()?;
        let totp = authenticator(&seed, &hex::encode(random::<4>()?))?;
        let nonce = random::<12>()?;
        let mut sealed = seed.to_vec();
        cipher(&key)?
            .seal_in_place_append_tag(
                Nonce::assume_unique_for_key(nonce),
                Aad::from(id.as_bytes()),
                &mut sealed,
            )
            .map_err(|_| StoreError::Authenticator)?;
        let setup = Enrollment {
            key: hex::encode(key),
            qr: totp.to_qr_base64().map_err(|_| StoreError::Authenticator)?,
            manual: totp.secret().to_base32(),
        };
        let db = self.conn.lock().expect("store lock poisoned");
        let inserted = db.execute("INSERT OR REPLACE INTO token_recovery(token_id,pending,key_hash,sealed_seed,expires)
            SELECT id,1,?1,?2,?3 FROM api_tokens WHERE id=?4 AND token_hash=?5 AND role='admin' AND revoked_at IS NULL
            AND NOT EXISTS(SELECT 1 FROM token_recovery WHERE token_id=?4 AND pending=0)",
            params![hash_token(&setup.key), [nonce.as_slice(), &sealed].concat(), now()+600, id, hash_token(token.trim())])?;
        Ok((inserted == 1).then_some(setup))
    }

    /// Confirm a pending setup for the same signed-in administrator.
    pub fn confirm_recovery(&self, id: &str, key: &str, code: &str) -> Result<bool, StoreError> {
        Ok(self.check_recovery(Some(id), key, code, now())?.is_some())
    }

    /// Replace only the affected admin bearer. Existing sessions use that same bearer.
    pub fn recover_token(&self, key: &str, code: &str) -> Result<Option<String>, StoreError> {
        self.check_recovery(None, key, code, now())
    }

    fn check_recovery(
        &self,
        setup: Option<&str>,
        key: &str,
        code: &str,
        time: i64,
    ) -> Result<Option<String>, StoreError> {
        let key = key.trim();
        let code = code.trim();
        if key.len() != 64 || code.len() != 6 || !code.bytes().all(|c| c.is_ascii_digit()) {
            return Ok(None);
        }
        let Ok(raw) = hex::decode(key) else {
            return Ok(None);
        };
        let mut db = self.conn.lock().expect("store lock poisoned");
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let hash = hash_token(key);
        let row = tx.query_row("SELECT token_id,sealed_seed,last_step FROM token_recovery JOIN api_tokens ON id=token_id
            WHERE key_hash=?1 AND pending=?2 AND (pending=0 OR expires>?3)
            AND locked_until<=?3 AND role='admin' AND revoked_at IS NULL",
            params![hash, setup.is_some(),time],|r| Ok((r.get::<_,String>(0)?,r.get::<_,Vec<u8>>(1)?,r.get::<_,i64>(2)?))).optional()?;
        let Some((id, mut sealed, last_step)) = row else {
            return Ok(None);
        };
        if setup.is_some_and(|expected| expected != id) || sealed.len() < 12 {
            return Ok(None);
        }
        let (nonce, data) = sealed.split_at_mut(12);
        let nonce =
            Nonce::try_assume_unique_for_key(nonce).map_err(|_| StoreError::Authenticator)?;
        let seed = cipher(&raw)?
            .open_in_place(nonce, Aad::from(id.as_bytes()), data)
            .map_err(|_| StoreError::Authenticator)?;
        let step = authenticator(seed, &id)?
            .check(code, time as u64)
            .map(|v| v as i64);
        let Some(step) = step.filter(|s| *s > last_step) else {
            tx.execute(
                "UPDATE token_recovery SET locked_until=CASE WHEN failures>=4 THEN ?1 ELSE 0 END,
                failures=(failures+1)%5 WHERE key_hash=?2",
                params![time + 900, hash],
            )?;
            tx.commit()?;
            return Ok(None);
        };
        let result = if setup.is_some() {
            String::new()
        } else {
            let token = mint_token()?;
            tx.execute(
                "UPDATE api_tokens SET token_hash=?1, created_at=?2, last_used_at=NULL WHERE id=?3",
                params![hash_token(&token), now_rfc3339(), id],
            )?;
            tx.execute(
                "DELETE FROM token_recovery WHERE token_id=? AND pending=1",
                [&id],
            )?;
            token
        };
        tx.execute("UPDATE token_recovery SET pending=0, expires=0, last_step=?1, failures=0, locked_until=0 WHERE key_hash=?2",params![step,hash])?;
        tx.commit()?;
        Ok(Some(result))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn totp(setup: &Enrollment, id: &str) -> Totp {
        let secret = totp_rs::Secret::try_from_base32(&setup.manual).unwrap();
        authenticator(secret.as_bytes(), id).unwrap()
    }

    #[test]
    fn recovery_is_bound_to_one_live_admin_and_cannot_be_replayed() {
        let db = Store::open_in_memory().unwrap();
        let (admin, old) = db.create_token("web", "admin").unwrap();
        let (client, machine) = db.create_token("sync", "client").unwrap();
        assert!(db.begin_recovery(&client.id, &machine).unwrap().is_none());
        assert!(db.begin_recovery(&admin.id, &machine).unwrap().is_none());
        let setup = db.begin_recovery(&admin.id, &old).unwrap().unwrap();
        let clock = now();
        let otp = totp(&setup, &admin.id);
        let code = |t: i64| otp.generate(t as u64).to_string();
        let verify = |id: Option<&str>, t| db.check_recovery(id, &setup.key, &code(t), t).unwrap();
        assert!(verify(None, clock).is_none());
        assert!(verify(Some(&client.id), clock).is_none());
        assert!(verify(Some(&admin.id), clock + 601).is_none());
        assert!(verify(Some(&admin.id), clock).is_some());
        assert!(db.has_recovery(&admin.id).unwrap());
        assert!(verify(None, clock).is_none());
        assert!(db.verify_token(&old).unwrap().is_some());
        assert!(db.begin_recovery(&admin.id, &old).unwrap().is_none());
        let new = verify(None, clock + 60).unwrap();
        assert!(verify(None, clock + 60).is_none());
        assert!(db.verify_token(&old).unwrap().is_none());
        assert!(db.verify_token(&machine).unwrap().is_some());
        assert_eq!(db.verify_token(&new).unwrap().unwrap().id, admin.id);
        db.revoke_token(&admin.id).unwrap();
        assert!(verify(None, clock + 120).is_none());
        assert!(!db.reset_recovery("web").unwrap());
        assert!(db.reset_recovery(&admin.id).unwrap());
        assert!(!db.has_recovery(&admin.id).unwrap());
    }

    #[test]
    fn failure_budget_survives_restart_and_expires() {
        let temp = tempfile::tempdir().unwrap();
        let file = temp.path().join("data.db");
        let db = Store::open(&file).unwrap();
        let (admin, token) = db.create_token("web", "admin").unwrap();
        let setup = db.begin_recovery(&admin.id, &token).unwrap().unwrap();
        let otp = totp(&setup, &admin.id);
        let t = now();
        let code = otp.generate(t as u64).to_string();
        db.check_recovery(Some(&admin.id), &setup.key, &code, t)
            .unwrap()
            .unwrap();
        for _ in 0..5 {
            assert!(
                db.check_recovery(None, &setup.key, &code, t)
                    .unwrap()
                    .is_none()
            );
        }
        drop(db);
        let db = Store::open(&file).unwrap();
        for delta in [60, 901] {
            let code = otp.generate((t + delta) as u64).to_string();
            assert_eq!(
                db.check_recovery(None, &setup.key, &code, t + delta)
                    .unwrap()
                    .is_some(),
                delta > 900
            );
        }
    }
}
