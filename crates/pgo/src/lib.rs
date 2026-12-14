//! CPU profiles in the format of pprof, as gc uses them for optimisation (`default.pgo`).
//! Oracle: cmd/internal/pgo/pprof.go.

mod inflate;

use dyigo_syntax::hash::HashMap;

/// Weights are samples or nanoseconds. Positions in functions are lines counted from that of the
/// function, whose names are those of gc.
#[derive(Default)]
pub struct Profile {
    /// For each place with calls: the functions called, the most frequent first.
    pub calls: HashMap<String, HashMap<i64, Vec<(String, i64)>>>,
    /// Samples in each line, with those of the functions called there.
    pub lines: HashMap<String, HashMap<i64, i64>>,
    pub total: i64,
    /// The least weight of a call that counts as hot: such calls have 99 % of all weight.
    pub hot: i64,
}

/// The fields of a message: number, and value or contents.
struct Fields<'a>(&'a [u8]);
enum Field<'a> {
    Int(u64),
    Bytes(&'a [u8]),
}
fn varint(b: &mut &[u8]) -> Option<u64> {
    let (mut v, mut shift) = (0, 0);
    loop {
        let (c, rest) = b.split_first()?;
        *b = rest;
        v |= ((c & 0x7f) as u64) << shift;
        if c & 0x80 == 0 || shift > 56 {
            return Some(v);
        }
        shift += 7;
    }
}
impl<'a> Iterator for Fields<'a> {
    type Item = (u64, Field<'a>);
    fn next(&mut self) -> Option<Self::Item> {
        let key = varint(&mut self.0)?;
        let value = match key & 7 {
            0 => Field::Int(varint(&mut self.0)?),
            2 => {
                let n = varint(&mut self.0)? as usize;
                let b = self.0.get(..n)?;
                self.0 = &self.0[n..];
                Field::Bytes(b)
            }
            t @ (1 | 5) => {
                self.0 = self.0.get(if t == 1 { 8 } else { 4 }..)?;
                Field::Int(0)
            }
            _ => return None,
        };
        Some((key >> 3, value))
    }
}
/// The numbers of a repeated field, which can be packed.
fn numbers(f: Field, out: &mut Vec<u64>) {
    match f {
        Field::Int(v) => out.push(v),
        Field::Bytes(mut b) => {
            while let Some(v) = varint(&mut b).filter(|_| true) {
                out.push(v);
            }
        }
    }
}

impl Profile {
    /// Reads profile.proto, compressed or not.
    pub fn read(data: &[u8]) -> Result<Profile, String> {
        let plain;
        let data = if data.starts_with(&[0x1f, 0x8b]) {
            plain = inflate::gunzip(data).ok_or("damaged gzip data")?;
            &plain[..]
        } else {
            data
        };
        let (mut strings, mut types, mut samples) = (vec![], vec![], vec![]);
        // Function and line of each part of a location, innermost first.
        let mut locations: HashMap<u64, Vec<(u64, i64)>> = HashMap::default();
        // Name and first line.
        let mut functions: HashMap<u64, (usize, i64)> = HashMap::default();
        for (n, f) in Fields(data) {
            match (n, f) {
                (1, Field::Bytes(b)) => {
                    let mut t = (0, 0);
                    for (n, f) in Fields(b) {
                        match (n, f) {
                            (1, Field::Int(v)) => t.0 = v as usize,
                            (2, Field::Int(v)) => t.1 = v as usize,
                            _ => {}
                        }
                    }
                    types.push(t);
                }
                (2, Field::Bytes(b)) => {
                    let (mut stack, mut values) = (vec![], vec![]);
                    for (n, f) in Fields(b) {
                        match n {
                            1 => numbers(f, &mut stack),
                            2 => numbers(f, &mut values),
                            _ => {}
                        }
                    }
                    samples.push((stack, values));
                }
                (4, Field::Bytes(b)) => {
                    let (mut id, mut lines) = (0, vec![]);
                    for (n, f) in Fields(b) {
                        match (n, f) {
                            (1, Field::Int(v)) => id = v,
                            (4, Field::Bytes(b)) => {
                                let mut l = (0, 0);
                                for (n, f) in Fields(b) {
                                    match (n, f) {
                                        (1, Field::Int(v)) => l.0 = v,
                                        (2, Field::Int(v)) => l.1 = v as i64,
                                        _ => {}
                                    }
                                }
                                lines.push(l);
                            }
                            _ => {}
                        }
                    }
                    locations.insert(id, lines);
                }
                (5, Field::Bytes(b)) => {
                    let (mut id, mut x) = (0, (0, 0));
                    for (n, f) in Fields(b) {
                        match (n, f) {
                            (1, Field::Int(v)) => id = v,
                            (2, Field::Int(v)) => x.0 = v as usize,
                            (5, Field::Int(v)) => x.1 = v as i64,
                            _ => {}
                        }
                    }
                    functions.insert(id, x);
                }
                (6, Field::Bytes(b)) => strings.push(String::from_utf8_lossy(b).into_owned()),
                _ => {}
            }
        }
        let name = |i: usize| strings.get(i).map_or("", |s| s.as_str());
        let known = |t: &(usize, usize)| [("samples", "count"), ("cpu", "nanoseconds")].contains(&(name(t.0), name(t.1)));
        let mut p = Profile::default();
        if samples.is_empty() {
            return Ok(p);
        }
        let value = types.iter().position(known).ok_or("profile does not contain a sample index with value/type \"samples/count\" or cpu/nanoseconds\"")?;
        if functions.values().all(|f| f.1 == 0) {
            return Err("profile missing Function.start_line data (Go version of profiled application too old? Go 1.20+ automatically adds this to profiles)".into());
        }
        let mut edges: HashMap<(&str, i64, &str), i64> = HashMap::default();
        for (stack, values) in &samples {
            let weight = values.get(value).copied().unwrap_or(0) as i64;
            p.total += weight;
            let frames: Vec<(&str, i64)> = stack.iter().filter_map(|l| locations.get(l)).flatten().filter_map(|(f, line)| {
                let (n, start) = functions.get(f)?;
                Some((name(*n), line - start))
            }).collect();
            // Recursion counts once.
            let mut seen = vec![];
            for (i, f) in frames.iter().enumerate() {
                if !seen.contains(&(f, None)) {
                    seen.push((f, None));
                    *p.lines.entry(f.0.into()).or_default().entry(f.1).or_default() += weight;
                }
                if i > 0 && !seen.contains(&(f, Some(frames[i - 1].0))) {
                    let callee = frames[i - 1].0;
                    seen.push((f, Some(callee)));
                    *edges.entry((f.0, f.1, callee)).or_default() += weight;
                }
            }
        }
        let mut weights: Vec<i64> = edges.values().copied().collect();
        weights.sort_by_key(|w| std::cmp::Reverse(*w));
        let sum: i64 = weights.iter().sum();
        let mut rest = sum - sum / 100;
        for w in weights {
            p.hot = w;
            rest -= w;
            if rest <= 0 {
                break;
            }
        }
        for ((caller, line, callee), w) in edges {
            p.calls.entry(caller.into()).or_default().entry(line).or_default().push((callee.into(), w));
        }
        for list in p.calls.values_mut().flat_map(|l| l.values_mut()) {
            list.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        }
        Ok(p)
    }

