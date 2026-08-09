# Contributing to CoverDrop for Windows

Thank you for helping improve CoverDrop. Contributions are accepted under the GNU GPL v3.0 or later.

## Development workflow

1. Fork the repository and create a focused branch.
2. Install dependencies with `npm ci`.
3. Run `npm run build` and `cargo test --manifest-path src-tauri\Cargo.toml`.
4. Describe user-visible changes and testing in the pull request.

Preserve the local-processing privacy model. Do not add analytics, upload PDF content, or send filenames off-device without an explicit design discussion and clear user consent.

## Poppler packaging

Do not commit Poppler executables or DLLs. For local release builds, place the verified 64-bit renderer under `src-tauri\binaries\windows-x86_64`. Any distributed installer must include applicable license notices and a compliant way to obtain the complete corresponding source. Update `THIRD_PARTY_NOTICES.md` whenever the renderer version or package changes.

Never commit credentials, private notes, certificates, signing keys, generated installers outside `downloads`, `node_modules`, `dist`, or `src-tauri\target`.
