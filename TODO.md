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

# TODO

## Operations

The remaining dbt-athena adapter methods that go through Glue, S3, STS or
Lake Formation (see dbt-labs/athena#18 and #19):

- [ ] `clean_up_partitions`: delete the partitions matching an expression,
      and their S3 data (`insert_overwrite` on Hive tables)
- [ ] `upload_seed_to_s3`: stage a seed's CSV in S3
- [ ] `swap_table`: swap a table's storage descriptor and partitions with
      another's (`ha` tables)
- [ ] `persist_docs_to_glue`: write descriptions and column comments to Glue
- [ ] `is_work_group_output_location_enforced` /
      `get_work_group_output_location`
- [ ] `delete_from_s3`: delete a location
- [ ] `generate_s3_location`
- [ ] `get_glue_table`, and relation, column and schema listings from Glue
- [ ] `get_caller_identity` (STS), for the account ID in locations
- [ ] Python models: Athena Spark sessions and calculations
- [ ] Lake Formation: LF-Tags, data cell filters and grants

## Other

- [ ] Apply the `athena.auth.*` options to the operations' AWS clients. They
      use only the SDK's default chain now. The Athena driver's auth
      pipeline is crate-private, so this needs either a public API upstream
      or a reimplementation here.
- [ ] Pass the `athena.aws.glue_endpoint` option on to the Glue client.
- [ ] The cdylib also exports the Athena driver's `AdbcDriverInit` fallback
      symbol, which initializes the unwrapped driver. Hide it, for example
      with a linker version script, so a driver manager that falls back to
      `AdbcDriverInit` gets this driver.
- [ ] An integration test against a real work group, gated on an
      environment variable: CTAS a Hive table, run `clean_up_table`, check
      the prefix is empty, then `DROP TABLE`.
- [ ] Cancellation: `Statement::cancel` does not stop a running operation.
- [ ] Move to a released version of the Athena driver instead of the git tag.
