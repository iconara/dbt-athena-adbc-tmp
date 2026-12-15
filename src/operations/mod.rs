//! The dbt operations a statement runs in place of its SQL.

use std::sync::Arc;

use adbc_core::error::Result;
use arrow_array::{RecordBatch, RecordBatchIterator, RecordBatchReader, StringArray};
use arrow_schema::{DataType, Field, Schema, SchemaRef};
use serde::de::DeserializeOwned;

use crate::error::{internal, invalid_arguments};

/// The name of the column that holds an operation's JSON result.
pub(crate) const RESULT_COLUMN: &str = "result";

/// Runs the operation `name` with its JSON `payload` and returns its JSON
/// result.
pub(crate) fn run(name: &str, payload: &str) -> Result<serde_json::Value> {
    let _ = payload;
    Err(invalid_arguments(format!(
        "unknown dbt operation: {name:?}"
    )))
}

/// Deserializes an operation's payload.
#[allow(dead_code)]
pub(crate) fn parse_payload<T: DeserializeOwned>(name: &str, payload: &str) -> Result<T> {
    serde_json::from_str(payload)
        .map_err(|err| invalid_arguments(format!("invalid payload for {name}: {err}")))
}

/// The schema of an operation's result: one non-null utf8 column.
pub(crate) fn result_schema() -> SchemaRef {
    Arc::new(Schema::new(vec![Field::new(
        RESULT_COLUMN,
        DataType::Utf8,
        false,
    )]))
}

/// An operation's result as a reader of one batch with one row.
pub(crate) fn result_reader(
    result: &serde_json::Value,
) -> Result<Box<dyn RecordBatchReader + Send + 'static>> {
    let schema = result_schema();
    let column = StringArray::from(vec![result.to_string()]);
    let batch = RecordBatch::try_new(Arc::clone(&schema), vec![Arc::new(column)])
        .map_err(|err| internal(format!("could not build the result: {err}")))?;
    Ok(Box::new(RecordBatchIterator::new([Ok(batch)], schema)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use googletest::prelude::*;
    use serde_json::json;

    #[gtest]
    fn rejects_an_unknown_operation() {
        let error = run("no_such_operation", "{}").unwrap_err();

        expect_that!(error.status, eq(adbc_core::error::Status::InvalidArguments));
        expect_that!(error.message, contains_substring("no_such_operation"));
    }

    #[gtest]
    fn returns_the_result_as_one_json_row() -> googletest::Result<()> {
        let mut reader = result_reader(&json!({"deleted_objects": 3})).or_fail()?;

        let batch = reader.next().or_fail()?.or_fail()?;
        expect_that!(batch.num_rows(), eq(1));
        let column = batch
            .column_by_name(RESULT_COLUMN)
            .and_then(|c| c.as_any().downcast_ref::<StringArray>())
            .or_fail()?;
        expect_that!(column.value(0), eq(r#"{"deleted_objects":3}"#));
        expect_that!(reader.next(), none());
        Ok(())
    }
}
