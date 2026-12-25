//! Keš ključ → bajtovi nad `redb` bazom, sa TTL-om.
//!
//! Svaka vrednost se čuva kao `[istek: u64 LE, ms od UNIX epohe; 0 = bez isteka][podaci]`.
//! Istekli unosi se ne vraćaju; brišu se lenjo pri čitanju ili zajedno preko
//! [`RedbStore::purge_expired`].

use duckify_domain::ports::KeyValueStore;
use duckify_domain::StorageError;
use redb::{Database, ReadableDatabase, ReadableTable, TableDefinition};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const TABLE: TableDefinition<&str, &[u8]> = TableDefinition::new("kv");
const HEADER: usize = 8;
const NO_EXPIRY: u64 = 0;
/// Memory for pages of the file; redb would otherwise use up to 1 GB.
const PAGE_CACHE: usize = 4 * 1024 * 1024;

type Clock = Arc<dyn Fn() -> SystemTime + Send + Sync>;

/// `KeyValueStore` u jednom `redb` fajlu. Bezbedan za deljenje među nitima (`Arc<RedbStore>`).
pub struct RedbStore {
    db: Database,
    clock: Clock,
}

impl std::fmt::Debug for RedbStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RedbStore").finish_non_exhaustive()
    }
}

impl RedbStore {
    /// Otvara (ili pravi) bazu na putanji; pravi i roditeljske foldere.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, StorageError> {
        Self::open_with_clock(path, Arc::new(SystemTime::now))
    }

    pub(crate) fn open_with_clock(
        path: impl AsRef<Path>,
        clock: Clock,
    ) -> Result<Self, StorageError> {
        let path = path.as_ref();
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(io)?;
        }
        let db = Database::builder()
            .set_cache_size(PAGE_CACHE)
            .create(path)
            .map_err(db_err)?;
        // Tabela postoji od starta, pa čitanje prazne baze nije greška.
        let tx = db.begin_write().map_err(db_err)?;
        tx.open_table(TABLE).map_err(db_err)?;
        tx.commit().map_err(db_err)?;
        Ok(Self { db, clock })
    }

    /// Briše sve istekle unose. Vraća koliko ih je obrisano.
    pub fn purge_expired(&self) -> Result<usize, StorageError> {
        let now = self.now_ms();
        let tx = self.db.begin_write().map_err(db_err)?;
        let mut removed = 0;
        {
            let mut table = tx.open_table(TABLE).map_err(db_err)?;
            table
                .retain(|_, v| {
                    let keep = !is_expired(v, now);
                    if !keep {
                        removed += 1;
                    }
                    keep
                })
                .map_err(db_err)?;
        }
        tx.commit().map_err(db_err)?;
        Ok(removed)
    }

    fn now_ms(&self) -> u64 {
        to_ms((self.clock)())
    }
}

impl KeyValueStore for RedbStore {
    fn get(&self, key: &str) -> Result<Option<Vec<u8>>, StorageError> {
        let now = self.now_ms();
        {
            let tx = self.db.begin_read().map_err(db_err)?;
            let table = tx.open_table(TABLE).map_err(db_err)?;
            let Some(guard) = table.get(key).map_err(db_err)? else {
                return Ok(None);
            };
            let raw = guard.value();
            if raw.len() < HEADER {
                return Err(StorageError::Corrupt(format!(
                    "entry '{key}' is shorter than its header"
                )));
            }
            if !is_expired(raw, now) {
                return Ok(Some(raw[HEADER..].to_vec()));
            }
        }
        self.delete(key)?;
        Ok(None)
    }

    fn put(&self, key: &str, value: &[u8], ttl: Option<Duration>) -> Result<(), StorageError> {
        let expires = match ttl {
            None => NO_EXPIRY,
            // `max(1)` da TTL od nule ne bi značio "bez isteka".
            Some(ttl) => self
                .now_ms()
                .saturating_add(u64::try_from(ttl.as_millis()).unwrap_or(u64::MAX))
                .max(1),
        };
        let mut buf = Vec::with_capacity(HEADER + value.len());
        buf.extend_from_slice(&expires.to_le_bytes());
        buf.extend_from_slice(value);

        let tx = self.db.begin_write().map_err(db_err)?;
        {
            let mut table = tx.open_table(TABLE).map_err(db_err)?;
            table.insert(key, buf.as_slice()).map_err(db_err)?;
        }
        tx.commit().map_err(db_err)
    }

    fn delete(&self, key: &str) -> Result<(), StorageError> {
        let tx = self.db.begin_write().map_err(db_err)?;
        {
            let mut table = tx.open_table(TABLE).map_err(db_err)?;
            table.remove(key).map_err(db_err)?;
        }
        tx.commit().map_err(db_err)
    }
}

