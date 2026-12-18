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

# AGENTS.md

## General guidance

### Copyright and license

Use this copyright header:

```
Copyright (c) 2026 ADBC Drivers Contributors

Licensed under the Apache License, Version 2.0 (the "License");
you may not use this file except in compliance with the License.
You may obtain a copy of the License at

        http://www.apache.org/licenses/LICENSE-2.0

Unless required by applicable law or agreed to in writing, software
distributed under the License is distributed on an "AS IS" BASIS,
WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
See the License for the specific language governing permissions and
limitations under the License.
```

Adjust the year and comment syntax for the file.

### Build and test

At the end of a task, make sure the following pass:

```sh
% cargo build
% cargo test
% cargo clippy --all-targets
```

Keep `Cargo.lock` in sync with `Cargo.toml`, and include any lockfile changes
in the same commit as the change that caused them.

### Comments

Comments, commit messages, PR descriptions should almost never reference how
the code was before, because we can already see this in the diff. Comments
should be used sparingly.

### Coding conventions

Be clear and explicit over being clever.

Avoid the `let ... else { ... }` construction, it's too easy for a human to misread
as an `if let ... { ... }`.

Don't use `matches!` unnecessarily; a chain of `matches!` in an if-else or
with subsequent if statements should just use an actual `match`.

### Handling `Result`

`unwrap` and `expect` are strictly forbidden, except in tests.
Prefer `map_err`. Clippy enforces this (`[lints.clippy]` in `Cargo.toml`,
`clippy.toml`).

### Using `ErrorHelper`

When using `ErrorHelper` to construct errors, use the appropriate error
category, not just `internal`. You may need to match on the error to determine
an appropriate error category.

When using `ErrorHelper`'s `.context()`, the argument should be a verb phrase
describing the action that failed, since it gets templated into an error
message like "could not <context>: <message>". For example:
`.context("list data catalogs")`, `.context("parse timestamp value")`. The
`.message()` should then just be the stringified underlying error, not a
redundant "Failed to X" prefix.

For `ErrorHelper::internal()`, which requires a location argument, use the
`driverbase::location!()` macro to automatically capture the file and line
number: `ErrorHelper::internal(driverbase::location!())`.

## Testing: unit tests

Run tests with:

```sh
% cargo test
```

Run tests and record coverage with:

```sh
% cargo llvm-cov
```

Unit tests should cover the public interface of a module, not private functions.
The exception is when a public function’s dependencies (e.g. API clients)
cannot be injected through the public interface. In that case, extract the
logic into a private function that accepts those dependencies as parameters,
and have the public function do only minimal setup before calling it. Tests
may then call the private function directly, passing in mocks or fakes.

Within a test case, use the arrange, act, assert pattern: set up the test
environment, then perform the action, and finally assert the expected outcome.
Tests should test only one thing, but this does not necessarily mean that
there is only one assertion – multiple assertions can be needed to test
different aspects of the expected outcome.

Use descriptive names for test cases that describe the expected behavior,
without a `test_` prefix. For example `default_chain_does_not_accept_access_keys`,
not `validate_auth_option_1`. Avoid using "and" in test names – if "and"
is required, the test probably tests more than one thing.

When the tests of a module cover multiple functions, group the tests in modules
named from the function (optionally with a `_test` suffix to avoid shadowing
the function name). Also use modules to further group tests that share a
specific context. For example, instead of many tests with a suffix like
`_when_the_value_is_empty`, group them together in a module called
`when_the_value_is_empty`.

Extract shared setup into helper functions. This keeps individual test bodies
focused on the action and assertion. Use [rstest](https://docs.rs/rstest/latest/rstest/)'s
`#[fixture]` when the setup is non-trivial and used by many tests, and a plain
function otherwise.

Use [googletest](https://docs.rs/googletest/latest/googletest/)'s `assert_that!`
and not Rust's built in assertion macros.

When mocking the AWS SDK use [aws_smithy_mocks](https://docs.rs/aws-smithy-mocks/latest/aws_smithy_mocks/)
(`mock!`, `mock_client!`, `Rule`, `RuleMode`) to create offline clients for
unit tests that exercise statement execution without network access.

When asserting that a result is `Err`, always assert the error type, status,
code, or message – never use just `assert_that!(res, err(anything()))`.
Functions often return different errors in different conditions, and it's
important that tests fail for the right reasons.

Logging is part of the behaviour of the code, so test it like any other
outcome. Use [tracing-test](https://docs.rs/tracing-test/latest/tracing_test/)
(`#[traced_test]` with `logs_contain` or `logs_assert`) to assert that the
expected message is logged at the expected level with the expected fields, and
that nothing is logged where a log line would be wrong (e.g. a warning for an
expected condition). Make sure error fixtures are built the way the SDK builds
them (e.g. set both the exception's `message` and its `ErrorMetadata`), or the
logged text will not match what users see.
