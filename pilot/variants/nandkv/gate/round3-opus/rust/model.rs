// model.py: logical store and snapshots: per-command phase information.
//
// Python dicts here are only looked up or iterated where the order cannot show (sets built,
// maps filled), so they are HashMaps.
use crate::reader::Cmd;
use std::collections::{HashMap, HashSet};

pub const VALUE: i64 = 0;
pub const DELETE: i64 = 1;

pub struct Phase {
    pub req: HashSet<i64>,          // frozenset of record numbers that must be present
    pub instore: HashMap<i64, i64>, // dict key -> version
}

// The per-command dict d: "op", "num", "key", "exists", "want".
pub struct Info {
    pub op: i64,
    pub num: i64,
    pub key: Option<i64>,
    pub exists: bool,
    pub want: Option<i64>,
}

pub struct Model {
    pub pre: Vec<Phase>,
    pub post: Vec<Phase>,
    pub rkey: HashMap<i64, i64>,
    pub rkind: HashMap<i64, i64>,
    pub info: Vec<Info>,
    pub live_until: HashMap<i64, i64>,
}

fn phase(store: &HashMap<i64, i64>, snaps: &HashMap<i64, HashMap<i64, i64>>) -> Phase {
    let mut req: HashSet<i64> = store.values().cloned().collect();
    for s in snaps.values() {
        req.extend(s.values().cloned());
    }
    Phase { req, instore: store.clone() }
}

// Returns (pre, post, rkey, rkind, info, live_until). A freed or read snapshot that does not
// exist panics, as Python's KeyError.
pub fn build_phases(cmds: &Vec<Cmd>) -> Model {
    let mut store: HashMap<i64, i64> = HashMap::new();
    let mut snaps: HashMap<i64, HashMap<i64, i64>> = HashMap::new();
    let mut nsnap = 0i64;
    let mut rkey: HashMap<i64, i64> = HashMap::new();
    let mut rkind: HashMap<i64, i64> = HashMap::new();
    let mut pre: Vec<Phase> = Vec::new();
    let mut post: Vec<Phase> = Vec::new();
    let mut info: Vec<Info> = Vec::new();

    for (idx, c) in cmds.iter().enumerate() {
        let num = idx as i64 + 1;
        pre.push(phase(&store, &snaps));
        let op = c[0];
        let mut d = Info { op, num, key: None, exists: false, want: None };
        if op == 1 {
            let k = c[1];
            rkey.insert(num, k);
            rkind.insert(num, VALUE);
            store.insert(k, num);
            d.key = Some(k);
        } else if op == 2 {
            let k = c[1];
            d.key = Some(k);
            d.exists = store.contains_key(&k);
            rkey.insert(num, k);
            rkind.insert(num, DELETE);
            if store.contains_key(&k) {
                store.remove(&k);
            }
        } else if op == 3 {
            let k = c[1];
            d.want = store.get(&k).cloned();
        } else if op == 4 {
            nsnap += 1;
            snaps.insert(nsnap, store.clone());
        } else if op == 5 {
            snaps.remove(&c[1]).expect("KeyError: del snaps[s]");
        } else if op == 6 {
            d.want = snaps.get(&c[1]).expect("KeyError: snaps[s]").get(&c[2]).cloned();
        }
        post.push(phase(&store, &snaps));
        info.push(d);
    }
    let mut live_until: HashMap<i64, i64> = HashMap::new();
    for i in 0..cmds.len() {
        for &r in pre[i].req.iter() {
            live_until.insert(r, i as i64);
        }
        for &r in post[i].req.iter() {
            live_until.insert(r, i as i64 + 1);
        }
    }
    Model { pre, post, rkey, rkind, info, live_until }
}
