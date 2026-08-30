use std::collections::HashMap;
use std::io::{self, BufWriter, Write};
use std::process::exit;

use heroprotocol::pprint::pformat;
use heroprotocol::value::Value;
use heroprotocol::{EventStream, Replay};

const USAGE: &str = "usage: heroprotocol [--gameevents] [--messageevents] [--trackerevents]
                    [--attributeevents] [--header] [--details] [--initdata]
                    [--stats] [--json] <file.StormReplay>";

#[derive(Default)]
struct Args {
    replay_file: String,
    gameevents: bool,
    messageevents: bool,
    trackerevents: bool,
    attributeevents: bool,
    header: bool,
    details: bool,
    initdata: bool,
    stats: bool,
    json: bool,
}

fn parse_args() -> Args {
    let mut args = Args::default();
    for arg in std::env::args().skip(1) {
        let flag = match arg.as_str() {
            "--gameevents" => &mut args.gameevents,
            "--messageevents" => &mut args.messageevents,
            "--trackerevents" => &mut args.trackerevents,
            "--attributeevents" => &mut args.attributeevents,
            "--header" => &mut args.header,
            "--details" => &mut args.details,
            "--initdata" => &mut args.initdata,
            "--stats" => &mut args.stats,
            "--json" => &mut args.json,
            "-h" | "--help" => {
                println!("{USAGE}");
                exit(0);
            }
            _ if arg.starts_with('-') || !args.replay_file.is_empty() => {
                eprintln!("unexpected argument: {arg}\n{USAGE}");
                exit(2);
            }
            _ => {
                args.replay_file = arg;
                continue;
            }
        };
        *flag = true;
    }
    if args.replay_file.is_empty() {
        eprintln!("{USAGE}");
        exit(2);
    }
    args
}

/// Counts and bit totals per event name, in the order the names first appear.
#[derive(Default)]
struct Stats {
    counted: Vec<(&'static str, u64, u64)>,
    index: HashMap<&'static str, usize>,
}

impl Stats {
    fn add(&mut self, name: &'static str, bits: u64) {
        let i = *self.index.entry(name).or_insert(self.counted.len());
        if i == self.counted.len() {
            self.counted.push((name, 0, 0));
        }
        self.counted[i].1 += 1;
        self.counted[i].2 += bits;
    }

    /// Sorted by size, and stable, so events of equal size keep the order python gives them.
    fn print(&mut self) {
        self.counted.sort_by_key(|&(_, _, bits)| bits);
        for &(name, count, bits) in &self.counted {
            eprintln!("\"{name}\", {count}, {},", bits / 8);
        }
    }
}

struct Logger<W: Write> {
    out: W,
    json: bool,
    stats: Stats,
}

impl<W: Write> Logger<W> {
    fn log(&mut self, value: &Value) -> io::Result<()> {
        if let (Some(Value::Str(name)), Some(bits)) =
            (value.get("_event"), value.get("_bits").and_then(Value::as_i64))
        {
            self.stats.add(name, bits as u64);
        }
        let line = if self.json { value.to_json() } else { pformat(value, 120) };
        writeln!(self.out, "{line}")
    }

    fn log_events(&mut self, events: heroprotocol::Result<EventStream<'_>>) -> io::Result<()> {
        let events = self.unwrap(events);
        for event in events {
            let event = self.unwrap(event);
            self.log(&event)?;
        }
        Ok(())
    }

    /// Flush what is already decoded before a decoding error ends the run.
    fn unwrap<T>(&mut self, value: heroprotocol::Result<T>) -> T {
        value.unwrap_or_else(|e| {
            let _ = self.out.flush();
            eprintln!("{e}");
            exit(1);
        })
    }
}

fn main() {
    let args = parse_args();
    let replay = Replay::open(&args.replay_file).unwrap_or_else(|e| {
        eprintln!("{}: {e}", args.replay_file);
        exit(1);
    });

    if replay.protocol_build() < replay.base_build() {
        eprintln!(
            "warning: no tables for base build {}, reading with {}",
            replay.base_build(),
            replay.protocol_build()
        );
    }

    let mut logger = Logger {
        out: BufWriter::new(io::stdout().lock()),
        json: args.json,
        stats: Stats::default(),
    };

    if let Err(e) = run(&args, &replay, &mut logger) {
        return stop_writing(e);
    }
    if let Err(e) = logger.out.flush() {
        return stop_writing(e);
    }
    if args.stats {
        logger.stats.print();
    }
}

fn run<W: Write>(args: &Args, replay: &Replay, logger: &mut Logger<W>) -> io::Result<()> {
    if args.header {
        logger.log(replay.header())?;
    }
    if args.details {
        let details = logger.unwrap(replay.details());
        logger.log(&details)?;
    }
    if args.initdata {
        let initdata = logger.unwrap(replay.initdata());
        if let Some(handles) = initdata
            .get("m_syncLobbyState")
            .and_then(|state| state.get("m_gameDescription"))
            .and_then(|description| description.get("m_cacheHandles"))
        {
            logger.log(handles)?;
        }
        logger.log(&initdata)?;
    }
    if args.gameevents {
        logger.log_events(replay.game_events())?;
    }
    if args.messageevents {
        logger.log_events(replay.message_events())?;
    }
    if args.trackerevents {
        logger.log_events(replay.tracker_events())?;
    }
    if args.attributeevents {
        let attributes = logger.unwrap(replay.attributes());
        logger.log(&attributes)?;
    }
    Ok(())
}

/// A closed pipe is how `| head` ends, so it is not a failure.
fn stop_writing(e: io::Error) {
    if e.kind() == io::ErrorKind::BrokenPipe {
        return;
    }
    eprintln!("{e}");
    exit(1);
}
