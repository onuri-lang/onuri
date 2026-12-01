use std::cell::Cell;

struct Client<'a> {
    budget: &'a Cell<u32>,
    granted: u32,
}

fn request(c: &mut Client, cost: u32) -> u32 {
    if cost <= c.budget.get() {
        c.budget.set(c.budget.get() - cost);
        c.granted += 1;
        1
    } else {
        0
    }
}

fn main() {
    let budget = Cell::new(host::input(0));
    let mut clients = [0, 1, 2].map(|_| Client { budget: &budget, granted: 0 });
    let mut i = 1;
    while i + 1 < host::input_len() {
        let who = host::input(i) as usize;
        host::output(request(&mut clients[who], host::input(i + 1)));
        i += 2;
    }
    for c in &clients {
        host::output(c.granted);
    }
    host::output(budget.get());
}
