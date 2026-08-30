use heroprotocol::versions::{BUILDS, build, build_or_older};

#[test]
fn exact_build_wins() {
    let (found, protocol) = build_or_older(85027).unwrap();
    assert_eq!(found, 85027);
    assert!(std::ptr::eq(protocol, build(85027).unwrap()));
}

#[test]
fn newer_build_falls_back_to_the_newest_known() {
    let &(newest, protocol) = BUILDS.last().unwrap();
    assert!(build(newest + 1).is_none());

    let (found, fallback) = build_or_older(newest + 1).unwrap();
    assert_eq!(found, newest);
    assert!(std::ptr::eq(fallback, protocol));
}

#[test]
fn older_than_every_known_build_has_no_tables() {
    let &(oldest, _) = BUILDS.first().unwrap();
    assert!(build_or_older(oldest - 1).is_none());
}
