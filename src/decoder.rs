//! Bit reader and the two instance decoders, bit-packed and versioned.

use crate::error::{Error, Result};
use crate::protocol::{Bounds, Field, TypeInfo};
use crate::value::{Key, Value};

pub struct BitPackedBuffer<'a> {
    data: &'a [u8],
    used: usize,
    next: u8,
    nextbits: u32,
    bigendian: bool,
}

impl<'a> BitPackedBuffer<'a> {
    pub fn new(data: &'a [u8], bigendian: bool) -> Self {
        BitPackedBuffer { data, used: 0, next: 0, nextbits: 0, bigendian }
    }

    pub fn done(&self) -> bool {
        self.nextbits == 0 && self.used >= self.data.len()
    }

    pub fn used_bits(&self) -> u64 {
        self.used as u64 * 8 - self.nextbits as u64
    }

    pub fn remaining_bits(&self) -> u64 {
        (self.data.len() - self.used) as u64 * 8 + self.nextbits as u64
    }

    pub fn byte_align(&mut self) {
        self.nextbits = 0;
    }

    pub fn read_aligned_bytes(&mut self, count: usize) -> Result<&'a [u8]> {
        self.byte_align();
        let end = self.used.checked_add(count).ok_or(Error::Truncated)?;
        if end > self.data.len() {
            self.used = self.data.len();
            return Err(Error::Truncated);
        }
        let data = &self.data[self.used..end];
        self.used = end;
        Ok(data)
    }

    pub fn read_unaligned<const N: usize>(&mut self) -> Result<[u8; N]> {
        let mut bytes = [0u8; N];
        for byte in &mut bytes {
            *byte = self.read_bits(8)? as u8;
        }
        Ok(bytes)
    }

    /// Read up to 64 bits. Big-endian fills from the top, little-endian from the bottom.
    pub fn read_bits(&mut self, bits: u32) -> Result<u64> {
        let mut result: u64 = 0;
        let mut resultbits = 0;
        while resultbits != bits {
            let copybits = self.fill(bits - resultbits)?;
            let copy = (self.next & mask(copybits)) as u64;
            if self.bigendian {
                result |= copy << (bits - resultbits - copybits);
            } else {
                result |= copy << resultbits;
            }
            self.consume(copybits);
            resultbits += copybits;
        }
        Ok(result)
    }

    /// Read any number of bits as a big-endian magnitude.
    pub fn read_bits_wide(&mut self, bits: u32) -> Result<Vec<u8>> {
        let mut result = vec![0u8; bits.div_ceil(8) as usize];
        let mut resultbits = 0;
        while resultbits != bits {
            let copybits = self.fill(bits - resultbits)?;
            shift_in(&mut result, self.next & mask(copybits), copybits);
            self.consume(copybits);
            resultbits += copybits;
        }
        Ok(result)
    }

    /// Make sure a partial byte is loaded, then say how many of its bits to take.
    fn fill(&mut self, wanted: u32) -> Result<u32> {
        if self.nextbits == 0 {
            if self.done() {
                return Err(Error::Truncated);
            }
            self.next = self.data[self.used];
            self.used += 1;
            self.nextbits = 8;
        }
        Ok(wanted.min(self.nextbits))
    }

    fn consume(&mut self, bits: u32) {
        self.next = self.next.checked_shr(bits).unwrap_or(0);
        self.nextbits -= bits;
    }
}

fn mask(bits: u32) -> u8 {
    ((1u16 << bits) - 1) as u8
}

fn shift_in(magnitude: &mut [u8], value: u8, bits: u32) {
    let mut carry = value as u16;
    for byte in magnitude.iter_mut().rev() {
        let wide = ((*byte as u16) << bits) | carry;
        *byte = wide as u8;
        carry = wide >> 8;
    }
}

pub struct Decoder<'a> {
    buffer: BitPackedBuffer<'a>,
    typeinfos: &'static [TypeInfo],
    versioned: bool,
}

impl<'a> Decoder<'a> {
    pub fn bit_packed(data: &'a [u8], typeinfos: &'static [TypeInfo]) -> Self {
        Decoder { buffer: BitPackedBuffer::new(data, true), typeinfos, versioned: false }
    }

    pub fn versioned(data: &'a [u8], typeinfos: &'static [TypeInfo]) -> Self {
        Decoder { buffer: BitPackedBuffer::new(data, true), typeinfos, versioned: true }
    }

    pub fn done(&self) -> bool {
        self.buffer.done()
    }

    pub fn used_bits(&self) -> u64 {
        self.buffer.used_bits()
    }

    pub fn byte_align(&mut self) {
        self.buffer.byte_align();
    }

