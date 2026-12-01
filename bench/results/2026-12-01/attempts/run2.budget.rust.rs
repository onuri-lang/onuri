struct Client {
    granted: u32,
}

fn request(client: &mut Client, budget: &mut u32, cost: u32) -> bool {
    if cost <= *budget {
        *budget -= cost;
        client.granted += 1;
        true
    } else {
        false
    }
}

fn main() {
    let n = host::input_len();
    if n == 0 {
        return;
    }
    let mut budget = host::input(0);
    let mut clients = [Client { granted: 0 }, Client { granted: 0 }, Client { granted: 0 }];
    let mut i = 1;
    while i + 1 < n {
        let c = host::input(i) as usize;
        let cost = host::input(i + 1);
        let ok = c < 3 && request(&mut clients[c], &mut budget, cost);
        host::output(if ok { 1 } else { 0 });
        i += 2;
    }
    for c in clients.iter() {
        host::output(c.granted);
    }
    host::output(budget);
}
