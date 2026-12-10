# ADR-0013: Testing and CI strategy

- Status: accepted (the E2E driver is confirmed by the M0 Windows CI item)
- Date: 2026-12-09

## Context

Keel's risk lives in the Rust core (merge, storage, migrations, command layer); its UI runs in
WebView2 on Windows. CI must be fast for everyday changes and still prove the real app on Windows.

## Decision

**Test layers**

1. **Core (Rust):** unit and integration tests per crate; property-based convergence tests
   (`proptest`, [ADR-0006](0006-convergence-tests.md)); migration tests with fixtures; index
   rebuild-equals-incremental tests. Run with `cargo test --workspace`.
2. **Frontend unit/component:** Vitest; components rendered in a real browser with Vitest browser
   mode (`@vitest/browser-playwright`, Chromium) and `vitest-browser-react`; Tauri commands mocked
   with `mockIPC` from `@tauri-apps/api/mocks`. Screenshot tests with Vitest's
   `toMatchScreenshot`; baselines are per platform, so they are recorded on the Linux CI image and
   compared there only.
3. **E2E against the real app on Windows:** WebDriver against the built Tauri app, with
   WebdriverIO and `@wdio/tauri-service` on its `embedded` provider (Q5). The shell crate's `e2e`
   Cargo feature compiles `tauri-plugin-wdio-webdriver` into a test build of the app; the plugin
   serves W3C WebDriver from inside the app and drives WebView2 directly, so neither `tauri-driver`
   nor a version-matched `msedgedriver` is involved. Release builds never enable the feature. The
   service and the plugin are pinned exactly to `2.0.0-next.1`: the stable 1.x plugin depends on
   `gtk` 0.18, which Cargo cannot resolve next to Tauri 2.13's `gtk` 0.19 even as an optional
   dependency; move to the stable 2.x line once it is released. `pnpm --dir apps/desktop run e2e`
   builds the test app (`tauri build --debug --no-bundle --features e2e`) and runs the specs in
   `apps/desktop/e2e/` against it, with a WebView2 profile of its own under `target/e2e/`.
   `tauri-driver` with a matching `msedgedriver` (Windows and Linux only; a version mismatch makes
   the run hang) remains the fallback.

**CI (GitHub Actions)**

- **Linux job** (fast, every push and PR): `cargo fmt --check`, `cargo clippy -D warnings`,
  `cargo test --workspace`, frontend typecheck, lint and Vitest (incl. browser mode), bindings
  freshness check, `actionlint`, license check. Runs on GitHub-hosted `ubuntu-latest`; the job
  installs Tauri's Linux build dependencies (`libwebkit2gtk-4.1-dev` etc.). The repository is
  public, so GitHub-hosted runners are free, and no self-hosted runner runs pull-request code.
- **Windows job** (`windows-latest`, GitHub-hosted, currently Windows Server 2025 with Edge and
  Edge Driver preinstalled): `tauri build`, E2E smoke/regression tests, installer artifact. Runs on
  PRs to `main`, on `dev` pushes, and on demand (Q17).
- Releases (M5) build signed installers on Windows with `tauri-apps/tauri-action@v1`.

## Consequences

- Most feedback comes from Linux in minutes; Windows-specific breakage shows up on the `dev` push
  that introduced it.
- WebView2 presence on the `windows-latest` image is not listed in its README, so the Windows job
  prints the WebView2 runtime version it finds and fails when there is none.
- The agent workflow's `act` support is off (no Docker on the development machine); workflows are
  checked with `actionlint` and by running them on GitHub.

## References

- Tauri testing: <https://v2.tauri.app/develop/tests/>, WebDriver
  <https://v2.tauri.app/develop/tests/webdriver/>, CI example
  <https://v2.tauri.app/develop/tests/webdriver/ci/>, mocking
  <https://v2.tauri.app/develop/tests/mocking/>
- WebdriverIO Tauri: <https://webdriver.io/docs/desktop-testing/tauri>
- Vitest browser mode: <https://vitest.dev/guide/browser/>
- Runner images: <https://github.com/actions/runner-images>
