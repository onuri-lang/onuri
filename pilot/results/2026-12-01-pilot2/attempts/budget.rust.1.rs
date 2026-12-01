#![allow(unused_unsafe)]

struct Budget {
    remaining: u32,
}

struct Client {
    granted: u32,
}

fn request(client: &mut Client, budget: &mut Budget, cost: u32) -> bool {
    if cost <= budget.remaining {
        budget.remaining -= cost;
        client.granted += 1;
        true
    } else {
        false
    }
}

fn main() {
    let n = unsafe { host::input_len() };
    if n == 0 {
        return;
    }
    let mut budget = Budget { remaining: unsafe { host::input(0) } };
    let mut clients = [Client { granted: 0 }, Client { granted: 0 }, Client { granted: 0 }];
    let mut i = 1;
    while i + 1 < n {
        let c = unsafe { host::input(i) } as usize;
        let cost = unsafe { host::input(i + 1) };
        let ok = c < 3 && request(&mut clients[c], &mut budget, cost);
        unsafe { host::output(if ok { 1 } else { 0 }) };
        i += 2;
    }
    for c in clients.iter() {
        unsafe { host::output(c.granted) };
    }
    unsafe { host::output(budget.remaining) };
}
