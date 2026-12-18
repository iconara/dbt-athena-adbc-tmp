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

use std::future::Future;
use std::sync::{Arc, Mutex};

use adbc_core::error::{Result, Status};
use aws_config::{BehaviorVersion, Region};
use aws_sdk_s3::types::{Delete, ObjectIdentifier};
use tokio::runtime::Runtime;

use driverbase::error::ErrorHelper as _;

use crate::error::{ErrorHelper, status_for_error_code};
use crate::s3_location::S3Location;

/// The most keys one `DeleteObjects` request accepts.
const DELETE_OBJECTS_BATCH_SIZE: usize = 1000;

/// The AWS clients the operations use.
///
/// Credentials come from the AWS SDK's default chain; the Athena driver's
/// `athena.auth.*` options are not applied to these clients yet.
#[derive(Clone, Debug)]
pub(crate) struct AwsClients {
    pub(crate) glue: aws_sdk_glue::Client,
    pub(crate) s3: aws_sdk_s3::Client,
}

/// A connection's AWS clients, created on the first operation so that a
/// connection that only runs SQL never loads an AWS config.
pub(crate) struct LazyAwsContext {
    region: Option<String>,
    context: Mutex<Option<Arc<AwsContext>>>,
}

impl LazyAwsContext {
    pub(crate) fn new(region: Option<String>) -> Self {
        Self {
            region,
            context: Mutex::new(None),
        }
    }

    pub(crate) fn get(&self) -> Result<Arc<AwsContext>> {
        let mut context = self.context.lock().map_err(|_| {
            ErrorHelper::internal(driverbase::location!())
                .context("create the AWS clients")
                .message("the lock is poisoned")
                .to_adbc()
        })?;
        if let Some(context) = context.as_ref() {
            return Ok(Arc::clone(context));
        }
        let created = Arc::new(AwsContext::new(self.region.clone())?);
        *context = Some(Arc::clone(&created));
        Ok(created)
    }

    #[cfg(test)]
    pub(crate) fn is_created(&self) -> bool {
        self.context.lock().is_ok_and(|context| context.is_some())
    }
}

/// A runtime for the AWS calls, and the clients.
pub(crate) struct AwsContext {
    /// Always `Some` until dropped.
    runtime: Option<Runtime>,
    clients: AwsClients,
}

impl Drop for AwsContext {
    /// Shuts the runtime down without waiting: dropping a runtime the usual
    /// way panics when the connection is closed from async code.
    fn drop(&mut self) {
        if let Some(runtime) = self.runtime.take() {
            runtime.shutdown_background();
        }
    }
}

impl AwsContext {
    fn new(region: Option<String>) -> Result<Self> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .thread_name("dbt-athena-adbc")
            .enable_all()
            .build()
            .map_err(|err| {
                ErrorHelper::internal(driverbase::location!())
                    .context("start a runtime for the AWS clients")
                    .message(err.to_string())
                    .to_adbc()
            })?;
        let config = run_on(&runtime, async move {
            let mut loader = aws_config::defaults(BehaviorVersion::latest());
            if let Some(region) = region {
                loader = loader.region(Region::new(region));
            }
            Ok(loader.load().await)
        })?;
        let clients = AwsClients {
            glue: aws_sdk_glue::Client::new(&config),
            s3: aws_sdk_s3::Client::new(&config),
        };
        Ok(Self {
            runtime: Some(runtime),
            clients,
        })
    }

    /// Runs `f` with the clients and waits for its result.
    pub(crate) fn run<T, F, Fut>(&self, f: F) -> Result<T>
    where
        F: FnOnce(AwsClients) -> Fut,
        Fut: Future<Output = Result<T>> + Send + 'static,
        T: Send + 'static,
    {
        let runtime = self.runtime.as_ref().ok_or_else(|| {
            ErrorHelper::internal(driverbase::location!())
                .context("run an AWS operation")
                .message("the runtime is shut down")
                .to_adbc()
        })?;
        run_on(runtime, f(self.clients.clone()))
    }
}

/// Runs `future` on `runtime` and blocks the calling thread until it is done.
///
/// The future is spawned rather than passed to `Runtime::block_on`, which
/// panics when the calling thread is itself inside a tokio runtime, as it is
/// when the driver is called from an async application.
fn run_on<T, Fut>(runtime: &Runtime, future: Fut) -> Result<T>
where
    Fut: Future<Output = Result<T>> + Send + 'static,
    T: Send + 'static,
{
    let (sender, receiver) = std::sync::mpsc::sync_channel(1);
    runtime.spawn(async move {
        let _ = sender.send(future.await);
    });
    receiver.recv().map_err(|_| {
        ErrorHelper::internal(driverbase::location!())
            .context("run an AWS operation")
            .message("it stopped without a result")
            .to_adbc()
    })?
}

