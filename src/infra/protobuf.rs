//! Just enough Protocol Buffers wire format for a handful of small messages: writing fields
//! and reading them back by number.
//!
//! Hand-rolled for the reason `http.rs` is: a protobuf crate (and the code generator that
//! usually comes with it) is a lot of machinery for the few messages `grpc.rs` carries for the
//! emulator, and the format itself is small. There is no schema here — a caller knows the field
//! numbers it wants, writes them with `put_*` and picks them out of `Fields`. A field it does
//! not know is skipped, which is how a newer peer's extra fields stay harmless.
//!
//! The reader never trusts a length: it is checked against the bytes that are there before
//! anything is sliced, and a varint is at most ten bytes.
//!
//! A leaf: standard library and its own input.

/// Why a message cannot be read any further.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    /// The bytes end inside a field.
    Truncated,
    /// A varint longer than ten bytes, or one that does not fit 64 bits.
    BadVarint,
    /// A wire type this reader does not handle (groups are long deprecated), or a field number
    /// that is zero or out of range.
    BadField,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Error::Truncated => "protobuf message is truncated",
            Error::BadVarint => "protobuf varint is malformed",
            Error::BadField => "protobuf field is malformed",
        })
    }
}

const WIRE_VARINT: u8 = 0;
const WIRE_FIXED64: u8 = 1;
const WIRE_LEN: u8 = 2;
const WIRE_FIXED32: u8 = 5;

/// The largest field number the format allows (29 bits).
const MAX_FIELD: u64 = (1 << 29) - 1;

// ── writing ──────────────────────────────────────────────────────────

pub fn put_varint(out: &mut Vec<u8>, mut value: u64) {
    while value >= 0x80 {
        out.push((value as u8 & 0x7f) | 0x80);
        value >>= 7;
    }
    out.push(value as u8);
}

fn put_key(out: &mut Vec<u8>, field: u32, wire: u8) {
    put_varint(out, (u64::from(field) << 3) | u64::from(wire));
}

/// An unsigned integer, a bool or an enum.
pub fn put_uint(out: &mut Vec<u8>, field: u32, value: u64) {
    put_key(out, field, WIRE_VARINT);
    put_varint(out, value);
}

/// A signed 32-bit integer. A negative one is sign-extended to ten bytes, as the format says,
/// so that a reader of `int32` and of `int64` agree on it.
pub fn put_int32(out: &mut Vec<u8>, field: u32, value: i32) {
    put_uint(out, field, i64::from(value) as u64);
}

pub fn put_bytes(out: &mut Vec<u8>, field: u32, value: &[u8]) {
    put_key(out, field, WIRE_LEN);
    put_varint(out, value.len() as u64);
    out.extend_from_slice(value);
}

pub fn put_string(out: &mut Vec<u8>, field: u32, value: &str) {
    put_bytes(out, field, value.as_bytes());
}

/// A nested message: `fill` writes its fields into a fresh buffer, and what it wrote is
/// length-prefixed into `out`.
pub fn put_message(out: &mut Vec<u8>, field: u32, fill: impl FnOnce(&mut Vec<u8>)) {
    let mut inner = Vec::new();
    fill(&mut inner);
    put_bytes(out, field, &inner);
}

// ── reading ──────────────────────────────────────────────────────────

/// One field's value, by the wire type it came with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Value<'a> {
    Varint(u64),
    Fixed64(u64),
    Fixed32(u32),
    /// A string, bytes or a nested message: the caller knows which.
    Bytes(&'a [u8]),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Field<'a> {
    pub number: u32,
    pub value: Value<'a>,
}

impl<'a> Field<'a> {
    pub fn as_uint(&self) -> Option<u64> {
        match self.value {
            Value::Varint(v) => Some(v),
            _ => None,
        }
    }

    /// An `int32` (or enum): the low 32 bits, read as signed.
    #[cfg(test)]
    pub fn as_int32(&self) -> Option<i32> {
        self.as_uint().map(|v| v as u32 as i32)
    }

    pub fn as_bytes(&self) -> Option<&'a [u8]> {
        match self.value {
            Value::Bytes(b) => Some(b),
            _ => None,
        }
    }

    /// UTF-8 text, or `None` for another wire type or bytes that are not text.
    pub fn as_str(&self) -> Option<&'a str> {
        self.as_bytes().and_then(|b| std::str::from_utf8(b).ok())
    }
}

