use std::{sync::{Arc, Mutex}, time::Instant};

use serde::{Deserialize, Serialize};

use super::{AgentLaunch, Task};

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Progress {
    native_identity: bool,
    registered: bool,
    admitted: bool,
    input_ready: bool,
    input_required: Option<bool>,
}

/// Native reports may race the host reply. Store their first verified times, not
/// the order in which the launch task happens to observe them.
pub(crate) type NativeEvents = Mutex<NativeTimes>;

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct NativeTimes {
    pub(crate) identity: Option<Instant>,
    pub(crate) registration: Option<Instant>,
    pub(crate) ready: Option<Instant>,
}

#[derive(Clone, Debug)]
pub(super) struct Trace {
    start: Instant,
    prepared: Instant,
    pub(super) events: Arc<NativeEvents>,
    pub(super) host: Option<Instant>,
    pub(super) admitted: Option<Instant>,
    pub(super) submitting: Option<Instant>,
    pub(super) input_required: Option<bool>,
}

impl Trace {
    pub(super) fn new(start: Instant, send: bool) -> Self {
        Self {
            start, prepared: Instant::now(), events: Arc::default(),
            host: None, admitted: None, submitting: None,
            input_required: if send { None } else { Some(false) },
        }
    }

    pub(super) fn progress(&self) -> Progress {
        let events = self.events.lock().unwrap();
        Progress {
            native_identity: events.identity.is_some(),
            registered: events.registration.is_some(),
            admitted: self.admitted.is_some(),
            input_ready: events.ready.is_some(),
            input_required: self.input_required,
        }
    }

    pub(super) fn log(&self, task: &Task, send: bool, view: &AgentLaunch) {
        let ms = |at: Instant| at.duration_since(self.start).as_millis();
        let events = *self.events.lock().unwrap();
        let total = ms(Instant::now());
        let record = serde_json::json!({
            "event": "agent_launch", "launchId": view.launch_id, "harness": task.harness.label(),
            "suite": task.env.suite, "sendInitialMessage": send, "stage": view.stage,
            "inputRequired": self.input_required, "inputSubmitted": view.input_submitted,
            "failureCode": view.failure.as_ref().map(|failure| &failure.code),
            "ms": {
                "prepare": ms(self.prepared), "hostLaunch": self.host.map(ms),
                "nativeIdentity": events.identity.map(ms),
                "registration": events.registration.map(ms),
                "admission": self.admitted.map(ms), "inputReady": events.ready.map(ms),
                "submissionStart": self.submitting.map(ms), "submission": self.submitting.map(|_| total),
                "total": total,
            },
        });
        use std::io::Write;
        let _ = writeln!(std::io::stderr().lock(), "{record}");
    }
}