fn is_expired(raw: &[u8], now_ms: u64) -> bool {
    let Some(head) = raw.get(..HEADER) else {
        // Oštećen unos tretiramo kao istekao da bi ga čišćenje uklonilo.
        return true;
    };
    let mut b = [0u8; HEADER];
    b.copy_from_slice(head);
    let expires = u64::from_le_bytes(b);
    expires != NO_EXPIRY && expires <= now_ms
}

fn to_ms(t: SystemTime) -> u64 {
    t.duration_since(UNIX_EPOCH)
        .map(|d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
        .unwrap_or(0)
}

fn io(e: std::io::Error) -> StorageError {
    StorageError::Io(e.to_string())
}

fn db_err(e: impl Into<redb::Error>) -> StorageError {
    match e.into() {
        redb::Error::Io(e) => StorageError::Io(e.to_string()),
        redb::Error::DatabaseAlreadyOpen => {
            StorageError::Io("cache is already open in another process".into())
        }
        other => StorageError::Corrupt(other.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    struct FakeClock(AtomicU64);

    impl FakeClock {
        fn new() -> Arc<Self> {
            Arc::new(Self(AtomicU64::new(1_000_000)))
        }
        fn advance(&self, d: Duration) {
            self.0.fetch_add(d.as_millis() as u64, Ordering::SeqCst);
        }
        fn clock(self: &Arc<Self>) -> Clock {
            let me = Arc::clone(self);
            Arc::new(move || UNIX_EPOCH + Duration::from_millis(me.0.load(Ordering::SeqCst)))
        }
    }

    fn store(dir: &tempfile::TempDir, clock: &Arc<FakeClock>) -> RedbStore {
        RedbStore::open_with_clock(dir.path().join("a/b/cache.redb"), clock.clock()).unwrap()
    }

    #[test]
    fn put_get_delete() {
        let dir = tempfile::tempdir().unwrap();
        let s = store(&dir, &FakeClock::new());
        assert_eq!(s.get("k").unwrap(), None);
        s.put("k", b"vrednost", None).unwrap();
        assert_eq!(s.get("k").unwrap().as_deref(), Some(&b"vrednost"[..]));
        s.put("k", b"", None).unwrap();
        assert_eq!(s.get("k").unwrap().as_deref(), Some(&b""[..]));
        s.delete("k").unwrap();
        s.delete("k").unwrap();
        assert_eq!(s.get("k").unwrap(), None);
    }

    #[test]
    fn ttl_istice() {
        let dir = tempfile::tempdir().unwrap();
        let clock = FakeClock::new();
        let s = store(&dir, &clock);
        s.put("kratko", b"1", Some(Duration::from_secs(10)))
            .unwrap();
        s.put("zauvek", b"2", None).unwrap();
        clock.advance(Duration::from_secs(9));
        assert!(s.get("kratko").unwrap().is_some());
        clock.advance(Duration::from_secs(1));
        assert_eq!(s.get("kratko").unwrap(), None);
        assert!(s.get("zauvek").unwrap().is_some());
    }

    #[test]
    fn nulti_ttl_odmah_istice() {
        let dir = tempfile::tempdir().unwrap();
        let s = store(&dir, &FakeClock::new());
        s.put("k", b"x", Some(Duration::ZERO)).unwrap();
        assert_eq!(s.get("k").unwrap(), None);
    }

    #[test]
    fn purge_brise_samo_istekle() {
        let dir = tempfile::tempdir().unwrap();
        let clock = FakeClock::new();
        let s = store(&dir, &clock);
        for i in 0..5 {
            s.put(&format!("t{i}"), b"x", Some(Duration::from_secs(1)))
                .unwrap();
        }
        s.put("ostaje", b"y", Some(Duration::from_secs(100)))
            .unwrap();
        clock.advance(Duration::from_secs(2));
        assert_eq!(s.purge_expired().unwrap(), 5);
        assert_eq!(s.purge_expired().unwrap(), 0);
        assert!(s.get("ostaje").unwrap().is_some());
    }

    #[test]
    fn podaci_prezive_ponovno_otvaranje() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cache.redb");
        {
            let s = RedbStore::open(&path).unwrap();
            s.put("k", b"trajno", None).unwrap();
        }
        let s = RedbStore::open(&path).unwrap();
        assert_eq!(s.get("k").unwrap().as_deref(), Some(&b"trajno"[..]));
    }

    #[test]
    fn deli_se_medju_nitima() {
        let dir = tempfile::tempdir().unwrap();
        let s = Arc::new(RedbStore::open(dir.path().join("c.redb")).unwrap());
        let handles: Vec<_> = (0..4)
            .map(|i| {
                let s = Arc::clone(&s);
                std::thread::spawn(move || {
                    for j in 0..10 {
                        s.put(&format!("{i}-{j}"), &[i as u8, j as u8], None)
                            .unwrap();
                    }
                })
            })
            .collect();
        for h in handles {
            h.join().unwrap();
        }
        assert_eq!(s.get("3-9").unwrap(), Some(vec![3, 9]));
    }
}
