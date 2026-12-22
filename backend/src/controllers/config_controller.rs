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
};

#[derive(Serialize)]
struct Readback<'a> {
    files: Files<'a>,
    diagnostics: &'a [Diagnostic],
}

struct Files<'a> {
    startup: &'a [ConfigFile],
    catalog: Option<&'a ConfigFile>,
    origin: Option<&'a str>,
}

impl Serialize for Files<'_> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut origin = self.origin;
        serializer.collect_seq(self.startup.iter().chain(self.catalog).map(|file| file.readback(origin.take())))
    }
}

pub(crate) fn mode(name: &'static str) -> Response {
    ([(header::CACHE_CONTROL, "no-store")], Json(serde_json::json!({ "mode": name }))).into_response()
}

pub(crate) async fn get(State(state): State<AppState>) -> Response {
    tokio::task::spawn_blocking(move || {
        let view = &state.config_view;
        let catalog = ConfigFile::task_options(&state.tasks);
        let files = Files {
            startup: &view.effective,
            catalog: Some(&catalog),
            origin: state.service_origin().ok(),
        };
        readback(files, &view.diagnostics)
    })
    .await
    .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

pub(crate) async fn get_source(State(state): State<AppState>) -> Response {
    let view = &state.config_view;
    source(&view.source, &view.diagnostics)
}

fn source(startup: &[ConfigFile], diagnostics: &[Diagnostic]) -> Response {
    readback(Files { startup, catalog: None, origin: None }, diagnostics)
}

fn readback(files: Files<'_>, diagnostics: &[Diagnostic]) -> Response {
    ([(header::CACHE_CONTROL, "no-store")], Json(Readback { files, diagnostics })).into_response()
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
                    source(&snapshot.files, &snapshot.diagnostics)
                }),
            )
            .route("/api/{*path}", any(|| async { StatusCode::NOT_FOUND }))
            .fallback_service(page)
            .with_state(Arc::new(self))
            .merge(checks)
    }
}
