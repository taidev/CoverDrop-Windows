# CoverDrop development instructions

This document is the working handoff for agents and maintainers developing CoverDrop. Read it before changing code, packaging a release, or publishing to GitHub. It describes the current Windows implementation, the behavior that must remain stable, and the checks required before work is considered complete.

## 1. Project identity

- Product name shown to users: `CoverDrop`
- Windows source repository: `https://github.com/taidev/CoverDrop-Windows`
- macOS reference repository: `https://github.com/taidev/CoverDrop-macOS`
- Windows working directory: `C:\CoverDrop`
- macOS checkout, when present: `C:\CoverDrop-macOS`
- Current public version: `1.0.0`
- Windows architecture: 64-bit Intel and AMD (`x86_64`)
- Rust target: `x86_64-pc-windows-msvc`
- License: GPL-3.0-or-later

The repositories are platform-specific. Preserve feature and visual parity where practical, but do not copy platform-specific renderer, signing, environment, installer, or path logic blindly between Windows and macOS.

## 2. Product purpose and non-negotiable behavior

CoverDrop converts the first page of a PDF into a cover image. It supports individual files and recursive folder batches, JPEG/PNG/WebP/GIF output, physical and pixel dimensions, proportional fit, fill-and-crop with nine anchors, duplicate-name numbering, and preservation of source subfolders.

Maintain these guarantees:

- PDF processing remains local. Do not upload PDFs, previews, filenames, or generated images.
- Never modify a source PDF.
- The installed Windows application must work without developer tools or a system Poppler installation.
- Release builds must use the bundled renderer and fail clearly when it is missing.
- Paths containing spaces and non-ASCII characters must work.
- Keep the interface responsive during preview and batch generation.
- Preserve the existing visual design unless the task explicitly requests a redesign.
- Keep the application name `CoverDrop`, even though the repository/package is `CoverDrop-Windows`.

## 3. Repository map

- `src/main.tsx`: React interface, local UI state, Tauri command calls, preview cancellation/preloading, progress, and dialogs.
- `src/styles.css`: complete application styling, themes, bundled Inter font declarations, dialog styling, and the Generate-button icon mask.
- `public/`: logo, Generate icon, and locally bundled Inter WOFF2 files. Runtime UI must not depend on Google Fonts network requests.
- `src-tauri/src/lib.rs`: settings, validation, Poppler discovery/execution, preview cache, export planning, image processing, concurrency, Tauri commands, tests, and benchmark smoke test.
- `src-tauri/src/main.rs`: desktop entry point.
- `src-tauri/tauri.conf.json`: product metadata, window configuration, CSP, scoped asset protocol, icons, resources, and NSIS settings.
- `src-tauri/capabilities/default.json`: minimum Tauri permissions. External URL opening is restricted to `https://taidev.org`.
- `src-tauri/binaries/windows-x86_64/`: local Windows Poppler payload used for builds. This directory is intentionally ignored by Git.
- `third_party/licenses/` and `THIRD_PARTY_NOTICES.md`: retained third-party license texts, provenance, checksums, and redistribution obligations.
- `docs/`: README screenshot and GitHub social-preview assets.
- `downloads/`: public installer copy. Only the explicitly allowed final installer should be tracked.
- `RELEASE_NOTES_1.0.0.md`: release notes used for GitHub release `v1.0.0`.

## 4. Versions and metadata

For every release, keep the version identical in:

- `package.json`
- `package-lock.json`
- `src-tauri/Cargo.toml`
- `src-tauri/Cargo.lock` when Cargo updates the package entry
- `src-tauri/tauri.conf.json`
- installer filename and metadata
- README download links
- release notes
- Git tag and GitHub release title

Keep repository URLs pointed at `taidev/CoverDrop-Windows`. A version change is incomplete until all metadata, documentation, installer names, hashes, and public links agree.

## 5. Preview pipeline invariants

The optimized preview path is intentional. Do not regress it to Base64 or oversized PNG rendering.

- Render only the first page.
- Preview render is JPEG, quality 82, capped at 1,400 pixels on the longest side.
- Preview rendering currently uses 96 PPI plus the 1,400-pixel cap.
- Store previews in Tauri's application cache directory under `previews`.
- Cache key must include the canonical PDF path, file size, modification time, and `PREVIEW_CACHE_VERSION`.
- A changed PDF must produce a new key automatically.
- Retain no more than 256 preview JPEGs and remove entries older than 30 days.
- Do not clear the cache on application exit.
- Expose cached files only through Tauri's asset protocol. The allowed scope is `$APPCACHE/previews/**`.
- The frontend must use `convertFileSrc`; do not transfer preview bytes as Base64.
- Cancel obsolete preview requests when the selected PDF changes.
- Kill and wait for cancelled or timed-out Poppler processes.
- Treat `PREVIEW_CANCELLED` as expected control flow and do not display an error dialog for it.
- Preload the adjacent PDF previews after the active preview is ready.
- Run Poppler work through `spawn_blocking`, not directly on Tauri's asynchronous command thread.
- Temporary render directories must clean themselves up after success, failure, timeout, or cancellation.

