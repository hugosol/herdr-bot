//! Host-side Agent closure shared by native auto_close.
use super::*;

pub(crate) async fn close_agent_sessions(state: &AppState, agent_id: &str) -> Result<usize, (&'static str, String)> {
    let instances = state.sessions.instances_for_close(agent_id).await
        .map_err(|error| (error.code(), error.message()))?;
    let mut closed = 0;
    let mut first_error = None;
    for instance in instances {
        match instance.close().await {
            Ok(()) => closed += 1,
            Err(error) => if first_error.is_none() { first_error = Some((error.code(), error.message())); },
        }
    }
    first_error.map_or(Ok(closed), Err)
}
