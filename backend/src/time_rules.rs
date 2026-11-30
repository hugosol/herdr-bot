//! Compute due signals from rules and caller-supplied wall-clock time.

use std::fmt;

use chrono::{DateTime, Utc};
use chrono_tz::Tz;
use croner::Cron;

#[derive(Debug)]
pub struct TimeRule(Rule);

#[derive(Debug)]
enum Rule {
    Once(DateTime<Utc>),
    Cron { pattern: Cron, zone: Tz },
}

#[derive(Debug)]
pub enum TimeRuleError {
    CronFieldCount,
    InvalidCron(String),
    InvalidTimeZone,
}

impl fmt::Display for TimeRuleError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::CronFieldCount => {
                f.write_str("expected five cron fields: minute hour day month weekday")
            }
            Self::InvalidCron(reason) => write!(f, "invalid cron expression: {reason}"),
            Self::InvalidTimeZone => f.write_str("expected an IANA time zone"),
        }
    }
}

impl std::error::Error for TimeRuleError {}

impl TimeRule {
    pub fn once(at: DateTime<Utc>) -> Self {
        Self(Rule::Once(at))
    }

    /// Parse a five-field Croner expression with an explicit IANA time zone.
    pub fn cron(expression: &str, time_zone: &str) -> Result<Self, TimeRuleError> {
        if expression.split_whitespace().take(6).count() != 5 {
            return Err(TimeRuleError::CronFieldCount);
        }
        let pattern = expression
            .parse::<Cron>()
            .map_err(|error| TimeRuleError::InvalidCron(error.to_string()))?;
        let zone = time_zone
            .parse()
            .map_err(|_| TimeRuleError::InvalidTimeZone)?;
        Ok(Self(Rule::Cron { pattern, zone }))
    }

    /// Start a schedule strictly after `started_at`, without replaying old occurrences.
    pub fn schedule(self, started_at: DateTime<Utc>) -> TimeSchedule {
        TimeSchedule {
            next_deadline: self.next_after(started_at),
            rule: self,
        }
    }

    fn next_after(&self, now: DateTime<Utc>) -> Option<DateTime<Utc>> {
        match &self.0 {
            Rule::Once(at) => (*at > now).then_some(*at),
            Rule::Cron { pattern, zone } => pattern
                .find_next_occurrence(&now.with_timezone(zone), false)
                .ok()
                .map(|next| next.to_utc()),
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct DueSignal {
    pub scheduled_for: DateTime<Utc>,
}

#[derive(Debug)]
pub struct TimeSchedule {
    rule: TimeRule,
    next_deadline: Option<DateTime<Utc>>,
}

impl TimeSchedule {
    /// The absolute time to arm a timer for, if the rule has another occurrence.
    pub fn next_deadline(&self) -> Option<DateTime<Utc>> {
        self.next_deadline
    }

    /// Observe wall time without a normal timer wake. Crossed deadlines are skipped;
    /// a clock rollback never reopens a deadline that was already retired.
    pub fn observe(&mut self, now: DateTime<Utc>) -> Option<DueSignal> {
        self.advance(now, None)
    }

    /// Observe the normal wake of the timer armed for `deadline`, even if `now`
    /// is slightly later. Use [`Self::observe`] for a clock jump or resume rather
    /// than treating a crossed deadline as a timer wake.
    ///
    /// Early and stale wakes do not change the schedule. A due deadline is retired
    /// before returning the signal, regardless of how the caller handles it.
    pub fn wake(&mut self, deadline: DateTime<Utc>, now: DateTime<Utc>) -> Option<DueSignal> {
        self.advance(now, Some(deadline))
    }

    fn advance(
        &mut self,
        now: DateTime<Utc>,
        wake_for: Option<DateTime<Utc>>,
    ) -> Option<DueSignal> {
        let scheduled_for = self.next_deadline?;
        if now < scheduled_for || wake_for.is_some_and(|deadline| deadline != scheduled_for) {
            return None;
        }
        self.next_deadline = self.rule.next_after(now);
        (now == scheduled_for || wake_for.is_some()).then_some(DueSignal { scheduled_for })
    }
}
