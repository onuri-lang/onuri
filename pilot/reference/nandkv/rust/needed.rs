//! The needed-record test: which records must survive the erase of a page so that the chip
//! still shows the store and keeps the snapshots.

use crate::device::Device;
use crate::store::Kind;

impl Device {
    /// Must record `number` survive the erase of `page`?
    pub(crate) fn needed(&self, number: u32, page: usize) -> bool {
        // A copy elsewhere already keeps it.
        if self.chip.records_outside(page).any(|other| other == number) {
            return false;
        }
        let record = self.records.get(number);
        match record.kind {
            // A value record is needed while the store or a live snapshot holds its version.
            Kind::Value => self.store.holds(record.key, number),
            Kind::Delete => self.delete_needed(record.key, number, page),
        }
    }

    /// A delete record is needed while its key is out of the store, it is the key's newest
    /// record, and an older record of the key would show through once it is gone.
    fn delete_needed(&self, key: u32, number: u32, page: usize) -> bool {
        if self.store.contains(key) {
            return false;
        }
        let newest = self
            .chip
            .occupied()
            .map(|(_, record)| record)
            .filter(|&record| self.records.key(record) == key)
            .max();
        if newest != Some(number) {
            return false;
        }
        self.chip
            .records_outside(page)
            .any(|record| self.records.key(record) == key && record < number)
    }
}
