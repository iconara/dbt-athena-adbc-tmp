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

//! `expire_glue_table_versions`: deletes all but the newest `to_keep` Glue
//! versions of a table, as dbt-athena's adapter method of the same name does
//! after a table or view is built. Glue keeps a version per update, and a
//! table's versions count against the account's quota.
//!
//! Payload: `{"catalog_id"?, "database", "table", "to_keep", "delete_s3"?}`.
//! With `delete_s3`, the S3 location of each deleted version is deleted too,
//! unless a version that is kept still uses it.
//!
//! Result: `{"deleted_versions": [...], "errors": [{"version_id", "message"}]}`.
//! Like dbt-athena, a version that cannot be deleted does not fail the
//! operation: it is reported in `errors` and the rest are still deleted.

use std::collections::HashSet;

use adbc_core::error::Result;
use aws_sdk_glue::types::TableVersion;
use serde::Deserialize;
use serde_json::json;

use crate::aws::{AwsClients, delete_prefix};
use driverbase::error::ErrorHelper as _;

use crate::error::ErrorHelper;
use crate::s3_location::S3Location;

pub(crate) const NAME: &str = "expire_glue_table_versions";

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Payload {
    #[serde(default)]
    catalog_id: Option<String>,
    database: String,
    table: String,
    to_keep: usize,
    #[serde(default)]
    delete_s3: bool,
}

/// A version's ID, numeric for ordering, and its S3 location.
struct Version {
    id: String,
    number: u64,
    location: Option<String>,
}

pub(crate) async fn run(clients: AwsClients, payload: Payload) -> Result<serde_json::Value> {
    if payload.to_keep == 0 {
        return Err(ErrorHelper::invalid_argument()
            .context(format!("parse the payload of {NAME}"))
            .message("to_keep must be at least 1, the current version")
            .to_adbc());
    }
    let mut versions = list_versions(&clients.glue, &payload).await?;
    versions.sort_by_key(|v| std::cmp::Reverse(v.number));
    let expired = versions.split_off(payload.to_keep.min(versions.len()));
    let kept_locations: HashSet<&str> = versions
        .iter()
        .filter_map(|v| v.location.as_deref())
        .collect();

    let mut deleted_versions = Vec::new();
    let mut errors = Vec::new();
    let mut deleted_locations = HashSet::new();
    for version in &expired {
        let deleted = clients
            .glue
            .delete_table_version()
            .set_catalog_id(payload.catalog_id.clone())
            .database_name(&payload.database)
            .table_name(&payload.table)
            .version_id(&version.id)
            .send()
            .await;
        if let Err(err) = deleted {
            errors.push(json!({
                "version_id": version.id,
                "message": ErrorHelper::from_aws(err)
                    .context(format!(
                        "delete version {} of {}.{}",
                        version.id, payload.database, payload.table
                    ))
                    .to_adbc()
                    .message,
            }));
            continue;
        }
        deleted_versions.push(version.id.clone());
        if !payload.delete_s3 {
            continue;
        }
        let location = match version.location.as_deref() {
            Some(location) => location,
            None => continue,
        };
        if kept_locations.contains(location) || !deleted_locations.insert(location) {
            continue;
        }
        let deleted = match S3Location::parse(location) {
            Ok(location) => delete_prefix(&clients.s3, &location).await,
            Err(err) => Err(err),
        };
        if let Err(err) = deleted {
            errors.push(json!({"version_id": version.id, "message": err.message}));
        }
    }
    Ok(json!({"deleted_versions": deleted_versions, "errors": errors}))
}

/// Every version of the table; none when the table does not exist.
async fn list_versions(glue: &aws_sdk_glue::Client, payload: &Payload) -> Result<Vec<Version>> {
    let mut pages = glue
        .get_table_versions()
        .set_catalog_id(payload.catalog_id.clone())
        .database_name(&payload.database)
        .table_name(&payload.table)
        .into_paginator()
        .send();
    let mut versions = Vec::new();
    while let Some(page) = pages.next().await {
        let page = match page {
            Ok(page) => page,
            Err(err)
                if err
                    .as_service_error()
                    .is_some_and(|e| e.is_entity_not_found_exception()) =>
            {
                return Ok(Vec::new());
            }
            Err(err) => {
                return Err(ErrorHelper::from_aws(err)
                    .context(format!(
                        "list the versions of {}.{}",
                        payload.database, payload.table
                    ))
                    .to_adbc());
            }
        };
        for version in page.table_versions() {
            versions.push(parse_version(version)?);
        }
    }
    Ok(versions)
}

