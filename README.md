<!-- Copyright (c) 2026 ADBC Drivers Contributors

  Licensed under the Apache License, Version 2.0 (the "License");
  you may not use this file except in compliance with the License.
  You may obtain a copy of the License at

          http://www.apache.org/licenses/LICENSE-2.0

  Unless required by applicable law or agreed to in writing, software
  distributed under the License is distributed on an "AS IS" BASIS,
  WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
  See the License for the specific language governing permissions and
  limitations under the License. -->

# dbt-athena-adbc

An ADBC driver that wraps the [Amazon Athena ADBC driver](https://github.com/adbc-drivers/amazon-athena)
(`rust/v0.1.1`) and adds the catalog and storage operations dbt needs that
Athena SQL does not provide, such as deleting a Hive table's S3 data when the
table is dropped.

The library is `adbc_driver_dbt_athena`, and its entrypoint is
`AdbcDriverDbtAthenaInit`.

## Operations

A statement with the `athena.dbt.operation` option set runs that operation instead
of its SQL. Statements without the option are passed through to the Athena
ADBC driver. The `athena.dbt.operation.payload` option holds its input as JSON (`{}`
when unset). `execute` returns one row with one utf8 column, `result`, which
holds the JSON result. `execute_update` runs the operation and reports an
unknown row count. Setting `athena.dbt.operation` to an empty string clears it.

```rust
stmt.set_option(OptionStatement::Other("athena.dbt.operation".into()), "clean_up_table".into())?;
stmt.set_option(
    OptionStatement::Other("athena.dbt.operation.payload".into()),
    r#"{"database": "analytics", "table": "orders"}"#.into(),
)?;
let reader = stmt.execute()?; // result: {"table_found": true, "location": "s3://…", "deleted_objects": 12}
```

The names and semantics follow dbt-athena's adapter methods.

| operation | payload | result |
|---|---|---|
| `clean_up_table` | `{"catalog_id"?, "database", "table"}` | `{"table_found", "location", "deleted_objects"}` |
| `expire_glue_table_versions` | `{"catalog_id"?, "database", "table", "to_keep", "delete_s3"?}` | `{"deleted_versions": [...], "errors": [{"version_id", "message"}]}` |

- **`clean_up_table`** deletes every object under the table's location before
  the table is dropped (`DROP TABLE` still runs as SQL). A missing table, or
  one without a location, deletes nothing. The location is treated as a
  directory: `s3://b/t/orders` does not touch `t/orders_v2/`. A location at
  the bucket root is refused.
- **`expire_glue_table_versions`** deletes all but the newest `to_keep` (at
  least 1) Glue versions. With `delete_s3`, it also deletes the S3 data of
  each deleted version, unless a kept version uses the same location. A
  version that cannot be deleted is reported in `errors`, and the rest are
  still deleted.

Errors look like the Athena driver's: `[athena] could not <action>: <cause>`.
An unknown operation or an invalid payload gives `InvalidArguments`. An AWS
error gets its status from its error code, the same way the Athena driver
does it, for example `AccessDeniedException` gives `Unauthorized`.

### Credentials

The operations' Glue and S3 clients use the region the Athena driver is
configured with (`athena.aws.region`, or the URI). Their credentials come
from the AWS SDK's default chain (environment, profile, IMDS and so on).
**The `athena.auth.*` options are not applied to them yet.** The
credentials need the matching IAM permissions, for example
`glue:GetTable`, `glue:GetTableVersions`, `glue:DeleteTableVersion`,
`s3:ListBucket` and `s3:DeleteObject`.

## Development

```sh
cargo build
cargo clippy --all-targets
cargo test
```

The tests mock Glue and S3 with `aws-smithy-mocks` and need no AWS account.
Opening a connection does need one, since the Athena driver checks the
credentials when it connects.
