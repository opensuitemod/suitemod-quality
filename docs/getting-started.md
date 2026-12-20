# Set up a project

## Install the CLI

From the Quality source checkout, use rustup, a system linker and the pinned toolchain. A local installation builds a binary in Cargo’s bin directory. Add that directory to your PATH.

```sh
cargo install --locked --path .
suitemod-quality --version
```

The executable works after the source folder moves. A checked Rust project needs its own Rust toolchain with rustfmt and Clippy. For npm projects use Node 24, npm 11 and the project's locked dependencies. Only run trusted projects. Cargo, npm and their build and lifecycle scripts can execute code.

## Generate a configuration

In the project directory, run the following commands.

```sh
suitemod-quality init
suitemod-quality full --config suitemod-quality.toml --list
suitemod-quality install --config suitemod-quality.toml
suitemod-quality fast --config suitemod-quality.toml
suitemod-quality full --config suitemod-quality.toml --html quality.html --json > quality.json
```

Initialization reads manifests without running scripts. It creates one new file and refuses to overwrite an existing one. Use `init --config path/to/checks.toml` to choose another filename. The containing directory becomes the project root. The separate install step runs locked Cargo fetch or npm ci as appropriate. npm ci replaces the installed dependencies in that project.

| Preset | Detection and checks |
| --- | --- |
| Automatic | Detect Cargo.toml at the root and package.json at the root or in client, frontend or web. If several npm projects exist, write a configuration for each. |
| `--preset rust` | Check only the root Cargo workspace. Full mode adds tests and Clippy without default features and with all features. |
| `--preset typescript` | Check only the frontend. Prefer project scripts. The type check fallback uses the local TypeScript compiler with `--noEmit`. |
| `--preset react` | Check only the frontend. Prefer project scripts. The Oxlint fallback enables React and JSX accessibility rules. TypeScript projects also get a type check fallback. |
| `--preset mixed` | Require both manifests and detect the frontend tools. |

A project’s existing `check` script takes precedence. Inspect its contents for actual coverage. Otherwise, the generator looks for `lint`, `typecheck`, `type-check`, `check:types` and `format:check`. It can use project-local Oxlint, ESLint, TypeScript and Prettier binaries. React projects need a lint or check script or a supported linter. A TypeScript fallback needs TypeScript and a tsconfig. Add missing tools as project development dependencies. Use `test:ci` or a non-interactive `test` script for full runs.

Edit `[frontend]` to choose a single npm script with `check = "check"`, a list like `check = ["lint", "typecheck"]` or explicit `tools = ["react", "typescript", "prettier"]`. Available tools include `oxlint` and `eslint`. The `react` token runs Oxlint with the two plugins. The runner never installs an unlisted linter on demand. For a tool that needs custom arguments, put the command in a package script.

## Measure line coverage

Start with a measurement and choose a project threshold. The numbers below are examples. Full and release modes run each configured producer and compare covered lines with total lines before rounding. Fast mode skips coverage.

```toml
name = "workshop"

[rust]
coverage = { min_lines = 80 }

[frontend]
path = "client"
check = "check"
coverage = { script = "coverage", min_lines = 75 }
```

- Rust uses [cargo-llvm-cov](https://github.com/taiki-e/cargo-llvm-cov) for the locked workspace with all features. Install `rustup component add llvm-tools-preview` for the project toolchain and `cargo install cargo-llvm-cov --version 0.9.4 --locked` once.
- The npm script must produce a fresh Istanbul JSON summary. For example, a project using c8 and Node’s test runner can define `"coverage": "c8 --reporter=json-summary node --test"`. The default path is `coverage/coverage-summary.json` under the frontend. Use `report = "reports/lines.json"` inside the coverage table to change it.
- Set `min_lines` to a whole percentage from 0 to 100. An unchanged report, missing counts, zero measured lines or a producer error prevents success. Check which source files the producer instruments before adopting a threshold.

## Keep modules independent

Add policies to the existing stack sections. This example keeps the core free of HTTP and database adapters. If a shared library brings in a forbidden package, Quality reports a path such as `workshop-core → shared → workshop-http`.

```toml
[rust.policy]
ban = ["obsolete-driver"]
deny_duplicates = true
allow_duplicates = ["reviewed-package"]
allow_licenses = ["MIT", "Apache-2.0", "MIT OR Apache-2.0"]

[[rust.policy.boundaries]]
from = "workshop-core"
forbid = ["workshop-http", "workshop-postgres"]

[[frontend.policy.boundaries]]
from = "@workshop/ui"
forbid = ["@workshop/admin"]
```

Both stacks accept the same keys. Policies run in fast, full, audit and release modes. Use exact package names. A missing source fails the check, while an absent forbidden package is fine. Multiple versions of the same package count as duplicates. Repeated references to one version are fine. A duplicate exception affects only that rule. A license list compares the **entire declared expression** as a string. A missing declaration fails the list. This is a metadata check and does not interpret legal compatibility.

The Rust graph comes from [Cargo metadata](https://doc.rust-lang.org/cargo/commands/cargo-metadata.html) with all features, including workspace members, build and development dependencies. The frontend uses [npm query](https://docs.npmjs.com/cli/v11/commands/npm-query/) with package-lock-only and a v2 or v3 package-lock.json. The application root is excluded from npm license and version checks. Workspace links resolve to their actual packages. Policies inspect package edges exposed by these tools. They cannot see imports within a single package or identify the exact dependencies shipped in a particular binary.

## Run in CI

The [consumer workflow](../examples/quality.yml) uses an explicitly supplied copy of Quality under `vendor/suitemod-quality` from the [v0.1.0 release](https://github.com/opensuitemod/suitemod-quality/releases/tag/v0.1.0). Put that reviewed source copy in your project, commit the configuration and lockfiles, and place the workflow in `.github/workflows/`. Quality declares its own workspace so its dependencies and lockfile stay separate. Add the project’s browsers, test databases and coverage tools when required. The [runner workflow](../.github/workflows/quality.yml) tests Quality itself.

Use the process exit status. The HTML file includes commands, directories, timings and findings, with links to failing checks. Reports work offline. Tool logs go to stderr. A new run can replace an existing Quality HTML report. Choose a different filename to keep prior results. Review findings and paths before sharing a report.

## Use a Suitemod workspace

For the built-in plans, run the installed binary in the directory containing the Suitemod checkouts or select it explicitly.

```sh
suitemod-quality fast --target core --workspace /path/to/workspace
suitemod-quality artifacts --target ui --workspace /path/to/workspace
```

The UI candidate helper ships inside the executable and uses Python 3. The `quality` target checks the runner’s own sources and needs a `suitemod-quality` checkout. The [local launcher](../check) keeps using its own source folder. Standalone projects select their file explicitly with `--config`.

[Example configuration](../examples/suitemod-quality.toml) · [Modes and reports](index.md)
