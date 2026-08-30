# heroprotocol

Read a Heroes of the Storm replay and get back what happened in the match: the map and the players, every unit that spawned or died, every hero pick, every chat line, every click.

This is a Rust port of [Blizzard's heroprotocol](https://github.com/Blizzard/heroprotocol), the reference python decoder. It prints the same text, from one binary, with no python installed.

## Try it

```
cargo build --release
./target/release/heroprotocol --trackerevents game.StormReplay | head -12
```

```
{'_bits': 384,
 '_event': 'NNet.Replay.Tracker.SUnitBornEvent',
 '_eventid': 1,
 '_gameloop': 0,
 'm_controlPlayerId': 12,
 'm_unitTagIndex': 0,
 'm_unitTagRecycle': 1,
 'm_unitTypeName': b'TownCannonTowerL3',
 'm_upkeepPlayerId': 12,
 'm_x': 182,
 'm_y': 122}
```

Add `--json` and each record becomes one line, ready for `jq`:

```
{"m_unitTagIndex": 123, "m_killerPlayerId": 0, "m_x": 210, "m_y": 135, "_event": "NNet.Replay.Tracker.SUnitDiedEvent", "_gameloop": 2, "_bits": 272}
```

## What is in a replay

| flag | what it prints |
| --- | --- |
| `--header` | game version and match length |
| `--details` | map, players, heroes, who won |
| `--initdata` | the lobby as it stood before the first tick |
| `--attributeevents` | game mode and the rest of the lobby settings |
| `--trackerevents` | spawns, deaths, hero picks and bans, score |
| `--gameevents` | every input every player made |
| `--messageevents` | chat and pings |
| `--stats` | how many events of each kind, and how many bytes, on stderr |

Every event carries `_gameloop`, the game tick it happened on. The game runs 16 ticks per second, so tick 17310 is minute 18. Events also carry `_bits`, the size of the record in the stream.

Without `--json` the output is what python's `pprint(value, width=120)` writes, so scripts built on the original keep working.

## Use it as a library

```rust
use heroprotocol::Replay;

let replay = Replay::open("game.StormReplay")?;
println!("build {}", replay.base_build());
println!("{}", replay.details()?.to_json());

for event in replay.tracker_events()? {
    println!("{}", event?.to_json());
}
```

A decoded record is a `Value`: `Null`, `Bool`, `Int`, `Real`, `Blob`, `Str`, `BitArray`, `Array` or `Struct`. Fields keep the order the decoder read them, `value.get("m_x")` looks one up, and `to_json` prints it.

To decode bytes you got some other way, take the tables for a build and call them directly:

```rust
let protocol = heroprotocol::build(59239).unwrap();
let header = protocol.decode_replay_header(&user_data)?;
```

## Which builds work

All 390 that Blizzard publishes, from 29406 to 96477. A replay names its build in the header, and the crate picks the tables for it.

Those 390 build files hold only 32 distinct tables, so `src/versions/` keeps one generated module per distinct table. Everything else in `src/` is hand written. When a new build ships, put its `protocolNNNNN.py` in a checkout of the original and run:

```
python3 tools/gen_protocols.py path/to/heroprotocol/versions src/versions
```

## Tests

```
cargo test
HEROPROTOCOL_TEST_REPLAY=game.StormReplay cargo test
```

The tests cover both decoders, the MPQ archive hashing, and both output formats. Point `HEROPROTOCOL_TEST_REPLAY` at a real file and the end to end test decodes every stream of it.

## Differences from the python original

The decoded values are the same, and every output matches the original byte for byte on a build 59239 replay.

Four paths raise an exception in the python original under python 3, and work here: floats in the bit-packed decoder, bit arrays and skipped fields in the versioned decoder, and `--json` on any record that holds a blob, which the port writes as latin-1 text.

Two things print or behave differently on purpose. A bit array prints as `(length, integer)` from both decoders, where python's versioned decoder prints bytes. A length field that claims more data than the file holds is an error here, not a huge allocation.

## License

MIT, for this port and for the code it is a port of. See `LICENSE`, and `NOTICE` for the terms of [mpyq](https://github.com/eagleflo/mpyq), which `src/mpq.rs` comes from.
