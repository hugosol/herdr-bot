// Approved S2 seam: time rules evaluated by an in-process clock, with UTC signals as output.
use chrono::{DateTime, Utc};
use pi_argonauts::time_rules::TimeRule;

fn utc(value: &str) -> DateTime<Utc> {
    value.parse().unwrap()
}

#[test]
fn p6_once_signals_only_at_its_future_time() {
    // P6: an early observation must not fire the independently specified UTC deadline.
    let due = utc("2026-12-02T01:15:24Z");
    let mut schedule = TimeRule::once(due).schedule(utc("2026-12-01T18:00:00Z"));

    assert_eq!(schedule.next_deadline(), Some(due));
    assert!(schedule.observe(utc("2026-12-02T01:15:23Z")).is_none());
    assert_eq!(schedule.observe(due).unwrap().scheduled_for, due);
    assert_eq!(schedule.next_deadline(), None);
}

#[test]
fn p7_cron_uses_the_explicit_iana_zone_and_minute_precision() {
    // P7: Shanghai's 09:00 on these dates is 01:00 UTC, not 09:00 UTC or system time.
    let mut schedule = TimeRule::cron("0 9 * * *", "Asia/Shanghai")
        .unwrap()
        .schedule(utc("2026-12-02T00:59:59.999Z"));
    let due = utc("2026-12-02T01:00:00Z");

    assert_eq!(schedule.next_deadline(), Some(due));
    assert_eq!(schedule.observe(due).unwrap().scheduled_for, due);
    assert_eq!(schedule.next_deadline(), Some(utc("2026-12-03T01:00:00Z")));
}

#[test]
fn p7_cron_rejects_other_field_counts_invalid_values_and_missing_iana_zone() {
    // P7: accepting the library's seconds/year/alias forms would weaken the five-field seam.
    for zone in ["", "+08:00", "Asia/Shanghaai"] {
        assert!(
            TimeRule::cron("0 9 * * *", zone).is_err(),
            "accepted {zone:?}"
        );
    }
    for expression in [
        "60 9 * * *",
        "0 9 * *",
        "30 0 9 * * *",
        "0 0 9 * * * 2026",
        "@daily",
    ] {
        assert!(
            TimeRule::cron(expression, "Asia/Shanghai").is_err(),
            "accepted {expression:?}"
        );
    }
}

#[test]
fn p8_repeated_observation_and_rollback_do_not_replay_cron_signals() {
    // P8: remember more than the immediately preceding observation or signal.
    let before_first = utc("2026-12-02T00:59:59Z");
    let first = utc("2026-12-02T01:00:00Z");
    let second = utc("2026-12-02T01:01:00Z");
    let third = utc("2026-12-02T01:02:00Z");
    let mut schedule = TimeRule::cron("* * * * *", "UTC")
        .unwrap()
        .schedule(before_first);

    assert_eq!(schedule.observe(first).unwrap().scheduled_for, first);
    assert!(schedule.observe(first).is_none());
    assert_eq!(schedule.observe(second).unwrap().scheduled_for, second);
    for now in [before_first, first, second, second] {
        assert!(schedule.observe(now).is_none(), "replayed at {now}");
    }
    assert_eq!(schedule.observe(third).unwrap().scheduled_for, third);
}

#[test]
fn p9_forward_jump_skips_missed_cron_occurrences() {
    // P9: skipping from 00:59 to 01:07 must not return any earlier minute.
    let mut schedule = TimeRule::cron("* * * * *", "UTC")
        .unwrap()
        .schedule(utc("2026-12-02T00:59:00Z"));
    assert_eq!(schedule.next_deadline(), Some(utc("2026-12-02T01:00:00Z")));

    let jumped_to = utc("2026-12-02T01:07:15Z");
    assert!(schedule.observe(jumped_to).is_none());
    assert!(schedule.observe(jumped_to).is_none());
    assert!(schedule.observe(utc("2026-12-02T01:00:00Z")).is_none());
    let next = utc("2026-12-02T01:08:00Z");
    assert_eq!(schedule.next_deadline(), Some(next));
    assert_eq!(schedule.observe(next).unwrap().scheduled_for, next);
}

#[test]
fn p9_expired_one_shots_do_not_revive_after_a_jump_or_registration() {
    // P9: if either the running clock or a fresh registration is past the one-shot,
    // even a rollback to its exact instant must not revive it.
    let before = utc("2026-12-02T00:59:00Z");
    let due = utc("2026-12-02T01:00:00Z");
    let after = utc("2026-12-02T01:07:15Z");
    let mut running = TimeRule::once(due).schedule(before);
    let mut restarted = TimeRule::once(due).schedule(after);
    assert_eq!(running.next_deadline(), Some(due));
    assert_eq!(restarted.next_deadline(), None);
    for now in [after, before, due, after] {
        assert!(running.observe(now).is_none());
        assert!(restarted.observe(now).is_none());
    }
    assert_eq!(running.next_deadline(), None);
}

#[test]
fn p9_normal_wake_latency_signals_the_armed_time_not_the_wake_time() {
    // P9: normal timer latency is not a clock jump; an early or stale timer isn't valid.
    let before = utc("2026-12-02T00:59:59Z");
    let due = utc("2026-12-02T01:00:00Z");
    let woke_at = utc("2026-12-02T01:00:00.275Z");
    for mut schedule in [
        TimeRule::once(due).schedule(before),
        TimeRule::cron("* * * * *", "UTC").unwrap().schedule(before),
    ] {
        assert!(schedule.wake(due, before).is_none());
        assert!(
            schedule
                .wake(utc("2026-12-02T00:59:00Z"), woke_at)
                .is_none()
        );
        assert_eq!(schedule.wake(due, woke_at).unwrap().scheduled_for, due);
        assert!(schedule.wake(due, woke_at).is_none());
    }
}

#[test]
fn p10_signal_progress_does_not_depend_on_the_consumer_outcome() {
    // P10: a failed or ignored signal must neither be reissued nor block the next UTC time.
    let start = utc("2026-12-02T00:59:59Z");
    let first = utc("2026-12-02T01:00:00Z");
    let second = utc("2026-12-02T01:01:00Z");
    let new_schedule = || TimeRule::cron("* * * * *", "UTC").unwrap().schedule(start);
    let mut accepted = new_schedule();
    let mut rejected = new_schedule();
    let mut unconsumed = new_schedule();

    let delivered = accepted
        .wake(first, first)
        .map(|signal| Ok::<_, ()>(signal.scheduled_for));
    let failed = rejected
        .wake(first, first)
        .map(|signal| Err::<(), _>(signal.scheduled_for));
    let ignored = unconsumed.wake(first, first);
    assert_eq!(delivered, Some(Ok(first)));
    assert_eq!(failed, Some(Err(first)));
    assert_eq!(
        ignored.as_ref().map(|signal| signal.scheduled_for),
        Some(first)
    );

    for schedule in [&mut accepted, &mut rejected, &mut unconsumed] {
        assert!(schedule.wake(first, first).is_none());
        assert_eq!(schedule.next_deadline(), Some(second));
        assert_eq!(schedule.wake(second, second).unwrap().scheduled_for, second);
    }
}
