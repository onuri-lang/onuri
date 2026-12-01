//! The server L1 request corpus, shared by the interpreter litmus test
//! (interp/tests/server_l1.rs) and the native x86-64 run
//! (cg-x64/tests/net.rs) through `#[path]`.

struct Lcg(u64);
impl Lcg {
    fn next(&mut self, n: u64) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (self.0 >> 33) % n
    }
}

fn request(rng: &mut Lcg) -> Vec<u8> {
    let id = rng.next(1_000_000_000);
    let headers = ["Host: x\r\n", "Accept: */*\r\n", "User-Agent: t\r\n", ""];
    let h = headers[rng.next(4) as usize];
    let good = format!("GET /user/{id} HTTP/1.1\r\n{h}\r\n");
    match rng.next(10) {
        0 => format!("POST /user/{id} HTTP/1.1\r\n\r\n"),
        1 => format!("GET /users/{id} HTTP/1.1\r\n\r\n"),
        2 => "GET /user/ HTTP/1.1\r\n\r\n".to_string(),
        3 => format!("GET /user/{id}x HTTP/1.1\r\n\r\n"),
        4 => format!("GET /user/{id} HTTP/2\r\n\r\n"),
        5 => good[..good.len() - 2].to_string(), // never completes the header block
        6 => format!(
            "GET /user/{id} HTTP/1.0\r\n{}\r\n",
            "X: y\r\n".repeat(rng.next(120) as usize)
        ), // may exceed 512
        7 => "GET /user/12345678901 HTTP/1.1\r\n\r\n".to_string(), // too many digits
        _ => good,
    }
    .into_bytes()
}

fn split(rng: &mut Lcg, s: &[u8]) -> Vec<Vec<u8>> {
    let (mut out, mut i) = (Vec::new(), 0);
    while i < s.len() {
        let n = (1 + rng.next(40) as usize).min(s.len() - i);
        out.push(s[i..i + n].to_vec());
        i += n;
    }
    out
}

/// The 204 requests, and each one split into the chunks the network delivers.
pub fn corpus() -> (Vec<Vec<u8>>, Vec<Vec<Vec<u8>>>) {
    let mut rng = Lcg(2026);
    let mut reqs: Vec<Vec<u8>> = (0..200).map(|_| request(&mut rng)).collect();
    // Fixed edge cases: header block ending at 511, 512 and 513 bytes, and a leading-zero id.
    for total in [511, 512, 513] {
        let head = b"GET /user/42 HTTP/1.1\r\nX: ".to_vec();
        let pad = total - head.len() - 4;
        reqs.push([head, vec![b'a'; pad], b"\r\n\r\n".to_vec()].concat());
    }
    reqs.push(b"GET /user/000000007 HTTP/1.0\r\n\r\n".to_vec());
    let conns = reqs.iter().map(|r| split(&mut rng, r)).collect();
    (reqs, conns)
}
