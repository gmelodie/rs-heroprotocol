# heroprotocol

A Rust port of Blizzard's [heroprotocol](https://github.com/Blizzard/heroprotocol), the reference decoder for Heroes of the Storm replay files. It reads the MPQ archive, picks the protocol tables for the replay's base build, and decodes the header, the game details, the lobby init data, the attributes and the three event streams.

390 game builds are supported, from 29406 to 96477. The MPQ reader is a port of [mpyq](https://github.com/eagleflo/mpyq).

## Command line

```
cargo build --release
./target/release/heroprotocol --details --trackerevents game.StormReplay
```

Flags match the original CLI: `--header`, `--details`, `--initdata`, `--gameevents`, `--messageevents`, `--trackerevents`, `--attributeevents`, `--stats`, `--json`.

Without `--json` the output is the same text python's `pprint.pprint(value, width=120)` writes, so existing diffs and tools keep working. With `--json` each record is one JSON object per line.

## Library

```rust
use heroprotocol::{Replay, Value};

let replay = Replay::open("game.StormReplay")?;
println!("build {}", replay.base_build());
println!("{}", replay.details()?.to_json());

for event in replay.tracker_events()? {
    println!("{}", event?.to_json());
}
```

`Value` is the decoded tree: `Null`, `Bool`, `Int`, `Real`, `Blob`, `Str`, `BitArray`, `Array` and `Struct`. A `Struct` keeps its fields in decoding order, and `Value::get` looks one up by name.

For a stream the crate does not model, use the protocol tables directly:

```rust
let protocol = heroprotocol::build(59239).unwrap();
let header = protocol.decode_replay_header(&user_data_content)?;
```

## Layout

| path | holds |
| --- | --- |
| `src/decoder.rs` | the bit reader and both instance decoders, bit-packed and versioned |
| `src/protocol.rs` | the table types, the decoding entry points and the event stream |
| `src/mpq.rs` | the MPQ archive reader |
| `src/value.rs` | the decoded value tree and its JSON output |
| `src/pprint.rs` | the python-compatible text output |
| `src/versions/` | generated tables, one module per distinct protocol |
| `tools/gen_protocols.py` | the generator that writes `src/versions/` |

The 390 build files of the original hold only 32 distinct tables, so builds that share a table share a generated module.

To follow a new game build, drop the new `protocolNNNNN.py` into a checkout of the original and regenerate:

```
python3 tools/gen_protocols.py path/to/heroprotocol/versions src/versions
```

## Differences from the original

The decoded values are identical. The port fixes the paths that raise an exception in the python original under python 3, and it prints one value differently.

- `_real32` and `_real64` in the bit-packed decoder read their bytes as bytes, so floats decode instead of raising `TypeError`.
- `_bitarray` and `_skip_instance` in the versioned decoder use integer division for the byte count, instead of passing a float to a slice.
- `--json` writes blob bytes as latin-1 text, so a stream that holds any blob prints instead of raising `TypeError` on the first one.
- A bit array prints as `(length, integer)` from both decoders. The python versioned decoder prints `(length, bytes)` there.
- A length field that claims more data than the buffer holds is an error rather than a huge allocation.

The output of `--header`, `--details`, `--initdata`, `--attributeevents`, `--gameevents`, `--messageevents`, `--trackerevents` and `--stats` is byte for byte the same as the original on a replay of build 59239, both with and without `--json` where python survives.

## Tests

```
cargo test
HEROPROTOCOL_TEST_REPLAY=game.StormReplay cargo test
```

The unit tests cover both decoders, the MPQ hashing, the JSON and the text output. With `HEROPROTOCOL_TEST_REPLAY` set, the end to end test decodes every stream of a real replay.

## License

MIT, from Blizzard Entertainment. See `LICENSE` for the original terms and `NOTICE` for the mpyq terms.
