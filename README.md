# Suitemod Quality

Run Rust and frontend checks from one command. See which package introduced a forbidden dependency, enforce line coverage thresholds and share a self-contained HTML report. Suitemod Quality runs your project’s tools locally and returns a failing exit status when a check fails or cannot run.

[Installation and presets](docs/getting-started.md) · [Example configuration](examples/suitemod-quality.toml) · [GitHub Actions example](examples/quality.yml) · [Built-in checks](#check-a-suitemod-change)

## Check your own project

Install the tagged source with rustup and a system linker. Run these commands from the directory where you keep your projects.

```sh
git clone --branch v0.1.0 --depth 1 https://github.com/opensuitemod/suitemod-quality.git
cd suitemod-quality
cargo install --locked --path .
```

In a trusted Rust or npm project with dependencies installed, generate a configuration and review the commands before running them.

```sh
suitemod-quality init
suitemod-quality full --config suitemod-quality.toml --list
suitemod-quality fast --config suitemod-quality.toml
suitemod-quality full --config suitemod-quality.toml --html quality.html --json > quality.json
```

Choose `init --preset rust`, `typescript`, `react` or `mixed` to override detection. The generator keeps existing files intact. You can also write the configuration yourself.

```toml
name = "workshop"

[rust]
path = "."

[frontend]
path = "client"
check = ["lint", "typecheck"]
test = "test:browser"
```

| Capability | What you can verify |
| --- | --- |
| [Presets](docs/getting-started.md#generate-a-configuration) | Check Rust feature combinations, TypeScript types, lint rules and existing npm scripts. |
| [Coverage](docs/getting-started.md#measure-line-coverage) | Set separate Rust and frontend line minimums. Detect missing or stale reports. |
| [Dependency policies](docs/getting-started.md#keep-modules-independent) | Flag multiple versions, banned packages and unexpected license declarations. Trace indirect dependencies between packages. |
| [CI reports](docs/getting-started.md#run-in-ci) | Use JSON for automation and HTML to inspect failures offline. |

Coverage and package rules are opt-in. Paths resolve relative to the TOML file. See [standalone modes](docs/index.md#standalone-project-modes) for exact coverage.

## Check a Suitemod change

Use a sibling checkout of `suitemod-ui` for Admin and Guidance or `suitemod-platform` for the portable Rust crates. Administration uses both. Run these commands from `suitemod-quality`. The installed CLI also accepts [an explicit workspace](docs/getting-started.md#use-a-suitemod-workspace).

```sh
./check fast --target ui --list
./check install --target ui
./check fast --target ui
./check full --target ui
```

`install` refreshes dependencies with npm ci and installs Chromium. Repeat it after changing a frontend lockfile. The full UI run builds and tests the packages separately and together in temporary directories. It works before you have prepared release archives.

## Choose what to check

| Target | What it covers |
| --- | --- |
| `admin` | React shell, navigation, notification components and Admin package |
| `guidance` | Help Center, tours, catalog, CLI and Guidance package |
| `ui` | Admin and Guidance, including the combined browser example |
| `core` | Platform Cargo workspace, portable access rules, dependency boundaries and examples |
| `administration` | Laravel Rust host, React frontend, server workflows and browser tests |
| `platform` | Core workspace and Administration |
| `quality` | This runner, its Rust CLI and Python helper tests |
| `all` | All applicable components, the default |

| Command | When to run it |
| --- | --- |
| `./check fast` | During development. Runs linting, formatting, type checks, unit tests and builds without starting a database. |
| `./check` | Before integration. Runs the full workflows, including isolated UI consumers and Staff, clean Administration, external registration and populated Administration checks. |
| `./check artifacts --target ui` | Check existing local UI archives, snapshots, checksums and consumer locks without rebuilding them. |
| `./check audit` | Query RustSec and the configured npm registry for advisories. |
| `./check release --target ui` | Evaluate prepared UI candidates, including clean rebuilds, Chromium and dependency audits. |
| `./check release --target platform` | Exercise the Rust workspace and host, including both clean installation variants and all host dependency audits. |
| `./check preview` | Build the Linux demo and run Chromium against the extracted Docker Compose bundle. |

## Evaluate a candidate

After preparing the local UI release files, run the following commands.

```sh
./check artifacts --target ui
./check release --target ui --json > target/ui-review.json
./check release --target platform --json > target/platform-review.json
```

Each report covers just the requested scope. An Administration dependency issue can block the host while the independent UI checks pass. Use the command exit status in CI. Keep the tool log on stderr for troubleshooting. See [candidate files and report interpretation](docs/index.md#candidate-files).

## Requirements

- Install rustup and a system linker. The [toolchain](rust-toolchain.toml) matches Platform. The launcher builds the Rust CLI with its lockfile. The first build may download dependencies.
- UI checks use Git, Node 24, npm and Python 3.10+. Browser checks use Playwright Chromium. A UI-only check needs no PostgreSQL or Docker.
- Host and Quality checks use Python 3.10+ and Ruff. Install Ruff with `pipx install ruff==0.17.8` or place the executable in `target/bin`. Full host checks use a local Docker engine and disposable PostgreSQL. Preview also requires binutils, tar, Docker Engine 28+ and Compose v2+.
- Audit and release modes need network access and cargo-audit for Rust targets. Use `cargo install cargo-audit --version 0.23.0 --locked`. npm audit sends dependency metadata to the configured registry.

To work on Quality itself, run `./check fast --target quality`. Keep package-specific tests and database safeguards in their owning checkouts.

[How checks work](docs/index.md) · [Runner](src/main.rs) · [License](LICENSE)
