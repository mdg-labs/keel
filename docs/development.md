# Development setup (Windows)

How to set up a Windows 11 machine for Keel from scratch, run the app, the gate and the tests, and
use the vendored agent workflow. Keel is developed natively on Windows (not WSL); the decision is
in [ADR-0001](adr/0001-app-shell-tauri.md) and the short form in [CLAUDE.md](../CLAUDE.md)
("Windows development").

## Where the repository lives

Clone the repository to a plain local folder such as `C:\Users\<you>\src\keel`. **Never put the
repository, or a Keel data folder, in OneDrive** (or Dropbox or any other synced folder): file sync
tools can create conflicting copies of the files Keel writes
([ADR-0014](adr/0014-persistence-on-disk.md)). In Git Bash, `echo "$OneDrive"` prints your OneDrive
folder; the clone must not be inside it.

## Prerequisites

| Tool | Why |
|------|-----|
| Windows 11 | Primary target; ships the WebView2 runtime |
| Git for Windows | Provides Git Bash, which runs `scripts/*.sh` and the agent workflow |
| Rust through rustup, MSVC target | The core crates and the Tauri shell; `rust-toolchain.toml` pins the version, with `rustfmt` and `clippy` ([The Rust toolchain](#the-rust-toolchain)) |
| Visual Studio Build Tools, C++ workload | The MSVC linker and Windows SDK that Rust's MSVC target needs |
| Node and pnpm | The React + TypeScript frontend |
| `jq`, `actionlint`, `shellcheck` | The agent workflow scripts and the CI checks |
| `cargo-deny` | The license check in the gate |

### Install with winget

Run these in PowerShell. The IDs are the ones used on the maintainer's machine; each was checked
with `winget show --id <id> --exact`.

```powershell
winget install --id Rustlang.Rustup
winget install --id Microsoft.VisualStudio.BuildTools --override "--wait --passive --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"
winget install --id Schniz.fnm
winget install --id pnpm.pnpm
winget install --id jqlang.jq
winget install --id rhysd.actionlint
winget install --id koalaman.shellcheck
```

The Build Tools installer is large and takes a while; `--passive` shows its progress window.
Open a new terminal afterwards so the new `PATH` entries are picked up.

`cargo-deny` is not on winget; install it with Cargo:

```powershell
cargo install cargo-deny --locked
```

CI pins `cargo-deny` 0.22.3 (`.github/workflows/ci.yml`), the version the gate was run with on
the maintainer's machine. If a license check disagrees with CI, compare versions first.

### The Rust toolchain

`rust-toolchain.toml` pins one Rust version for every machine. rustup uses it for every `cargo` and
`rustc` run inside the repository; `rustup toolchain install`, without a toolchain name and run from
the repository, installs it with its components. The CI and release jobs install it the same way, so
the version is written in that one file.

The standard library's notices in `THIRD_PARTY_LICENSES_RUST.txt` are generated from the copyright
report and license texts of the pinned toolchain, and another version may list other code there. A change
that moves the pin therefore regenerates the file with `bash scripts/check-notices.sh` and commits
both together.

### Node

The Node version is pinned in `apps/desktop/.node-version`, and the pnpm version through
`packageManager` in `apps/desktop/package.json`. Install and select the Node version with fnm,
from the repository root:

```bash
cd apps/desktop
fnm install    # reads .node-version
fnm use
```

`fnm use` only works in a shell that evaluated `fnm env` (see [Git Bash setup](#git-bash-setup)).
In any other shell it fails with "We can't find the necessary environment variables".

### Check the toolchain

In Git Bash, every one of these should print a version:

```bash
cargo --version; rustc --version; node --version; pnpm --version
jq --version; actionlint -version; shellcheck --version | head -2; cargo deny --version
```

### Chromium for the component tests

The frontend component tests (`*.test.tsx`) run in headless Chromium through Vitest browser mode and
Playwright ([ADR-0013](adr/0013-testing-and-ci.md)); the pure unit tests (`*.test.ts`) run in
node. Install the Chromium build once after the frontend dependencies, and again after a change of
the `playwright` version in `apps/desktop/package.json`:

```bash
pnpm --dir apps/desktop install --frozen-lockfile
pnpm --dir apps/desktop exec playwright install chromium
```

The download goes to `%LOCALAPPDATA%\ms-playwright` (Playwright's default; set
`PLAYWRIGHT_BROWSERS_PATH` to use another folder, for every run). Without it,
`pnpm --dir apps/desktop run check` and `run test` fail at once with a message that names this
command. An agent never installs the browser on its own; it reports the missing build.

### Screenshot tests

Screenshot tests (`*.screenshot.test.tsx`, Vitest's `toMatchScreenshot`) compare a rendered
component with a baseline PNG in `__screenshots__/` next to the test. Baselines depend on the
operating system's font and image rendering, so they are recorded on the Linux CI image and
compared there only ([ADR-0013](adr/0013-testing-and-ci.md)); the file names carry the platform
(`…-chromium-linux.png`). On Windows the tests are reported as skipped, with the reason, so
`pnpm --dir apps/desktop run check` stays green without baselines for Windows.

Every normal run, in the `linux` CI job and in `vitest run` anywhere, fails a screenshot test
whose baseline is missing and writes nothing into the tree (`update: "none"` in
`apps/desktop/vite.config.ts`). Only the recording job writes baselines. Animations are disabled,
the viewport is fixed (`browser.viewport` in `apps/desktop/vite.config.ts`) and the fonts are
bundled, so a run reproduces the same pixels.

**Record or update baselines** when you add a screenshot test or change what one shows on purpose:

1. Push your branch (a short-lived one such as `screenshots/<issue>`; never `main`) and dispatch
   the recording job on it. The workflow file must already be known to GitHub for the dispatch, so
   it must exist on the default branch:

   ```bash
   gh workflow run ci.yml -R mdg-labs/keel --ref <branch> -f record_screenshots=true
   gh run list -R mdg-labs/keel --workflow ci.yml --branch <branch> --limit 1
   gh run watch -R mdg-labs/keel <run-id>
   ```

   With `record_screenshots` set, only the `record-screenshots` job runs on `ubuntu-latest`
   (not the Windows job). A dispatch without the input starts the Windows job, as before. The job
   runs `pnpm --dir apps/desktop run screenshots:record` (the screenshot tests in update mode)
   and uploads every baseline PNG as the `screenshot-baselines` artifact.

2. Download the artifact of that run into the tree:

   ```bash
   bash scripts/fetch-screenshots.sh <run-id>
   ```

   It needs `gh` signed in with access to `mdg-labs/keel`, and copies the PNGs to
   `apps/desktop/src/**/__screenshots__/`. It refuses an artifact that holds anything else.

3. Open each PNG and check that it shows what the test is meant to show, then commit the PNGs
   with the change that needs them and put the run URL in the commit body. The `linux` job of
   the next push compares against them.

A new Chromium build can shift pixels: after a change of the `playwright` version in
`apps/desktop/package.json`, record again and review the differences before committing them.

### WebView2

Windows 11 ships the WebView2 runtime. To check it, read its version from the registry (in Git
Bash `//v` stops Git Bash from rewriting the switch into a path):

```bash
reg query 'HKLM\SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}' //v pv
```

A `pv` value such as `158.0.4370.61` means the runtime is present. If the key does not exist,
install the runtime from <https://developer.microsoft.com/microsoft-edge/webview2/>.

## Smart App Control must be off

Windows **Smart App Control** must be off on a development machine. While it enforces, Windows
refuses to run locally compiled, unsigned binaries, so every Cargo build script and every test
binary fails with "os error 4551", and nothing in the workspace builds or tests.

The setting is in Windows Security, under App & browser control, "Smart App Control settings".
Turning it off is the maintainer's decision about their own machine; an agent or a script never
changes it. Check Microsoft's documentation before turning it off, since it may not be possible to
turn it on again without resetting Windows.

## Git Bash setup

`scripts/gate.sh` and the vendored agent workflow (`.claude/scripts/*.sh`) are bash scripts, and
they run in Git Bash. Two things in your Git Bash profile matter.

**Node through fnm.** Put this in `~/.bashrc`:

```bash
# Node via fnm (Git Bash)
if command -v fnm >/dev/null 2>&1; then
  eval "$(fnm env --shell bash)"
fi
```

Without `--use-on-cd`, a new shell has the default fnm Node on `PATH` and `fnm use` works in it.
Do not add `--use-on-cd` for shells that are driven by a tool: it installs an alias that makes
`cd` run `fnm use` in every directory that has a `.node-version` or `package.json`. In the Claude
Code Bash tool, where the alias is inherited but the `FNM_*` variables that `fnm env` exports are
not, every `cd` into such a directory prints "We can't find the necessary environment variables"
and returns 1, which stops a `cd dir && command` chain before the command runs. If you keep
`--use-on-cd` for interactive use, scripts and agents should avoid `cd`: use `git -C`,
`pnpm --dir` or `cargo --manifest-path`.

**A `jq` wrapper that prints LF.** The Windows `jq.exe` prints CRLF line endings. Bash keeps the
trailing carriage return as part of every value read from `jq -r`, which breaks the vendored
scripts (for example file names with a trailing carriage return). Create `~/bin/jq`, which Git
Bash puts ahead of the winget `PATH` entries:

```bash
mkdir -p ~/bin
cat > ~/bin/jq <<'EOF'
#!/usr/bin/env bash
# Windows jq prints CRLF; --binary makes it print LF so bash scripts can read its output.
exec "$LOCALAPPDATA/Microsoft/WinGet/Packages/jqlang.jq_Microsoft.Winget.Source_8wekyb3d8bbwe/jq.exe" --binary "$@"
EOF
chmod +x ~/bin/jq
```

Open a new Git Bash and check both that `command -v jq` prints `~/bin/jq` and that the output has
no carriage return:

```bash
echo '{"a":"x"}' | jq -r .a | od -c    # expect: x \n, with no \r
```

## Everyday commands

All commands run from the repository root in Git Bash.

Install the frontend dependencies once after cloning, and again whenever
`apps/desktop/pnpm-lock.yaml` changes, before you run the app or the frontend check:

```bash
pnpm --dir apps/desktop install --frozen-lockfile
```

| Purpose | Command |
|---------|---------|
| Full gate (before any push) | `bash scripts/gate.sh` |
| Run the app in dev mode | `pnpm --dir apps/desktop tauri dev` |
| Rust tests | `cargo test --workspace` |
| Rust format check | `cargo fmt --all --check` |
| Rust lint | `cargo clippy --workspace --all-targets -- -D warnings` |
| Frontend typecheck, lint, tests | `pnpm --dir apps/desktop run check` (needs [Chromium](#chromium-for-the-component-tests)) |
| Frontend tests only | `pnpm --dir apps/desktop run test` |
| Fetch recorded screenshot baselines | `bash scripts/fetch-screenshots.sh <run-id>` (see [Screenshot tests](#screenshot-tests)) |

The gate runs, in order and stopping at the first failure: the frontend dependency install
(`pnpm --dir apps/desktop install --frozen-lockfile`, from `bootstrap` in `.claude/workflow.json`),
`scripts/check-deps.sh` (adapter crates depend on `keel-core` only, never on `keel-domain`,
`keel-store` or `keel-index`),
`scripts/check-versions.sh` (the app, the frontend package and the crates, in their manifests and in
`Cargo.lock`, have the same version; `scripts/set-version.sh` sets it, see
[release.md](release.md)), `cargo fmt`,
`cargo clippy`, `cargo test`, `scripts/check-bindings.sh` (the generated `bindings.gen.ts` is
current), the frontend check (typecheck, ESLint and both Vitest projects: the component tests in
Chromium and the unit tests in node), `cargo deny check licenses`, `scripts/check-npm-licenses.sh`
and `scripts/check-notices.sh`. It first checks that `jq`, `cargo`, `pnpm` and `cargo-deny` are on
`PATH`. The first run compiles the whole dependency tree, which takes several minutes.

The last step regenerates the license notices the installer ships, `THIRD_PARTY_LICENSES_RUST.txt`
and `THIRD_PARTY_LICENSES_NPM.txt`, from the dependency trees of `Cargo.lock` and
`apps/desktop/pnpm-lock.yaml`, and compares them with the two files in the git index. When they are
stale it has already rewritten them: review and stage them, then run
`bash scripts/check-notices.sh` again. The same command regenerates them at any time, once the
frontend dependencies are installed. The Rust standard library's entries in the first file come from
the license files of the [pinned toolchain](#the-rust-toolchain) (`share/doc/rust/` in its sysroot):
one for the library, and one for each in-tree exception and out-of-tree crate its
`COPYRIGHT-library.html` lists. They name no toolchain version: moving the pin leaves them as they are
unless what those files say about the library changes, and then the step fails until the file is
regenerated and committed.

A license text is the one in the toolchain's `licenses/` folder. Two licenses of those crates have no
file there, so the text is one a copyright report of the toolchain reproduces: the Zlib text among the
crate's own notices, the MPL-2.0 text from `COPYRIGHT.html`. Where a crate offers a choice, a side
without a text is passed over only for BSL-1.0, LGPL-2.1-or-later and Unlicense. The generator stops
on any other license without a text, and on a report it cannot parse.

`pnpm --dir apps/desktop tauri dev` starts the Vite dev server on port 1420 and the app window.
Vite uses `strictPort`, so the command fails when something else already holds port 1420. The
first build compiles the Tauri shell and its dependencies; later runs rebuild only what changed.
Stop it with Ctrl+C.

Like every other run of the app, it opens the workspace remembered in the data directory when it
starts, else the first one there, and creates one when there is none (see
[Workspace data](#workspace-data)). To run it
against a throwaway workspace, set `KEEL_DATA_DIR` to a temporary folder:

```bash
KEEL_DATA_DIR="$(mktemp -d)" pnpm --dir apps/desktop tauri dev
```

An agent always runs the app this way. `pnpm --dir apps/desktop run e2e` builds `keel` and
`keel-mcp` next to the app and sets its own data directory, `target/e2e/data`
(`apps/desktop/wdio.conf.ts`), whatever the environment holds. The specs that start an app of
their own give it a new folder under `target/e2e/specs`, and the helper that runs `keel` and
`keel-mcp` on that folder refuses any folder outside `target/e2e`.

## Content security policy

`app.security.csp` in `apps/desktop/src-tauri/tauri.conf.json` is the content security policy of
the app window. By default the window loads only what the app ships (`default-src 'self'`, and
`script-src 'self'`: no inline script and no `eval`), and no remote origin is allowed. The
relaxations beyond the app's own origin:

| Source | Why |
|--------|-----|
| `style-src 'unsafe-inline'` | DHTMLX Gantt draws its rows and bars from HTML that carries `style` attributes, and CodeMirror and Base UI add `<style>` elements to the page |
| `img-src data:` | The coss components and the DHTMLX stylesheet hold small images as `data:` URLs |
| `font-src data:` | The DHTMLX stylesheet holds its icon font as a `data:` URL |
| `connect-src http://ipc.localhost` | Tauri's IPC on Windows: a custom protocol the app serves itself, not a network address |

`base-uri` and `form-action` do not fall back to `default-src`, so both are set to `'self'`.

No relaxation names a remote origin, fonts included. The DHTMLX stylesheet declares a font named
`Inter` on `fonts.gstatic.com`; Keel draws the Gantt chart in the bundled font
(`features/gantt/gantt-theme.css`), but the webview reports a violation for a declared face whether
or not it is used. The plugin `keel:no-remote-gantt-fonts` in `apps/desktop/vite.config.ts` drops
those rules from the stylesheet in a build (the dev server and the component tests see it as DHTMLX
ships it, and have no policy). It fails the build when the stylesheet does not hold the six rules
it expects, still loads something remote without them, or is no longer read by that path, so an
update of DHTMLX cannot bring a remote origin back unnoticed.

The update check and the download are made by the Rust side of the updater plugin, and the release
notes open in the system browser, so the policy covers neither and names no address for them.

The policy applies to the built app. `tauri dev` loads the page from the Vite server, which sends
none, so a change that loads something new is checked with `pnpm --dir apps/desktop run e2e`: the
specs fail when a page they used has reported a violation (`apps/desktop/e2e/support/csp.ts`).

## Workspace data

Workspace data lives in `%APPDATA%\Keel\workspaces\<workspace-id>\`, resolved by `keel-core` (not
Tauri's identifier-based app data directory), and `KEEL_DATA_DIR` overrides the location for tests
and development runs ([ADR-0014](adr/0014-persistence-on-disk.md), `docs/open-questions.md` Q22).
The override is used when the variable is set and not empty; the data directory is then the value
itself, not a `Keel` folder inside it. When the app starts it opens the workspace whose ID
`last-workspace.json`, in the data directory itself, remembers, written each time a workspace
opens. A missing, unreadable or stale file, or a remembered workspace that cannot be opened, is
passed over: the app then opens the first workspace folder under `workspaces/` by folder name, and
when the first cannot be opened the start fails and creates no other workspace. When there is no workspace,
it creates one named "My workspace" with one person, "Me"
(`apps/desktop/src-tauri/src/state.rs`). Keep the data directory out of OneDrive for
the reason given [above](#where-the-repository-lives).

While you develop, never point a test, a spike or an agent at the folder you use for real
projects. Tests and spikes use temporary directories only.

## The CLI and the MCP server

`keel` (`crates/keel-cli`) and `keel-mcp` (`crates/keel-mcp`) use the same data directory as the
app ([Workspace data](#workspace-data)). While you develop, run them from the repository on a
temporary one:

```bash
KEEL_DATA_DIR="$(mktemp -d)" cargo run -p keel-cli -- --help
KEEL_DATA_DIR="$(mktemp -d)" cargo run -p keel-mcp -- --help
```

Neither creates a new workspace (`keel workspace restore` makes one from a backup): start the app
once with the same `KEEL_DATA_DIR` (see
[Everyday commands](#everyday-commands)) before you run a command that reads or writes. Their
tests run in `cargo test --workspace`. A `keel-mcp` that runs from `target\` keeps the build from
replacing its file on Windows, so close it before the next `cargo build`; for daily use install
both binaries as [docs/agent-access.md](agent-access.md) describes, which also covers registering
the server in Claude Code.

## The agent workflow

The repository carries a vendored agent workflow under `.claude/` (skills, agents, scripts and the
rules in `.claude/rules/`). Its configuration is `.claude/workflow.json`: branch names, the gate
and the per-path checks. Its scripts need the Git Bash setup above (`jq` in particular) and the
GitHub CLI (`gh`) signed in. Work lands on `dev`; `main` moves only through the promotion pull
request. See [CLAUDE.md](../CLAUDE.md) for the rules that bind every change.
