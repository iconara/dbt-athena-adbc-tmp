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
