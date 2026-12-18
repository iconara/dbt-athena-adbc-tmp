// Copyright (c) 2026 ADBC Drivers Contributors
//
// Licensed under the Apache License, Version 2.0 (the "License");
// you may not use this file except in compliance with the License.
// You may obtain a copy of the License at
//
//         http://www.apache.org/licenses/LICENSE-2.0
//
// Unless required by applicable law or agreed to in writing, software
// distributed under the License is distributed on an "AS IS" BASIS,
// WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
// See the License for the specific language governing permissions and
// limitations under the License.

//! Errors in the form the Athena driver produces them:
//! `[athena] could not <context>: <message>`.
//!
//! The AWS SDK error conversion follows the Athena driver's
//! (adbc-drivers/amazon-athena, `rust/src/error.rs`), with the Glue error
//! codes added.

use adbc_core::error::Status;
use aws_credential_types::provider::error::{CredentialsError, TokenError};
use aws_smithy_json::deserialize::error::DeserializeError;
use aws_smithy_runtime_api::client::result::SdkError;
use aws_smithy_types::error::display::DisplayErrorContext;
use aws_smithy_types::error::metadata::ProvideErrorMetadata;

#[derive(Clone, Copy, Debug)]
pub(crate) struct ErrorHelper {}

impl driverbase::error::ErrorHelper for ErrorHelper {
    const NAME: &'static str = "athena";
}

impl ErrorHelper {
    /// Converts an AWS SDK [`SdkError`] into a driver error with a status
    /// inferred from the error and a human-readable message.
    ///
    /// Call `.context("verb phrase")` on the result to add context, then
    /// `.to_adbc()` to convert it to an ADBC error:
    ///
    /// ```rust,ignore
    /// ErrorHelper::from_aws(e).context("get table analytics.orders").to_adbc()
    /// ```
    pub(crate) fn from_aws<E, R>(e: SdkError<E, R>) -> driverbase::error::Error<Self>
    where
        E: std::error::Error + ProvideErrorMetadata + Send + Sync + 'static,
        R: std::fmt::Debug + Send + Sync + 'static,
    {
        use driverbase::error::ErrorHelper as EH;

        let (status, message) = match &e {
            SdkError::ConstructionFailure(_) => (
                Status::InvalidArguments,
                format!("{}", DisplayErrorContext(&e)),
            ),
            SdkError::TimeoutError(_) => (Status::Timeout, format!("{}", DisplayErrorContext(&e))),
            SdkError::DispatchFailure(d) => {
                let status = match d.as_connector_error() {
                    Some(conn) if conn.is_timeout() => Status::Timeout,
                    Some(conn) if conn.is_user() => Status::InvalidArguments,
                    Some(conn) if conn.is_io() => Status::IO,
                    Some(conn) => classify_error_chain(conn as &(dyn std::error::Error + 'static))
                        .unwrap_or(Status::Unknown),
                    None => Status::Unknown,
                };
                (status, format!("{}", DisplayErrorContext(&e)))
            }
            SdkError::ResponseError(_) => {
                (Status::Internal, format!("{}", DisplayErrorContext(&e)))
            }
            SdkError::ServiceError(s) => (
                classify_service_error(s.err()),
                format_service_error(s.err()),
            ),
            _ => (Status::Unknown, format!("{}", DisplayErrorContext(&e))),
        };

        <Self as EH>::status(status).message(message)
    }
}

/// The status of an AWS error code, or `None` for codes with no specific
/// status.
pub(crate) fn status_for_error_code(code: Option<&str>) -> Option<Status> {
    match code {
        Some(
            "InvalidRequestException"
            | "InvalidRequest"
            | "InvalidInputException"
            | "MalformedQueryException"
            | "EncryptionTypeMismatch"
            | "InvalidWriteOffset",
        ) => Some(Status::InvalidArguments),
        Some("InternalServerException" | "InternalServiceException" | "InternalError") => {
            Some(Status::Internal)
        }
        Some(
            "TooManyRequestsException"
            | "TooManyParts"
            | "ThrottlingException"
            | "SlowDown"
            | "OperationTimeoutException",
        ) => Some(Status::IO),
        Some("AccessDenied" | "AccessDeniedException") => Some(Status::Unauthorized),
        Some(
            "ResourceNotFoundException" | "EntityNotFoundException" | "NoSuchBucket" | "NoSuchKey",
        ) => Some(Status::NotFound),
        Some(
            "UnrecognizedClientException"
            | "InvalidClientTokenId"
            | "ExpiredTokenException"
            | "ExpiredToken"
            | "AuthFailure"
            | "InvalidSignatureException"
            | "SignatureDoesNotMatch",
        ) => Some(Status::Unauthenticated),
        _ => None,
    }
}

fn classify_service_error<E>(err: &E) -> Status
where
    E: ProvideErrorMetadata + std::error::Error + 'static,
{
    status_for_error_code(err.code())
        .or_else(|| classify_error_chain(err))
        .unwrap_or(Status::Unknown)
}

/// Formats a service error as `"ErrorCode: message (request ID: ...)"`,
/// without the raw HTTP response details [`DisplayErrorContext`] includes.
fn format_service_error<E>(err: &E) -> String
where
    E: ProvideErrorMetadata + std::error::Error + 'static,
{
    let code = err.code().unwrap_or("unknown error");
    let msg = err
        .message()
        .map(str::to_owned)
        .or_else(|| format_deserialize_error(err))
        .unwrap_or_else(|| "(no message)".to_string());
    match err.meta().extra("aws_request_id") {
        Some(request_id) => format!("{code}: {msg} (request ID: {request_id})"),
        None => format!("{code}: {msg}"),
    }
}

fn format_deserialize_error(err: &(dyn std::error::Error + 'static)) -> Option<String> {
    let mut current = err.source();
    while let Some(source) = current {
        if let Some(err) = source.downcast_ref::<DeserializeError>() {
            return Some(format!(
                "{err} (this is a problem with the driver or SDK, please file a bug report)"
            ));
        }
        current = source.source();
    }
    None
}

/// Walks the error's source chain for a [`CredentialsError`] or
/// [`TokenError`] and returns the status that describes it.
fn classify_error_chain(err: &(dyn std::error::Error + 'static)) -> Option<Status> {
    let mut current: &(dyn std::error::Error + 'static) = err;
    loop {
        if let Some(cred_err) = current.downcast_ref::<CredentialsError>() {
            return Some(match cred_err {
                CredentialsError::ProviderTimedOut(_) => Status::Timeout,
                CredentialsError::InvalidConfiguration(_) => Status::InvalidArguments,
                _ => Status::Unauthenticated,
            });
        }
        if let Some(token_err) = current.downcast_ref::<TokenError>() {
            return Some(match token_err {
                TokenError::ProviderTimedOut(_) => Status::Timeout,
                TokenError::InvalidConfiguration(_) => Status::InvalidArguments,
                _ => Status::Unauthenticated,
            });
        }
        if current.downcast_ref::<DeserializeError>().is_some() {
            return Some(Status::Internal);
        }
        current = current.source()?;
    }
}
