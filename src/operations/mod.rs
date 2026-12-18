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

//! The dbt operations a statement runs in place of its SQL.
//!
//! Names and semantics follow dbt-athena's adapter methods, so that the dbt
//! engine maps them one-to-one.

mod clean_up_table;
mod expire_glue_table_versions;

use std::sync::Arc;

use adbc_core::error::Result;
use arrow_array::{RecordBatch, RecordBatchIterator, RecordBatchReader, StringArray};
use arrow_schema::{DataType, Field, Schema, SchemaRef};
use serde::de::DeserializeOwned;

use crate::aws::LazyAwsContext;
use driverbase::error::ErrorHelper as _;

use crate::error::ErrorHelper;

/// The name of the column that holds an operation's JSON result.
pub(crate) const RESULT_COLUMN: &str = "result";

/// Runs the operation `name` with its JSON `payload` and returns its JSON
/// result.
///
/// The payload is parsed before the AWS clients are created, so a malformed
/// payload fails without AWS.
pub(crate) fn run(name: &str, payload: &str, aws: &LazyAwsContext) -> Result<serde_json::Value> {
    match name {
        clean_up_table::NAME => {
            let payload = parse_payload(name, payload)?;
            aws.get()?
                .run(|clients| clean_up_table::run(clients, payload))
        }
        expire_glue_table_versions::NAME => {
            let payload = parse_payload(name, payload)?;
            aws.get()?
                .run(|clients| expire_glue_table_versions::run(clients, payload))
        }
        _ => Err(ErrorHelper::invalid_argument()
            .context("run a dbt operation")
            .format(format_args!("unknown operation {name:?}"))
            .to_adbc()),
    }
}

/// Deserializes an operation's payload.
pub(crate) fn parse_payload<T: DeserializeOwned>(name: &str, payload: &str) -> Result<T> {
    serde_json::from_str(payload).map_err(|err| {
        ErrorHelper::invalid_argument()
            .context(format!("parse the payload of {name}"))
            .message(err.to_string())
            .to_adbc()
    })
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
    let batch =
        RecordBatch::try_new(Arc::clone(&schema), vec![Arc::new(column)]).map_err(|err| {
            ErrorHelper::internal(driverbase::location!())
                .context("build the result of a dbt operation")
                .message(err.to_string())
                .to_adbc()
        })?;
    Ok(Box::new(RecordBatchIterator::new([Ok(batch)], schema)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use adbc_core::error::{Error, Status};
    use googletest::prelude::*;
    use serde_json::json;

    mod run {
        use super::*;

        #[gtest]
        fn rejects_an_unknown_operation() {
            let result = run("no_such_operation", "{}", &LazyAwsContext::new(None));

            assert_that!(
                result,
                err(all!(
                    field!(Error.status, eq(&Status::InvalidArguments)),
                    field!(
                        Error.message,
                        eq(
                            r#"[athena] could not run a dbt operation: unknown operation "no_such_operation""#
                        )
                    )
                ))
            );
        }

        #[gtest]
        fn rejects_a_malformed_payload() {
            let result = run(
                "clean_up_table",
                r#"{"table": 1}"#,
                &LazyAwsContext::new(None),
            );

            assert_that!(
                result,
                err(all!(
                    field!(Error.status, eq(&Status::InvalidArguments)),
                    field!(
                        Error.message,
                        starts_with("[athena] could not parse the payload of clean_up_table: ")
                    )
                ))
            );
        }

        #[gtest]
        fn parses_the_payload_before_creating_the_aws_clients() {
            let aws = LazyAwsContext::new(None);

            let _ = run("clean_up_table", r#"{"table": 1}"#, &aws);

            assert_that!(aws.is_created(), eq(false));
        }
    }

    mod result_reader {
        use super::*;

        #[gtest]
        fn returns_the_result_as_json_in_one_row() -> googletest::Result<()> {
            let mut reader = result_reader(&json!({"deleted_objects": 3})).or_fail()?;

            let batch = reader.next().or_fail()?.or_fail()?;
            let column = batch
                .column_by_name(RESULT_COLUMN)
                .and_then(|c| c.as_any().downcast_ref::<StringArray>())
                .or_fail()?;
            assert_that!(batch.num_rows(), eq(1));
            assert_that!(column.value(0), eq(r#"{"deleted_objects":3}"#));
            Ok(())
        }

        #[gtest]
        fn returns_a_single_batch() -> googletest::Result<()> {
            let mut reader = result_reader(&json!({})).or_fail()?;

            let _ = reader.next();

            assert_that!(reader.next(), none());
            Ok(())
        }
    }
}
