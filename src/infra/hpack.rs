//! HPACK (RFC 7541), the header compression HTTP/2 uses: a small encoder for the requests this
//! crate sends and a complete decoder for whatever a server answers with.
//!
//! Hand-rolled for the reason `http.rs` is. The two directions are not alike on purpose. A
//! request is written as literals that are never indexed and never Huffman-coded: the few
//! headers a gRPC call carries are cheap to send in full, and nothing is then left in the
//! peer's table to keep in step. A response is the server's choice, so the decoder takes every
//! representation the RFC allows — the static table, the dynamic table and its size updates,
//! Huffman strings — and refuses what could make it spend memory the peer picked: the table is
//! kept within the size this side advertised and the whole header list within `MAX_HEADER_LIST`.
//!
//! A leaf: standard library and its own input.

use std::collections::VecDeque;
use std::sync::OnceLock;

/// The most a decoded header list may add up to, counting each field as its name, its value and
/// 32 octets, the way RFC 7541 counts a table entry. A server's headers are a few hundred bytes;
/// the number is an upper bound against a peer that sends a block that inflates (a Huffman string
/// can be nearly twice its size, and one index can name a large entry again and again).
pub const MAX_HEADER_LIST: usize = 64 * 1024;

/// The table size HTTP/2 starts with, until a SETTINGS frame says otherwise.
pub const DEFAULT_TABLE_SIZE: usize = 4096;

/// Why a header block cannot be taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    /// The block ends inside a representation.
    Truncated,
    /// An index of zero, or past the end of both tables.
    BadIndex,
    /// An integer that does not fit, or a Huffman string that is malformed: padding that is not
    /// the start of the EOS code, longer than seven bits, or EOS itself.
    BadEncoding,
    /// A size update larger than the size this side allowed, or one that is not at the start of
    /// the block.
    BadSizeUpdate,
    /// The list is bigger than `MAX_HEADER_LIST`.
    TooLarge,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Error::Truncated => "header block is truncated",
            Error::BadIndex => "header block names a table entry that does not exist",
            Error::BadEncoding => "header block is malformed",
            Error::BadSizeUpdate => "header block resizes the table out of turn or too far",
            Error::TooLarge => "header list is too large",
        })
    }
}

// ── encoding ─────────────────────────────────────────────────────────

fn put_integer(out: &mut Vec<u8>, prefix_bits: u8, flags: u8, mut value: usize) {
    let max = (1usize << prefix_bits) - 1;
    if value < max {
        out.push(flags | value as u8);
        return;
    }
    out.push(flags | max as u8);
    value -= max;
    while value >= 128 {
        out.push((value % 128) as u8 | 0x80);
        value /= 128;
    }
    out.push(value as u8);
}

fn put_string(out: &mut Vec<u8>, text: &str) {
    put_integer(out, 7, 0, text.len());
    out.extend_from_slice(text.as_bytes());
}

/// One header as a literal without indexing and with a new name, written out in full.
pub fn encode_literal(out: &mut Vec<u8>, name: &str, value: &str) {
    out.push(0x00);
    put_string(out, name);
    put_string(out, value);
}

// ── the tables ───────────────────────────────────────────────────────

/// RFC 7541 Appendix A, from index 1.
const STATIC_TABLE: [(&str, &str); 61] = [
    (":authority", ""),
    (":method", "GET"),
    (":method", "POST"),
    (":path", "/"),
    (":path", "/index.html"),
    (":scheme", "http"),
    (":scheme", "https"),
    (":status", "200"),
    (":status", "204"),
    (":status", "206"),
    (":status", "304"),
    (":status", "400"),
    (":status", "404"),
    (":status", "500"),
    ("accept-charset", ""),
    ("accept-encoding", "gzip, deflate"),
    ("accept-language", ""),
    ("accept-ranges", ""),
    ("accept", ""),
    ("access-control-allow-origin", ""),
    ("age", ""),
    ("allow", ""),
    ("authorization", ""),
    ("cache-control", ""),
    ("content-disposition", ""),
    ("content-encoding", ""),
    ("content-language", ""),
    ("content-length", ""),
    ("content-location", ""),
    ("content-range", ""),
    ("content-type", ""),
    ("cookie", ""),
    ("date", ""),
    ("etag", ""),
    ("expect", ""),
    ("expires", ""),
    ("from", ""),
    ("host", ""),
    ("if-match", ""),
    ("if-modified-since", ""),
    ("if-none-match", ""),
    ("if-range", ""),
    ("if-unmodified-since", ""),
    ("last-modified", ""),
    ("link", ""),
    ("location", ""),
    ("max-forwards", ""),
    ("proxy-authenticate", ""),
    ("proxy-authorization", ""),
    ("range", ""),
    ("referer", ""),
    ("refresh", ""),
    ("retry-after", ""),
    ("server", ""),
    ("set-cookie", ""),
    ("strict-transport-security", ""),
    ("transfer-encoding", ""),
    ("user-agent", ""),
    ("vary", ""),
    ("via", ""),
    ("www-authenticate", ""),
];

