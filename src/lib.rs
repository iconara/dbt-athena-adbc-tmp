//! An ADBC driver that wraps the Amazon Athena ADBC driver, and adds the
//! catalog and storage operations dbt needs, such as deleting a table's S3
//! data when the table is dropped.
//!
//! Every ADBC call is passed through to the Athena driver, except when a
//! statement has the [`OPTION_OPERATION`] option set: then the statement runs
//! that operation instead of its SQL, and returns its JSON result as one row
//! with one utf8 column, `result`. See `README.md` for the operations.

mod aws;
mod connection;
mod database;
mod driver;
mod error;
mod operations;
mod s3_location;
mod statement;

pub use connection::DbtConnection;
pub use database::DbtDatabase;
pub use driver::DbtDriver;
pub use statement::{DbtStatement, OPTION_OPERATION, OPTION_OPERATION_PAYLOAD};

// The entrypoint is left out of the unit-test build. No unit test calls it,
// and because it is `#[no_mangle]`, the unit-test build and the library build
// that the integration tests link would export it under the same name with
// different coverage data, which makes llvm-cov warn about mismatched data.
#[cfg(not(test))]
mod ffi;
#[cfg(not(test))]
pub use ffi::AdbcDriverAthenaDbtInit;
