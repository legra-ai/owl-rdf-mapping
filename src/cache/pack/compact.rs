//! Rewriting the pack without evicted records.
use async_fs_io::{AsyncFile, FsError};
use hashbrown::{HashMap, HashSet};

use super::record::PACK_MAGIC;
use super::scan::Slot;
use super::store::DocumentPack;
use crate::cache::CacheKey;

impl DocumentPack {
    /// Rewrite the pack without the records of `evicted`, and without the
    /// bytes of forgotten or superseded records. Live records are copied
    /// one at a time, in file order, into a sibling that then replaces the
    /// pack.
    pub(in crate::cache) async fn compact(
        &self,
        evicted: &HashSet<CacheKey>,
    ) -> Result<(), FsError> {
        let mut guard = self.contents().await?;
        let contents = guard.as_mut().expect("scanned above");
        // bounded: the slots of the pack, within the cache budget.
        let mut kept: Vec<Slot> = contents
            .slots
            .values()
            .filter(|slot| !evicted.contains(&slot.header.key()))
            .copied()
            .collect();
        kept.sort_unstable_by_key(|slot| slot.offset);
        let sibling = self.path().with_extension("pack.compacting");
        let mut target = AsyncFile::create(&sibling).await?;
        target.write_all(&PACK_MAGIC).await?;
        let mut offset = PACK_MAGIC.len() as u64;
        let mut slots = HashMap::with_capacity(kept.len());
        let mut live = 0u64;
        for slot in kept {
            let len = usize::try_from(slot.header.record_len()).unwrap_or(usize::MAX);
            let Some(record) = self.readers.read_at(self.path(), slot.offset, len).await? else {
                continue;
            };
            target.write_all(&record).await?;
            slots.insert(slot.header.key(), Slot { offset, ..slot });
            offset = offset.saturating_add(len as u64);
            live = live.saturating_add(len as u64);
        }
        target.flush().await?;
        drop(target);
        async_fs_io::rename(&sibling, self.path()).await?;
        self.readers.replaced();
        contents.appender = None;
        contents.fresh = false;
        contents.slots = slots;
        contents.live = live;
        contents.dead = 0;
        Ok(())
    }
}
