//! Фото шпалер ([`super::super::walls`]).

use super::*;

fn hang(bench: &mut Bench, wall: i64) -> Vec<String> {
    bench.files.ask_wall(wall);
    bench.run()
}

fn bench() -> Bench {
    Bench {
        server: vec![7; 300 * 1024],
        ..Bench::default()
    }
}

#[test]
fn a_wall_goes_to_the_screen_and_nowhere_else() {
    let mut bench = bench();
    assert_eq!(hang(&mut bench, 5), ["get wall 50", "wall 5 307200"]);
    // Ніхто таких не показував.
    assert!(hang(&mut bench, -5).is_empty());
    assert_eq!(hang(&mut bench, 6), ["get wall 60", "wall 6 307200"]);
    assert!(bench.small.is_empty() && bench.media.is_empty() && bench.drafts.is_empty());
}

#[test]
fn a_wall_waits_for_the_window_and_is_asked_only_once() {
    let mut bench = Bench {
        busy: true,
        ..bench()
    };
    for wall in [5, 6, 5] {
        assert!(hang(&mut bench, wall).is_empty());
    }
    bench.busy = false;
    // Останнє прохання — ближче до очей.
    let said = [
        "get wall 50",
        "wall 5 307200",
        "get wall 60",
        "wall 6 307200",
    ];
    assert_eq!(bench.run(), said);
}

#[test]
fn a_wall_waits_as_long_as_the_server_said() {
    let mut bench = Bench {
        flood: true,
        ..bench()
    };
    assert_eq!(hang(&mut bench, 5), ["get wall 50"]);
    bench.flood = false;
    assert!(bench.run().is_empty());
    let wait = bench.files.deadline().unwrap() - Instant::now();
    assert!(wait > Duration::from_secs(8), "{wait:?}");
}

/// Час настав, а вікно ще зайняте: минулий строк крутив би головний цикл без сну.
#[test]
fn a_wall_whose_time_came_does_not_hurry_anyone() {
    let mut bench = Bench {
        flood: true,
        ..bench()
    };
    assert_eq!(hang(&mut bench, 5), ["get wall 50"]);
    (bench.flood, bench.busy) = (false, true);
    let past = Instant::now().checked_sub(Duration::from_secs(1));
    bench.files.walls.set_again(past);
    assert!(bench.files.deadline().is_some());
    bench.files.calm = past;
    assert!(bench.run().is_empty() && bench.files.deadline().is_none());
    bench.busy = false;
    assert_eq!(bench.run(), ["get wall 50", "wall 5 307200"]);
}

#[test]
fn without_autoload_a_wall_stays_small() {
    let mut bench = Bench {
        manual: true,
        ..bench()
    };
    assert!(hang(&mut bench, 5).is_empty());
    bench.manual = false;
    assert!(bench.run().is_empty());
}

#[test]
fn a_wall_too_big_for_a_frame_is_not_shown() {
    let mut bench = Bench {
        server: vec![7; kg_ipc::WALL_PHOTO_MAX + 1],
        ..Bench::default()
    };
    assert_eq!(hang(&mut bench, 5), ["get wall 50"]);
}
