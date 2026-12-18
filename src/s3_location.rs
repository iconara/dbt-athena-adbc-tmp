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

use std::fmt;

use adbc_core::error::Result;

use driverbase::error::ErrorHelper as _;

use crate::error::ErrorHelper;

/// An `s3://bucket/prefix` location.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct S3Location {
    pub(crate) bucket: String,
    /// The key prefix, without a leading `/`; may be empty.
    pub(crate) prefix: String,
}

impl S3Location {
    pub(crate) fn parse(uri: &str) -> Result<Self> {
        let rest = uri
            .strip_prefix("s3://")
            .or_else(|| uri.strip_prefix("s3a://"))
            .or_else(|| uri.strip_prefix("s3n://"))
            .ok_or_else(|| {
                ErrorHelper::invalid_argument()
                    .context(format!("parse the S3 location {uri:?}"))
                    .message("the scheme is not s3://")
                    .to_adbc()
            })?;
        let (bucket, prefix) = rest.split_once('/').unwrap_or((rest, ""));
        if bucket.is_empty() {
            return Err(ErrorHelper::invalid_argument()
                .context(format!("parse the S3 location {uri:?}"))
                .message("the bucket is missing")
                .to_adbc());
        }
        Ok(Self {
            bucket: bucket.to_string(),
            prefix: prefix.trim_start_matches('/').to_string(),
        })
    }

    /// The prefix as a "directory": ending with `/`, so that deleting
    /// `s3://b/tables/orders` leaves `s3://b/tables/orders_v2/` alone.
    ///
    /// Fails when the prefix is empty, since that would be the whole bucket.
    pub(crate) fn directory_prefix(&self) -> Result<String> {
        if self.prefix.trim_matches('/').is_empty() {
            return Err(ErrorHelper::invalid_argument()
                .context(format!("use {self} as a directory"))
                .message("it is the whole bucket")
                .to_adbc());
        }
        if self.prefix.ends_with('/') {
            Ok(self.prefix.clone())
        } else {
            Ok(format!("{}/", self.prefix))
        }
    }
}

impl fmt::Display for S3Location {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "s3://{}/{}", self.bucket, self.prefix)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use adbc_core::error::{Error, Status};
    use googletest::prelude::*;
    use rstest::rstest;

    mod parse {
        use super::*;

        #[gtest]
        fn takes_the_bucket_from_the_host() -> googletest::Result<()> {
            let location = S3Location::parse("s3://bucket/tables/orders").or_fail()?;

            assert_that!(location.bucket, eq("bucket"));
            Ok(())
        }

        #[gtest]
        fn takes_the_prefix_from_the_path() -> googletest::Result<()> {
            let location = S3Location::parse("s3://bucket/tables/orders").or_fail()?;

            assert_that!(location.prefix, eq("tables/orders"));
            Ok(())
        }

        #[rstest]
        #[case("s3a://bucket/p")]
        #[case("s3n://bucket/p")]
        #[gtest]
        fn accepts_a_hadoop_scheme(#[case] uri: &str) {
            assert_that!(
                S3Location::parse(uri),
                ok(field!(S3Location.bucket, eq("bucket")))
            );
        }

        #[rstest]
        #[case::other_scheme("https://bucket/key")]
        #[case::no_scheme("bucket/key")]
        #[gtest]
        fn rejects_a_location_that_is_not_s3(#[case] uri: &str) {
            assert_that!(
                S3Location::parse(uri),
                err(all!(
                    field!(Error.status, eq(&Status::InvalidArguments)),
                    field!(Error.message, ends_with("the scheme is not s3://"))
                ))
            );
        }

        #[gtest]
        fn rejects_a_location_without_a_bucket() {
            assert_that!(
                S3Location::parse("s3:///key"),
                err(all!(
                    field!(Error.status, eq(&Status::InvalidArguments)),
                    field!(
                        Error.message,
                        eq(
                            r#"[athena] could not parse the S3 location "s3:///key": the bucket is missing"#
                        )
                    )
                ))
            );
        }
    }

    mod directory_prefix {
        use super::*;

        #[gtest]
        fn appends_a_slash() -> googletest::Result<()> {
            let location = S3Location::parse("s3://bucket/tables/orders").or_fail()?;

            assert_that!(location.directory_prefix(), ok(eq("tables/orders/")));
            Ok(())
        }

        #[gtest]
        fn keeps_a_trailing_slash() -> googletest::Result<()> {
            let location = S3Location::parse("s3://bucket/tables/orders/").or_fail()?;

            assert_that!(location.directory_prefix(), ok(eq("tables/orders/")));
            Ok(())
        }

        #[rstest]
        #[case("s3://bucket")]
        #[case("s3://bucket/")]
        #[case("s3://bucket//")]
        #[gtest]
        fn refuses_the_bucket_root(#[case] uri: &str) -> googletest::Result<()> {
            let location = S3Location::parse(uri).or_fail()?;

            assert_that!(
                location.directory_prefix(),
                err(all!(
                    field!(Error.status, eq(&Status::InvalidArguments)),
                    field!(Error.message, ends_with("it is the whole bucket"))
                ))
            );
            Ok(())
        }
    }
}