/// A header's name and value as the bytes the peer sent.
type Entry = (Vec<u8>, Vec<u8>);

fn entry_size(entry: &Entry) -> usize {
    entry.0.len() + entry.1.len() + 32
}

// ── Huffman ──────────────────────────────────────────────────────────

/// RFC 7541 Appendix B: the code and its length in bits for each octet, and last the EOS
/// symbol, which must never appear in a string.
const HUFFMAN: [(u32, u8); 257] = [
    (0x1ff8, 13),
    (0x7fffd8, 23),
    (0xfffffe2, 28),
    (0xfffffe3, 28),
    (0xfffffe4, 28),
    (0xfffffe5, 28),
    (0xfffffe6, 28),
    (0xfffffe7, 28),
    (0xfffffe8, 28),
    (0xffffea, 24),
    (0x3ffffffc, 30),
    (0xfffffe9, 28),
    (0xfffffea, 28),
    (0x3ffffffd, 30),
    (0xfffffeb, 28),
    (0xfffffec, 28),
    (0xfffffed, 28),
    (0xfffffee, 28),
    (0xfffffef, 28),
    (0xffffff0, 28),
    (0xffffff1, 28),
    (0xffffff2, 28),
    (0x3ffffffe, 30),
    (0xffffff3, 28),
    (0xffffff4, 28),
    (0xffffff5, 28),
    (0xffffff6, 28),
    (0xffffff7, 28),
    (0xffffff8, 28),
    (0xffffff9, 28),
    (0xffffffa, 28),
    (0xffffffb, 28),
    (0x14, 6),
    (0x3f8, 10),
    (0x3f9, 10),
    (0xffa, 12),
    (0x1ff9, 13),
    (0x15, 6),
    (0xf8, 8),
    (0x7fa, 11),
    (0x3fa, 10),
    (0x3fb, 10),
    (0xf9, 8),
    (0x7fb, 11),
    (0xfa, 8),
    (0x16, 6),
    (0x17, 6),
    (0x18, 6),
    (0x0, 5),
    (0x1, 5),
    (0x2, 5),
    (0x19, 6),
    (0x1a, 6),
    (0x1b, 6),
    (0x1c, 6),
    (0x1d, 6),
    (0x1e, 6),
    (0x1f, 6),
    (0x5c, 7),
    (0xfb, 8),
    (0x7ffc, 15),
    (0x20, 6),
    (0xffb, 12),
    (0x3fc, 10),
    (0x1ffa, 13),
    (0x21, 6),
    (0x5d, 7),
    (0x5e, 7),
    (0x5f, 7),
    (0x60, 7),
    (0x61, 7),
    (0x62, 7),
    (0x63, 7),
    (0x64, 7),
    (0x65, 7),
    (0x66, 7),
    (0x67, 7),
    (0x68, 7),
    (0x69, 7),
    (0x6a, 7),
    (0x6b, 7),
    (0x6c, 7),
    (0x6d, 7),
    (0x6e, 7),
    (0x6f, 7),
    (0x70, 7),
    (0x71, 7),
    (0x72, 7),
    (0xfc, 8),
    (0x73, 7),
    (0xfd, 8),
    (0x1ffb, 13),
    (0x7fff0, 19),
    (0x1ffc, 13),
    (0x3ffc, 14),
    (0x22, 6),
    (0x7ffd, 15),
    (0x3, 5),
    (0x23, 6),
    (0x4, 5),
    (0x24, 6),
    (0x5, 5),
    (0x25, 6),
    (0x26, 6),
    (0x27, 6),
    (0x6, 5),
    (0x74, 7),
    (0x75, 7),
    (0x28, 6),
    (0x29, 6),
    (0x2a, 6),
    (0x7, 5),
    (0x2b, 6),
    (0x76, 7),
    (0x2c, 6),
    (0x8, 5),
    (0x9, 5),
    (0x2d, 6),
    (0x77, 7),
    (0x78, 7),
    (0x79, 7),
    (0x7a, 7),
    (0x7b, 7),
    (0x7ffe, 15),
    (0x7fc, 11),
    (0x3ffd, 14),
    (0x1ffd, 13),
    (0xffffffc, 28),
    (0xfffe6, 20),
    (0x3fffd2, 22),
    (0xfffe7, 20),
    (0xfffe8, 20),
    (0x3fffd3, 22),
    (0x3fffd4, 22),
    (0x3fffd5, 22),
    (0x7fffd9, 23),
    (0x3fffd6, 22),
    (0x7fffda, 23),
    (0x7fffdb, 23),
    (0x7fffdc, 23),
    (0x7fffdd, 23),
    (0x7fffde, 23),
    (0xffffeb, 24),
    (0x7fffdf, 23),
    (0xffffec, 24),
    (0xffffed, 24),
    (0x3fffd7, 22),
    (0x7fffe0, 23),
    (0xffffee, 24),
    (0x7fffe1, 23),
    (0x7fffe2, 23),
    (0x7fffe3, 23),
    (0x7fffe4, 23),
    (0x1fffdc, 21),
    (0x3fffd8, 22),
    (0x7fffe5, 23),
    (0x3fffd9, 22),
    (0x7fffe6, 23),
    (0x7fffe7, 23),
    (0xffffef, 24),
    (0x3fffda, 22),
    (0x1fffdd, 21),
    (0xfffe9, 20),
    (0x3fffdb, 22),
    (0x3fffdc, 22),
    (0x7fffe8, 23),
    (0x7fffe9, 23),
    (0x1fffde, 21),
    (0x7fffea, 23),
    (0x3fffdd, 22),
    (0x3fffde, 22),
    (0xfffff0, 24),
    (0x1fffdf, 21),
    (0x3fffdf, 22),
    (0x7fffeb, 23),
    (0x7fffec, 23),
    (0x1fffe0, 21),
    (0x1fffe1, 21),
    (0x3fffe0, 22),
    (0x1fffe2, 21),
    (0x7fffed, 23),
    (0x3fffe1, 22),
    (0x7fffee, 23),
    (0x7fffef, 23),
    (0xfffea, 20),
    (0x3fffe2, 22),
    (0x3fffe3, 22),
    (0x3fffe4, 22),
    (0x7ffff0, 23),
    (0x3fffe5, 22),
    (0x3fffe6, 22),
    (0x7ffff1, 23),
    (0x3ffffe0, 26),
    (0x3ffffe1, 26),
    (0xfffeb, 20),
    (0x7fff1, 19),
    (0x3fffe7, 22),
    (0x7ffff2, 23),
    (0x3fffe8, 22),
    (0x1ffffec, 25),
    (0x3ffffe2, 26),
    (0x3ffffe3, 26),
    (0x3ffffe4, 26),
    (0x7ffffde, 27),
    (0x7ffffdf, 27),
    (0x3ffffe5, 26),
    (0xfffff1, 24),
    (0x1ffffed, 25),
    (0x7fff2, 19),
    (0x1fffe3, 21),
    (0x3ffffe6, 26),
    (0x7ffffe0, 27),
    (0x7ffffe1, 27),
    (0x3ffffe7, 26),
    (0x7ffffe2, 27),
    (0xfffff2, 24),
    (0x1fffe4, 21),
    (0x1fffe5, 21),
    (0x3ffffe8, 26),
    (0x3ffffe9, 26),
    (0xffffffd, 28),
    (0x7ffffe3, 27),
    (0x7ffffe4, 27),
    (0x7ffffe5, 27),
    (0xfffec, 20),
    (0xfffff3, 24),
    (0xfffed, 20),
    (0x1fffe6, 21),
    (0x3fffe9, 22),
    (0x1fffe7, 21),
    (0x1fffe8, 21),
    (0x7ffff3, 23),
    (0x3fffea, 22),
    (0x3fffeb, 22),
    (0x1ffffee, 25),
    (0x1ffffef, 25),
    (0xfffff4, 24),
    (0xfffff5, 24),
    (0x3ffffea, 26),
    (0x7ffff4, 23),
    (0x3ffffeb, 26),
    (0x7ffffe6, 27),
    (0x3ffffec, 26),
    (0x3ffffed, 26),
    (0x7ffffe7, 27),
    (0x7ffffe8, 27),
    (0x7ffffe9, 27),
    (0x7ffffea, 27),
    (0x7ffffeb, 27),
    (0xffffffe, 28),
    (0x7ffffec, 27),
    (0x7ffffed, 27),
    (0x7ffffee, 27),
    (0x7ffffef, 27),
    (0x7fffff0, 27),
    (0x3ffffee, 26),
    (0x3fffffff, 30),
];

