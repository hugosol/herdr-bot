use std::sync::Arc;

use axum::{
    Json, Router,
    extract::State,
    http::{StatusCode, header},
    response::{IntoResponse, Response},
    routing::{any, get as route_get},
};
use serde::Serialize;
use tower_http::services::ServeDir;

use crate::{
    AppState,
    config::{ConfigFile, ConfigOnly, Diagnostic},
    tasks::{Issue, Snapshot},
};

#[derive(Serialize)]
struct Readback<'a, File> {
    files: Vec<File>,
    diagnostics: &'a [Diagnostic],
    #[serde(rename = "taskIssues")]
    task_issues: Vec<Issue>,
}

pub(crate) fn mode(name: &'static str) -> Response {
    ([(header::CACHE_CONTROL, "no-store")], Json(serde_json::json!({ "mode": name }))).into_response()
}

pub(crate) async fn get(State(state): State<AppState>) -> Response {
    normal(state, false).await
}

pub(crate) async fn get_source(State(state): State<AppState>) -> Response {
    normal(state, true).await
}

async fn normal(state: AppState, source: bool) -> Response {
    tokio::task::spawn_blocking(move || {
        let view = &state.config_view;
        let (files, catalog, origin) = if source {
            (view.source.as_ref(), ConfigFile::task_options_source(&state.tasks), None)
        } else {
            (view.effective.as_slice(), ConfigFile::task_options(&state.tasks), state.service_origin().ok())
        };
        let issues = Snapshot::diagnostics(Some(state.tasks.storage_file()), Some(&state.suites.directory));
        readback(files, Some(catalog), origin, &view.diagnostics, issues)
    })
    .await
    .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

fn readback(
    startup: &[ConfigFile],
    catalog: Option<ConfigFile>,
    mut origin: Option<&str>,
    diagnostics: &[Diagnostic],
    task_issues: Vec<Issue>,
) -> Response {
    let files = startup.iter().chain(catalog.as_ref()).map(|file| file.readback(origin.take())).collect();
    ([(header::CACHE_CONTROL, "no-store")], Json(Readback { files, diagnostics, task_issues })).into_response()
}

impl ConfigOnly {
    pub fn into_router(self) -> Router {
        let page = ServeDir::new(&self.static_directory);
        let checks = crate::environment::routes(self.roots.clone(), self.suite_directory.clone());
        Router::new()
            .route("/api/config/mode", route_get(|| async { mode("config-only") }))
            .route(
                "/api/config/source",
                route_get(|State(snapshot): State<Arc<Self>>| async move {
                    tokio::task::spawn_blocking(move || {
                        let issues = Snapshot::diagnostics(
                            snapshot.task_file.as_deref(),
                            snapshot.suite_directory.as_deref(),
                        );
                        readback(&snapshot.files, None, None, &snapshot.diagnostics, issues)
                    })
                    .await
                    .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
                }),
            )
            .route("/api/{*path}", any(|| async { StatusCode::NOT_FOUND }))
            .fallback_service(page)
            .with_state(Arc::new(self))
            .merge(checks)
    }
}