When the cached preview format or rendering behavior changes, increment `PREVIEW_CACHE_VERSION` so incompatible entries are invalidated.

## 6. Export pipeline invariants

- Automatic-size exports render at the selected PPI without forced enlargement.
- Never restore unconditional `-scale-to 8000` behavior.
- The 8,000-pixel value is a safety ceiling, not a normal target.
- Custom-size render budgets use a modest allowance: 1.25× for fit and 1.5× when both crop dimensions are present.
- Explicit pixel dimensions remain exact and are independent of PPI.
- For automatic-size JPEG, let Poppler create the final JPEG and copy it directly.
- For automatic-size PNG, copy Poppler's PNG directly.
- Decode and re-encode only when custom resizing, cropping, WebP, GIF, or another conversion requires it.
- Use Lanczos3 for resizing and cropping.
- Lightweight automatic JPEG/PNG jobs at 72 or 96 PPI may use up to four workers.
- Custom-size, high-PPI, WebP, GIF, and other heavy jobs remain limited to two workers.
- Reserve destination filenames atomically with `create_new`; parallel workers must never overwrite one another.
- Duplicate names must remain `name.ext`, `name-2.ext`, `name-3.ext`, and so on.
- Recursive folder jobs must preserve source subfolder structure.
- Remove a reserved empty output file when processing fails.
- Keep the 90-second renderer timeout unless measured Windows testing supports a deliberate change.
- Keep the 10,000-file batch limit, 10,000-pixel dimension limit, and 40-million-pixel combined limit unless the limits and memory impact are explicitly reviewed.

## 7. Resolution and saved-setting rules

Supported PPI values are exactly:

- `72 (Recommended)`
- `96`
- `144`
- `192`
- `300`

Default PPI is 72. Backend validation must reject other values even if the frontend is bypassed.

Conversions:

- inches: `inches × PPI`
- centimetres: `(cm / 2.54) × PPI`
- millimetres: `(mm / 25.4) × PPI`
- points: `(points / 72) × PPI`
- pixels: unchanged

The legacy hidden 150-PPI value is migrated to 72 only when `ppi_migrated` is false. Once migration is marked complete, preserve the user's explicit PPI selection.

## 8. Windows Poppler and process handling

The expected development and packaged renderer layout is:

`src-tauri\binaries\windows-x86_64\bin\pdftoppm.exe`

The whole `binaries` resource tree is included by Tauri so required DLLs, fonts, data, and supporting resources travel with the installer.

Rules:

- In release builds, resolve only the packaged renderer from Tauri's resource directory.
- Do not silently fall back to a system `pdftoppm` in release builds.
- `PDFTOPPM_PATH` is a debug-only override for testing.
- Debug builds may use the development bundle and may fall back to the command name.
- Use `CREATE_NO_WINDOW` on Windows so Poppler never flashes a console window.
- Pass paths through `Command` arguments; never build a shell command string.
- Always kill and wait for cancelled or timed-out child processes.
- Do not add macOS-only Fontconfig environment settings unless Windows testing proves they are required.
- If Windows Poppler needs a writable persistent font cache in a future package, document the reason and location before adding it.

Before packaging, verify that `pdftoppm.exe` and every required DLL/resource are present. The current Poppler provenance and checksums are documented in `THIRD_PARTY_NOTICES.md`.

## 9. Interface rules

- Use the locally bundled Inter font consistently across text, buttons, inputs, and selects.
- Keep light and dark themes working.
- The Generate button text is exactly `Generate`; while active it is exactly `Generating...`.
- Keep the existing Generate icon from `public/generate-icon.svg`.
- Keep active progress inline.
- Success and error confirmations belong in the centered neutral modal matching Help.
- Confirmation dialogs must not use red, green, or orange treatment colors.
- Confirmation dialogs must close through OK, the close button, backdrop click, or Escape.
- PNG and GIF quality controls remain disabled and display `Automatic`.
- Resolution and Image quality stay in the same row.
- Preview cancellation must remain invisible to the user.
- Use accessible labels for icon-only buttons and dialog controls.

