//! An ADBC driver that wraps the Amazon Athena ADBC driver, so that the
//! catalog and storage operations dbt needs can be added on top of it.
//!
//! Every ADBC call is passed through to the Athena driver.

mod connection;
mod database;
mod driver;
mod error;
mod statement;

pub use connection::DbtConnection;
pub use database::DbtDatabase;
pub use driver::DbtDriver;
pub use statement::DbtStatement;

use adbc_core::error::AdbcStatusCode;
use adbc_core::options::AdbcVersion;
use adbc_ffi::{FFI_AdbcDriver, FFI_AdbcError, FFIDriver};

/// The driver's entrypoint.
///
/// This does what `adbc_ffi::export_driver!` generates, except for the
/// `AdbcDriverInit` fallback symbol: the wrapped Athena driver already defines
/// one, and a second definition would not link.
///
/// # Safety
///
/// `driver` must point to memory large enough for an `AdbcDriver`, and `error`
/// must be null or point to a valid `AdbcError`.
#[allow(non_snake_case)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn AdbcDriverAthenaDbtInit(
    version: std::os::raw::c_int,
    driver: *mut std::os::raw::c_void,
    error: *mut FFI_AdbcError,
) -> AdbcStatusCode {
    let version = adbc_ffi::check_err!(AdbcVersion::try_from(version), error);
    if version != AdbcVersion::V110 {
        let err = adbc_core::error::Error::with_message_and_status(
            format!(
                "Unsupported ADBC version: got={version:?} expected={:?}",
                AdbcVersion::V110
            ),
            adbc_core::error::Status::NotImplemented,
        );
        adbc_ffi::check_err!(Err(err), error);
    }
    adbc_ffi::check_not_null!(driver, error);
    let ffi_driver = <DbtDriver as FFIDriver>::ffi_driver();
    // SAFETY: the caller guarantees `driver` points to an `AdbcDriver`.
    unsafe { std::ptr::write_unaligned(driver as *mut FFI_AdbcDriver, ffi_driver) };
    adbc_core::constants::ADBC_STATUS_OK
}