const EOS: u16 = 256;

/// The code as a binary tree: a node's two children, each a node's index (`>= 0x8000` marks a
/// leaf holding the symbol in its low bits). Built once, from the table above.
fn huffman_tree() -> &'static [[u16; 2]] {
    static TREE: OnceLock<Vec<[u16; 2]>> = OnceLock::new();
    TREE.get_or_init(|| {
        const NONE: u16 = 0;
        let mut nodes: Vec<[u16; 2]> = vec![[NONE; 2]];
        for (symbol, &(code, bits)) in HUFFMAN.iter().enumerate() {
            let mut at = 0usize;
            for i in (0..bits).rev() {
                let bit = ((code >> i) & 1) as usize;
                if i == 0 {
                    nodes[at][bit] = 0x8000 | symbol as u16;
                } else {
                    if nodes[at][bit] == NONE {
                        nodes.push([NONE; 2]);
                        nodes[at][bit] = (nodes.len() - 1) as u16;
                    }
                    at = nodes[at][bit] as usize;
                }
            }
        }
        nodes
    })
}

fn huffman_decode(input: &[u8], budget: usize) -> Result<Vec<u8>, Error> {
    let tree = huffman_tree();
    let mut out = Vec::with_capacity(input.len() * 8 / 5);
    let (mut at, mut pending_bits, mut pending_ones) = (0usize, 0u32, true);
    for &byte in input {
        for i in (0..8).rev() {
            let bit = ((byte >> i) & 1) as usize;
            pending_bits += 1;
            pending_ones &= bit == 1;
            let next = tree[at][bit];
            if next & 0x8000 != 0 {
                let symbol = next & 0x7fff;
                if symbol == EOS {
                    return Err(Error::BadEncoding);
                }
                if out.len() >= budget {
                    return Err(Error::TooLarge);
                }
                out.push(symbol as u8);
                (at, pending_bits, pending_ones) = (0, 0, true);
            } else if next == 0 {
                return Err(Error::BadEncoding);
            } else {
                at = next as usize;
            }
        }
    }
    // What is left over is padding: the most significant bits of EOS, which are all ones, and
    // fewer than a byte of them.
    if pending_bits > 7 || !pending_ones {
        return Err(Error::BadEncoding);
    }
    Ok(out)
}