fn parse_version(version: &TableVersion) -> Result<Version> {
    let id = version.version_id().ok_or_else(|| {
        ErrorHelper::invalid_data()
            .context("read a Glue table version")
            .message("the version has no ID")
            .to_adbc()
    })?;
    let number = id.parse().map_err(|_| {
        ErrorHelper::invalid_data()
            .context("read a Glue table version")
            .format(format_args!("the version ID {id:?} is not a number"))
            .to_adbc()
    })?;
    let location = version
        .table()
        .and_then(|t| t.storage_descriptor())
        .and_then(|sd| sd.location())
        .filter(|location| !location.is_empty())
        .map(str::to_string);
    Ok(Version {
        id: id.to_string(),
        number,
        location,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    use adbc_core::error::{Error, Status};
    use aws_sdk_glue::operation::delete_table_version::{
        DeleteTableVersionError, DeleteTableVersionOutput,
    };
    use aws_sdk_glue::operation::get_table_versions::{
        GetTableVersionsError, GetTableVersionsOutput,
    };
    use aws_sdk_glue::types::{StorageDescriptor, Table};
    use aws_sdk_s3::operation::delete_objects::DeleteObjectsOutput;
    use aws_sdk_s3::operation::list_objects_v2::ListObjectsV2Output;
    use aws_sdk_s3::types::Object;
    use aws_smithy_mocks::{Rule, RuleMode, mock, mock_client};
    use googletest::prelude::*;
    use rstest::rstest;

    fn payload(to_keep: usize, delete_s3: bool) -> Payload {
        Payload {
            catalog_id: None,
            database: "analytics".into(),
            table: "orders".into(),
            to_keep,
            delete_s3,
        }
    }

    /// A version at `s3://bucket/orders/<location>`.
    fn version(id: &str, location: &str) -> TableVersion {
        TableVersion::builder()
            .version_id(id)
            .table(
                Table::builder()
                    .name("orders")
                    .storage_descriptor(
                        StorageDescriptor::builder()
                            .location(format!("s3://bucket/orders/{location}"))
                            .build(),
                    )
                    .build()
                    .expect("a valid table"),
            )
            .build()
    }

    /// Glue versions 1 to 4, with 3 and 4 at the same location, in two pages
    /// and out of order.
    fn get_versions() -> Rule {
        mock!(aws_sdk_glue::Client::get_table_versions)
            .sequence()
            .output(|| {
                GetTableVersionsOutput::builder()
                    .table_versions(version("2", "v2"))
                    .table_versions(version("4", "v3"))
                    .next_token("page-2")
                    .build()
            })
            .output(|| {
                GetTableVersionsOutput::builder()
                    .table_versions(version("1", "v1"))
                    .table_versions(version("3", "v3"))
                    .build()
            })
            .build()
    }

    /// Accepts every version deletion and records the IDs.
    fn delete_versions(deleted: Arc<Mutex<Vec<String>>>) -> Rule {
        mock!(aws_sdk_glue::Client::delete_table_version).then_compute_output(move |r| {
            deleted
                .lock()
                .expect("not poisoned")
                .push(r.version_id().unwrap_or_default().to_string());
            DeleteTableVersionOutput::builder().build()
        })
    }

    /// Lists one object under every prefix and records the prefixes.
    fn list_objects(prefixes: Arc<Mutex<Vec<String>>>) -> Rule {
        mock!(aws_sdk_s3::Client::list_objects_v2).then_compute_output(move |r| {
            let prefix = r.prefix().unwrap_or_default().to_string();
            prefixes.lock().expect("not poisoned").push(prefix.clone());
            ListObjectsV2Output::builder()
                .contents(
                    Object::builder()
                        .key(format!("{prefix}data.parquet"))
                        .build(),
                )
                .build()
        })
    }

    fn delete_objects() -> Rule {
        mock!(aws_sdk_s3::Client::delete_objects)
            .then_output(|| DeleteObjectsOutput::builder().build())
    }

    fn recorded(values: &Arc<Mutex<Vec<String>>>) -> Vec<String> {
        values.lock().expect("not poisoned").clone()
    }

    #[rstest]
    #[case::keep_one(1, vec!["3", "2", "1"])]
    #[case::keep_two(2, vec!["2", "1"])]
    #[case::keep_all(4, vec![])]
    #[case::keep_more_than_exist(10, vec![])]
    #[gtest]
    #[tokio::test]
    async fn deletes_all_but_the_newest_versions(
        #[case] to_keep: usize,
        #[case] expected: Vec<&str>,
    ) -> googletest::Result<()> {
        let deleted = Arc::new(Mutex::new(Vec::new()));
        let get = get_versions();
        let delete = delete_versions(Arc::clone(&deleted));
        let clients = AwsClients {
            glue: mock_client!(aws_sdk_glue, RuleMode::MatchAny, [&get, &delete]),
            s3: mock_client!(aws_sdk_s3, []),
        };

        let result = run(clients, payload(to_keep, false)).await.or_fail()?;

        assert_that!(recorded(&deleted), eq(&expected));
        assert_that!(
            result,
            eq(&json!({"deleted_versions": expected, "errors": []}))
        );
        Ok(())
    }

    #[gtest]
    #[tokio::test]
    async fn deletes_the_s3_data_no_kept_version_uses() -> googletest::Result<()> {
        let prefixes = Arc::new(Mutex::new(Vec::new()));
        let get = get_versions();
        let delete = delete_versions(Arc::new(Mutex::new(Vec::new())));
        let list = list_objects(Arc::clone(&prefixes));
        let delete_s3 = delete_objects();
        let clients = AwsClients {
            glue: mock_client!(aws_sdk_glue, RuleMode::MatchAny, [&get, &delete]),
            s3: mock_client!(aws_sdk_s3, RuleMode::MatchAny, [&list, &delete_s3]),
        };

        // Keeps version 4, at v3/, which version 3 shares.
        run(clients, payload(1, true)).await.or_fail()?;

        assert_that!(
            recorded(&prefixes),
            unordered_elements_are![eq("orders/v2/"), eq("orders/v1/")]
        );
        Ok(())
    }

    mod when_a_version_cannot_be_deleted {
        use super::*;

        /// Clients where Glue fails to delete version 2 only.
        fn clients(get: &Rule, fail: &Rule, delete: &Rule) -> AwsClients {
            AwsClients {
                glue: mock_client!(aws_sdk_glue, RuleMode::MatchAny, [get, fail, delete]),
                s3: mock_client!(aws_sdk_s3, []),
            }
        }

        fn fail_version_2() -> Rule {
            mock!(aws_sdk_glue::Client::delete_table_version)
                .match_requests(|r| r.version_id() == Some("2"))
                .then_error(|| {
                    DeleteTableVersionError::generic(
                        aws_sdk_glue::error::ErrorMetadata::builder()
                            .code("InternalServiceException")
                            .message("try again")
                            .build(),
                    )
                })
        }

        #[gtest]
        #[tokio::test]
        async fn reports_the_version() -> googletest::Result<()> {
            let (get, fail) = (get_versions(), fail_version_2());
            let delete = delete_versions(Arc::new(Mutex::new(Vec::new())));

            let result = run(clients(&get, &fail, &delete), payload(1, false))
                .await
                .or_fail()?;

            assert_that!(
                result["errors"],
                eq(&json!([{
                    "version_id": "2",
                    "message": "[athena] could not delete version 2 of analytics.orders: InternalServiceException: try again",
                }]))
            );
            Ok(())
        }

        #[gtest]
        #[tokio::test]
        async fn deletes_the_other_versions() -> googletest::Result<()> {
            let (get, fail) = (get_versions(), fail_version_2());
            let delete = delete_versions(Arc::new(Mutex::new(Vec::new())));

            let result = run(clients(&get, &fail, &delete), payload(1, false))
                .await
                .or_fail()?;

            assert_that!(result["deleted_versions"], eq(&json!(["3", "1"])));
            Ok(())
        }
    }

    #[gtest]
    #[tokio::test]
    async fn deletes_nothing_for_a_missing_table() -> googletest::Result<()> {
        let get = mock!(aws_sdk_glue::Client::get_table_versions).then_error(|| {
            GetTableVersionsError::EntityNotFoundException(
                aws_sdk_glue::types::error::EntityNotFoundException::builder().build(),
            )
        });
        let clients = AwsClients {
            glue: mock_client!(aws_sdk_glue, [&get]),
            s3: mock_client!(aws_sdk_s3, []),
        };

        let result = run(clients, payload(1, true)).await.or_fail()?;

        assert_that!(result, eq(&json!({"deleted_versions": [], "errors": []})));
        Ok(())
    }

    #[gtest]
    #[tokio::test]
    async fn refuses_to_keep_no_versions() {
        let clients = AwsClients {
            glue: mock_client!(aws_sdk_glue, []),
            s3: mock_client!(aws_sdk_s3, []),
        };

        let result = run(clients, payload(0, false)).await;

        assert_that!(
            result,
            err(all!(
                field!(Error.status, eq(&Status::InvalidArguments)),
                field!(
                    Error.message,
                    eq(
                        "[athena] could not parse the payload of expire_glue_table_versions: to_keep must be at least 1, the current version"
                    )
                )
            ))
        );
    }
}
