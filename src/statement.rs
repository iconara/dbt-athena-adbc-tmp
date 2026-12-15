use std::sync::Arc;

use adbc_core::error::Result;
use adbc_core::options::{OptionStatement, OptionValue};
use adbc_core::{Optionable, PartitionedResult, Statement};
use adbc_driver_manager::ManagedStatement;
use arrow_array::{RecordBatch, RecordBatchReader};
use arrow_schema::Schema;

use crate::aws::LazyAwsContext;
use driverbase::error::ErrorHelper as _;

use crate::error::ErrorHelper;
use crate::operations;

/// The statement option that selects a dbt operation, run in place of the
/// statement's SQL. An empty value clears it.
pub const OPTION_OPERATION: &str = "athena.dbt.operation";

/// The statement option that holds the operation's JSON payload; `{}` when
/// unset.
pub const OPTION_OPERATION_PAYLOAD: &str = "athena.dbt.operation.payload";

/// The operation options of a statement, kept apart from the statement so
/// they can be tested without a connection.
#[derive(Debug, Default)]
pub(crate) struct OperationOptions {
    operation: Option<String>,
    payload: Option<String>,
}

impl OperationOptions {
    /// Takes the option if it is one of the operation options.
    pub(crate) fn try_set(
        &mut self,
        option: &OptionStatement,
        value: &OptionValue,
    ) -> Result<bool> {
        let OptionStatement::Other(key) = option else {
            return Ok(false);
        };
        let slot = match key.as_str() {
            OPTION_OPERATION => &mut self.operation,
            OPTION_OPERATION_PAYLOAD => &mut self.payload,
            _ => return Ok(false),
        };
        let value = ErrorHelper::option_as_string(option, value).map_err(|e| e.to_adbc())?;
        *slot = Some(value.to_string()).filter(|v| !v.is_empty());
        Ok(true)
    }

    /// The value of an operation option, or `None` for other options.
    pub(crate) fn try_get(&self, option: &OptionStatement) -> Option<Result<String>> {
        let OptionStatement::Other(key) = option else {
            return None;
        };
        let value = match key.as_str() {
            OPTION_OPERATION => &self.operation,
            OPTION_OPERATION_PAYLOAD => &self.payload,
            _ => return None,
        };
        Some(
            value
                .clone()
                .ok_or_else(|| ErrorHelper::get_unknown_option(option).to_adbc()),
        )
    }

    /// The selected operation and its payload, if an operation is set.
    pub(crate) fn selected(&self) -> Option<(&str, &str)> {
        let operation = self.operation.as_deref()?;
        Some((operation, self.payload.as_deref().unwrap_or("{}")))
    }
}

pub struct DbtStatement {
    inner: ManagedStatement,
    operation: OperationOptions,
    aws: Arc<LazyAwsContext>,
}

impl DbtStatement {
    pub(crate) fn new(inner: ManagedStatement, aws: Arc<LazyAwsContext>) -> Self {
        Self {
            inner,
            operation: OperationOptions::default(),
            aws,
        }
    }

    fn run_operation(&self) -> Option<Result<serde_json::Value>> {
        let (name, payload) = self.operation.selected()?;
        Some(operations::run(name, payload, &self.aws))
    }
}

impl Optionable for DbtStatement {
    type Option = OptionStatement;

    fn set_option(&mut self, key: Self::Option, value: OptionValue) -> Result<()> {
        if self.operation.try_set(&key, &value)? {
            return Ok(());
        }
        self.inner.set_option(key, value)
    }

    fn get_option_string(&self, key: Self::Option) -> Result<String> {
        if let Some(value) = self.operation.try_get(&key) {
            return value;
        }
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
        match self.run_operation() {
            Some(result) => operations::result_reader(&result?),
            None => self.inner.execute(),
        }
    }

    fn execute_update(&mut self) -> Result<Option<i64>> {
        match self.run_operation() {
            // An operation affects no rows of a result set.
            Some(result) => result.map(|_| None),
            None => self.inner.execute_update(),
        }
    }

    fn execute_schema(&mut self) -> Result<Schema> {
        if self.operation.selected().is_some() {
            return Ok(operations::result_schema().as_ref().clone());
        }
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

#[cfg(test)]
mod tests {
    use super::*;
    use googletest::prelude::*;
    use rstest::rstest;

    fn other(key: &str) -> OptionStatement {
        OptionStatement::Other(key.into())
    }

    fn string(value: &str) -> OptionValue {
        OptionValue::String(value.into())
    }

    #[gtest]
    fn selects_nothing_by_default() {
        expect_that!(OperationOptions::default().selected(), none());
    }

    #[gtest]
    fn selects_the_operation_with_its_payload() -> googletest::Result<()> {
        let mut options = OperationOptions::default();
        options
            .try_set(&other(OPTION_OPERATION), &string("clean_up_table"))
            .or_fail()?;
        options
            .try_set(&other(OPTION_OPERATION_PAYLOAD), &string(r#"{"a":1}"#))
            .or_fail()?;

        expect_that!(
            options.selected(),
            some((eq("clean_up_table"), eq(r#"{"a":1}"#)))
        );
        Ok(())
    }

    #[gtest]
    fn defaults_the_payload_to_an_empty_object() -> googletest::Result<()> {
        let mut options = OperationOptions::default();
        options
            .try_set(&other(OPTION_OPERATION), &string("clean_up_table"))
            .or_fail()?;

        expect_that!(options.selected(), some((anything(), eq("{}"))));
        Ok(())
    }

    #[gtest]
    fn an_empty_value_clears_the_operation() -> googletest::Result<()> {
        let mut options = OperationOptions::default();
        options
            .try_set(&other(OPTION_OPERATION), &string("clean_up_table"))
            .or_fail()?;
        options
            .try_set(&other(OPTION_OPERATION), &string(""))
            .or_fail()?;

        expect_that!(options.selected(), none());
        expect_that!(
            options.try_get(&other(OPTION_OPERATION)),
            some(err(anything()))
        );
        Ok(())
    }

    #[gtest]
    fn reads_back_the_options() -> googletest::Result<()> {
        let mut options = OperationOptions::default();
        options
            .try_set(&other(OPTION_OPERATION), &string("clean_up_table"))
            .or_fail()?;

        expect_that!(
            options.try_get(&other(OPTION_OPERATION)),
            some(ok(eq("clean_up_table")))
        );
        Ok(())
    }

    #[rstest]
    #[case::sql_option(other("athena.statement.output_location"))]
    #[case::standard_option(OptionStatement::IngestMode)]
    #[gtest]
    fn leaves_other_options_to_the_athena_driver(
        #[case] key: OptionStatement,
    ) -> googletest::Result<()> {
        let mut options = OperationOptions::default();

        expect_that!(options.try_set(&key, &string("x")), ok(eq(&false)));
        expect_that!(options.try_get(&key), none());
        Ok(())
    }

    #[gtest]
    fn rejects_a_non_string_value() {
        let mut options = OperationOptions::default();

        expect_that!(
            options.try_set(&other(OPTION_OPERATION), &OptionValue::Int(1)),
            err(anything())
        );
    }
}