## 10. Security and privacy boundaries

- Production CSP must remain restrictive. Do not add broad `connect-src`, remote scripts, remote fonts, or arbitrary asset paths.
- Production preview images are allowed only from `self`, `asset:`, and the Windows Tauri asset origin `http://asset.localhost`.
- Keep `freezePrototype: true` unless a documented compatibility issue requires reconsideration.
- Tauri opener permissions are allowlisted to the exact TaiDev URL. Do not restore the broad opener default.
- Validate formats, units, PPI, input existence/type, batch size, and output dimensions in Rust.
- Do not trust frontend validation as a security boundary.
- Never log or transmit PDF contents or sensitive paths unnecessarily.
- Do not commit `.env` files, credentials, tokens, certificates, private keys, signing material, or user documents.
- Security reports should follow `SECURITY.md` and use synthetic PDFs where possible.

Dependency checks should include `npm audit` and a Rust advisory scan when available. Evaluate Rust advisories by target: Linux-only GTK findings do not automatically affect the Windows binary, but all findings must be reported accurately rather than ignored.

## 11. Licensing and repository hygiene

CoverDrop source is GPL-3.0-or-later. Public installers contain Poppler and other third-party components with their own obligations.

- Preserve `LICENSE`, `THIRD_PARTY_NOTICES.md`, and all required texts under `third_party/licenses`.
- When changing the Poppler distribution, update package version, provenance URL, package hash, renderer hash, source link, and notices.
- Verify that corresponding source obligations match the exact binaries being distributed.
- Preserve the Inter SIL Open Font License when distributing the bundled font.
- Never commit `node_modules`, `dist`, `src-tauri/target`, `src-tauri/gen`, private notes, credentials, certificates, or standalone Poppler binaries.
- Review `.gitignore` before adding generated artifacts.
- The final public installer may be tracked in `downloads`; older or intermediate installers must remain ignored.
- Do not delete or overwrite unrelated user work.

## 12. Agent workflow

Before editing:

1. Read this file, `README.md`, `THIRD_PARTY_NOTICES.md`, and the files directly involved in the task.
2. Run `git status -sb` and preserve existing user changes.
3. Inspect current behavior before assuming the macOS or Windows implementation is identical.
4. Make the smallest coherent change that satisfies the request.

While editing:

1. Keep frontend and Rust command contracts synchronized.
2. Add or update tests for backend behavior and edge cases.
3. Avoid broad permission, CSP, filesystem, or network changes.
4. Do not remove performance safeguards merely to simplify code.
5. Keep user-facing wording concise and non-technical.

Before committing or publishing:

1. Run the relevant validation suite.
2. Run `git diff --check`.
3. Review `git diff` and the exact staged file list.
4. Search staged content for secrets and forbidden build paths.
5. Stage explicit files rather than using a broad add command in a mixed worktree.
6. Confirm installer name, size, version, architecture, and SHA-256.
7. Do not upload an installer, alter a public release, or publish signing material without explicit user authorization.
8. After pushing, verify the public README, download links, release asset, screenshot, and social preview.
9. Leave the intended branch synchronized and clean.

## 13. Required validation commands

Run from PowerShell in `C:\CoverDrop`:

```powershell
npm ci
cargo fmt --manifest-path src-tauri\Cargo.toml
cargo test --manifest-path src-tauri\Cargo.toml
cargo clippy --manifest-path src-tauri\Cargo.toml --all-targets -- -D warnings
npm run build
npm audit
npm run tauri build -- --bundles nsis --target x86_64-pc-windows-msvc
```

If PowerShell passes the Clippy flags incorrectly, use:

```powershell
cargo clippy --manifest-path src-tauri\Cargo.toml --all-targets -- "-D" "warnings"
```

Do not skip a failing check. Fix it, or clearly report why it cannot run and what remains unverified.

## 14. Test expectations

Keep automated coverage for at least:

- default PPI 72
- physical-unit conversion at 72 and 300 PPI
- one-time migration from legacy 150 PPI to 72
- preservation of explicitly selected PPI
- small custom render budgets
- crop oversampling
- JPEG and PNG direct-output fast paths
- four-worker lightweight jobs
- two-worker heavy jobs
- atomic duplicate-name numbering
- existing proportional resize and anchored crop behavior
- preview rendering, cache reuse, and temporary-file cleanup where practical

Manual Windows QA for a public installer must include:

