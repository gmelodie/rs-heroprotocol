//! Protocol tables and the decoding entry points built on them.

use crate::decoder::{BitPackedBuffer, Decoder};
use crate::error::{Error, Result};
use crate::value::{Key, Value};

#[derive(Clone, Copy, Debug)]
pub struct Bounds {
    pub offset: i64,
    pub bits: u32,
}

#[derive(Clone, Copy, Debug)]
pub struct Field {
    pub name: &'static str,
    pub typeid: u32,
    pub tag: i32,
}

#[derive(Clone, Copy, Debug)]
pub struct ChoiceField {
    pub tag: i64,
    pub name: &'static str,
    pub typeid: u32,
}

#[derive(Clone, Copy, Debug)]
pub struct EventType {
    pub eventid: i64,
    pub typeid: u32,
    pub name: &'static str,
}

#[derive(Clone, Copy, Debug)]
pub enum TypeInfo {
    Array(Bounds, u32),
    BitArray(Bounds),
    Blob(Bounds),
    Bool,
    Choice(Bounds, &'static [ChoiceField]),
    Fourcc,
    Int(Bounds),
    Null,
    Optional(u32),
    Real32,
    Real64,
    Struct(&'static [Field]),
}

pub const fn b(offset: i64, bits: u32) -> Bounds {
    Bounds { offset, bits }
}

pub const fn f(name: &'static str, typeid: u32, tag: i32) -> Field {
    Field { name, typeid, tag }
}

pub const fn c(tag: i64, name: &'static str, typeid: u32) -> ChoiceField {
    ChoiceField { tag, name, typeid }
}

pub const fn e(eventid: i64, typeid: u32, name: &'static str) -> EventType {
    EventType { eventid, typeid, name }
}

/// The decoding tables of one game build.
pub struct Protocol {
    pub typeinfos: &'static [TypeInfo],
    pub game_event_types: &'static [EventType],
    pub game_eventid_typeid: u32,
    pub message_event_types: &'static [EventType],
    pub message_eventid_typeid: u32,
    pub tracker_event_types: &'static [EventType],
    pub tracker_eventid_typeid: u32,
    pub svaruint32_typeid: u32,
    pub replay_userid_typeid: u32,
    pub replay_header_typeid: u32,
    pub game_details_typeid: u32,
    pub replay_initdata_typeid: u32,
}

impl Protocol {
    /// Game events, from `replay.game.events`.
    pub fn decode_replay_game_events<'a>(&'static self, data: &'a [u8]) -> EventStream<'a> {
        EventStream::new(
            Decoder::bit_packed(data, self.typeinfos),
            self,
            self.game_eventid_typeid,
            self.game_event_types,
            true,
        )
    }

    /// Chat and ping messages, from `replay.message.events`.
    pub fn decode_replay_message_events<'a>(&'static self, data: &'a [u8]) -> EventStream<'a> {
        EventStream::new(
            Decoder::bit_packed(data, self.typeinfos),
            self,
            self.message_eventid_typeid,
            self.message_event_types,
            true,
        )
    }

    /// Tracker events, from `replay.tracker.events`.
    pub fn decode_replay_tracker_events<'a>(&'static self, data: &'a [u8]) -> EventStream<'a> {
        EventStream::new(
            Decoder::versioned(data, self.typeinfos),
            self,
            self.tracker_eventid_typeid,
            self.tracker_event_types,
            false,
        )
    }

    /// The replay header, from the MPQ user data header. Any protocol reads it.
    pub fn decode_replay_header(&self, data: &[u8]) -> Result<Value> {
        Decoder::versioned(data, self.typeinfos).instance(self.replay_header_typeid)
    }

    /// The game details, from `replay.details`.
    pub fn decode_replay_details(&self, data: &[u8]) -> Result<Value> {
        Decoder::versioned(data, self.typeinfos).instance(self.game_details_typeid)
    }

    /// The initial lobby state, from `replay.initData`.
    pub fn decode_replay_initdata(&self, data: &[u8]) -> Result<Value> {
        Decoder::bit_packed(data, self.typeinfos).instance(self.replay_initdata_typeid)
    }

    /// Game attributes, from `replay.attributes.events`.
    pub fn decode_replay_attributes_events(&self, data: &[u8]) -> Result<Value> {
        decode_replay_attributes_events(data)
    }
}

/// Game attributes, from `replay.attributes.events`. The layout has no protocol tables.
pub fn decode_replay_attributes_events(data: &[u8]) -> Result<Value> {
    let mut buffer = BitPackedBuffer::new(data, false);
    if buffer.done() {
        return Ok(Value::struct_new());
    }

    let source = buffer.read_bits(8)? as i128;
    let map_namespace = buffer.read_bits(32)? as i128;
    buffer.read_bits(32)?;

    let mut scopes = Vec::new();
    while !buffer.done() {
        let namespace = buffer.read_bits(32)? as i128;
        let attrid = buffer.read_bits(32)? as i64;
        let scope = buffer.read_bits(8)? as i64;
        let value = Value::Struct(vec![
            (Key::Name("namespace"), Value::Int(namespace)),
            (Key::Name("attrid"), Value::Int(attrid as i128)),
            (Key::Name("value"), Value::Blob(attribute_value(&mut buffer)?)),
        ]);
        push_attribute(&mut scopes, scope, attrid, value);
    }

    Ok(Value::Struct(vec![
        (Key::Name("source"), Value::Int(source)),
        (Key::Name("mapNamespace"), Value::Int(map_namespace)),
        (Key::Name("scopes"), Value::Struct(scopes)),
    ]))
}

/// Four bytes, reversed, with the padding NULs of both ends cut away.
fn attribute_value(buffer: &mut BitPackedBuffer<'_>) -> Result<Vec<u8>> {
    let mut bytes = buffer.read_aligned_bytes(4)?.to_vec();
    bytes.reverse();
    let start = bytes.iter().position(|&byte| byte != 0).unwrap_or(bytes.len());
    let end = bytes.iter().rposition(|&byte| byte != 0).map_or(start, |i| i + 1);
    Ok(bytes[start..end].to_vec())
}

fn push_attribute(scopes: &mut Vec<(Key, Value)>, scope: i64, attrid: i64, value: Value) {
    let Some(attributes) = entry(scopes, Key::Int(scope), Value::struct_new).fields_mut() else {
        return;
    };
    if let Value::Array(list) = entry(attributes, Key::Int(attrid), || Value::Array(Vec::new())) {
        list.push(value);
    }
}

fn entry(map: &mut Vec<(Key, Value)>, key: Key, empty: fn() -> Value) -> &mut Value {
    match map.iter().position(|(k, _)| *k == key) {
        Some(i) => &mut map[i].1,
        None => {
            map.push((key, empty()));
            &mut map.last_mut().unwrap().1
        }
    }
}

/// Events prefixed with a gameloop delta and, in some streams, a user id.
pub struct EventStream<'a> {
    decoder: Decoder<'a>,
    protocol: &'static Protocol,
    eventid_typeid: u32,
    event_types: &'static [EventType],
    decode_user_id: bool,
    gameloop: i128,
    stopped: bool,
}

impl<'a> EventStream<'a> {
    fn new(
        decoder: Decoder<'a>,
        protocol: &'static Protocol,
        eventid_typeid: u32,
        event_types: &'static [EventType],
        decode_user_id: bool,
    ) -> Self {
        EventStream {
            decoder,
            protocol,
            eventid_typeid,
            event_types,
            decode_user_id,
            gameloop: 0,
            stopped: false,
        }
    }

