use adbc_core::error::{Error, Status};

pub(crate) fn internal(message: impl Into<String>) -> Error {
    Error::with_message_and_status(message, Status::Internal)
}