// ── decoding ─────────────────────────────────────────────────────────

/// A connection's decoder. Its dynamic table lives as long as the connection does, and every
/// header block of the connection has to go through it in order, even one whose headers nobody
/// wants, or the table falls out of step with the peer's.
#[derive(Debug)]
pub struct Decoder {
    table: VecDeque<Entry>,
    size: usize,
    /// What the table may hold now: the peer may lower it from the limit with a size update.
    max_size: usize,
    /// The limit this side advertised (`SETTINGS_HEADER_TABLE_SIZE`): no update may exceed it.
    limit: usize,
}

impl Default for Decoder {
    fn default() -> Self {
        Decoder::new(DEFAULT_TABLE_SIZE)
    }
}

/// An integer with an `n`-bit prefix, and the rest of the input. The value is capped well
/// within `usize` on any platform, since a peer picks the continuation bytes.
fn read_integer(input: &[u8], prefix_bits: u8) -> Result<(usize, &[u8]), Error> {
    let (&first, mut rest) = input.split_first().ok_or(Error::Truncated)?;
    let max = (1usize << prefix_bits) - 1;
    let mut value = usize::from(first) & max;
    if value < max {
        return Ok((value, rest));
    }
    let mut shift = 0u32;
    loop {
        let (&byte, tail) = rest.split_first().ok_or(Error::Truncated)?;
        rest = tail;
        if shift > 28 {
            return Err(Error::BadEncoding);
        }
        value += usize::from(byte & 0x7f) << shift;
        shift += 7;
        if byte & 0x80 == 0 {
            // Nothing legitimate is anywhere near this: it is only a bound on what is added up.
            return if value > (1 << 30) {
                Err(Error::BadEncoding)
            } else {
                Ok((value, rest))
            };
        }
    }
}