- normal PDF
- image-heavy PDF
- PDF in a path containing spaces
- PDF in a path containing non-ASCII characters
- several PDFs in one batch
- duplicate basenames
- recursive folder structure
- automatic JPEG and PNG
- custom fit and crop
- WebP and GIF
- 72 and 300 PPI
- preview switching/cancellation
- cold preview and cached preview
- installation and launch on a machine that has no system Poppler

## 15. Performance verification

Do not claim an improvement without measurements. The ignored Rust benchmark can be run by setting:

```powershell
$env:COVERDROP_BENCH_RENDERER = 'C:\CoverDrop\src-tauri\binaries\windows-x86_64\bin\pdftoppm.exe'
$env:COVERDROP_BENCH_PDF = 'C:\path\normal.pdf'
$env:COVERDROP_BENCH_HEAVY_PDF = 'C:\path\image-heavy.pdf'
$env:COVERDROP_BENCH_UNICODE_PDF = 'C:\path with spaces\unicode-name.pdf'
$env:COVERDROP_BENCH_BATCH_DIR = 'C:\path\batch'
cargo test --manifest-path src-tauri\Cargo.toml windows_performance_smoke_and_benchmark -- --ignored --nocapture
```

The 1.0.0 Windows release measurements were:

- former 8,000-pixel preview path: 17,934 ms
- optimized uncached preview: 405 ms
- cached preview lookup: approximately 81 microseconds
- former default export path: 19,441 ms
- default JPEG export at 72 PPI: 189 ms
- custom 1200×800 export: 1,168 ms
- six-file batch: 430 ms

Treat these as historical reference values, not guaranteed results. Record hardware, inputs, build profile, and new timings when comparing future changes.

## 16. Windows installer and release process

The NSIS installer is configured as `perMachine`, uses `src-tauri/icons/icon.ico`, requires administrator approval, and installs under `C:\Program Files\CoverDrop`.

Preferred filename pattern:

`CoverDrop_Windows_<version>_x64-setup.exe`

The generated installer is normally under:

`src-tauri\target\x86_64-pc-windows-msvc\release\bundle\nsis`

Release checklist:

1. Confirm all versions and metadata match.
2. Run the complete validation suite.
3. Inspect the installer as a 64-bit Windows executable.
4. Confirm bundled Poppler, DLLs, and resources are present.
5. Install and run without a system Poppler installation.
6. Complete the manual PDF matrix.
7. Copy the verified installer into `downloads` using the preferred name.
8. Calculate SHA-256 and update README/release notes.
9. Review staged files for secrets, build output, and standalone renderer binaries.
10. Commit and push source deliberately.
11. Create/update tag and release only after explicit authorization.
12. Upload the exact verified installer and confirm GitHub's asset digest.
13. Verify the repository direct-download URL and release-asset URL return successfully.
14. Keep SmartScreen guidance accurate.

Current 1.0.0 installer reference:

- File: `downloads\CoverDrop_Windows_1.0.0_x64-setup.exe`
- Size: 14,193,307 bytes
- SHA-256: `2E28230960B8D1F774815836EE7EA0CD2F07F53714320550C801ED8BCC43924A`
- Release: `https://github.com/taidev/CoverDrop-Windows/releases/tag/v1.0.0`

The 1.0.0 Windows installer is not Authenticode-signed. Users may see Microsoft Defender SmartScreen's `Unknown publisher` warning. Never claim an installer is signed unless its signature is verified on the final file.

## 17. macOS parity guidance

The macOS repository is the visual and feature reference, but platform-specific release rules differ.

- Compare UX, wording, features, screenshots, README structure, and performance behavior when asked for parity.
- Keep the direct-download badge above the featured screenshot in both repositories.
- Windows supports x64 Intel and AMD PCs; the current macOS release supports Apple Silicon only.
- Windows uses NSIS and MSVC; macOS uses a DMG and native macOS targets.
- Windows release renderer layout uses `bin\pdftoppm.exe`; macOS layouts use the native executable without `.exe`.
- Do not copy macOS Fontconfig settings, signing language, notarization steps, resource paths, or process flags into Windows.
- Do not change the other platform's repository unless the user explicitly places it in scope.

## 18. Definition of done

A development task is complete only when:

- the requested behavior is implemented, not merely audited
- existing functionality and visual design are preserved unless intentionally changed
- relevant automated checks pass
- appropriate manual behavior is verified
- performance claims have measured evidence
- security and licensing implications are reviewed
- documentation and version metadata are current
- the exact staged file list contains only intended files
- any public change is verified after upload
- signing, packaging, licensing, or functional limitations are reported clearly
- the local repository is left in the expected clean, synchronized state
