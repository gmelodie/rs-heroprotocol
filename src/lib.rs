//! Decoder for Heroes of the Storm replay files, a port of Blizzard's heroprotocol.

pub mod decoder;
pub mod error;
pub mod mpq;
pub mod pprint;
pub mod protocol;
pub mod value;
pub mod versions;

use std::cell::OnceCell;

pub use error::{Error, Result};
pub use protocol::{EventStream, Protocol};
pub use value::{Key, Value};
pub use versions::{build, build_or_older, latest};

/// A replay file: its archive, its header and the protocol its build needs.
pub struct Replay {
    archive: mpq::Archive,
    protocol: &'static Protocol,
    protocol_build: u32,
    header: Value,
    game: OnceCell<Vec<u8>>,
    message: OnceCell<Vec<u8>>,
    tracker: OnceCell<Vec<u8>>,
}

impl Replay {
    pub fn open(path: impl AsRef<std::path::Path>) -> Result<Replay> {
        Replay::new(mpq::Archive::open(path)?)
    }

    pub fn new(archive: mpq::Archive) -> Result<Replay> {
        let user_data = archive
            .user_data()
            .ok_or_else(|| Error::Corrupted("replay has no user data header".into()))?;
        let header = latest().decode_replay_header(&user_data.content)?;

        let base_build = header
            .get("m_version")
            .and_then(|v| v.get("m_baseBuild"))
            .and_then(Value::as_i64)
            .ok_or_else(|| Error::Corrupted("header has no m_baseBuild".into()))?;
        let (protocol_build, protocol) = build_or_older(base_build as u32)
            .ok_or_else(|| Error::Unsupported(format!("base build {base_build}")))?;

        Ok(Replay {
            archive,
            protocol,
            protocol_build,
            header,
            game: OnceCell::new(),
            message: OnceCell::new(),
            tracker: OnceCell::new(),
        })
    }

    pub fn archive(&self) -> &mpq::Archive {
        &self.archive
    }

    pub fn protocol(&self) -> &'static Protocol {
        self.protocol
    }

    pub fn header(&self) -> &Value {
        &self.header
    }

    /// The build the tables come from, below `base_build` for an unpublished build.
    pub fn protocol_build(&self) -> u32 {
        self.protocol_build
    }

    pub fn base_build(&self) -> u32 {
        self.header
            .get("m_version")
            .and_then(|v| v.get("m_baseBuild"))
            .and_then(Value::as_i64)
            .unwrap_or(0) as u32
    }

    pub fn details(&self) -> Result<Value> {
        self.protocol.decode_replay_details(&self.read("replay.details")?)
    }

    pub fn initdata(&self) -> Result<Value> {
        self.protocol.decode_replay_initdata(&self.read("replay.initData")?)
    }

    pub fn attributes(&self) -> Result<Value> {
        protocol::decode_replay_attributes_events(&self.read("replay.attributes.events")?)
    }

    pub fn game_events(&self) -> Result<EventStream<'_>> {
        let data = self.stream(&self.game, "replay.game.events")?;
        Ok(self.protocol.decode_replay_game_events(data))
    }

    pub fn message_events(&self) -> Result<EventStream<'_>> {
        let data = self.stream(&self.message, "replay.message.events")?;
        Ok(self.protocol.decode_replay_message_events(data))
    }

    pub fn tracker_events(&self) -> Result<EventStream<'_>> {
        let data = self.stream(&self.tracker, "replay.tracker.events")?;
        Ok(self.protocol.decode_replay_tracker_events(data))
    }

    /// Decompress a stream once and hold it, so its events can borrow it.
    fn stream<'a>(&self, cell: &'a OnceCell<Vec<u8>>, name: &str) -> Result<&'a [u8]> {
        if let Some(data) = cell.get() {
            return Ok(data);
        }
        let data = self.read(name)?;
        Ok(cell.get_or_init(|| data))
    }

    fn read(&self, name: &str) -> Result<Vec<u8>> {
        self.archive
            .read_file(name)?
            .ok_or_else(|| Error::Corrupted(format!("replay has no {name}")))
    }
}