/// Deletes every object under `location`, treated as a directory: a location
/// `s3://b/t/orders` deletes `t/orders/...` but not `t/orders_v2/...`.
///
/// Returns the number of objects deleted. Fails on the first object S3 does
/// not delete, after the rest of its batch has been attempted.
pub(crate) async fn delete_prefix(s3: &aws_sdk_s3::Client, location: &S3Location) -> Result<u64> {
    let prefix = location.directory_prefix()?;
    let mut pages = s3
        .list_objects_v2()
        .bucket(&location.bucket)
        .prefix(&prefix)
        .into_paginator()
        .send();
    let mut keys = Vec::new();
    let mut deleted = 0;
    while let Some(page) = pages.next().await {
        let page = page.map_err(|err| {
            ErrorHelper::from_aws(err)
                .context(format!("list the objects under {location}"))
                .to_adbc()
        })?;
        keys.extend(
            page.contents()
                .iter()
                .filter_map(|o| o.key())
                .map(str::to_string),
        );
        while keys.len() >= DELETE_OBJECTS_BATCH_SIZE {
            let batch: Vec<String> = keys.drain(..DELETE_OBJECTS_BATCH_SIZE).collect();
            deleted += delete_objects(s3, &location.bucket, batch).await?;
        }
    }
    if !keys.is_empty() {
        deleted += delete_objects(s3, &location.bucket, keys).await?;
    }
    Ok(deleted)
}

async fn delete_objects(s3: &aws_sdk_s3::Client, bucket: &str, keys: Vec<String>) -> Result<u64> {
    let count = keys.len() as u64;
    let objects = keys
        .into_iter()
        .map(|key| ObjectIdentifier::builder().key(key).build())
        .collect::<std::result::Result<Vec<_>, _>>()
        .map_err(|err| {
            ErrorHelper::internal(driverbase::location!())
                .context("build a DeleteObjects request")
                .message(err.to_string())
                .to_adbc()
        })?;
    let delete = Delete::builder()
        .set_objects(Some(objects))
        .quiet(true)
        .build()
        .map_err(|err| {
            ErrorHelper::internal(driverbase::location!())
                .context("build a DeleteObjects request")
                .message(err.to_string())
                .to_adbc()
        })?;
    let output = s3
        .delete_objects()
        .bucket(bucket)
        .delete(delete)
        .send()
        .await
        .map_err(|err| {
            ErrorHelper::from_aws(err)
                .context(format!("delete objects in s3://{bucket}"))
                .to_adbc()
        })?;
    let errors = output.errors();
    if let Some(first) = errors.first() {
        let status = status_for_error_code(first.code()).unwrap_or(Status::IO);
        return Err(ErrorHelper::status(status)
            .context(format!(
                "delete {} of {count} objects in s3://{bucket}",
                errors.len()
            ))
            .format(format_args!(
                "s3://{bucket}/{}: {}: {}",
                first.key().unwrap_or_default(),
                first.code().unwrap_or("unknown error"),
                first.message().unwrap_or("(no message)"),
            ))
            .to_adbc());
    }
    Ok(count)
}

#[cfg(test)]
mod tests {
    use super::*;
    use adbc_core::error::Error;
    use aws_sdk_s3::operation::delete_objects::{DeleteObjectsInput, DeleteObjectsOutput};
    use aws_sdk_s3::operation::list_objects_v2::ListObjectsV2Output;
    use aws_sdk_s3::types::{Error as S3Error, Object};
    use aws_smithy_mocks::{RuleMode, mock, mock_client};
    use googletest::prelude::*;

    mod delete_prefix {
        use super::*;

        fn page(first: usize, count: usize, next: Option<&str>) -> ListObjectsV2Output {
            let objects = (first..first + count)
                .map(|i| {
                    Object::builder()
                        .key(format!("t/orders/{i}.parquet"))
                        .build()
                })
                .collect();
            ListObjectsV2Output::builder()
                .set_contents(Some(objects))
                .set_is_truncated(Some(next.is_some()))
                .set_next_continuation_token(next.map(str::to_string))
                .build()
        }

        fn batch_of(len: usize) -> impl Fn(&DeleteObjectsInput) -> bool {
            move |r| r.delete().is_some_and(|d| d.objects().len() == len)
        }

