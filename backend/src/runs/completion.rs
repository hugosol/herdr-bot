//! Host-side Chat closure shared by native auto_close.
use super::*;

pub(crate) async fn close_chat_sessions(state: &AppState, chat_id: &str) -> Result<usize, (&'static str, String)> {
    let targets = state.sessions.targets_for_chat(&state.herdr, chat_id).await
        .map_err(|error| (error.code(), error.message()))?;
    let mut closed = 0;
    let mut first_error = None;
    for target in targets {
        let result = if target.is_app() { state.herdr.close_app_target(&target).await }
            else { state.herdr.close_tui_tab(&target.location.workspace_id, &target.location.tab_id).await };
        match result {
            Ok(()) => closed += 1,
            Err(error) => if first_error.is_none() { first_error = Some((error.code(), error.message())); },
        }
    }
    first_error.map_or(Ok(closed), Err)
}
