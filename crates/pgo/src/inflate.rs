//! Decompression of gzip files (RFC 1951 and 1952).

struct Bits<'a> {
    data: &'a [u8],
    at: usize,
    hold: u64,
    have: u32,
}
impl Bits<'_> {
    fn need(&mut self, n: u32) {
        while self.have < n {
            // Zeros after the end; the caller looks at `at`.
            self.hold |= (self.data.get(self.at).copied().unwrap_or(0) as u64) << self.have;
            self.at += 1;
            self.have += 8;
        }
    }
    fn take(&mut self, n: u32) -> usize {
        self.need(n);
        let v = self.hold & ((1 << n) - 1);
        self.hold >>= n;
        self.have -= n;
        v as usize
    }
}

/// A Huffman code: the number of symbols of each length, and the symbols in order.
struct Code {
    count: [u16; 16],
    symbols: Vec<u16>,
}
impl Code {
    fn new(lengths: &[u8]) -> Code {
        let mut count = [0; 16];
        lengths.iter().for_each(|l| count[*l as usize] += 1);
        count[0] = 0;
        let mut symbols: Vec<u16> = (0..lengths.len() as u16).filter(|s| lengths[*s as usize] != 0).collect();
        symbols.sort_by_key(|s| lengths[*s as usize]);
        Code { count, symbols }
    }
    fn next(&self, b: &mut Bits) -> Option<usize> {
        let (mut code, mut first, mut index) = (0i32, 0i32, 0i32);
        for n in &self.count[1..] {
            code |= b.take(1) as i32;
            let n = *n as i32;
            if code - first < n {
                return Some(self.symbols[(index + code - first) as usize] as usize);
            }
            index += n;
            first = (first + n) << 1;
            code <<= 1;
        }
        None
    }
}

/// Base and extra bits of lengths from code 257 on, and of distances.
fn length(code: usize, b: &mut Bits) -> Option<usize> {
    Some(match code {
        257..=264 => code - 254,
        265..=284 => {
            let extra = (code as u32 - 261) / 4;
            ((4 + (code - 265) % 4) << extra) + 3 + b.take(extra)
        }
        285 => 258,
        _ => return None,
    })
}
fn distance(code: usize, b: &mut Bits) -> Option<usize> {
    Some(match code {
        0..=3 => code + 1,
        4..=29 => {
            let extra = code as u32 / 2 - 1;
            ((2 + code % 2) << extra) + 1 + b.take(extra)
        }
        _ => return None,
    })
}

pub fn gunzip(data: &[u8]) -> Option<Vec<u8>> {
    if data.get(..3)? != [0x1f, 0x8b, 8] {
        return None;
    }
    let flags = *data.get(3)?;
    let mut at = 10;
    if flags & 4 != 0 {
        at += 2 + u16::from_le_bytes(data.get(at..at + 2)?.try_into().unwrap()) as usize;
    }
    for f in [8, 16] {
        if flags & f != 0 {
            at += data.get(at..)?.iter().position(|c| *c == 0)? + 1;
        }
    }
    at += (flags & 2) as usize;
    let mut b = Bits { data, at, hold: 0, have: 0 };
    let mut out: Vec<u8> = vec![];
    loop {
        let last = b.take(1) == 1;
        let (literals, distances) = match b.take(2) {
            0 => {
                let unused = b.have % 8;
                b.take(unused);
                let (n, _) = (b.take(16), b.take(16));
                for _ in 0..n {
                    let c = b.take(8) as u8;
                    out.push(c);
                }
                if last || b.at > data.len() + 8 {
                    break;
                }
                continue;
            }
            1 => {
                let lengths: Vec<u8> = (0..288).map(|i| match i { 0..=143 => 8, 144..=255 => 9, 256..=279 => 7, _ => 8 }).collect();
                (Code::new(&lengths), Code::new(&[5; 30]))
            }
            2 => {
                let (n, d, c) = (b.take(5) + 257, b.take(5) + 1, b.take(4) + 4);
                let mut lengths = [0; 19];
                for i in [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15].into_iter().take(c) {
                    lengths[i] = b.take(3) as u8;
                }
                let code = Code::new(&lengths);
                let mut lengths: Vec<u8> = vec![];
                while lengths.len() < n + d {
                    let (value, times) = match code.next(&mut b)? {
                        16 => (*lengths.last()?, 3 + b.take(2)),
                        17 => (0, 3 + b.take(3)),
                        18 => (0, 11 + b.take(7)),
                        l => (l as u8, 1),
                    };
                    lengths.extend(std::iter::repeat_n(value, times));
                }
                (Code::new(&lengths[..n]), Code::new(&lengths[n..n + d]))
            }
            _ => return None,
        };
        loop {
            match literals.next(&mut b)? {
                c @ 0..=255 => out.push(c as u8),
                256 => break,
                c => {
                    let n = length(c, &mut b)?;
                    let d = distances.next(&mut b)?;
                    let from = out.len().checked_sub(distance(d, &mut b)?)?;
                    for i in from..from + n {
                        out.push(out[i]);
                    }
                }
            }
            if b.at > data.len() + 8 {
                return None; // truncated
            }
        }
        if last {
            break;
        }
    }
    Some(out)
}
