//! BENCH: the benchmark runner (docs/spec/harness.md 8.6).

use std::sync::{Arc, Mutex};
use std::time::Duration;

use oxleaf::testing::bench::{nearest_rank_p95, p95};

#[test]
fn ac_bench_07_nearest_rank_p95_takes_the_value_at_position_ceil_of_95_percent() {
    let ascending = |count: u32| (1..=count).map(f64::from).collect::<Vec<_>>();

    assert_eq!(nearest_rank_p95(&ascending(1000)), 950.0);
    assert_eq!(nearest_rank_p95(&ascending(20)), 19.0);
    assert_eq!(nearest_rank_p95(&[7.0]), 7.0);
    // Where 0.95 × N is no whole number, the position is the next one up.
    assert_eq!(nearest_rank_p95(&ascending(10)), 10.0);
    assert_eq!(nearest_rank_p95(&ascending(21)), 20.0);
}

#[laravel::test]
async fn ac_bench_08_p95_runs_the_warmups_then_rounds_of_timed_samples() {
    // Each round is slower than the one before, so the three results differ: a sample of round
    // 0 sleeps 1 ms, of round 1 3 ms and of round 2 9 ms.
    let pauses = [1, 3, 9];
    let received = Arc::new(Mutex::new(Vec::new()));
    let record = Arc::clone(&received);

    let measurement = p95(2, 4, 3, move |number| {
        let call = {
            let mut calls = record.lock().expect("the list of calls");
            calls.push(number);
            calls.len()
        };
        async move {
            // The first two calls are the warm-ups; four samples make a round.
            if let Some(timed) = call.checked_sub(3) {
                std::thread::sleep(Duration::from_millis(pauses[timed / 4]));
            }
        }
    })
    .await;

    let received = received.lock().expect("the list of calls").clone();
    assert_eq!(received.len(), 14);
    assert_eq!(received[2..], (0..12).collect::<Vec<u32>>());
    assert_eq!(measurement.samples, 4);
    assert_eq!(measurement.rounds.len(), 3);
    let mut sorted = measurement.rounds.clone();
    sorted.sort_by(f64::total_cmp);
    assert_eq!(measurement.value, sorted[1]);

    // The rounds are in the order they ran, in milliseconds, and no warm-up is in them: a
    // round's result is at least the pause of its samples.
    for (round, pause) in measurement.rounds.iter().zip(pauses) {
        assert!(
            *round >= f64::from(u32::try_from(pause).expect("a small number")),
            "{:?}",
            measurement.rounds
        );
    }
    assert_eq!(measurement.extra, serde_json::json!({}));
}
