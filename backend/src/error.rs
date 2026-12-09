//! One error type for every handler, rendered as a friendly JSON message.

use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use shared::api::ApiError;

#[derive(Debug, thiserror::Error)]
pub enum AppError {
    #[error("{0}")]
    NotFound(String),
    #[error("{0}")]
    BadRequest(String),
    #[error("{0}")]
    Forbidden(String),
    #[error("{0}")]
    Unauthorized(String),
    #[error("{0}")]
    TooMany(String),
    /// A stale edit or a duplicate: reload, or open the existing record.
    #[error("{0}")]
    Conflict(String),
    /// A stored value this version can't read (`convert::unreadable`).
    #[error("{0}")]
    Unreadable(String),
    #[error("database error: {0}")]
    Db(#[from] sea_orm::DbErr),
    #[error("{0}")]
    Internal(#[from] anyhow::Error),
}

pub type AppResult<T> = Result<T, AppError>;

impl AppError {
    pub fn not_found(what: &str) -> Self {
        AppError::NotFound(format!("We couldn't find that {what}. It may have been removed."))
    }
    pub fn bad(msg: impl Into<String>) -> Self {
        AppError::BadRequest(msg.into())
    }
    pub fn forbidden(msg: impl Into<String>) -> Self {
        AppError::Forbidden(msg.into())
    }
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        let (status, message) = match &self {
            AppError::NotFound(m) => (StatusCode::NOT_FOUND, m.clone()),
            AppError::BadRequest(m) => (StatusCode::BAD_REQUEST, m.clone()),
            AppError::Forbidden(m) => (StatusCode::FORBIDDEN, m.clone()),
            AppError::Unauthorized(m) => (StatusCode::UNAUTHORIZED, m.clone()),
            AppError::TooMany(m) => (StatusCode::TOO_MANY_REQUESTS, m.clone()),
            AppError::Conflict(m) => (StatusCode::CONFLICT, m.clone()),
            AppError::Unreadable(m) => {
                tracing::error!(error = %m, "unreadable record");
                (StatusCode::INTERNAL_SERVER_ERROR, m.clone())
            }
            AppError::Db(e) if nul_in_text(e) => (StatusCode::BAD_REQUEST, "Text can't contain a NUL character.".into()),
            AppError::Db(e) => {
                tracing::error!(error = %e, "database error");
                (StatusCode::INTERNAL_SERVER_ERROR, "Something went wrong saving or loading data. Please try again.".into())
            }
            AppError::Internal(e) => {
                tracing::error!(error = %e, "internal error");
                (StatusCode::INTERNAL_SERVER_ERROR, "Something went wrong on our side. Please try again.".into())
            }
        };
        (status, Json(ApiError { message })).into_response()
    }
}

/// Postgres refuses a NUL byte in text (SQLSTATE 22021): the request's fault, not the server's.
fn nul_in_text(e: &sea_orm::DbErr) -> bool {
    use sea_orm::{sqlx, DbErr, RuntimeErr};
    match e {
        DbErr::Exec(RuntimeErr::SqlxError(sqlx::Error::Database(d))) | DbErr::Query(RuntimeErr::SqlxError(sqlx::Error::Database(d))) => {
            d.code().as_deref() == Some("22021")
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sea_orm::{ConnectionTrait, DbBackend, Statement};

    #[tokio::test]
    async fn a_nul_byte_in_text_is_a_bad_request_and_other_database_errors_stay_500() {
        let Some(db) = crate::testdb::connect().await else { return };
        let nul = db.query_one(Statement::from_sql_and_values(DbBackend::Postgres, "SELECT $1::text", ["a\0b".into()])).await.unwrap_err();
        assert_eq!(AppError::from(nul).into_response().status(), StatusCode::BAD_REQUEST);
        let other = db.query_one(Statement::from_string(DbBackend::Postgres, "SELECT * FROM no_such_table")).await.unwrap_err();
        assert_eq!(AppError::from(other).into_response().status(), StatusCode::INTERNAL_SERVER_ERROR);
    }
}