    pub fn instance(&mut self, typeid: u32) -> Result<Value> {
        let typeinfo = *self
            .typeinfos
            .get(typeid as usize)
            .ok_or_else(|| Error::Corrupted(format!("typeid {typeid}")))?;
        if self.versioned {
            self.versioned_instance(typeinfo)
        } else {
            self.bit_packed_instance(typeinfo)
        }
    }

    fn bit_packed_instance(&mut self, typeinfo: TypeInfo) -> Result<Value> {
        match typeinfo {
            TypeInfo::Array(bounds, typeid) => {
                let length = self.bit_packed_int(bounds)?;
                let mut items = Vec::new();
                for _ in 0..self.count(length, 1)? {
                    items.push(self.instance(typeid)?);
                }
                Ok(Value::Array(items))
            }
            TypeInfo::BitArray(bounds) => {
                let length = self.bit_packed_int(bounds)?;
                let bits = self.bit_count(length)?;
                Ok(Value::BitArray { len: length as i64, bits: self.buffer.read_bits_wide(bits)? })
            }
            TypeInfo::Blob(bounds) => {
                let length = self.bit_packed_int(bounds)?;
                let length = self.count(length, 8)?;
                Ok(Value::Blob(self.buffer.read_aligned_bytes(length)?.to_vec()))
            }
            TypeInfo::Bool => Ok(Value::Bool(self.buffer.read_bits(1)? != 0)),
            TypeInfo::Choice(bounds, choices) => {
                let tag = self.bit_packed_int(bounds)? as i64;
                let choice = choices
                    .iter()
                    .find(|c| c.tag == tag)
                    .ok_or_else(|| Error::Corrupted(format!("choice tag {tag}")))?;
                let value = self.instance(choice.typeid)?;
                Ok(Value::Struct(vec![(Key::Name(choice.name), value)]))
            }
            TypeInfo::Fourcc => {
                let value = self.buffer.read_bits(32)? as u32;
                Ok(Value::Blob(value.to_be_bytes().to_vec()))
            }
            TypeInfo::Int(bounds) => Ok(Value::Int(self.bit_packed_int(bounds)?)),
            TypeInfo::Null => Ok(Value::Null),
            TypeInfo::Optional(typeid) => {
                if self.buffer.read_bits(1)? != 0 {
                    self.instance(typeid)
                } else {
                    Ok(Value::Null)
                }
            }
            TypeInfo::Real32 => {
                Ok(Value::Real(f32::from_be_bytes(self.buffer.read_unaligned()?) as f64))
            }
            TypeInfo::Real64 => Ok(Value::Real(f64::from_be_bytes(self.buffer.read_unaligned()?))),
            TypeInfo::Struct(fields) => {
                let mut result = Value::struct_new();
                for field in fields {
                    let value = self.instance(field.typeid)?;
                    merge_field(&mut result, field, fields.len(), value)?;
                }
                Ok(result)
            }
        }
    }

    fn bit_packed_int(&mut self, bounds: Bounds) -> Result<i128> {
        Ok(bounds.offset as i128 + self.buffer.read_bits(bounds.bits)? as i128)
    }

    fn versioned_instance(&mut self, typeinfo: TypeInfo) -> Result<Value> {
        match typeinfo {
            TypeInfo::Array(_, typeid) => {
                self.expect_skip(0)?;
                let length = self.vint()?;
                let mut items = Vec::new();
                for _ in 0..self.count(length, 8)? {
                    items.push(self.instance(typeid)?);
                }
                Ok(Value::Array(items))
            }
            TypeInfo::BitArray(_) => {
                self.expect_skip(1)?;
                let length = self.vint()?;
                let bytes = self.count(length, 8)?.div_ceil(8);
                Ok(Value::BitArray {
                    len: length as i64,
                    bits: self.buffer.read_aligned_bytes(bytes)?.to_vec(),
                })
            }
            TypeInfo::Blob(_) => {
                self.expect_skip(2)?;
                let length = self.vint()?;
                let length = self.count(length, 8)?;
                Ok(Value::Blob(self.buffer.read_aligned_bytes(length)?.to_vec()))
            }
            TypeInfo::Bool => {
                self.expect_skip(6)?;
                Ok(Value::Bool(self.buffer.read_bits(8)? != 0))
            }
            TypeInfo::Choice(_, choices) => {
                self.expect_skip(3)?;
                let tag = self.vint()? as i64;
                let Some(choice) = choices.iter().find(|c| c.tag == tag) else {
                    self.skip_instance()?;
                    return Ok(Value::struct_new());
                };
                let value = self.instance(choice.typeid)?;
                Ok(Value::Struct(vec![(Key::Name(choice.name), value)]))
            }
            TypeInfo::Fourcc => {
                self.expect_skip(7)?;
                Ok(Value::Blob(self.buffer.read_aligned_bytes(4)?.to_vec()))
            }
            TypeInfo::Int(_) => {
                self.expect_skip(9)?;
                Ok(Value::Int(self.vint()?))
            }
            TypeInfo::Null => Ok(Value::Null),
            TypeInfo::Optional(typeid) => {
                self.expect_skip(4)?;
                if self.buffer.read_bits(8)? != 0 { self.instance(typeid) } else { Ok(Value::Null) }
            }
            TypeInfo::Real32 => {
                self.expect_skip(7)?;
                let bytes = self.buffer.read_aligned_bytes(4)?;
                Ok(Value::Real(f32::from_be_bytes(bytes.try_into().unwrap()) as f64))
            }
            TypeInfo::Real64 => {
                self.expect_skip(8)?;
                let bytes = self.buffer.read_aligned_bytes(8)?;
                Ok(Value::Real(f64::from_be_bytes(bytes.try_into().unwrap())))
            }
            TypeInfo::Struct(fields) => {
                self.expect_skip(5)?;
                let length = self.vint()?;
                let mut result = Value::struct_new();
                for _ in 0..self.count(length, 8)? {
                    let tag = self.vint()? as i32;
                    match fields.iter().find(|f| f.tag == tag) {
                        Some(field) => {
                            let value = self.instance(field.typeid)?;
                            merge_field(&mut result, field, fields.len(), value)?;
                        }
                        None => self.skip_instance()?,
                    }
                }
                Ok(result)
            }
        }
    }

