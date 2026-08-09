# CoverDrop for Windows

CoverDrop is a privacy-friendly Windows desktop app that converts the first page of a PDF into a polished cover image. This repository is the **64-bit Windows edition** for Intel and AMD PCs.

[![Download CoverDrop 1.0.0](https://img.shields.io/badge/Download-CoverDrop%201.0.0-006bde?style=for-the-badge&logo=windows)](https://github.com/taidev/CoverDrop-Windows/releases/download/v1.0.0/CoverDrop_Windows_1.0.0_x64-setup.exe)

![CoverDrop desktop app showing a selected PDF, cover preview, and export settings](docs/coverdrop-screenshot.png)

## Download and install

- [Download CoverDrop 1.0.0 for 64-bit Windows](https://github.com/taidev/CoverDrop-Windows/releases/download/v1.0.0/CoverDrop_Windows_1.0.0_x64-setup.exe)
- [Download the repository copy directly](https://raw.githubusercontent.com/taidev/CoverDrop-Windows/main/downloads/CoverDrop_Windows_1.0.0_x64-setup.exe)
- [View the v1.0.0 release](https://github.com/taidev/CoverDrop-Windows/releases/tag/v1.0.0)

The NSIS installer targets 64-bit Windows and installs CoverDrop for all users under `C:\Program Files\CoverDrop`. Administrator approval is required. The 1.0.0 installer is not Authenticode-signed, so Microsoft Defender SmartScreen may show an **Unknown publisher** warning. Verify the SHA-256 checksum shown in the GitHub release before running it.

## Features

- Convert the first page of one PDF or a whole folder of PDFs.
- Export JPEG, PNG, WebP, or GIF images.
- Choose 72, 96, 144, 192, or 300 PPI for automatic-size exports.
- Resize by pixels, inches, centimetres, millimetres, or points.
- Fit proportionally or fill and crop from a chosen anchor.
- Preview covers quickly with an on-disk cache and preserve source subfolders in batch jobs.
- Keep duplicate output names safe by numbering them automatically.
- Use light or dark appearance without changing the source PDFs.

## Privacy

PDF processing is local. CoverDrop does not upload PDFs, previews, filenames, or generated images to a server. The bundled Poppler renderer and the image conversion pipeline run on the Windows computer. The app only opens the TaiDev website when the user selects the TaiDev link.

## Development

Requirements:

- 64-bit Windows 10 or Windows 11
- Node.js and npm
- Rust with the `x86_64-pc-windows-msvc` target
- Microsoft Visual C++ Build Tools
- A complete 64-bit Windows Poppler distribution under `src-tauri\binaries\windows-x86_64`

Install and validate:

```powershell
cd C:\CoverDrop
npm ci
npm run build
cargo test --manifest-path src-tauri\Cargo.toml
```

Build the NSIS installer from an x64 Visual Studio developer shell:

```powershell
npm run tauri build -- --bundles nsis --target x86_64-pc-windows-msvc
```

The installer is generated under `src-tauri\target\x86_64-pc-windows-msvc\release\bundle\nsis`.

Poppler executables and DLLs are deliberately excluded from this Git repository. Maintainers must obtain the documented upstream Windows package, verify it, and keep it only in the local packaging tree. See [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).

## License and third-party software

CoverDrop source code is licensed under the [GNU General Public License v3.0 or later](LICENSE).

Public Windows installers include Poppler 26.02.0 and its runtime dependencies. Poppler is GPL software, not LGPL software. Anyone redistributing an installer must comply with the applicable Poppler, poppler-data, and dependency licenses and provide access to the complete corresponding source required by those licenses. Exact provenance and source links are recorded in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).

Contributions are welcome under the same license. See [CONTRIBUTING.md](CONTRIBUTING.md) and report security issues according to [SECURITY.md](SECURITY.md).
