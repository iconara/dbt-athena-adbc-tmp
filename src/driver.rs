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
        let inner = match self.inner.take() {
            Some(inner) => inner,
            None => {
                let init: FFI_AdbcDriverInitFunc = adbc_driver_athena::AdbcDriverAthenaInit;
                ManagedDriver::load_static(&init, AdbcVersion::V110)?
            }
        };
        Ok(self.inner.insert(inner))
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