/// The fields of a message in the order they were written. Ends at the first error, which is
/// yielded once.
pub struct Fields<'a> {
    rest: &'a [u8],
}

pub fn fields(message: &[u8]) -> Fields<'_> {
    Fields { rest: message }
}

fn read_varint(buf: &mut &[u8]) -> Result<u64, Error> {
    let mut value = 0u64;
    for (i, &byte) in buf.iter().enumerate().take(10) {
        let bits = u64::from(byte & 0x7f);
        // The tenth byte holds the last bit of a 64-bit value and nothing else.
        if i == 9 && bits > 1 {
            return Err(Error::BadVarint);
        }
        value |= bits << (7 * i);
        if byte & 0x80 == 0 {
            *buf = &buf[i + 1..];
            return Ok(value);
        }
    }
    Err(if buf.len() >= 10 {
        Error::BadVarint
    } else {
        Error::Truncated
    })
}

fn take<'a>(buf: &mut &'a [u8], n: usize) -> Result<&'a [u8], Error> {
    if buf.len() < n {
        return Err(Error::Truncated);
    }
    let (head, tail) = buf.split_at(n);
    *buf = tail;
    Ok(head)
}

impl<'a> Iterator for Fields<'a> {
    type Item = Result<Field<'a>, Error>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.rest.is_empty() {
            return None;
        }
        let item = self.read();
        if item.is_err() {
            self.rest = &[];
        }
        Some(item)
    }
}

