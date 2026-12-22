use std::{collections::BTreeMap, path::{Path, PathBuf}, sync::{Arc, OnceLock}, time::Duration};

use chrono::{DateTime, Utc};
use tokio::sync::{Mutex, mpsc, oneshot};

use crate::{AppState, time_rules::TimeSchedule};

use super::{ActionChain, Clock, Invocation, Rule, Timing, clock::SystemClock, document, execute};

pub(crate) struct Runtime {
    pub(super) path: PathBuf,
    pub(super) edit: Mutex<()>,
    // Last completed invocation per rule, including any ordered fallback launches.
    // The creation table remains authoritative for the individual results.
    pub(super) latest_agent_launches: Mutex<BTreeMap<String, Arc<[String]>>>,
    sender: OnceLock<mpsc::UnboundedSender<Replacement>>,
}

impl Runtime {
    pub(crate) fn new(config_directory: &Path) -> Self {
        Self {
            path: config_directory.join("meta-data").join("triggers.json"),
            edit: Mutex::new(()),
            latest_agent_launches: Mutex::default(),
            sender: OnceLock::new(),
        }
    }

    pub(super) fn is_running(&self) -> bool {
        self.sender.get().is_some_and(|sender| !sender.is_closed())
    }

    pub(super) async fn replace(&self, rules: Vec<(String, Rule)>) -> Result<(), document::Error> {
        let sender = self.sender.get().ok_or(document::Error::Unavailable)?;
        let (applied, receipt) = oneshot::channel();
        sender.send(Replacement { rules, applied }).map_err(|_| document::Error::Unavailable)?;
        receipt.await.map_err(|_| document::Error::Unavailable)
    }
}

/// Start once after the listener has been attached, so startup actions can dispatch.
pub fn start(state: AppState) {
    start_with_clock(state, SystemClock);
}

pub fn start_with_clock(state: AppState, clock: impl Clock) {
    state.triggers.sender.get_or_init(|| {
        let (sender, receiver) = mpsc::unbounded_channel();
        let rules = document::load_startup(&state.triggers.path);
        tokio::spawn(run(state.clone(), receiver, clock, rules));
        sender
    });
}

struct Replacement {
    rules: Vec<(String, Rule)>,
    applied: oneshot::Sender<()>,
}

struct Scheduled {
    kind: &'static str,
    schedule: TimeSchedule,
    definition: Arc<(String, ActionChain)>,
}

#[derive(Default)]
struct ScheduleSet {
    active: Vec<Scheduled>,
    retired_through: BTreeMap<String, DateTime<Utc>>,
}

impl ScheduleSet {
    fn install(&mut self, state: &AppState, rules: Vec<(String, Rule)>, now: DateTime<Utc>, startup: bool) {
        for entry in self.active.drain(..) {
            let retired = self.retired_through.get_mut(&entry.definition.0).expect("scheduled rule has a time floor");
            *retired = (*retired).max(now);
        }
        for (id, rule) in rules {
            if !rule.enabled { continue; }
            match rule.timing {
                Timing::Startup if startup => {
                    let state = state.clone();
                    tokio::spawn(async move { execute(state, &id, &rule.actions, Invocation::Startup).await });
                }
                Timing::Startup => {},
                Timing::Scheduled { kind, rule: timing } => {
                    // Keep the per-rule floor across swaps, even for expired or removed rules.
                    let retired = self.retired_through.entry(id.clone()).or_insert(now);
                    *retired = (*retired).max(now);
                    let schedule = timing.schedule(*retired);
                    if schedule.next_deadline().is_some() {
                        self.active.push(Scheduled { kind, schedule, definition: Arc::new((id, rule.actions)) });
                    }
                }
            }
        }
    }

    fn next_deadline(&self) -> Option<DateTime<Utc>> {
        self.active.iter().filter_map(|entry| entry.schedule.next_deadline()).min()
    }

    fn tick(&mut self, state: &AppState, now: DateTime<Utc>, continuous: bool) {
        let retired_through = &mut self.retired_through;
        self.active.retain_mut(|entry| {
            let deadline = entry.schedule.next_deadline().expect("active schedule has a deadline");
            if deadline > now { return true; }
            let signal = if continuous {
                entry.schedule.wake(deadline, now)
            } else {
                entry.schedule.observe(now)
            };
            let retired = retired_through.get_mut(&entry.definition.0).expect("scheduled rule has a time floor");
            *retired = (*retired).max(now);
            if let Some(signal) = signal {
                let state = state.clone();
                let definition = Arc::clone(&entry.definition);
                let invocation = Invocation::Scheduled { kind: entry.kind, at: signal.scheduled_for };
                tokio::spawn(async move { execute(state, &definition.0, &definition.1, invocation).await });
            }
            entry.schedule.next_deadline().is_some()
        });
    }
}

async fn run(state: AppState, mut replacements: mpsc::UnboundedReceiver<Replacement>, mut clock: impl Clock, rules: Vec<(String, Rule)>) {
    // Probe distant deadlines to distinguish a clock change from a normal timer wake.
    const CLOCK_PROBE: Duration = Duration::from_secs(1);
    let mut previous = clock.sample();
    let mut schedules = ScheduleSet::default();
    schedules.install(&state, rules, previous.wall, true);
    loop {
        let replacement = if let Some(next) = schedules.next_deadline() {
            let delay = (next - previous.wall).to_std().unwrap_or_default().min(CLOCK_PROBE);
            tokio::select! {
                biased;
                replacement = replacements.recv() => replacement,
                () = clock.sleep(delay) => {
                    let now = clock.sample();
                    schedules.tick(&state, now.wall, now.follows(previous));
                    previous = now;
                    continue;
                }
            }
        } else {
            replacements.recv().await
        };
        let Some(Replacement { rules, applied }) = replacement else { return; };
        let now = clock.sample();
        schedules.install(&state, rules, now.wall, false);
        previous = now;
        let _ = applied.send(());
    }
}