    fn next_event(&mut self) -> Result<Value> {
        let start_bits = self.decoder.used_bits();

        let delta = self.decoder.instance(self.protocol.svaruint32_typeid)?;
        self.gameloop += varuint32_value(&delta);

        let userid = match self.decode_user_id {
            true => Some(self.decoder.instance(self.protocol.replay_userid_typeid)?),
            false => None,
        };

        let eventid = self
            .decoder
            .instance(self.eventid_typeid)?
            .as_i64()
            .ok_or_else(|| Error::Corrupted("non-integer eventid".into()))?;
        let event_type = self
            .event_types
            .iter()
            .find(|t| t.eventid == eventid)
            .ok_or_else(|| Error::Corrupted(format!("eventid {eventid}")))?;

        let mut event = self.decoder.instance(event_type.typeid)?;
        let Some(fields) = event.fields_mut() else {
            return Err(Error::Corrupted(format!("event {} is not a struct", event_type.name)));
        };
        fields.push((Key::Name("_event"), Value::Str(event_type.name)));
        fields.push((Key::Name("_eventid"), Value::Int(eventid as i128)));
        fields.push((Key::Name("_gameloop"), Value::Int(self.gameloop)));
        if let Some(userid) = userid {
            fields.push((Key::Name("_userid"), userid));
        }

        self.decoder.byte_align();
        let bits = (self.decoder.used_bits() - start_bits) as i128;
        event.fields_mut().unwrap().push((Key::Name("_bits"), Value::Int(bits)));

        Ok(event)
    }
}

impl Iterator for EventStream<'_> {
    type Item = Result<Value>;

    fn next(&mut self) -> Option<Result<Value>> {
        if self.stopped || self.decoder.done() {
            return None;
        }
        let event = self.next_event();
        if event.is_err() {
            self.stopped = true;
        }
        Some(event)
    }
}

/// The number inside an `NNet.SVarUint32` choice.
fn varuint32_value(value: &Value) -> i128 {
    let Value::Struct(fields) = value else {
        return 0;
    };
    match fields.first() {
        Some((_, Value::Int(v))) => *v,
        _ => 0,
    }
}

pub fn unit_tag(index: u32, recycle: u32) -> u32 {
    (index << 18) + recycle
}

pub fn unit_tag_index(tag: u32) -> u32 {
    (tag >> 18) & 0x3fff
}

pub fn unit_tag_recycle(tag: u32) -> u32 {
    tag & 0x3ffff
}
