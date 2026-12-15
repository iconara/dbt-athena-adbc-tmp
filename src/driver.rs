use adbc_core::Driver;
use adbc_core::error::Result;
use adbc_core::options::{AdbcVersion, OptionDatabase, OptionValue};
use adbc_driver_manager::ManagedDriver;
use adbc_ffi::FFI_AdbcDriverInitFunc;

use crate::database::DbtDatabase;

/// The wrapper driver. It loads the Athena driver in-process through its C
/// entrypoint, since the Athena driver exposes no Rust API.
#[derive(Default)]
pub struct DbtDriver {
    inner: Option<ManagedDriver>,
}

impl DbtDriver {
    fn inner(&mut self) -> Result<&mut ManagedDriver> {
        if self.inner.is_none() {
            let init: FFI_AdbcDriverInitFunc = adbc_driver_athena::AdbcDriverAthenaInit;
            self.inner = Some(ManagedDriver::load_static(&init, AdbcVersion::V110)?);
        }
        // Set above when it was missing.
        self.inner
            .as_mut()
            .ok_or_else(|| crate::error::internal("the Athena driver is not loaded"))
    }
}

impl Driver for DbtDriver {
    type DatabaseType = DbtDatabase;

    fn new_database(&mut self) -> Result<Self::DatabaseType> {
        self.new_database_with_opts(vec![])
    }

    fn new_database_with_opts(
        &mut self,
        opts: impl IntoIterator<Item = (OptionDatabase, OptionValue)>,
    ) -> Result<Self::DatabaseType> {
        Ok(DbtDatabase::new(
            self.inner()?.new_database_with_opts(opts)?,
        ))
    }
}
