use adbc_core::error::Result;
use adbc_core::options::{OptionStatement, OptionValue};
use adbc_core::{Optionable, PartitionedResult, Statement};
use adbc_driver_manager::ManagedStatement;
use arrow_array::{RecordBatch, RecordBatchReader};
use arrow_schema::Schema;

pub struct DbtStatement {
    inner: ManagedStatement,
}

impl DbtStatement {
    pub(crate) fn new(inner: ManagedStatement) -> Self {
        Self { inner }
    }
}

impl Optionable for DbtStatement {
    type Option = OptionStatement;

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

impl Statement for DbtStatement {
    fn bind(&mut self, batch: RecordBatch) -> Result<()> {
        self.inner.bind(batch)
    }

    fn bind_stream(&mut self, reader: Box<dyn RecordBatchReader + Send>) -> Result<()> {
        self.inner.bind_stream(reader)
    }

    fn execute(&mut self) -> Result<Box<dyn RecordBatchReader + Send + 'static>> {
        self.inner.execute()
    }

    fn execute_update(&mut self) -> Result<Option<i64>> {
        self.inner.execute_update()
    }

    fn execute_schema(&mut self) -> Result<Schema> {
        self.inner.execute_schema()
    }

    fn execute_partitions(&mut self) -> Result<PartitionedResult> {
        self.inner.execute_partitions()
    }

    fn get_parameter_schema(&self) -> Result<Schema> {
        self.inner.get_parameter_schema()
    }

    fn prepare(&mut self) -> Result<()> {
        self.inner.prepare()
    }

    fn set_sql_query(&mut self, query: impl AsRef<str>) -> Result<()> {
        self.inner.set_sql_query(query)
    }

    fn set_substrait_plan(&mut self, plan: impl AsRef<[u8]>) -> Result<()> {
        self.inner.set_substrait_plan(plan)
    }

    fn cancel(&mut self) -> Result<()> {
        self.inner.cancel()
    }
}
