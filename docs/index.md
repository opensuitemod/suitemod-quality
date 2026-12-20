# How the checks fit together

Keep the [runner](../check) small. Libraries own unit tests and formatting. Platform owns feature combinations, data isolation, migrations and browser fixtures. A failed tool returns a nonzero exit status. The HTTP suite deliberately rejects a history insert to prove rollback.

- [Clippy](https://doc.rust-lang.org/clippy/usage.html) runs with warnings denied for the standalone Staff demo, clean Administration build and populated Administration demo during the full check. Platform's dependency tests also check whether an optional crate enters the host at all.
- [Oxlint](https://oxc.rs/docs/guide/usage/linter) adds React and JSX accessibility rules to the existing TypeScript and Prettier checks. [Biome](https://biomejs.dev/installation/quick-start/) also combines linting and formatting. Switching formatters would rewrite the existing packages without adding a user workflow test. Keep one formatter.
- [Playwright and axe](https://playwright.dev/docs/accessibility-testing) check selected rendered WCAG A and AA rules. The keyboard and draft tests cover interactions separately. Automated scans cannot certify conformance. Check zoom, screen reader output and color changes manually before release.
- [Ruff](https://docs.astral.sh/ruff/) checks the Python launchers. No Python service or interpreter is added to the Rust application.
- [RustSec](https://rustsec.org/) and [npm audit](https://docs.npmjs.com/cli/v11/commands/npm-audit/) require network access. Audit separately to distinguish advisory service failures from local regressions. The npm gate fails at moderate severity and above. Investigate transitive findings at the owning dependency. Do not apply automatic breaking upgrades. Consider [cargo-deny](https://embarkstudios.github.io/cargo-deny/) when a distribution has a defined source and license policy.

Add a regression test where the defect can be observed. Before creating shared helpers for a second application, run its own commands and confirm the shared behavior. Never point the demo checks at a persistent database.

## Standalone project modes

See [project setup](getting-started.md) for installation, presets, optional coverage, graph policies and GitHub Actions. Use `init` to generate an editable file without running project scripts.

Use `--config PATH` instead of `--target` to check a project without a Suitemod repository layout. The executable accepts an explicit TOML file. It never searches the parent directory for instructions. A project needs a nonempty `name` and at least one of `[rust]` and `[frontend]`. Each optional `path` defaults to the configuration directory and must resolve inside it. Choose the Cargo workspace or npm package root containing its manifest and lockfile.

| Mode | Rust | Frontend |
| --- | --- | --- |
| `install` | Fetch locked dependencies | Run npm ci with its lockfile |
| `fast` | Format check, Clippy with warnings denied and default feature tests | Run selected npm checks and local tools |
| `full` | Add Clippy and tests with default features disabled and with all features enabled | Also run the optional `test` script |
| `audit` | Cargo audit with dependency tree context | npm audit at moderate severity |
| `release` | Full checks and audit | Full checks and audit |

Dependency policies also run in fast, full, audit and release. Coverage runs in full and release. A named script may use a colon, such as `test:browser`. Arguments and shell fragments are rejected. As with Cargo builds and npm ci, project code can execute. Review scripts and manifests before running an unfamiliar project. The launcher builds Quality with its pinned Rust toolchain. Your project selects its own toolchain and must supply any browser or database setup its scripts require.

Use `--list --json` to inspect the exact commands. The report's target is the project name. A failing check returns 1. Invalid configuration, unsupported modes or mixing project and built-in targets returns 2. The built-in `artifacts` and `preview` modes are specific to the Suitemod distribution. A standalone release check does not certify an archive, verify an arbitrary module graph or publish a release.

## Candidate files

Use `./check artifacts --target ui` to inspect the local candidates under `suitemod-ui/packages/{admin,guidance}/dist/release`. This check reads the files in place. Each folder needs the following files.

| File | What Quality verifies |
| --- | --- |
| `SHA256SUMS` | A unique entry for every required file. All six digests must match. |
| `suitemod-<package>-<version>.tgz` | Package name, version, license, exports, README, stylesheet, entry point and types. |
| `source-<version>.tar.gz` | The selected package and shared files match the working checkout, including executable permissions. Git supplies tracked and non-ignored untracked paths. |
| `consumer-lock.json` | The standalone consumer resolved the reviewed archive by its SHA-512 integrity value. |
| `admin-lock.json` in Guidance, `platform-lock.json` in Admin | With both packages selected, check that both consumer locks resolve both reviewed tarballs. |
| `dependencies.cdx.json` and `audit.json` | Inventory name and version, plus the recorded npm audit threshold. Release mode also performs fresh advisory checks. |

The UI package scripts produce tarballs and consumer locks. Separate release preparation supplies the source snapshot, Platform lock, inventory, audit and checksum list. Quality never repairs a candidate. If artifacts are missing, use `./check full --target ui` during development. If they disagree, review the difference and prepare a consistent candidate before release.

The CLI embeds the [UI helper](../scripts/candidate.py). It copies working sources into a temporary directory and runs the package owner's verification scripts there. Release mode compares the resulting npm archives byte for byte using SHA-256. Keep Node and npm versions consistent. The source snapshot is inspected without extracting or executing it. A local checksum verifies consistency only. It cannot establish publisher identity or a release commit.

## Interpret results

The [plan](../src/plan.rs) selects commands. Use `--list` to inspect a plan before execution. Unsupported mode and target pairs exit with code 2. The runner continues across checks, then returns 0 for success or 1 if any check failed or could not run. The JSON summary includes a schema version, selected mode and target, overall status, command arguments, working directory, elapsed milliseconds and individual outcomes. A planned check has not run. A failed check needs investigation. An error such as a missing tool or invalid audit response means verification is incomplete. RustSec warnings remain visible even when the audit passes.

For Rust findings, Quality checks the reported name and version against `cargo tree --locked --workspace --all-features --target all`. The tree includes build and test dependencies. An absent crate can be an optional dependency recorded only in the lockfile. Check the exact deployment features separately before drawing conclusions about the binary. If Cargo cannot provide the tree, the report marks that information as unavailable. This context never changes the audit exit status.

The Platform release plan runs the workspace verifier, Staff tests, clean Administration bootstrap, clean and populated Equipment lending checks and the populated Administration tests. Administration uses the linked UI checkout. The combined UI lock checks do not replace testing a fresh Platform frontend with the exact archives installed. Run the preview check separately if distributing the Docker demo.

Identity checks use a private file worker, synthetic signed callbacks, a loopback OpenID Connect provider and a virtual authenticator. They cover inbox isolation, rollback, invitation replacement, access changes and recovery. A real mailbox, tenant and recovery rehearsal require a separate authorized pilot. Keep operator credentials out of the test environment.
