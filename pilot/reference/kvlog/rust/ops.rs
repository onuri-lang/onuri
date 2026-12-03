//! The key operations on a store that is up: PUT, DEL, GET and SCAN after their device
//! and state checks. Shared by the commands and by GEN.

use crate::crc::pack_words;
use crate::device::Device;
use crate::error::{success, Io, Status};
use crate::record::{record_size, Kind, BARE_SIZE};
use crate::store::Store;

/// Pairs SCAN reports at most.
const SCAN_PAIRS: usize = 8;

/// Whether one more live key would exceed the capacity.
pub fn would_exceed(capacity: u32, live_keys: u32, live: bool) -> bool {
    !live && live_keys >= capacity
}

/// PUT after its checks 3, 4 and 5.
pub fn put(dev: &mut Device, store: &mut Store, key: u32, len: u32, w: u32) -> Io<Vec<u32>> {
    if would_exceed(store.capacity, store.live_keys, store.is_live(key)) {
        return Ok(Status::Full.alone());
    }
    store.compact_for_write(dev)?;
    if !store.fits(record_size(len as usize)) {
        return Ok(Status::NoSpace.alone());
    }
    let loc = store.write_new(dev, Kind::Put, key, len as u8, w, 0)?;
    store.point_entry(key, loc);
    Ok(success(&[]))
}

/// DEL after its checks 4 and 5.
pub fn del(dev: &mut Device, store: &mut Store, key: u32) -> Io<Vec<u32>> {
    if !store.is_live(key) {
        return Ok(Status::NotFound.alone());
    }
    store.compact_for_write(dev)?;
    if !store.fits(BARE_SIZE) {
        return Ok(Status::NoSpace.alone());
    }
    let loc = store.write_new(dev, Kind::Del, key, 0, 0, 0)?;
    store.point_entry(key, loc);
    Ok(success(&[]))
}

/// GET after its checks 4 and 5.
pub fn get(dev: &Device, store: &Store, key: u32) -> Vec<u32> {
    let loc = match store.entries.get(&key) {
        Some(&loc) if store.rec(loc).kind == Kind::Put => loc,
        _ => return Status::NotFound.alone(),
    };
    let value = store.value(dev, loc);
    let mut results = vec![value.len() as u32];
    results.extend(pack_words(&value));
    success(&results)
}

/// SCAN after its checks: the count of live keys in `lo..=hi`, then the first pairs.
pub fn scan(store: &Store, lo: u32, hi: u32) -> Vec<u32> {
    let mut count = 0u32;
    let mut pairs = Vec::with_capacity(2 * SCAN_PAIRS);
    for (&key, &loc) in store.entries.range(lo..=hi) {
        let rec = store.rec(loc);
        if rec.kind != Kind::Put {
            continue;
        }
        count += 1;
        if pairs.len() < 2 * SCAN_PAIRS {
            pairs.push(key);
            pairs.push(rec.len as u32);
        }
    }
    let mut results = vec![count];
    results.extend(pairs);
    success(&results)
}