    fn expect_skip(&mut self, expected: u8) -> Result<()> {
        let found = self.buffer.read_bits(8)?;
        if found != expected as u64 {
            return Err(Error::Corrupted(format!("expected tag {expected}, found {found}")));
        }
        Ok(())
    }

    fn vint(&mut self) -> Result<i128> {
        let mut byte = self.buffer.read_bits(8)?;
        let negative = byte & 1 != 0;
        let mut value = ((byte >> 1) & 0x3f) as i128;
        let mut bits = 6;
        while byte & 0x80 != 0 {
            byte = self.buffer.read_bits(8)?;
            value |= ((byte & 0x7f) as i128) << bits;
            bits += 7;
            if bits > 126 {
                return Err(Error::Corrupted("oversized vint".into()));
            }
        }
        Ok(if negative { -value } else { value })
    }

    fn skip_instance(&mut self) -> Result<()> {
        match self.buffer.read_bits(8)? {
            0 => {
                let length = self.vint()?;
                for _ in 0..self.count(length, 8)? {
                    self.skip_instance()?;
                }
            }
            1 => {
                let length = self.vint()?;
                let bytes = self.count(length, 8)?.div_ceil(8);
                self.buffer.read_aligned_bytes(bytes)?;
            }
            2 => {
                let length = self.vint()?;
                let length = self.count(length, 8)?;
                self.buffer.read_aligned_bytes(length)?;
            }
            3 => {
                self.vint()?;
                self.skip_instance()?;
            }
            4 => {
                if self.buffer.read_bits(8)? != 0 {
                    self.skip_instance()?;
                }
            }
            5 => {
                let length = self.vint()?;
                for _ in 0..self.count(length, 8)? {
                    self.vint()?;
                    self.skip_instance()?;
                }
            }
            6 => {
                self.buffer.read_aligned_bytes(1)?;
            }
            7 => {
                self.buffer.read_aligned_bytes(4)?;
            }
            8 => {
                self.buffer.read_aligned_bytes(8)?;
            }
            9 => {
                self.vint()?;
            }
            other => return Err(Error::Corrupted(format!("skip tag {other}"))),
        }
        Ok(())
    }

    /// A count the rest of the buffer can still hold, at `bits_each` bits per element.
    fn count(&self, length: i128, bits_each: u64) -> Result<usize> {
        if length < 0 {
            return Err(Error::Corrupted(format!("negative length {length}")));
        }
        let length = length as u128;
        if length * bits_each as u128 > self.buffer.remaining_bits() as u128 {
            return Err(Error::Truncated);
        }
        Ok(length as usize)
    }

    fn bit_count(&self, length: i128) -> Result<u32> {
        let length = self.count(length, 1)?;
        u32::try_from(length).map_err(|_| Error::Truncated)
    }
}

/// Assign a struct field, splicing `__parent` into the result the way python does.
fn merge_field(result: &mut Value, field: &Field, fields: usize, value: Value) -> Result<()> {
    if field.name != "__parent" {
        return insert(result, Key::Name(field.name), value);
    }

    match value {
        Value::Struct(parent) => {
            for (key, value) in parent {
                insert(result, key, value)?;
            }
        }
        parent if fields == 1 => *result = parent,
        parent => insert(result, Key::Name("__parent"), parent)?,
    }
    Ok(())
}

fn insert(result: &mut Value, key: Key, value: Value) -> Result<()> {
    match result.insert(key, value) {
        true => Ok(()),
        false => Err(Error::Corrupted("field follows a non-struct __parent".into())),
    }
}
