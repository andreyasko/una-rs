//! A store in memory: for tests, and for a host that keeps nothing between
//! runs. A transaction is a copy taken at `begin`, put back on `rollback`.

use std::collections::{BTreeMap, HashMap, HashSet};

use crate::Result;
use crate::protocol::Held;
use crate::store::{Store, Stored, Write};

#[derive(Debug, Clone, Default)]
struct Data {
    meta: HashMap<String, String>,
    entities: HashMap<(String, String), Stored>,
    /// By list, entries by position (lowest first is newest).
    lists: HashMap<String, BTreeMap<i64, (String, String)>>,
    writes: BTreeMap<i64, Write>,
    next_seq: i64,
}

#[derive(Debug, Default)]
pub struct MemoryStore {
    data: Data,
    saved: Option<Data>,
}

impl MemoryStore {
    pub fn new() -> Self {
        Self::default()
    }

    fn unlist(&mut self, kind: &str, id: &str) {
        for entries in self.data.lists.values_mut() {
            entries.retain(|_, (k, i)| !(k == kind && i == id));
        }
    }
}

fn key(kind: &str, id: &str) -> (String, String) {
    (kind.to_owned(), id.to_owned())
}

impl Store for MemoryStore {
    fn begin(&mut self) -> Result<()> {
        self.saved = Some(self.data.clone());
        Ok(())
    }

    fn commit(&mut self) -> Result<()> {
        self.saved = None;
        Ok(())
    }

    fn rollback(&mut self) -> Result<()> {
        if let Some(saved) = self.saved.take() {
            self.data = saved;
        }
        Ok(())
    }

    fn get_meta(&mut self, key: &str) -> Result<Option<String>> {
        Ok(self.data.meta.get(key).cloned())
    }

    fn set_meta(&mut self, key: &str, value: Option<&str>) -> Result<()> {
        match value {
            Some(v) => self.data.meta.insert(key.to_owned(), v.to_owned()),
            None => self.data.meta.remove(key),
        };
        Ok(())
    }

    fn get_entity(&mut self, kind: &str, id: &str) -> Result<Option<Stored>> {
        Ok(self.data.entities.get(&key(kind, id)).cloned())
    }

    fn version_of(&mut self, kind: &str, id: &str) -> Result<Option<String>> {
        Ok(self
            .data
            .entities
            .get(&key(kind, id))
            .map(|e| e.version.clone()))
    }

    fn put_entity(&mut self, entity: &Stored) -> Result<()> {
        self.data
            .entities
            .insert(key(&entity.kind, &entity.id), entity.clone());
        Ok(())
    }

    fn delete_entity(&mut self, kind: &str, id: &str) -> Result<()> {
        self.data.entities.remove(&key(kind, id));
        self.unlist(kind, id);
        Ok(())
    }

    fn holds(&mut self, kinds: &[String], limit: usize) -> Result<Vec<Held>> {
        let mut all: Vec<&Stored> = self
            .data
            .entities
            .values()
            .filter(|e| kinds.contains(&e.kind))
            .collect();
        all.sort_by_key(|e| std::cmp::Reverse(e.seen));
        Ok(all
            .into_iter()
            .take(limit)
            .map(|e| Held {
                kind: e.kind.clone(),
                id: e.id.clone(),
                version: e.version.clone(),
            })
            .collect())
    }

    fn max_seen(&mut self) -> Result<i64> {
        Ok(self
            .data
            .entities
            .values()
            .map(|e| e.seen)
            .max()
            .unwrap_or(0))
    }

    fn list(&mut self, list: &str, limit: usize) -> Result<Vec<Stored>> {
        let Some(entries) = self.data.lists.get(list) else {
            return Ok(Vec::new());
        };
        Ok(entries
            .values()
            .filter_map(|k| self.data.entities.get(k).cloned())
            .take(limit)
            .collect())
    }

    fn list_head(&mut self, list: &str) -> Result<Option<String>> {
        Ok(self
            .data
            .lists
            .get(list)
            .and_then(|e| e.values().next())
            .map(|(_, id)| id.clone()))
    }

    fn list_push_top(&mut self, list: &str, kind: &str, id: &str) -> Result<()> {
        let entries = self.data.lists.entry(list.to_owned()).or_default();
        entries.retain(|_, (k, i)| !(k == kind && i == id));
        let pos = entries.keys().next().map_or(0, |p| p - 1);
        entries.insert(pos, key(kind, id));
        Ok(())
    }

    fn list_push_bottom(&mut self, list: &str, kind: &str, id: &str) -> Result<()> {
        let entries = self.data.lists.entry(list.to_owned()).or_default();
        entries.retain(|_, (k, i)| !(k == kind && i == id));
        let pos = entries.keys().next_back().map_or(0, |p| p + 1);
        entries.insert(pos, key(kind, id));
        Ok(())
    }

    fn list_clear(&mut self, list: &str) -> Result<()> {
        self.data.lists.remove(list);
        Ok(())
    }

    fn list_len(&mut self, list: &str) -> Result<usize> {
        Ok(self.data.lists.get(list).map_or(0, BTreeMap::len))
    }

    fn list_trim(&mut self, list: &str, keep: usize) -> Result<()> {
        if let Some(entries) = self.data.lists.get_mut(list)
            && let Some(&edge) = entries.keys().nth(keep)
        {
            entries.split_off(&edge);
        }
        Ok(())
    }

    fn delete_unlisted(&mut self) -> Result<usize> {
        let listed: HashSet<&(String, String)> =
            self.data.lists.values().flat_map(|e| e.values()).collect();
        let gone: Vec<(String, String)> = self
            .data
            .entities
            .keys()
            .filter(|k| !listed.contains(k))
            .cloned()
            .collect();
        for k in &gone {
            self.data.entities.remove(k);
        }
        Ok(gone.len())
    }

    fn writes(&mut self) -> Result<Vec<Write>> {
        Ok(self.data.writes.values().cloned().collect())
    }

    fn put_write(&mut self, write: &Write) -> Result<i64> {
        let mut write = write.clone();
        if write.seq == 0 {
            self.data.next_seq += 1;
            write.seq = self.data.next_seq;
        }
        let seq = write.seq;
        self.data.writes.insert(seq, write);
        Ok(seq)
    }

    fn delete_write(&mut self, seq: i64) -> Result<()> {
        self.data.writes.remove(&seq);
        Ok(())
    }

    fn wipe(&mut self) -> Result<()> {
        let next_seq = self.data.next_seq;
        self.data = Data {
            next_seq,
            ..Data::default()
        };
        Ok(())
    }
}