impl<'a> Fields<'a> {
    fn read(&mut self) -> Result<Field<'a>, Error> {
        let key = read_varint(&mut self.rest)?;
        let number = key >> 3;
        if number == 0 || number > MAX_FIELD {
            return Err(Error::BadField);
        }
        let value = match (key & 7) as u8 {
            WIRE_VARINT => Value::Varint(read_varint(&mut self.rest)?),
            WIRE_FIXED64 => {
                let b = take(&mut self.rest, 8)?;
                Value::Fixed64(u64::from_le_bytes(
                    b.try_into().map_err(|_| Error::Truncated)?,
                ))
            }
            WIRE_FIXED32 => {
                let b = take(&mut self.rest, 4)?;
                Value::Fixed32(u32::from_le_bytes(
                    b.try_into().map_err(|_| Error::Truncated)?,
                ))
            }
            WIRE_LEN => {
                let len = read_varint(&mut self.rest)?;
                // A length is the peer's number: compared as it is, never narrowed first.
                if len > self.rest.len() as u64 {
                    return Err(Error::Truncated);
                }
                Value::Bytes(take(&mut self.rest, len as usize)?)
            }
            _ => return Err(Error::BadField),
        };
        Ok(Field {
            number: number as u32,
            value,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(message: &[u8]) -> Result<Vec<Field<'_>>, Error> {
        fields(message).collect()
    }

    #[test]
    fn varints_round_trip_at_their_edges() {
        for v in [
            0u64,
            1,
            127,
            128,
            300,
            16383,
            16384,
            u32::MAX as u64,
            u64::MAX,
        ] {
            let mut out = Vec::new();
            put_uint(&mut out, 1, v);
            let got = all(&out).unwrap();
            assert_eq!(got.len(), 1);
            assert_eq!(got[0].as_uint(), Some(v), "{v}");
        }
        let mut out = Vec::new();
        put_varint(&mut out, 300);
        assert_eq!(out, [0xac, 0x02]);
    }

    #[test]
    fn a_negative_int32_is_ten_bytes_and_reads_back() {
        let mut out = Vec::new();
        put_int32(&mut out, 1, -2);
        assert_eq!(out.len(), 1 + 10);
        assert_eq!(all(&out).unwrap()[0].as_int32(), Some(-2));
    }

    #[test]
    fn the_documented_example_encodes_as_published() {
        // https://protobuf.dev/programming-guides/encoding/: field 1 = 150 is 08 96 01.
        let mut out = Vec::new();
        put_uint(&mut out, 1, 150);
        assert_eq!(out, [0x08, 0x96, 0x01]);
        // field 2 = "testing" is 12 07 74 65 73 74 69 6e 67.
        let mut out = Vec::new();
        put_string(&mut out, 2, "testing");
        assert_eq!(out, [0x12, 0x07, b't', b'e', b's', b't', b'i', b'n', b'g']);
    }

    #[test]
    fn nested_messages_and_strings_read_back_by_number() {
        let mut out = Vec::new();
        put_uint(&mut out, 1, 7);
        put_message(&mut out, 3, |m| {
            put_string(m, 1, "hi");
            put_uint(m, 2, 9);
        });
        put_bytes(&mut out, 4, &[1, 2, 3]);
        let got = all(&out).unwrap();
        assert_eq!(got.len(), 3);
        assert_eq!((got[0].number, got[0].as_uint()), (1, Some(7)));
        let inner = all(got[1].as_bytes().unwrap()).unwrap();
        assert_eq!(inner[0].as_str(), Some("hi"));
        assert_eq!(inner[1].as_uint(), Some(9));
        assert_eq!(got[2].as_bytes(), Some(&[1u8, 2, 3][..]));
        // The wrong accessor for the wire type says no rather than guess.
        assert_eq!(got[0].as_bytes(), None);
        assert_eq!(got[2].as_uint(), None);
    }

    #[test]
    fn fixed_width_fields_are_read_and_unknown_ones_can_be_skipped() {
        let mut out = vec![
            (5 << 3) | 5,
            1,
            0,
            0,
            0,
            (6 << 3) | 1,
            2,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
        ];
        put_uint(&mut out, 7, 1);
        let got = all(&out).unwrap();
        assert_eq!(got[0].value, Value::Fixed32(1));
        assert_eq!(got[1].value, Value::Fixed64(2));
        assert_eq!(
            got.iter().find(|f| f.number == 7).unwrap().as_uint(),
            Some(1)
        );
    }

    #[test]
    fn a_message_cut_short_is_an_error_not_a_short_field() {
        let mut out = Vec::new();
        put_string(&mut out, 1, "hello");
        for cut in 1..out.len() {
            assert_eq!(all(&out[..cut]), Err(Error::Truncated), "cut at {cut}");
        }
        // A varint that never ends within the bytes there are.
        assert_eq!(all(&[0x08, 0x80]), Err(Error::Truncated));
    }

    #[test]
    fn a_length_bigger_than_the_message_is_refused_without_allocating() {
        // Claims u64::MAX bytes.
        let mut msg = vec![0x0a];
        msg.extend_from_slice(&[0xff; 9]);
        msg.push(0x01);
        assert_eq!(all(&msg), Err(Error::Truncated));
    }

    #[test]
    fn malformed_keys_and_varints_are_refused() {
        assert_eq!(all(&[0x00, 0x01]), Err(Error::BadField), "field zero");
        assert_eq!(all(&[(1 << 3) | 3, 0]), Err(Error::BadField), "a group");
        let mut long = vec![0x08];
        long.extend_from_slice(&[0xff; 10]);
        long.push(0x01);
        assert_eq!(all(&long), Err(Error::BadVarint));
        // Ten bytes whose last one carries more than the 64th bit.
        let mut big = vec![0x08];
        big.extend_from_slice(&[0xff; 9]);
        big.push(0x02);
        assert_eq!(all(&big), Err(Error::BadVarint));
    }

    #[test]
    fn the_error_ends_the_iteration() {
        let mut it = fields(&[0x08, 0x80]);
        assert!(it.next().unwrap().is_err());
        assert!(it.next().is_none());
    }
}
