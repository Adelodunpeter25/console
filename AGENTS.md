# AGENTS.md — Working Rules

## Commits
- Commit after every task with a **single-line commit message**.
- Stage only the files the task touched; never commit unrelated changes.
- Use `git add <files>` then `git commit -m "<subject>"`.

## Tests & Verification
- The only test suite is the cross-language golden-fixture decode tests: `proto/testdata/`
  JSON blobs decoded by Go, Rust, Kotlin and TypeScript to prove the four proto implementations agree.
  There are no behaviour/unit tests.
- When a proto message changes, update its fixture in `proto/testdata/<area>/` and run all
  four decode suites:
  - `cd apps/server-go && go test ./tests/api/ -run Proto -v`
  - `cd apps/desktop && cargo test -p console-proto`
  - `cd apps/android && ./gradlew :app:testDebugUnitTest --tests "*FixtureTest"`
  - `cd apps/web && npm test`
- **Do not create new test files anywhere** (server, desktop, Android, web), with one exception:
  protobuf decoding tests that read a fixture from `proto/testdata/`. Anything else is
  verified by building. The behaviour tests that used to sit next to the fixture tests were
  removed, so only fixture decoding tests remain; do not bring behaviour tests back.
- Scratch tests are fine: write a temporary test to check your own work, then delete it
  before committing. Never commit one.
- Everything else is verified by building:
  - `make check` (Go vet) and `make build-server`
  - `make desktop-check` (`cargo check --locked`)
  - `cd apps/android && ./gradlew :app:assembleDebug`
  - `make web-check` and `make web-build`
- Never write inline `#[cfg(test)]` modules at the bottom of Rust source files; always place
  tests in dedicated `tests/` files. Same rule for Kotlin: no test functions inside
  `app/src/main` sources.
- **Android tests live in `apps/android/tests/`** (one flat folder, wired into the `test`
  source set in `app/build.gradle.kts`).
- **Web tests live in `apps/web/tests/`**, never next to the source.
- CI builds the Android release APK on every push to main, but it does not run the
  Kotlin unit tests, so they are not enforced automatically.

## Scope
- Don't over-engineer. Make the minimal change that satisfies the task.
- Follow existing code patterns and conventions.
- **Comments only when needed.** The code should explain itself; add a comment
  only for a non-obvious *why* (a trap, an invariant, an external constraint),
  never to narrate what the line does or to restate the field/function name.

## Working Tree & User Changes
- **Never discard, checkout, or reset uncommitted user changes** (`git checkout <file>`, `git restore`, `git reset`, etc.).
- As long as a modified file was not touched by your current task, leave it completely alone.
- Even if user changes cause compilation errors, do NOT revert or fix them without explicit permission; report the compilation error to the user instead.

## Communication & Summaries
- After finishing each task, provide a **short, concise summary in plain English** (2-4 sentences max, no code or technical jargon) describing what broke, how it was fixed, and what to expect.
