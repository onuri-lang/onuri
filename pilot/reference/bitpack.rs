#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Unsigned,
    Signed,
    Reserved,
}

#[derive(Clone, Copy)]
struct Field {
    kind: Kind,
    width: u32,
}

impl Field {
    fn from_descriptor(d: u32) -> Field {
        match d {
            1..=32 => Field {
                kind: Kind::Unsigned,
                width: d,
            },
            65..=96 => Field {
                kind: Kind::Signed,
                width: d - 64,
            },
            _ => Field {
                kind: Kind::Reserved,
                width: d - 128,
            },
        }
    }

    fn mask(&self) -> u64 {
        (1u64 << self.width) - 1
    }

    /// The field's bits as a signed number (sign-extended from `width` bits).
    fn signed(&self, u: u64) -> i64 {
        let shift = 64 - self.width;
        ((u << shift) as i64) >> shift
    }

    fn zigzag(&self, d: u64) -> u64 {
        let negative = (d >> (self.width - 1)) & 1 == 1;
        let doubled = d << 1;
        if negative {
            (doubled ^ self.mask()) & self.mask()
        } else {
            doubled & self.mask()
        }
    }
}

/// Reads bits highest first, byte 0 first.
struct BitReader<'a> {
    bytes: &'a [u32],
    pos: usize,
}

impl<'a> BitReader<'a> {
    fn new(bytes: &'a [u32]) -> Self {
        BitReader { bytes, pos: 0 }
    }

    fn read(&mut self, width: u32) -> u64 {
        let mut v = 0u64;
        for _ in 0..width {
            let byte = self.bytes[self.pos / 8];
            let bit = (byte >> (7 - self.pos % 8)) & 1;
            v = (v << 1) | bit as u64;
            self.pos += 1;
        }
        v
    }
}

/// Writes bits lowest first, filling each byte from its lowest bit.
#[derive(Default)]
struct BitWriter {
    bytes: Vec<u32>,
    used: usize,
}

impl BitWriter {
    fn write(&mut self, v: u64, width: u32) {
        for b in 0..width {
            if self.used % 8 == 0 {
                self.bytes.push(0);
            }
            if (v >> b) & 1 == 1 {
                *self.bytes.last_mut().unwrap() |= 1 << (self.used % 8);
            }
            self.used += 1;
        }
    }
}

enum Problem {
    OutOfBits { whole_records: u32 },
    Reserved { record: u32, field: u32 },
}

fn decode(fields: &[Field], r: usize, stream: &[u32]) -> Result<Vec<Vec<u64>>, Problem> {
    let width: usize = fields.iter().map(|f| f.width as usize).sum();
    let bits = stream.len() * 8;
    if bits < r * width {
        return Err(Problem::OutOfBits {
            whole_records: (bits / width) as u32,
        });
    }
    let mut reader = BitReader::new(stream);
    let records: Vec<Vec<u64>> = (0..r)
        .map(|_| fields.iter().map(|f| reader.read(f.width)).collect())
        .collect();
    for (i, rec) in records.iter().enumerate() {
        for (j, f) in fields.iter().enumerate() {
            if f.kind == Kind::Reserved && rec[j] != 0 {
                return Err(Problem::Reserved {
                    record: i as u32,
                    field: j as u32,
                });
            }
        }
    }
    Ok(records)
}

fn output_ranges(fields: &[Field], records: &[Vec<u64>]) {
    if records.is_empty() {
        return;
    }
    for (j, f) in fields.iter().enumerate() {
        match f.kind {
            Kind::Reserved => {}
            Kind::Unsigned => {
                let column = records.iter().map(|rec| rec[j]);
                host::output(column.clone().min().unwrap() as u32);
                host::output(column.max().unwrap() as u32);
            }
            Kind::Signed => {
                let column = records.iter().map(|rec| f.signed(rec[j]));
                host::output(column.clone().min().unwrap() as u32);
                host::output(column.max().unwrap() as u32);
            }
        }
    }
}

fn repack(fields: &[Field], records: &[Vec<u64>]) -> Vec<u32> {
    let mut writer = BitWriter::default();
    for (i, rec) in records.iter().enumerate() {
        for (j, f) in fields.iter().enumerate().rev() {
            if f.kind == Kind::Reserved {
                continue;
            }
            let prev = if i > 0 { records[i - 1][j] } else { 0 };
            let d = rec[j].wrapping_sub(prev) & f.mask();
            let z = match f.kind {
                Kind::Signed => f.zigzag(d),
                _ => d,
            };
            writer.write(z, f.width);
        }
    }
    writer.bytes
}

fn main() {
    let input: Vec<u32> = (0..host::input_len()).map(host::input).collect();
    let f = input[0] as usize;
    let fields: Vec<Field> = input[1..1 + f]
        .iter()
        .map(|&d| Field::from_descriptor(d))
        .collect();
    let r = input[1 + f] as usize;
    let stream = &input[2 + f..];

    let records = match decode(&fields, r, stream) {
        Ok(records) => records,
        Err(Problem::OutOfBits { whole_records }) => {
            host::output(u32::MAX);
            host::output(whole_records);
            return;
        }
        Err(Problem::Reserved { record, field }) => {
            host::output(u32::MAX - 1);
            host::output(record);
            host::output(field);
            return;
        }
    };
    output_ranges(&fields, &records);
    let bytes = repack(&fields, &records);
    for &b in &bytes {
        host::output(b);
    }
    host::output(bytes.len() as u32);
}
