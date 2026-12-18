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

//! `clean_up_table`: deletes the S3 data of a table that is about to be
//! dropped, as dbt-athena's `clean_up_table` does before `DROP TABLE`.
//! Dropping a Hive table in Athena leaves its files in S3.
//!
//! Payload: `{"catalog_id"?, "database", "table"}`.
//! Result: `{"table_found", "location", "deleted_objects"}`. A missing table,
//! or one without a location (a view), deletes nothing.

use adbc_core::error::Result;
use serde::Deserialize;
use serde_json::json;

use crate::aws::{AwsClients, delete_prefix};
use crate::error::ErrorHelper;
use crate::s3_location::S3Location;

pub(crate) const NAME: &str = "clean_up_table";

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Payload {
    #[serde(default)]
    catalog_id: Option<String>,
    database: String,
    table: String,
}

pub(crate) async fn run(clients: AwsClients, payload: Payload) -> Result<serde_json::Value> {
    let response = clients
        .glue
        .get_table()
        .set_catalog_id(payload.catalog_id.clone())
        .database_name(&payload.database)
        .name(&payload.table)
        .send()
        .await;
    let table = match response {
        Ok(output) => output.table,
        Err(err)
            if err
                .as_service_error()
                .is_some_and(|e| e.is_entity_not_found_exception()) =>
        {
            None
        }
        Err(err) => {
            return Err(ErrorHelper::from_aws(err)
                .context(format!("get table {}.{}", payload.database, payload.table))
                .to_adbc());
        }
    };
    let table = match table {
        Some(table) => table,
        None => {
            return Ok(json!({"table_found": false, "location": null, "deleted_objects": 0}));
        }
    };
    let location = table
        .storage_descriptor()
        .and_then(|sd| sd.location())
        .filter(|location| !location.is_empty());
    let location = match location {
        Some(location) => location,
        None => {
            return Ok(json!({"table_found": true, "location": null, "deleted_objects": 0}));
        }
    };
    let deleted = delete_prefix(&clients.s3, &S3Location::parse(location)?).await?;
    Ok(json!({"table_found": true, "location": location, "deleted_objects": deleted}))
}

#[cfg(test)]
mod tests {
    use super::*;
    use adbc_core::error::{Error, Status};
    use aws_sdk_glue::operation::get_table::{GetTableError, GetTableOutput};
    use aws_sdk_glue::types::{StorageDescriptor, Table};
    use aws_sdk_s3::operation::delete_objects::DeleteObjectsOutput;
    use aws_sdk_s3::operation::list_objects_v2::ListObjectsV2Output;
    use aws_sdk_s3::types::Object;
    use aws_smithy_mocks::{RuleMode, mock, mock_client};
    use googletest::prelude::*;

    fn payload() -> Payload {
        Payload {
            catalog_id: None,
            database: "analytics".into(),
            table: "orders".into(),
        }
    }

    fn table_at(location: &str) -> GetTableOutput {
        GetTableOutput::builder()
            .table(
                Table::builder()
                    .name("orders")
                    .storage_descriptor(StorageDescriptor::builder().location(location).build())
                    .build()
                    .expect("a valid table"),
            )
            .build()
    }

    /// Clients where Glue answers `GetTable` with `get_table`, and S3 has no
    /// rules, so any S3 call fails.
    fn clients_without_s3(get_table: &aws_smithy_mocks::Rule) -> AwsClients {
        AwsClients {
            glue: mock_client!(aws_sdk_glue, [get_table]),
            s3: mock_client!(aws_sdk_s3, []),
        }
    }

    #[gtest]
    #[tokio::test]
    async fn deletes_the_objects_under_the_table_location() -> googletest::Result<()> {
        let get_table = mock!(aws_sdk_glue::Client::get_table)
            .match_requests(|r| {
                r.database_name() == Some("analytics") && r.name() == Some("orders")
            })
            .then_output(|| table_at("s3://bucket/tables/orders"));
        let list = mock!(aws_sdk_s3::Client::list_objects_v2)
            .match_requests(|r| {
                r.bucket() == Some("bucket") && r.prefix() == Some("tables/orders/")
            })
            .then_output(|| {
                ListObjectsV2Output::builder()
                    .contents(Object::builder().key("tables/orders/a.parquet").build())
                    .contents(Object::builder().key("tables/orders/b.parquet").build())
                    .build()
            });
        let delete = mock!(aws_sdk_s3::Client::delete_objects)
            .match_requests(|r| r.delete().is_some_and(|d| d.objects().len() == 2))
            .then_output(|| DeleteObjectsOutput::builder().build());
        let clients = AwsClients {
            glue: mock_client!(aws_sdk_glue, [&get_table]),
            s3: mock_client!(aws_sdk_s3, RuleMode::MatchAny, [&list, &delete]),
        };

        let result = run(clients, payload()).await.or_fail()?;

        assert_that!(
            result,
            eq(&json!({
                "table_found": true,
                "location": "s3://bucket/tables/orders",
                "deleted_objects": 2,
            }))
        );
        Ok(())
    }

    #[gtest]
    #[tokio::test]
    async fn deletes_nothing_for_a_missing_table() -> googletest::Result<()> {
        let get_table = mock!(aws_sdk_glue::Client::get_table).then_error(|| {
            GetTableError::EntityNotFoundException(
                aws_sdk_glue::types::error::EntityNotFoundException::builder().build(),
            )
        });

        let result = run(clients_without_s3(&get_table), payload())
            .await
            .or_fail()?;

        assert_that!(
            result,
            eq(&json!({"table_found": false, "location": null, "deleted_objects": 0}))
        );
        Ok(())
    }

    #[gtest]
    #[tokio::test]
    async fn deletes_nothing_for_a_table_without_a_location() -> googletest::Result<()> {
        let get_table = mock!(aws_sdk_glue::Client::get_table).then_output(|| table_at(""));

        let result = run(clients_without_s3(&get_table), payload())
            .await
            .or_fail()?;

        assert_that!(
            result,
            eq(&json!({"table_found": true, "location": null, "deleted_objects": 0}))
        );
        Ok(())
    }

    #[gtest]
    #[tokio::test]
    async fn refuses_a_table_at_the_bucket_root() {
        let get_table =
            mock!(aws_sdk_glue::Client::get_table).then_output(|| table_at("s3://bucket/"));

        let result = run(clients_without_s3(&get_table), payload()).await;

        assert_that!(
            result,
            err(all!(
                field!(Error.status, eq(&Status::InvalidArguments)),
                field!(
                    Error.message,
                    eq(
                        "[athena] could not use s3://bucket/ as a directory: it is the whole bucket"
                    )
                )
            ))
        );
    }

    #[gtest]
    #[tokio::test]
    async fn reports_other_glue_errors() {
        let get_table = mock!(aws_sdk_glue::Client::get_table).then_error(|| {
            GetTableError::generic(
                aws_sdk_glue::error::ErrorMetadata::builder()
                    .code("AccessDeniedException")
                    .message("not allowed")
                    .build(),
            )
        });

        let result = run(clients_without_s3(&get_table), payload()).await;

        assert_that!(
            result,
            err(all!(
                field!(Error.status, eq(&Status::Unauthorized)),
                field!(
                    Error.message,
                    eq(
                        "[athena] could not get table analytics.orders: AccessDeniedException: not allowed"
                    )
                )
            ))
        );
    }
}
