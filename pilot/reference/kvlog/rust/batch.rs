//! BATCH: several PUTs and DELs written together with a COMMIT, in one segment.

use std::collections::HashMap;

use crate::device::Device;
use crate::error::{success, Io, Status};
use crate::ops::would_exceed;
use crate::reader::SubOp;
use crate::record::{record_size, Kind, BARE_SIZE, MAX_VALUE};
use crate::store::Store;

/// Check 3: the number (from 1) of the first sub-operation that is not a PUT or DEL, or a
/// PUT whose value is too long.
pub fn first_malformed(ops: &[SubOp]) -> Option<u32> {
    ops.iter()
        .position(|op| match *op {
            SubOp::Put { len, .. } => len > MAX_VALUE,
            SubOp::Del { .. } => false,
            SubOp::Invalid => true,
        })
        .map(|i| i as u32 + 1)
}

/// Checks 6 and 7: runs the sub-operations in order against an overlay of the live keys.
/// Returns the failing status and sub-operation number.
fn first_refused(store: &Store, ops: &[SubOp]) -> Option<(Status, u32)> {
    let mut overlay: HashMap<u32, bool> = HashMap::new();
    let mut live_keys = store.live_keys;
    for (i, op) in ops.iter().enumerate() {
        let number = i as u32 + 1;
        match *op {
            SubOp::Put { key, .. } => {
                let live = overlay.get(&key).copied().unwrap_or_else(|| store.is_live(key));
                if would_exceed(store.capacity, live_keys, live) {
                    return Some((Status::Full, number));
                }
                if !live {
                    live_keys += 1;
                }
                overlay.insert(key, true);
            }
            SubOp::Del { key } => {
                let live = overlay.get(&key).copied().unwrap_or_else(|| store.is_live(key));
                if !live {
                    return Some((Status::NotFound, number));
                }
                live_keys -= 1;
                overlay.insert(key, false);
            }
            SubOp::Invalid => unreachable!("malformed batches are refused first"),
        }
    }
    None
}

/// Bytes the batch's records and its COMMIT take.
fn batch_size(ops: &[SubOp]) -> usize {
    let records: usize = ops
        .iter()
        .map(|op| match *op {
            SubOp::Put { len, .. } => record_size(len as usize),
            _ => BARE_SIZE,
        })
        .sum();
    records + BARE_SIZE
}

/// BATCH after checks 3, 4 and 5.
pub fn run(dev: &mut Device, store: &mut Store, ops: &[SubOp]) -> Io<Vec<u32>> {
    if let Some((status, number)) = first_refused(store, ops) {
        return Ok(status.with(number));
    }
    store.compact_for_write(dev)?;
    let total = batch_size(ops);
    if !store.fits(total) {
        return Ok(Status::NoSpace.alone());
    }
    if store.space_in_active() < total {
        store.open_segment(dev)?;
    }
    let batch = store.take_batch();
    for op in ops {
        let (kind, key, len, w) = match *op {
            SubOp::Put { key, len, w } => (Kind::Put, key, len as u8, w),
            SubOp::Del { key } => (Kind::Del, key, 0, 0),
            SubOp::Invalid => unreachable!("malformed batches are refused first"),
        };
        let loc = store.write_new(dev, kind, key, len, w, batch)?;
        store.point_entry(key, loc);
    }
    store.write_new(dev, Kind::Commit, ops.len() as u32, 0, 0, batch)?;
    Ok(success(&[]))
}