    /// The weight of a call of `callee` in a line of a function.
    pub fn call_weight(&self, function: &str, line: i64, callee: &str) -> i64 {
        self.called(function, line).iter().find(|c| c.0 == callee).map_or(0, |c| c.1)
    }
    /// The functions called in a line of a function, with their weights.
    pub fn called(&self, function: &str, line: i64) -> &[(String, i64)] {
        self.calls.get(function).and_then(|l| l.get(&line)).map_or(&[], |v| v)
    }
    /// The weight of the heaviest line of a function.
    pub fn weight(&self, function: &str) -> i64 {
        self.lines.get(function).and_then(|l| l.values().max().copied()).unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A message field with contents.
    fn field(n: u8, b: &[u8]) -> Vec<u8> {
        [&[n << 3 | 2, b.len() as u8][..], b].concat()
    }

    #[test]
    fn reads_calls() {
        let mut p = vec![];
        p.extend(field(1, &[8, 1, 16, 2])); // samples, count
        p.extend([field(4, &[8, 1, 34, 4, 8, 1, 16, 12]), field(4, &[8, 2, 34, 4, 8, 2, 16, 25])].concat());
        p.extend([field(5, &[8, 1, 16, 3, 40, 10]), field(5, &[8, 2, 16, 4, 40, 20])].concat());
        p.extend([field(2, &[10, 2, 1, 2, 18, 1, 7]), field(2, &[8, 2, 16, 3])].concat());
        for s in ["", "samples", "count", "f", "main"] {
            p.extend(field(6, s.as_bytes()));
        }
        let x = Profile::read(&p).unwrap();
        assert_eq!((x.total, x.hot), (10, 7));
        assert_eq!(x.called("main", 5), [("f".to_string(), 7)]);
        assert_eq!((x.lines["f"][&2], x.weight("main")), (7, 10));
    }

    #[test]
    fn decompresses() {
        // Lines like "16 gamma", with dynamic codes.
        const Z: &[u8] = &[31, 139, 8, 0, 0, 0, 0, 0, 2, 3, 93, 80, 81, 14, 66, 49, 8, 251, 127, 167, 216, 17, 182, 193, 24, 28, 103, 38, 70, 63, 124, 137, 31, 222, 63, 154, 208, 78, 227, 23, 163, 180, 208, 174, 150, 245, 120, 222, 215, 209, 202, 109, 157, 231, 58, 20, 125, 148, 203, 245, 245, 129, 13, 125, 31, 9, 136, 101, 85, 16, 76, 33, 244, 6, 2, 5, 220, 164, 51, 7, 179, 115, 2, 34, 4, 214, 177, 33, 6, 8, 34, 64, 102, 133, 11, 72, 6, 7, 65, 91, 202, 243, 209, 136, 72, 114, 131, 247, 71, 197, 195, 81, 109, 64, 211, 39, 189, 115, 52, 52, 197, 157, 158, 60, 40, 98, 60, 138, 27, 15, 186, 1, 177, 109, 202, 193, 133, 237, 230, 100, 240, 115, 225, 209, 153, 120, 6, 19, 111, 4, 148, 93, 127, 168, 212, 34, 185, 252, 109, 111, 76, 35, 76, 161, 254, 181, 152, 98, 114, 223, 224, 9, 93, 34, 255, 1, 0, 0];
        let x = inflate::gunzip(Z).unwrap();
        assert_eq!((x.len(), x.iter().fold(0u32, |h, c| h.wrapping_mul(31).wrapping_add(*c as u32))), (511, 439902264));
        assert!(inflate::gunzip(&Z[..Z.len() / 2]).is_none_or(|y| y != x));
    }
}
