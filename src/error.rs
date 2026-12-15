use adbc_core::error::{Error, Status};

pub(crate) fn invalid_arguments(message: impl Into<String>) -> Error {
    Error::with_message_and_status(message, Status::InvalidArguments)
}

pub(crate) fn invalid_state(message: impl Into<String>) -> Error {
    Error::with_message_and_status(message, Status::InvalidState)
}

pub(crate) fn internal(message: impl Into<String>) -> Error {
    Error::with_message_and_status(message, Status::Internal)
}

pub(crate) fn io(message: impl Into<String>) -> Error {
    Error::with_message_and_status(message, Status::IO)
}

/// An error from an AWS SDK call, with the whole error chain in the message.
pub(crate) fn aws<E: std::error::Error>(context: &str, err: E) -> Error {
    io(format!(
        "{context}: {}",
        aws_sdk_glue::error::DisplayErrorContext(err)
    ))
}