impl Decoder {
    /// A decoder whose table may hold at most `limit` octets, the `SETTINGS_HEADER_TABLE_SIZE`
    /// this side told the peer.
    pub fn new(limit: usize) -> Decoder {
        Decoder {
            table: VecDeque::new(),
            size: 0,
            max_size: limit,
            limit,
        }
    }

    fn evict_to(&mut self, room: usize) {
        while self.size > room {
            match self.table.pop_back() {
                Some(entry) => self.size -= entry_size(&entry),
                None => {
                    self.size = 0;
                    break;
                }
            }
        }
    }

    fn insert(&mut self, entry: Entry) {
        let size = entry_size(&entry);
        // An entry larger than the whole table empties it and is not added (RFC 7541, 4.4).
        self.evict_to(self.max_size.saturating_sub(size));
        if size > self.max_size {
            self.table.clear();
            self.size = 0;
            return;
        }
        self.size += size;
        self.table.push_front(entry);
    }

    fn lookup(&self, index: usize) -> Result<Entry, Error> {
        if index == 0 {
            return Err(Error::BadIndex);
        }
        if let Some((name, value)) = STATIC_TABLE.get(index - 1) {
            return Ok((name.as_bytes().to_vec(), value.as_bytes().to_vec()));
        }
        self.table
            .get(index - 1 - STATIC_TABLE.len())
            .cloned()
            .ok_or(Error::BadIndex)
    }

    /// The name at `index` alone, so that a large value is not copied for nothing.
    fn name_at(&self, index: usize) -> Result<Vec<u8>, Error> {
        if index == 0 {
            return Err(Error::BadIndex);
        }
        if let Some((name, _)) = STATIC_TABLE.get(index - 1) {
            return Ok(name.as_bytes().to_vec());
        }
        self.table
            .get(index - 1 - STATIC_TABLE.len())
            .map(|(name, _)| name.clone())
            .ok_or(Error::BadIndex)
    }

