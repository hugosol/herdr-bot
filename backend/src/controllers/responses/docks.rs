//! HTTP response mapping for dock registration and browsing.

use axum::{http::StatusCode, response::{IntoResponse, Response}};
use crate::docks::{self, browse, DockError};
use crate::controllers::rejected_owned;
use super::HttpError;

impl IntoResponse for HttpError<DockError> {
    fn into_response(self) -> Response {
        let error = self.0;
    let status = match &error {
        DockError::AlreadyRegistered(id) | DockError::DirectoryRegistered(id) => {
            return (StatusCode::CONFLICT, axum::Json(serde_json::json!({
                "code": error.code(), "message": error.message(), "existingId": id,
            }))).into_response();
        }
        DockError::InvalidOrder => StatusCode::CONFLICT,
        DockError::NotRegistered => StatusCode::NOT_FOUND,
        DockError::Unreadable(_) | DockError::Corrupt(_) | DockError::WriteFailed(_) => {
            StatusCode::INTERNAL_SERVER_ERROR
        }
        DockError::IdRequired
        | DockError::Required
        | DockError::NotAbsolute
        | DockError::NotFound
        | DockError::NotADirectory
        | DockError::Inaccessible(_) => StatusCode::BAD_REQUEST,
    };
    rejected_owned(status, error.code(), error.message())

    }
}

impl IntoResponse for HttpError<docks::LookupError> {
    fn into_response(self) -> Response {
        let error = self.0;
    match error {
        docks::LookupError::Registry(error) => HttpError(error).into_response(),
        docks::LookupError::Browse(error) => HttpError(error).into_response(),
    }

    }
}

impl IntoResponse for HttpError<docks::create::CreateDockError> {
    fn into_response(self) -> Response {
        let error = self.0;
    use docks::create::CreateDockError;
    let status = match &error {
        CreateDockError::AlreadyExists { .. } => StatusCode::CONFLICT,
        CreateDockError::ParentNotAbsolute(_)
        | CreateDockError::ParentNotFound(_)
        | CreateDockError::ParentNotDirectory(_)
        | CreateDockError::ParentInaccessible { .. }
        | CreateDockError::NameRequired
        | CreateDockError::InvalidName(_) => StatusCode::BAD_REQUEST,
        CreateDockError::CreateFailed { .. }
        | CreateDockError::GitInitFailed { .. }
        | CreateDockError::FinalizeFailed { .. } => StatusCode::INTERNAL_SERVER_ERROR,
    };
    rejected_owned(status, error.code(), error.message())

    }
}

impl IntoResponse for HttpError<browse::ReadError> {
    fn into_response(self) -> Response {
        let error = self.0;
    match error {
        browse::ReadError::Dock(error) => HttpError(error).into_response(),
        browse::ReadError::Browse(error) => HttpError(error).into_response(),
        browse::ReadError::Interrupted(message) => rejected_owned(
            StatusCode::INTERNAL_SERVER_ERROR, "read-failed", message.to_string(),
        ),
    }

    }
}

impl IntoResponse for HttpError<browse::BrowseError> {
    fn into_response(self) -> Response {
        let error = self.0;
    use browse::BrowseError;
    let status = match &error {
        BrowseError::DockNotRegistered | BrowseError::PathNotFound => StatusCode::NOT_FOUND,
        BrowseError::DockUnavailable(_) => StatusCode::NOT_FOUND,
        BrowseError::PathOutside | BrowseError::Link { .. } => StatusCode::FORBIDDEN,
        BrowseError::NotADirectory | BrowseError::NotAFile | BrowseError::InvalidPath(_) => StatusCode::BAD_REQUEST,
        BrowseError::ReadFailed(_) | BrowseError::GitIgnoreFailed(_) => StatusCode::INTERNAL_SERVER_ERROR,
    };
    rejected_owned(status, error.code(), error.message())

    }
}

impl IntoResponse for HttpError<docks::OpenRootError> {
    fn into_response(self) -> Response {
        match self.0 {
            docks::OpenRootError::Registry(error) => HttpError(error).into_response(),
            docks::OpenRootError::Root(error) => HttpError(error).into_response(),
            docks::OpenRootError::Launch(error) => rejected_owned(
                StatusCode::INTERNAL_SERVER_ERROR,
                "open-root-failed",
                format!("无法启动 Windows 资源管理器：{error}"),
            ),
        }
    }
}

impl IntoResponse for HttpError<docks::worktree::Error> {
    fn into_response(self) -> Response {
        use docks::worktree::Error;
        match self.0 {
            Error::Registry(error) => HttpError(error).into_response(),
            Error::Create(error) => HttpError(error).into_response(),
            Error::Git(error) => HttpError(error).into_response(),
            Error::Blocked(message) => rejected_owned(StatusCode::CONFLICT, "worktree-blocked", message),
            Error::TaskFailed => rejected_owned(StatusCode::INTERNAL_SERVER_ERROR, "worktree-task-failed",
                "Worktree 操作异常中断，请检查工作树和 Dock 登记状态。".to_string()),
            Error::Registration { path, error } => rejected_owned(StatusCode::INTERNAL_SERVER_ERROR, "dock-registration-failed",
                format!("Worktree 已创建，但 Dock 登记失败。工作树和分支已保留：{path}；{}", error.message())),
            Error::Unregistration { path, error } => rejected_owned(StatusCode::INTERNAL_SERVER_ERROR, "dock-unregistration-failed",
                format!("Worktree 已删除，但取消 Dock 登记失败：{path}；{}", error.message())),
        }
    }
}

impl IntoResponse for HttpError<docks::CreationError> {
    fn into_response(self) -> Response {
        match self.0 {
        docks::CreationError::Registry(error) => HttpError(error).into_response(),
        docks::CreationError::Create(error) => HttpError(error).into_response(),
        docks::CreationError::NotConfigured(error) => rejected_owned(StatusCode::BAD_REQUEST, "create-parent-not-configured", error.to_string()),
        docks::CreationError::TaskFailed => rejected_owned(StatusCode::INTERNAL_SERVER_ERROR, "create-task-failed", "新建 Dock 的任务异常结束，无法确认目录或 Git 状态。".to_string()),
        docks::CreationError::Registration { path, error } => rejected_owned(StatusCode::INTERNAL_SERVER_ERROR, "dock-registration-failed", format!("目录与 Git 初始化已完成，但 Dock 登记失败，目录已保留：{path}；{}", error.message())),
        }
    }
}
