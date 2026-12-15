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
    use googletest::prelude::*;
    use rstest::rstest;

    #[gtest]
    fn parses_bucket_and_prefix() -> googletest::Result<()> {
        let location = S3Location::parse("s3://bucket/tables/orders").or_fail()?;

        expect_that!(location.bucket, eq("bucket"));
        expect_that!(location.prefix, eq("tables/orders"));
        expect_that!(location.directory_prefix(), ok(eq("tables/orders/")));
        Ok(())
    }

    #[gtest]
    fn keeps_a_trailing_slash() -> googletest::Result<()> {
        let location = S3Location::parse("s3://bucket/tables/orders/").or_fail()?;

        expect_that!(location.directory_prefix(), ok(eq("tables/orders/")));
        Ok(())
    }

    #[rstest]
    #[case("s3a://bucket/p")]
    #[case("s3n://bucket/p")]
    #[gtest]
    fn accepts_hadoop_schemes(#[case] uri: &str) {
        expect_that!(
            S3Location::parse(uri),
            ok(field!(S3Location.bucket, eq("bucket")))
        );
    }

    #[rstest]
    #[case::other_scheme("https://bucket/key")]
    #[case::no_bucket("s3:///key")]
    #[case::no_scheme("bucket/key")]
    #[gtest]
    fn rejects_what_is_not_an_s3_location(#[case] uri: &str) {
        expect_that!(S3Location::parse(uri), err(anything()));
    }

    #[rstest]
    #[case("s3://bucket")]
    #[case("s3://bucket/")]
    #[case("s3://bucket//")]
    #[gtest]
    fn refuses_the_bucket_root(#[case] uri: &str) -> googletest::Result<()> {
        let location = S3Location::parse(uri).or_fail()?;

        expect_that!(location.directory_prefix(), err(anything()));
        Ok(())
    }
}
