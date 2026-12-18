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

//! The C entrypoint a driver manager loads.

use adbc_core::error::AdbcStatusCode;
use adbc_core::options::AdbcVersion;
use adbc_ffi::{FFI_AdbcDriver, FFI_AdbcError, FFIDriver};

use crate::DbtDriver;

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