    fn read_string<'a>(
        &self,
        input: &'a [u8],
        budget: usize,
    ) -> Result<(Vec<u8>, &'a [u8]), Error> {
        let huffman = input.first().ok_or(Error::Truncated)? & 0x80 != 0;
        let (len, rest) = read_integer(input, 7)?;
        if len > rest.len() {
            return Err(Error::Truncated);
        }
        let (raw, rest) = rest.split_at(len);
        if huffman {
            Ok((huffman_decode(raw, budget)?, rest))
        } else if len > budget {
            Err(Error::TooLarge)
        } else {
            Ok((raw.to_vec(), rest))
        }
    }

    /// The header fields of one complete header block (a HEADERS frame with its CONTINUATIONs
    /// joined). On an error the connection is not usable any more: the table may be half
    /// updated, and HTTP/2 says to end the connection.
    pub fn decode(&mut self, mut block: &[u8]) -> Result<Vec<(String, String)>, Error> {
        let mut headers = Vec::new();
        let mut total = 0usize;
        let mut seen_field = false;
        while let Some(&first) = block.first() {
            let (name, value) = if first & 0x80 != 0 {
                // Indexed.
                let (index, rest) = read_integer(block, 7)?;
                block = rest;
                self.lookup(index)?
            } else if first & 0xe0 == 0x20 {
                // A table size update: only ahead of the first field.
                let (size, rest) = read_integer(block, 5)?;
                block = rest;
                if seen_field || size > self.limit {
                    return Err(Error::BadSizeUpdate);
                }
                self.max_size = size;
                self.evict_to(size);
                continue;
            } else {
                // A literal: with indexing (6-bit prefix) or without or never (4-bit).
                let (indexed, prefix) = if first & 0x40 != 0 {
                    (true, 6)
                } else {
                    (false, 4)
                };
                let (index, rest) = read_integer(block, prefix)?;
                block = rest;
                let budget = MAX_HEADER_LIST.saturating_sub(total);
                let name = if index == 0 {
                    let (name, rest) = self.read_string(block, budget)?;
                    block = rest;
                    name
                } else {
                    self.name_at(index)?
                };
                let budget = MAX_HEADER_LIST.saturating_sub(total + name.len());
                let (value, rest) = self.read_string(block, budget)?;
                block = rest;
                let entry = (name, value);
                if indexed {
                    self.insert(entry.clone());
                }
                entry
            };
            seen_field = true;
            total += entry_size(&(name.clone(), value.clone()));
            if total > MAX_HEADER_LIST {
                return Err(Error::TooLarge);
            }
            headers.push((
                String::from_utf8_lossy(&name).into_owned(),
                String::from_utf8_lossy(&value).into_owned(),
            ));
        }
        Ok(headers)
    }

    /// The dynamic table's size in octets, as RFC 7541 counts it.
    #[cfg(test)]
    fn table_size(&self) -> usize {
        self.size
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(text: &str) -> Vec<u8> {
        let digits: Vec<u8> = text.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
        digits
            .chunks(2)
            .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
            .collect()
    }

    fn pairs(list: &[(&str, &str)]) -> Vec<(String, String)> {
        list.iter()
            .map(|(n, v)| (n.to_string(), v.to_string()))
            .collect()
    }

    /// Decode each block in turn on one decoder (a connection's), checking the headers and the
    /// table size after each.
    /// A header block in hex, the headers it decodes to, and the table size after it.
    type Step<'a> = (&'a str, &'a [(&'a str, &'a str)], usize);

    fn run(limit: usize, steps: &[Step<'_>]) {
        let mut decoder = Decoder::new(limit);
        for (i, (block, expected, size)) in steps.iter().enumerate() {
            let got = decoder.decode(&hex(block)).unwrap();
            assert_eq!(got, pairs(expected), "block {i}");
            assert_eq!(decoder.table_size(), *size, "table size after block {i}");
        }
    }

    #[test]
    fn rfc7541_c2_single_representations() {
        // C.2.1 literal with indexing, C.2.2 without, C.2.3 never indexed, C.2.4 indexed.
        run(
            4096,
            &[(
                "400a637573746f6d2d6b65790d637573746f6d2d686561646572",
                &[("custom-key", "custom-header")],
                55,
            )],
        );
        run(
            4096,
            &[(
                "040c2f73616d706c652f70617468",
                &[(":path", "/sample/path")],
                0,
            )],
        );
        run(
            4096,
            &[(
                "100870617373776f726406736563726574",
                &[("password", "secret")],
                0,
            )],
        );
        run(4096, &[("82", &[(":method", "GET")], 0)]);
    }

    #[test]
    fn rfc7541_c3_requests_without_huffman() {
        run(
            4096,
            &[
                (
                    "828684410f7777772e6578616d706c652e636f6d",
                    &[
                        (":method", "GET"),
                        (":scheme", "http"),
                        (":path", "/"),
                        (":authority", "www.example.com"),
                    ],
                    57,
                ),
                (
                    "828684be58086e6f2d6361636865",
                    &[
                        (":method", "GET"),
                        (":scheme", "http"),
                        (":path", "/"),
                        (":authority", "www.example.com"),
                        ("cache-control", "no-cache"),
                    ],
                    110,
                ),
                (
                    "828785bf400a637573746f6d2d6b65790c637573746f6d2d76616c7565",
                    &[
                        (":method", "GET"),
                        (":scheme", "https"),
                        (":path", "/index.html"),
                        (":authority", "www.example.com"),
                        ("custom-key", "custom-value"),
                    ],
                    164,
                ),
            ],
        );
    }

    #[test]
    fn rfc7541_c4_requests_with_huffman() {
        run(
            4096,
            &[
                (
                    "828684418cf1e3c2e5f23a6ba0ab90f4ff",
                    &[
                        (":method", "GET"),
                        (":scheme", "http"),
                        (":path", "/"),
                        (":authority", "www.example.com"),
                    ],
                    57,
                ),
                (
                    "828684be5886a8eb10649cbf",
                    &[
                        (":method", "GET"),
                        (":scheme", "http"),
                        (":path", "/"),
                        (":authority", "www.example.com"),
                        ("cache-control", "no-cache"),
                    ],
                    110,
                ),
                (
                    "828785bf408825a849e95ba97d7f8925a849e95bb8e8b4bf",
                    &[
                        (":method", "GET"),
                        (":scheme", "https"),
                        (":path", "/index.html"),
                        (":authority", "www.example.com"),
                        ("custom-key", "custom-value"),
                    ],
                    164,
                ),
            ],
        );
    }

    const C5_1: &[(&str, &str)] = &[
        (":status", "302"),
        ("cache-control", "private"),
        ("date", "Mon, 21 Oct 2013 20:13:21 GMT"),
        ("location", "https://www.example.com"),
    ];
    const C5_2: &[(&str, &str)] = &[
        (":status", "307"),
        ("cache-control", "private"),
        ("date", "Mon, 21 Oct 2013 20:13:21 GMT"),
        ("location", "https://www.example.com"),
    ];
    const C5_3: &[(&str, &str)] = &[
        (":status", "200"),
        ("cache-control", "private"),
        ("date", "Mon, 21 Oct 2013 20:13:22 GMT"),
        ("location", "https://www.example.com"),
        ("content-encoding", "gzip"),
        (
            "set-cookie",
            "foo=ASDJKHQKBZXOQWEOPIUAXQWEOIU; max-age=3600; version=1",
        ),
    ];

    #[test]
    fn rfc7541_c5_responses_without_huffman_evict_from_a_256_octet_table() {
        run(
            256,
            &[
                (
                    "4803333032580770726976617465611d4d6f6e2c203231204f637420323031332032303a31333a323120474d546e1768747470733a2f2f7777772e6578616d706c652e636f6d",
                    C5_1,
                    222,
                ),
                ("4803333037c1c0bf", C5_2, 222),
                (
                    "88c1611d4d6f6e2c203231204f637420323031332032303a31333a323220474d54c05a04677a69707738666f6f3d4153444a4b48514b425a584f5157454f50495541585157454f49553b206d61782d6167653d333630303b2076657273696f6e3d31",
                    C5_3,
                    215,
                ),
            ],
        );
    }

    #[test]
    fn rfc7541_c6_responses_with_huffman_evict_from_a_256_octet_table() {
        run(
            256,
            &[
                (
                    "488264025885aec3771a4b6196d07abe941054d444a8200595040b8166e082a62d1bff6e919d29ad171863c78f0b97c8e9ae82ae43d3",
                    C5_1,
                    222,
                ),
                ("4883640effc1c0bf", C5_2, 222),
                (
                    "88c16196d07abe941054d444a8200595040b8166e084a62d1bffc05a839bd9ab77ad94e7821dd7f2e6c7b335dfdfcd5b3960d5af27087f3672c1ab270fb5291f9587316065c003ed4ee5b1063d5007",
                    C5_3,
                    215,
                ),
            ],
        );
    }

    #[test]
    fn what_the_encoder_writes_the_decoder_reads_and_keeps_no_state() {
        let mut block = Vec::new();
        encode_literal(&mut block, ":method", "POST");
        encode_literal(&mut block, "te", "trailers");
        encode_literal(&mut block, "x-long", &"v".repeat(300));
        let mut decoder = Decoder::default();
        let got = decoder.decode(&block).unwrap();
        assert_eq!(
            got,
            pairs(&[
                (":method", "POST"),
                ("te", "trailers"),
                ("x-long", &"v".repeat(300))
            ])
        );
        assert_eq!(decoder.table_size(), 0);
        // RFC 7541 C.1: 1337 with a 5-bit prefix is 1f 9a 0a.
        let mut out = Vec::new();
        put_integer(&mut out, 5, 0, 1337);
        assert_eq!(out, [0x1f, 0x9a, 0x0a]);
        assert_eq!(read_integer(&out, 5).unwrap().0, 1337);
    }

    #[test]
    fn every_octet_round_trips_through_the_huffman_table() {
        // A test-only encoder: it proves that the table is prefix-free, complete, and agrees
        // with the tree the decoder walks.
        let all: Vec<u8> = (0..=255u8).collect();
        let (mut acc, mut bits) = (0u64, 0u32);
        let mut encoded = Vec::new();
        for &b in &all {
            let (code, len) = HUFFMAN[b as usize];
            acc = (acc << len) | u64::from(code);
            bits += u32::from(len);
            while bits >= 8 {
                encoded.push((acc >> (bits - 8)) as u8);
                bits -= 8;
            }
            acc &= (1 << bits) - 1;
        }
        if bits > 0 {
            let pad = 8 - bits;
            encoded.push(((acc << pad) as u8) | ((1u8 << pad) - 1));
        }
        assert_eq!(huffman_decode(&encoded, 1 << 20).unwrap(), all);
    }

    #[test]
    fn bad_huffman_padding_and_eos_are_refused() {
        // "0" is 00000; padded with zeros instead of ones.
        assert_eq!(huffman_decode(&[0x00], 100), Err(Error::BadEncoding));
        // A whole byte of padding: '0' (00000) then 3 ones is fine, but eight ones more is not.
        assert_eq!(huffman_decode(&[0x07, 0xff], 100), Err(Error::BadEncoding));
        // EOS (30 ones).
        assert_eq!(
            huffman_decode(&[0xff, 0xff, 0xff, 0xfc], 100),
            Err(Error::BadEncoding)
        );
        assert_eq!(huffman_decode(&[0x07], 100).unwrap(), b"0");
    }

    #[test]
    fn a_dynamic_table_is_capped_by_what_was_advertised() {
        // A size update above the advertised limit.
        let mut decoder = Decoder::new(100);
        let mut block = Vec::new();
        put_integer(&mut block, 5, 0x20, 101);
        assert_eq!(decoder.decode(&block), Err(Error::BadSizeUpdate));
        // Within it, and to zero, which empties the table.
        let mut decoder = Decoder::new(4096);
        decoder
            .decode(&hex("400a637573746f6d2d6b65790d637573746f6d2d686561646572"))
            .unwrap();
        assert_eq!(decoder.table_size(), 55);
        assert_eq!(decoder.decode(&hex("20")).unwrap(), vec![]);
        assert_eq!(decoder.table_size(), 0);
        // An update after a field is out of turn.
        assert_eq!(decoder.decode(&hex("8220")), Err(Error::BadSizeUpdate));
    }

    #[test]
    fn an_entry_bigger_than_the_table_empties_it_and_is_not_kept() {
        let mut decoder = Decoder::new(64);
        let mut block = vec![0x40];
        put_string(&mut block, "a-name");
        put_string(&mut block, &"v".repeat(100));
        let got = decoder.decode(&block).unwrap();
        assert_eq!(got.len(), 1);
        assert_eq!(decoder.table_size(), 0);
    }

    #[test]
    fn indexes_out_of_range_and_cut_blocks_are_errors() {
        let mut decoder = Decoder::default();
        assert_eq!(decoder.decode(&[0x80]), Err(Error::BadIndex));
        assert_eq!(
            decoder.decode(&hex("ff00")),
            Err(Error::BadIndex),
            "no dynamic entry yet"
        );
        assert_eq!(decoder.decode(&hex("400a6375")), Err(Error::Truncated));
        assert_eq!(decoder.decode(&hex("ff")), Err(Error::Truncated));
        // An integer whose continuation never stops growing.
        let mut long = vec![0x7f];
        long.extend_from_slice(&[0xff; 8]);
        assert_eq!(decoder.decode(&long), Err(Error::BadEncoding));
    }

    #[test]
    fn a_header_list_that_adds_up_too_large_is_refused() {
        let mut decoder = Decoder::new(0);
        let mut block = Vec::new();
        // Each field is about 4 KiB, so sixteen of them pass 64 KiB.
        for _ in 0..17 {
            encode_literal(&mut block, "x", &"v".repeat(4000));
        }
        assert_eq!(decoder.decode(&block), Err(Error::TooLarge));
        // One value larger than all of it is refused before it is copied.
        let mut block = Vec::new();
        encode_literal(&mut block, "x", &"v".repeat(MAX_HEADER_LIST + 1));
        assert_eq!(decoder.decode(&block), Err(Error::TooLarge));
        // And so is one that reuses a big table entry again and again.
        let mut decoder = Decoder::new(8192);
        let mut block = vec![0x40];
        put_string(&mut block, "big");
        put_string(&mut block, &"v".repeat(4000));
        decoder.decode(&block).unwrap();
        let reuse = vec![0xbe; 100];
        assert_eq!(decoder.decode(&reuse), Err(Error::TooLarge));
    }
}
