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
3. **E2E against the real app on Windows:** WebDriver against the built Tauri app. Tauri documents
   `tauri-driver` with `msedgedriver` matching the installed Edge version (Windows and Linux only;
   a version mismatch makes the run hang), and WebdriverIO's `@wdio/tauri-service` (1.5.x) as the
   maintained integration that keeps Edge WebDriver in sync. The M0 Windows CI item proves one of
   them on `windows-latest` with a smoke test; any app-side WebDriver plugin is enabled in test
   builds only.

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
- WebView2 presence on the `windows-latest` image is not listed in its README; the M0 item verifies
  it (Tauri's own CI example runs there).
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
