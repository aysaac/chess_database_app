# Releasing

Installers are built by GitHub Actions (`.github/workflows/release.yml`) and
attached to a GitHub release, one per version tag. **Only Linux and Windows are
built since v1.0.1**; macOS is commented out in the workflow's matrix:

| Platform | Installers |
|---|---|
| Linux x86-64 | `.AppImage`, `.deb`, `.rpm` (built on Ubuntu 22.04, so the AppImage runs on glibc ≥ 2.35) |
| Windows x86-64 | NSIS `-setup.exe`, `.msi` |
| macOS Apple silicon and Intel | `.dmg` each |

Each one bundles the official Stockfish 19 for its platform (ENG-09) via
`scripts/fetch-stockfish.sh` and `app/src-tauri/tauri.stockfish.json`.

The Linux job repacks the AppImage without the libwayland Tauri bundles,
which stopped it from starting on newer distributions
(`scripts/fix-appimage.sh` says why).

## Cutting a release

1. Set the new version in all three places (they must agree):
   - `Cargo.toml` → `[workspace.package] version`
   - `app/package.json` → `version` (and run `npm install` in `app/` to update
     the lock file)
   - `app/src-tauri/tauri.conf.json` → `version` (this one names the
     installers)
2. Run the checks (AGENTS.md → Commands), commit and merge to `main`.
3. Tag the merged commit and push the tag:
   ```sh
   git tag v0.2.0
   git push origin v0.2.0
   ```
4. The workflow fails at once if the tag doesn't match `tauri.conf.json`.
   Otherwise, after about 20 minutes, a **draft** release named
   "Chess Database v0.2.0" has every installer attached.
5. On GitHub → Releases, open the draft, add what changed to the
   notes, and **Publish**. From then on, installed copies offer it
   ([App updates](#app-updates-inf-05)).

A failed build leaves the draft partly filled. Delete the draft and the tag
(`git push --delete origin v0.2.0`, `git tag -d v0.2.0`), fix, and tag
again.

To build the installers without releasing, run the workflow by hand
(Actions → Release → Run workflow) or open a PR that changes it: the
installers are attached to the run as artifacts.

## Signing

Nothing is code-signed yet, so the first launch warns (the release notes
say how to get past it):

- **Windows:** SmartScreen. Signing needs a code-signing certificate (or
  Azure Trusted Signing); Tauri reads it from `bundle.windows`.
- **macOS:** the app is ad-hoc signed (`bundle.macOS.signingIdentity: "-"`),
  so Gatekeeper offers "Open Anyway" instead of calling it damaged. Signing
  and notarizing properly needs an Apple Developer account ($99/year) and
  the `APPLE_*` secrets tauri-action reads.

## App updates (INF-05)

Since the first release after v1.1.0, installed copies update themselves from
the **latest published release**, which is what's on `main` when you tag it. A
merge alone offers nothing to anyone, and neither does a draft: **publishing
the release is what sends it out**. A release marked as a pre-release isn't
offered either.

- At start-up (unless it's turned off in Settings) the database manager reads
  `releases/latest/download/latest.json`, and offers a newer version in a bar.
  **Update and restart** downloads it, asks the other windows to close (they
  ask about unsaved games) and restarts as the new version. Nothing installs
  by itself.
- It waits while a job that writes runs (an import), and on Windows while a
  second copy of the app is open, which the installer would close without
  asking. Cancel stops it until the installation starts. If a window was opened
  while a `.deb` or `.rpm` waited for the password, the app stays open and
  offers **Restart now**.
- Each kind of installation gets its own kind of installer: AppImage, `.deb`
  and `.rpm` (these two ask for the administrator's password), setup.exe and
  `.msi` (asks for permission). A copy built from source can't update itself.
- The app only installs files signed with the project's **update key**, for the
  version announced. This isn't code signing: SmartScreen still warns about
  installers downloaded with a browser.
- v1.1.0 and older have no updater: they need one last installer by hand.

**Once, before the first release with updates:** run
`scripts/setup-update-key.sh`. It makes the key, puts the private one in the
repository's secrets (`TAURI_SIGNING_PRIVATE_KEY`) and the public one in
`tauri.conf.json`: commit and merge that. Back the private key's file up. If
it's lost, no installed copy can ever be updated again except by hand. Until
this is done, the workflow stops at a version tag and says so.

The workflow signs the installers (`tauri.updater.json`), signs the AppImage
again after `fix-appimage.sh` changed it, and its last job writes
`latest.json` from the signatures (`scripts/update-manifest.mjs`), which fails
if they were made with another key than `tauri.conf.json`'s. Before
publishing, check that the draft has `latest.json`.

`scripts/smoke/app-update.sh` tests an update end to end on Linux.

## Installing over an installed version

- **setup.exe:** asks once, closes the app, replaces it in its folder and
  starts it again; databases, settings and shortcuts stay
  (`app/src-tauri/windows/installer-hooks.nsh`). Tauri's own pages offer to
  uninstall first instead, and the installer stopped with "Error opening file
  for writing: stockfish.exe" when an engine still ran. Over an `.msi`
  installation, it uninstalls that one first. `/S` (silent) works too.
- **`.msi`:** replaces an older `.msi` installation. Over a setup.exe one it
  leaves two entries in "Apps & features", so point people to setup.exe.
- **`.deb`, `.rpm`:** `sudo apt install ./FILE.deb`, `sudo dnf install ./FILE.rpm`
  or `sudo rpm -U FILE.rpm` (`rpm -i` refuses when it's installed).
- **AppImage:** nothing is installed; the new file replaces the old one.

The release workflow installs the setup.exe twice on Windows, the second time
over the running app and engine.
