//! A snapshot path with no directory part (`"idx.iqdb"`) names a file in the
//! current directory. `Path::parent()` returns an empty path for it, which
//! cannot be opened, so the directory `fsync` after the rename needs `"."`.
//!
//! The current directory is process-wide, so this file holds a single test.

use std::io::{Read, Write};
use std::sync::Arc;

use iqdb_index::{Index, IndexCore, IndexStats};
use iqdb_persist::{PersistConfig, Persistable, PersistedIndex, Result};
use iqdb_types::{DistanceMetric, Hit, Metadata, Result as IqdbResult, SearchParams, VectorId};

/// Counts rows only; the payload is irrelevant to where the file lands.
#[derive(Debug)]
struct CountIndex {
    len: usize,
}

impl IndexCore for CountIndex {
    fn insert(&mut self, _: VectorId, _: Arc<[f32]>, _: Option<Metadata>) -> IqdbResult<()> {
        self.len += 1;
        Ok(())
    }
    fn delete(&mut self, _: &VectorId) -> IqdbResult<()> {
        self.len -= 1;
        Ok(())
    }
    fn search(&self, _: &[f32], _: &SearchParams) -> IqdbResult<Vec<Hit>> {
        Ok(Vec::new())
    }
    fn len(&self) -> usize {
        self.len
    }
    fn dim(&self) -> usize {
        2
    }
    fn metric(&self) -> DistanceMetric {
        DistanceMetric::Euclidean
    }
    fn flush(&mut self) -> IqdbResult<()> {
        Ok(())
    }
    fn stats(&self) -> IndexStats {
        IndexStats::default()
    }
}

impl Index for CountIndex {
    type Config = ();
    fn new(_: usize, _: DistanceMetric, _: ()) -> IqdbResult<Self> {
        Ok(Self { len: 0 })
    }
}

impl Persistable for CountIndex {
    const INDEX_TYPE: &'static str = "count";
    fn save_to(&self, w: &mut dyn Write) -> Result<()> {
        w.write_all(&[u8::try_from(self.len).unwrap()]).unwrap();
        Ok(())
    }
    fn load_from(r: &mut dyn Read) -> Result<Self> {
        let mut len = [0u8; 1];
        r.read_exact(&mut len).unwrap();
        Ok(Self {
            len: usize::from(len[0]),
        })
    }
}

#[test]
fn a_bare_file_name_saves_checkpoints_and_loads() {
    let dir = tempfile::tempdir().unwrap();
    let before = std::env::current_dir().unwrap();
    std::env::set_current_dir(dir.path()).unwrap();

    // Snapshot-only mode.
    let plain = PersistConfig::new("plain.iqdb");
    let saved = PersistedIndex::open_with(CountIndex { len: 3 }, plain.clone())
        .unwrap()
        .save();
    let loaded = PersistedIndex::<CountIndex>::load(plain).map(|db| db.index().len());

    // WAL mode: `open_with` and `checkpoint` both write a snapshot.
    let mut logged = PersistConfig::new("logged.iqdb");
    logged.wal_enabled = true;
    let replayed = PersistedIndex::open_with(CountIndex { len: 0 }, logged.clone())
        .and_then(|mut db| {
            db.insert(VectorId::from(1u64), Arc::from([1.0, 0.0]), None)?;
            db.checkpoint()?;
            db.insert(VectorId::from(2u64), Arc::from([0.0, 1.0]), None)
        })
        .and_then(|()| PersistedIndex::<CountIndex>::load(logged))
        .map(|db| db.index().len());

    // Leave the temp dir before asserting: Windows cannot delete a
    // process's current directory.
    std::env::set_current_dir(before).unwrap();

    saved.unwrap();
    assert_eq!(loaded.unwrap(), 3);
    assert_eq!(replayed.unwrap(), 2);
    assert!(dir.path().join("plain.iqdb").is_file());
    assert!(dir.path().join("logged.iqdb").is_file());
}
