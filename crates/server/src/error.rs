use axum::{
    Json,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use domain::FieldError;
use serde_json::json;

#[derive(Debug, thiserror::Error)]
pub enum AppError {
    #[error("some fields need correcting")]
    Invalid(Vec<FieldError>),
    #[error("{0}")]
    BadRequest(&'static str),
    #[error("not found")]
    NotFound,
    #[error("this was changed somewhere else; reload and try again")]
    Conflict,
    #[error("request refused")]
    Forbidden,
    /// Another service failed. The message is safe to show.
    #[error("{0}")]
    Upstream(String),
    /// Alice Blue is set up, but today's login is missing or has ended.
    #[error("Log in to Alice Blue for today, under Settings.")]
    LoginNeeded,
    #[error("database error: {0}")]
    Db(#[from] rusqlite::Error),
    #[error("internal error: {0}")]
    Internal(String),
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        let (status, code) = match &self {
            Self::Invalid(_) => (StatusCode::UNPROCESSABLE_ENTITY, "invalid"),
            Self::BadRequest(_) => (StatusCode::BAD_REQUEST, "bad_request"),
            Self::NotFound => (StatusCode::NOT_FOUND, "not_found"),
            Self::Conflict => (StatusCode::CONFLICT, "conflict"),
            Self::Forbidden => (StatusCode::FORBIDDEN, "forbidden"),
            Self::Upstream(_) => (StatusCode::BAD_GATEWAY, "upstream"),
            Self::LoginNeeded => (StatusCode::UNAUTHORIZED, "login_needed"),
            Self::Db(_) | Self::Internal(_) => (StatusCode::INTERNAL_SERVER_ERROR, "internal"),
        };
        let message = if status == StatusCode::INTERNAL_SERVER_ERROR {
            tracing::error!(error = %self, "request failed");
            "Something went wrong. The server log has the details.".to_owned()
        } else {
            self.to_string()
        };
        let fields = match self {
            Self::Invalid(fields) => fields,
            _ => vec![],
        };
        (status, Json(json!({ "code": code, "message": message, "fields": fields }))).into_response()
    }
}
