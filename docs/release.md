# Releasing Keel

How the maintainer releases a version of Keel, and how to withdraw a bad one.

**Agents never run these steps.** They do not set the version for a release, push a `v*` tag, run
the release workflow, create, edit, publish or delete a GitHub Release, or handle the signing key
([CLAUDE.md](../CLAUDE.md), "Hazards").

## What a release is

Pushing a tag `v<version>` runs [`.github/workflows/release.yml`](../.github/workflows/release.yml)
on `windows-latest`. It

1. refuses the tag when it differs from the versions in the tree (`scripts/check-versions.sh`),
2. builds the NSIS installer with `scripts/build-installer.sh`, so the app ships with `keel` and
   `keel-mcp`, and with `apps/desktop/src-tauri/tauri.release.conf.json`, which turns on the update
   check and the signed updater artifacts,
3. prepares a **draft** GitHub Release `Keel v<version>` with generated notes and uploads
   `Keel_<version>_x64-setup.exe`, its signature `Keel_<version>_x64-setup.exe.sig` and
   `latest.json`,
4. fails when the draft lacks one of the three.

Nothing is public until you publish the draft. The installer is not code signed yet (#267), so
Windows SmartScreen warns when it is started. The `.sig` file is the updater's signature, which the
installed app checks before it installs an update; it is not a code signature.

The workflow needs the repository's Actions secrets `TAURI_SIGNING_PRIVATE_KEY` and
`TAURI_SIGNING_PRIVATE_KEY_PASSWORD`, the private half of the public key in
`apps/desktop/src-tauri/tauri.conf.json`. Keep the offline backup of both: installed apps accept
updates from that key only, so losing it strands them
([open-questions.md](open-questions.md), Q15).

## Release a version

A version is `MAJOR.MINOR.PATCH`, at most `255.255.65535`, without a pre-release or build part.
Choose one higher than every version released before: the app offers only a higher version.

1. **Set the version** on `dev`, in a clean working tree:

   ```bash
   bash scripts/set-version.sh <version>
   bash scripts/gate.sh
   ```

   The script writes `tauri.conf.json`, `apps/desktop/package.json`, each crate's `Cargo.toml` and
   the crates' entries in `Cargo.lock`. The license notices and `pnpm-lock.yaml` do not hold
   Keel's version. Commit those files (`chore(release): set version <version>`) and push.

   The script changes nothing when it refuses the version or cannot write one of the files, and
   puts the old contents back when a write fails. If it is killed midway, or says it could not put a
   file back, restore the files and run it again:

   ```bash
   git restore -- Cargo.lock 'crates/*/Cargo.toml' apps/desktop/package.json \
     apps/desktop/src-tauri/Cargo.toml apps/desktop/src-tauri/tauri.conf.json
   ```

2. **Promote to `main`** through the promotion pull request, and merge it once its checks pass.

3. **Tag** the merged commit and push the tag:

   ```bash
   git fetch origin
   git tag v<version> origin/main
   git push origin v<version>
   ```

4. **Check the draft** once the workflow has passed (GitHub, Releases):

   - the tag and title name the version, and the draft is not marked as a pre-release;
   - the assets are the installer, its `.sig` and `latest.json`, and `latest.json` names the same
     version;
   - the generated notes are right; edit them in the draft;
   - optionally, download the installer and install it. An installed app opens your real data
     folder.

5. **Publish** the draft as the latest release. From then on the installed apps find it:
   they read `latest.json` of the latest release
   (`https://github.com/mdg-labs/keel/releases/latest/download/latest.json`), and the app's
   release notes link opens the page of the tag `v<version>`.

### When the workflow fails

Nothing has been published. For a passing failure (a download, a GitHub error), re-run the failed
job: it reuses the draft of the tag and replaces its assets. When the tagged tree itself is wrong,
delete the draft, if there is one, and the tag (`git push origin :refs/tags/v<version>` and
`git tag -d v<version>`), fix the tree on `dev`, promote again and tag the new commit.

## Withdraw a bad release

The app never offers a version lower than or equal to its own, so withdrawing a release does not
take it off machines that already have it.

1. **Stop offering it**: mark the release as a pre-release.

   ```bash
   gh release edit v<version> -R mdg-labs/keel --prerelease
   ```

   A pre-release is never the latest release, so the `latest.json` the apps read is again that of
   the release before it. Check on the releases page that the older one is marked as latest. If the
   withdrawn release was the only one, there is no `latest.json` any more and the update check
   fails until the next release.

2. **Fix the machines that have it**: release a higher version with the fix (the steps above). That
   is the only way an installed app moves on by itself.

3. To go back by hand, run the installer of an older release. A workspace whose document schema the
   bad release has upgraded then opens read-only in the older version
   ([ADR-0005](adr/0005-sync-ready-data-model.md)).

Do not delete the tag or reuse its version number: the next release gets a new one. Edit the notes
of the withdrawn release to say why it was withdrawn.
