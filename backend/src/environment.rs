//! One immutable startup catalog and one last check per service. No request supplies a command.
mod catalog;
mod probe;
#[cfg(test)]
mod tests;

use std::{
    collections::{BTreeMap, BTreeSet},
    net::SocketAddr,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{SystemTime, UNIX_EPOCH},
};

use axum::{
    Json, Router,
    extract::{ConnectInfo, State as Service},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use futures_util::{StreamExt, stream};
use serde::{Deserialize, Serialize};

use crate::paths::Roots;
pub(crate) use catalog::{Catalog, core_reference, valid_key};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum State {
    Unchecked,
    Passed,
    Failed,
    Blocked,
    Invalid,
}

#[derive(Clone, Debug, Serialize)]
pub(crate) struct SuiteStatus {
    pub id: String,
    pub name: String,
    pub dependencies: Vec<String>,
    pub issues: Vec<String>,
    pub state: State,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct DependencyStatus {
    key: String,
    entry: PathBuf,
    check_params: Option<Vec<String>>,
    expect_pattern: Option<String>,
    dependencies: BTreeSet<String>,
    required: bool,
    sources: Vec<String>,
    third_party: bool,
    state: State,
    message: Option<String>,
    stdout: String,
    stderr: String,
}

impl DependencyStatus {
    async fn check(&mut self, dependency: &catalog::Dependency) {
        if self.state == State::Invalid {
            return;
        }
        let Some(program) = locate(&dependency.entry) else {
            self.state = State::Failed;
            self.message = Some(format!("找不到可执行程序：{}", dependency.entry.display()));
            return;
        };
        self.state = State::Passed;
        let Some(args) = &self.check_params else { return };
        let output = probe::run(&program, args).await;
        self.stdout = output.stdout;
        self.stderr = output.stderr;
        self.message = output.error;
        if self.message.is_none()
            && let Some(pattern) = &dependency.pattern
            && !pattern.is_match(self.stdout.trim())
            && !pattern.is_match(self.stderr.trim())
        {
            self.message = Some("探测输出不符合预期".into());
        }
        if self.message.is_some() {
            self.state = State::Failed;
        }
    }
}

fn executable(path: &Path) -> bool {
    #[cfg(windows)]
    {
        path.is_file()
            && path
                .extension()
                .and_then(|s| s.to_str())
                .is_some_and(|ext| ["exe", "com", "bat", "cmd"].iter().any(|s| ext.eq_ignore_ascii_case(s)))
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        path.metadata().is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    }
}

fn locate(entry: &Path) -> Option<PathBuf> {
    if entry.is_absolute() {
        return executable(entry).then(|| entry.to_owned());
    }
    for directory in std::env::split_paths(&std::env::var_os("PATH")?).filter(|p| p.is_absolute()) {
        let path = directory.join(entry);
        if executable(&path) {
            return Some(path);
        }
        #[cfg(windows)]
        for extension in std::env::var("PATHEXT").unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".into()).split(';')
        {
            let mut candidate = path.clone().into_os_string();
            candidate.push(extension);
            let candidate = PathBuf::from(candidate);
            if executable(&candidate) {
                return Some(candidate);
            }
        }
    }
    None
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Report {
    checked_at: Option<u64>,
    confirmation: Option<String>,
    dependencies: Vec<DependencyStatus>,
    suites: Vec<SuiteStatus>,
    errors: Vec<String>,
}

impl Report {
    fn initial(roots: &Roots, directory: Option<&Path>) -> Self {
        let catalog = &roots.1;
        let mut dependencies = Vec::new();
        let mut confirmation = None;
        for (key, dep) in &catalog.dependencies {
            let declaration = &dep.declaration;
            let third_party = dep.sources.iter().any(Option::is_some);
            let error = dep.error.as_ref().or(dep.check_error.as_ref());
            if third_party && declaration.check_params.is_some() && error.is_none() {
                confirmation.get_or_insert_with(|| {
                    crate::herdr::secure_id().expect("environment confirmation nonce")
                });
            }
            dependencies.push(DependencyStatus {
                key: key.clone(),
                entry: dep.entry.clone(),
                check_params: declaration.check_params.clone(),
                expect_pattern: declaration.expect_pattern.clone(),
                dependencies: declaration.dependencies.clone(),
                required: declaration.required,
                sources: dep.sources.iter().map(|id| id.as_deref().unwrap_or("builtin").to_owned()).collect(),
                third_party,
                state: if error.is_some() { State::Invalid } else { State::Unchecked },
                message: error.cloned(),
                stdout: String::new(),
                stderr: String::new(),
            });
        }
        let mut report = Self {
            checked_at: None,
            confirmation,
            dependencies,
            suites: Vec::new(),
            errors: catalog.errors.clone(),
        };
        report.suites =
            directory.map(|dir| crate::suites::environment_suites(dir, roots, false)).unwrap_or_default();
        report.summarize(catalog);
        report
    }

    fn summarize(&mut self, catalog: &Catalog) {
        let mut status: BTreeMap<_, _> =
            self.dependencies.iter().map(|item| (item.key.clone(), item.state)).collect();
        // Each direct probe runs independently. Only after all finish do we propagate missing prerequisites.
        loop {
            let mut changed = false;
            for item in &mut self.dependencies {
                if item.state != State::Passed {
                    continue;
                }
                if let Some(missing) = item.dependencies.iter().find(|k| status.get(*k) != Some(&State::Passed)) {
                    item.state = State::Blocked;
                    item.message = Some(format!("自身检查通过，依赖 {missing} 未满足"));
                    status.insert(item.key.clone(), item.state);
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
        for suite in &mut self.suites {
            if let Some(group) = catalog.suites.get(&suite.id) {
                suite.dependencies.extend(group.keys.iter().cloned());
                suite.issues.extend(group.errors.iter().cloned());
                suite.issues.extend(group.settings.iter().map(|s| format!("配置未满足：{s}")));
            }
            suite.dependencies.sort();
            suite.dependencies.dedup();
            for key in &suite.dependencies {
                if !status.contains_key(key) {
                    suite.issues.push(format!("未声明依赖：{key}"));
                }
            }
            suite.state = if !suite.issues.is_empty() {
                State::Invalid
            } else if self.checked_at.is_none() {
                State::Unchecked
            } else if suite.dependencies.iter().all(|k| status.get(k) == Some(&State::Passed)) {
                State::Passed
            } else {
                State::Blocked
            };
        }
    }
}

struct Checks {
    roots: Roots,
    directory: Option<PathBuf>,
    latest: Mutex<Snapshot>,
}

#[derive(Clone, Serialize)]
struct Snapshot {
    running: bool,
    #[serde(flatten)]
    report: Arc<Report>,
}

impl Checks {
    async fn run(&self) -> Report {
        let mut next = Report::initial(&self.roots, None);
        let catalog = &self.roots.1;
        stream::iter(&mut next.dependencies)
            .for_each_concurrent(4, |item| {
                let dependency = &catalog.dependencies[&item.key];
                item.check(dependency)
            })
            .await;
        if let Some(directory) = self.directory.clone() {
            let roots = self.roots.clone();
            match tokio::task::spawn_blocking(move || {
                crate::suites::environment_suites(&directory, &roots, true)
            })
            .await
            {
                Ok(suites) => next.suites = suites,
                Err(_) => next.errors.push("Suite 资源检查未完成".into()),
            }
        }
        next.checked_at =
            Some(SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as u64);
        next.summarize(catalog);
        next
    }
}

pub(crate) fn routes(roots: Roots, directory: Option<PathBuf>) -> Router {
    let report = Report::initial(&roots, directory.as_deref());
    let checks =
        Checks { roots, directory, latest: Mutex::new(Snapshot { running: false, report: report.into() }) };
    Router::new()
        .route("/api/config/environment", get(read))
        .route("/api/config/environment/check", post(start))
        .with_state(Arc::new(checks))
}

fn local(peer: SocketAddr, headers: &HeaderMap) -> bool {
    if !crate::sessions::is_local_source(peer.ip()) {
        return false;
    }
    if let Some(site) = headers.get("sec-fetch-site")
        && site != "same-origin"
        && site != "none"
    {
        return false;
    }
    if let Some(host) = headers.get(header::HOST) {
        let Ok(host) = host.to_str() else { return false };
        let Ok(authority) = host.parse::<axum::http::uri::Authority>() else { return false };
        let name = authority.host().trim_matches(['[', ']']);
        if !matches!(name, "localhost" | "pi-argonauts.local")
            && !name.parse().is_ok_and(crate::sessions::is_local_source)
        {
            return false;
        }
        if let Some(origin) = headers.get(header::ORIGIN)
            && origin != format!("http://{host}").as_str()
        {
            return false;
        }
    }
    true
}

fn error(status: StatusCode, message: &str) -> Response {
    (status, Json(serde_json::json!({"message":message}))).into_response()
}

fn response(snapshot: Snapshot) -> Response {
    ([(header::CACHE_CONTROL, "no-store")], Json(snapshot)).into_response()
}

async fn read(
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Service(checks): Service<Arc<Checks>>,
) -> Response {
    if !local(peer, &headers) {
        return error(StatusCode::FORBIDDEN, "仅本机可查看环境检测");
    }
    let snapshot = checks.latest.lock().unwrap().clone();
    response(snapshot)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    confirmation: Option<String>,
}

async fn start(
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Service(checks): Service<Arc<Checks>>,
    Json(request): Json<Request>,
) -> Response {
    if !local(peer, &headers) {
        return error(StatusCode::FORBIDDEN, "仅本机可发起环境检测");
    }
    let snapshot = {
        let mut last = checks.latest.lock().unwrap();
        if last.running {
            return error(StatusCode::CONFLICT, "正在检测，请稍候");
        }
        if request.confirmation != last.report.confirmation {
            return error(StatusCode::CONFLICT, "请重新查看并确认本次探测命令");
        }
        last.running = true;
        last.clone()
    };
    tokio::spawn(async move {
        let report = checks.run().await;
        *checks.latest.lock().unwrap() = Snapshot { running: false, report: report.into() };
    });
    response(snapshot)
}
