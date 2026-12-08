use std::collections::{HashMap, HashSet};

use crate::reader::Cmd;

/// What one command means for the chip, independent of the chip layout.
pub struct Step {
    pub num: u32,
    pub op: u32,
    pub key: Option<u32>,
    pub writes: bool,
    pub has_result: bool,
    pub query: Option<u32>,
    pub need_pre: HashSet<u32>,
    pub del_pre: HashSet<u32>,
    pub need_post: HashSet<u32>,
    pub del_post: HashSet<u32>,
    pub min_words: u32,
}

fn needed(store: &HashMap<u32, u32>, snaps: &HashMap<u32, HashMap<u32, u32>>) -> HashSet<u32> {
    let mut s: HashSet<u32> = store.values().copied().collect();
    for sn in snaps.values() {
        s.extend(sn.values().copied());
    }
    s
}

fn deleted(named: &HashSet<u32>, store: &HashMap<u32, u32>) -> HashSet<u32> {
    named.iter().copied().filter(|k| !store.contains_key(k)).collect()
}

/// Simulate the logical store; return (steps, rec_key, rec_is_value).
pub fn build_timeline(cmds: &[Cmd]) -> (Vec<Step>, HashMap<u32, u32>, HashMap<u32, bool>) {
    let mut store: HashMap<u32, u32> = HashMap::new();
    let mut snaps: HashMap<u32, HashMap<u32, u32>> = HashMap::new();
    let mut nsnap: u32 = 0;
    let mut named: HashSet<u32> = HashSet::new();
    let mut rec_key: HashMap<u32, u32> = HashMap::new();
    let mut rec_val: HashMap<u32, bool> = HashMap::new();
    let mut steps = Vec::new();

    let mut need = needed(&store, &snaps);
    let mut dele = deleted(&named, &store);
    for (idx, cmd) in cmds.iter().enumerate() {
        let op = cmd.op;
        let args = &cmd.args;
        let num = idx as u32 + 1;
        let mut st = Step {
            num,
            op,
            key: None,
            writes: false,
            has_result: matches!(op, 1 | 2 | 3 | 6),
            query: None,
            need_pre: need.clone(),
            del_pre: dele.clone(),
            need_post: HashSet::new(),
            del_post: HashSet::new(),
            min_words: 0,
        };
        if op == 1 {
            // `key, val = args`: fails unless there are exactly two operands.
            if args.len() != 2 {
                panic!("ValueError: not enough values to unpack");
            }
            let key = args[0];
            st.key = Some(key);
            st.writes = true;
            rec_key.insert(num, key);
            rec_val.insert(num, true);
            store.insert(key, num);
            named.insert(key);
        } else if op == 2 {
            let key = args[0];
            st.key = Some(key);
            if store.contains_key(&key) {
                st.writes = true;
                rec_key.insert(num, key);
                rec_val.insert(num, false);
                store.remove(&key);
            }
            named.insert(key);
        } else if op == 3 {
            st.query = store.get(&args[0]).copied();
        } else if op == 4 {
            nsnap += 1;
            snaps.insert(nsnap, store.clone());
        } else if op == 5 {
            if snaps.remove(&args[0]).is_none() {
                panic!("KeyError: snapshot {}", args[0]);
            }
        } else if op == 6 {
            let Some(sn) = snaps.get(&args[0]) else {
                panic!("KeyError: snapshot {}", args[0]);
            };
            st.query = sn.get(&args[1]).copied();
        }
        need = needed(&store, &snaps);
        dele = deleted(&named, &store);
        st.need_post = need.clone();
        st.del_post = dele.clone();
        st.min_words = 1 + if st.has_result { 1 } else { 0 };
        steps.push(st);
    }
    (steps, rec_key, rec_val)
}
