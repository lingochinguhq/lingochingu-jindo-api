use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use thiserror::Error;
use tracing::error;

use crate::domain::models::{ApiErrorDetail, ApiErrorResponse};

/// Unified API error type mapped cleanly onto the exact Jindo error JSON envelope.
#[derive(Debug, Error)]
pub enum ApiError {
    #[error("unsupported language pair: {source_lang} -> {target_lang}")]
    UnsupportedLanguagePair {
        request_id: String,
        source_lang: String,
        target_lang: String,
    },

    #[error("unauthorized: {message}")]
    Unauthorized { request_id: String, message: String },

    #[error("invalid request: {message}")]
    InvalidRequest { request_id: String, message: String },

    #[error("payload too large: {message}")]
    PayloadTooLarge { request_id: String, message: String },

    #[error("external service error: {message}")]
    ExternalService {
        request_id: String,
        message: String,
        fallback_available: bool,
    },

    #[error("request timed out")]
    Timeout { request_id: String },

    #[error("internal server error")]
    Internal {
        request_id: String,
        #[source]
        source: anyhow::Error,
    },
}

impl ApiError {
    pub fn request_id(&self) -> &str {
        match self {
            Self::Unauthorized { request_id, .. }
            | Self::UnsupportedLanguagePair { request_id, .. }
            | Self::InvalidRequest { request_id, .. }
            | Self::PayloadTooLarge { request_id, .. }
            | Self::ExternalService { request_id, .. }
            | Self::Timeout { request_id }
            | Self::Internal { request_id, .. } => request_id,
        }
    }

    pub fn status_code(&self) -> StatusCode {
        match self {
            Self::Unauthorized { .. } => StatusCode::UNAUTHORIZED,
            Self::UnsupportedLanguagePair { .. } | Self::InvalidRequest { .. } => {
                StatusCode::BAD_REQUEST
            }
            Self::PayloadTooLarge { .. } => StatusCode::PAYLOAD_TOO_LARGE,
            Self::ExternalService { .. } => StatusCode::BAD_GATEWAY,
            Self::Timeout { .. } => StatusCode::GATEWAY_TIMEOUT,
            Self::Internal { .. } => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }

    pub fn code(&self) -> &'static str {
        match self {
            Self::Unauthorized { .. } => "UNAUTHORIZED",
            Self::UnsupportedLanguagePair { .. } => "UNSUPPORTED_LANGUAGE_PAIR",
            Self::InvalidRequest { .. } => "INVALID_REQUEST",
            Self::PayloadTooLarge { .. } => "PAYLOAD_TOO_LARGE",
            Self::ExternalService { .. } => "EXTERNAL_SERVICE_ERROR",
            Self::Timeout { .. } => "REQUEST_TIMEOUT",
            Self::Internal { .. } => "INTERNAL_ERROR",
        }
    }

    pub fn fallback_available(&self) -> bool {
        match self {
            Self::ExternalService {
                fallback_available, ..
            } => *fallback_available,
            Self::Timeout { .. } => true,
            Self::Unauthorized { .. }
            | Self::UnsupportedLanguagePair { .. }
            | Self::InvalidRequest { .. }
            | Self::PayloadTooLarge { .. }
            | Self::Internal { .. } => false,
        }
    }

    pub fn client_message(&self) -> String {
        match self {
            Self::UnsupportedLanguagePair {
                source_lang,
                target_lang,
            ..
            } => format!(
                "Language pair '{source_lang}' -> '{target_lang}' is not supported in Jindo beta. Supported pairs are bidirectional English (en) <-> zh, ko, ja, es, fr, ar, de."
            ),
            Self::Unauthorized { message, .. } => message.clone(),
            Self::InvalidRequest { message, .. } => message.clone(),
            Self::PayloadTooLarge { message, .. } => message.clone(),
            Self::ExternalService { message, .. } => message.clone(),
            Self::Timeout { .. } => "Translation pipeline timed out before completion.".to_string(),
            Self::Internal { .. } => {
                "An unexpected internal error occurred while processing the translation.".to_string()
            }
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let status = self.status_code();
        if let Self::Internal {
            ref request_id,
            ref source,
        } = self
        {
            error!(
                request_id = %request_id,
                error = ?source,
                "Internal error while handling request"
            );
        }

        let body = ApiErrorResponse {
            success: false,
            request_id: self.request_id().to_string(),
            error: ApiErrorDetail {
                code: self.code().to_string(),
                message: self.client_message(),
                fallback_available: self.fallback_available(),
            },
        };

        (status, Json(body)).into_response()
    }
}