        fn location() -> S3Location {
            S3Location::parse("s3://bucket/t/orders").expect("a valid location")
        }

        mod when_the_objects_span_pages {
            use super::*;

            /// 1400 objects in two pages of 700, deleted in a batch of 1000
            /// and one of 400.
            #[gtest]
            #[tokio::test]
            async fn deletes_in_batches_of_1000() -> googletest::Result<()> {
                let list = mock!(aws_sdk_s3::Client::list_objects_v2)
                    .sequence()
                    .output(|| page(0, 700, Some("p2")))
                    .output(|| page(700, 700, None))
                    .build();
                let full_batch = mock!(aws_sdk_s3::Client::delete_objects)
                    .match_requests(batch_of(1000))
                    .then_output(|| DeleteObjectsOutput::builder().build());
                let rest = mock!(aws_sdk_s3::Client::delete_objects)
                    .match_requests(batch_of(400))
                    .then_output(|| DeleteObjectsOutput::builder().build());
                let s3 = mock_client!(aws_sdk_s3, RuleMode::MatchAny, [&list, &full_batch, &rest]);

                delete_prefix(&s3, &location()).await.or_fail()?;

                assert_that!(full_batch.num_calls(), eq(1));
                assert_that!(rest.num_calls(), eq(1));
                Ok(())
            }

            #[gtest]
            #[tokio::test]
            async fn returns_the_number_of_deleted_objects() -> googletest::Result<()> {
                let list = mock!(aws_sdk_s3::Client::list_objects_v2)
                    .sequence()
                    .output(|| page(0, 700, Some("p2")))
                    .output(|| page(700, 700, None))
                    .build();
                let delete = mock!(aws_sdk_s3::Client::delete_objects)
                    .then_output(|| DeleteObjectsOutput::builder().build());
                let s3 = mock_client!(aws_sdk_s3, RuleMode::MatchAny, [&list, &delete]);

                let deleted = delete_prefix(&s3, &location()).await;

                assert_that!(deleted, ok(eq(&1400)));
                Ok(())
            }
        }

        #[gtest]
        #[tokio::test]
        async fn deletes_nothing_under_an_empty_prefix() {
            let list = mock!(aws_sdk_s3::Client::list_objects_v2)
                .then_output(|| ListObjectsV2Output::builder().build());
            let s3 = mock_client!(aws_sdk_s3, [&list]);

            let deleted = delete_prefix(&s3, &location()).await;

            assert_that!(deleted, ok(eq(&0)));
        }

        #[gtest]
        #[tokio::test]
        async fn fails_on_objects_s3_did_not_delete() {
            let list = mock!(aws_sdk_s3::Client::list_objects_v2).then_output(|| page(0, 2, None));
            let delete = mock!(aws_sdk_s3::Client::delete_objects).then_output(|| {
                DeleteObjectsOutput::builder()
                    .errors(
                        S3Error::builder()
                            .key("t/orders/1.parquet")
                            .code("AccessDenied")
                            .message("Access Denied")
                            .build(),
                    )
                    .build()
            });
            let s3 = mock_client!(aws_sdk_s3, RuleMode::MatchAny, [&list, &delete]);

            let result = delete_prefix(&s3, &location()).await;

            assert_that!(
                result,
                err(all!(
                    field!(Error.status, eq(&Status::Unauthorized)),
                    field!(
                        Error.message,
                        eq(
                            "[athena] could not delete 1 of 2 objects in s3://bucket: s3://bucket/t/orders/1.parquet: AccessDenied: Access Denied"
                        )
                    )
                ))
            );
        }
    }

    mod aws_context_run {
        use super::*;

        #[gtest]
        #[tokio::test]
        async fn runs_from_inside_a_tokio_runtime() -> googletest::Result<()> {
            let aws = LazyAwsContext::new(Some("eu-west-1".into()));
            let context = aws.get().or_fail()?;

            let region = context.run(|clients| async move {
                Ok(clients.s3.config().region().map(|r| r.to_string()))
            });

            assert_that!(region, ok(some(eq("eu-west-1"))));
            Ok(())
        }
    }

    mod lazy_aws_context_get {
        use super::*;

        #[gtest]
        fn creates_the_context_once() -> googletest::Result<()> {
            let aws = LazyAwsContext::new(Some("eu-west-1".into()));

            let first = aws.get().or_fail()?;
            let second = aws.get().or_fail()?;

            assert_that!(Arc::ptr_eq(&first, &second), eq(true));
            Ok(())
        }
    }
}
