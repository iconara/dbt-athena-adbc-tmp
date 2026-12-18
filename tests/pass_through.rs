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

//! The wrapper loaded through its C entrypoint, as a driver manager loads it,
//! passes options through to the Athena driver. None of this needs AWS:
//! opening a connection does, since the Athena driver checks the credentials.

#![allow(clippy::expect_used, clippy::unwrap_used, reason = "a test file")]

use adbc_core::error::{Error, Status};
use adbc_core::options::{AdbcVersion, OptionDatabase, OptionValue};
use adbc_core::{Driver, Optionable};
use adbc_driver_athena_dbt::AdbcDriverAthenaDbtInit;
use adbc_driver_manager::{ManagedDatabase, ManagedDriver};
use adbc_ffi::FFI_AdbcDriverInitFunc;
use googletest::prelude::*;
use rstest::{fixture, rstest};

#[fixture]
fn driver() -> ManagedDriver {
    let init: FFI_AdbcDriverInitFunc = AdbcDriverAthenaDbtInit;
    ManagedDriver::load_static(&init, AdbcVersion::V110).expect("the wrapper loads")
}

fn option(key: &str, value: &str) -> (OptionDatabase, OptionValue) {
    (
        OptionDatabase::Other(key.into()),
        OptionValue::String(value.into()),
    )
}

fn value_of(database: &ManagedDatabase, key: &str) -> adbc_core::error::Result<String> {
    database.get_option_string(OptionDatabase::Other(key.into()))
}

#[rstest]
#[gtest]
fn passes_database_options_to_the_athena_driver(mut driver: ManagedDriver) -> Result<()> {
    let database = driver
        .new_database_with_opts([
            option("athena.aws.region", "eu-west-1"),
            option("athena.work_group", "dbt"),
        ])
        .or_fail()?;

    assert_that!(
        value_of(&database, "athena.aws.region"),
        ok(eq("eu-west-1"))
    );
    assert_that!(value_of(&database, "athena.work_group"), ok(eq("dbt")));
    Ok(())
}

#[rstest]
#[gtest]
fn reports_the_athena_driver_rejecting_an_option(mut driver: ManagedDriver) {
    let database = driver.new_database_with_opts([option("athena.unknown_option", "x")]);

    assert_that!(
        database.map(|_| ()),
        err(all!(
            field!(Error.status, eq(&Status::NotImplemented)),
            field!(Error.message, contains_substring("athena.unknown_option"))
        ))
    );
}
