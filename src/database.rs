use adbc_core::error::Result;
use adbc_core::options::{OptionConnection, OptionDatabase, OptionValue};
use adbc_core::{Database, Optionable};
use adbc_driver_manager::ManagedDatabase;

use crate::connection::DbtConnection;

pub struct DbtDatabase {
    inner: ManagedDatabase,
}

impl DbtDatabase {
    pub(crate) fn new(inner: ManagedDatabase) -> Self {
        Self { inner }
    }
}

impl Optionable for DbtDatabase {
    type Option = OptionDatabase;

    fn set_option(&mut self, key: Self::Option, value: OptionValue) -> Result<()> {
        self.inner.set_option(key, value)
    }

    fn get_option_string(&self, key: Self::Option) -> Result<String> {
        self.inner.get_option_string(key)
    }

    fn get_option_bytes(&self, key: Self::Option) -> Result<Vec<u8>> {
        self.inner.get_option_bytes(key)
    }

    fn get_option_int(&self, key: Self::Option) -> Result<i64> {
        self.inner.get_option_int(key)
    }

    fn get_option_double(&self, key: Self::Option) -> Result<f64> {
        self.inner.get_option_double(key)
    }
}

impl Database for DbtDatabase {
    type ConnectionType = DbtConnection;

    fn new_connection(&self) -> Result<Self::ConnectionType> {
        self.new_connection_with_opts(vec![])
    }

    fn new_connection_with_opts(
        &self,
        opts: impl IntoIterator<Item = (OptionConnection, OptionValue)>,
    ) -> Result<Self::ConnectionType> {
        Ok(DbtConnection::new(
            self.inner.new_connection_with_opts(opts)?,
        ))
    }
}
