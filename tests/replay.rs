use heroprotocol::Replay;
use heroprotocol::value::Value;

/// Point HEROPROTOCOL_TEST_REPLAY at a .StormReplay file to run this end to end.
#[test]
fn decodes_a_replay() {
    let Ok(path) = std::env::var("HEROPROTOCOL_TEST_REPLAY") else {
        eprintln!("HEROPROTOCOL_TEST_REPLAY is unset, skipping");
        return;
    };
    let replay = Replay::open(&path).unwrap();

    let signature = replay.header().get("m_signature").and_then(Value::as_bytes).unwrap();
    assert!(signature.starts_with(b"Heroes of the Storm replay"));
    assert!(replay.base_build() > 0);

    assert!(replay.details().unwrap().get("m_playerList").is_some());
    assert!(replay.initdata().unwrap().get("m_syncLobbyState").is_some());
    assert!(replay.attributes().unwrap().get("scopes").is_some());

    let events: Vec<Value> = replay.tracker_events().unwrap().map(Result::unwrap).collect();
    assert!(!events.is_empty());
    assert!(gameloops_rise(&events));

    let events: Vec<Value> = replay.game_events().unwrap().map(Result::unwrap).collect();
    assert!(!events.is_empty());
    assert!(gameloops_rise(&events));
    assert!(events.iter().all(|e| e.get("_userid").is_some()));

    let again = replay.game_events().unwrap().count();
    assert_eq!(again, events.len());

    let events: Vec<Value> = replay.message_events().unwrap().map(Result::unwrap).collect();
    assert!(gameloops_rise(&events));
}

fn gameloops_rise(events: &[Value]) -> bool {
    let gameloops: Vec<i64> =
        events.iter().map(|e| e.get("_gameloop").and_then(Value::as_i64).unwrap()).collect();
    gameloops.windows(2).all(|w| w[0] <= w[1])
}
