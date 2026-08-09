# Third-party notices

CoverDrop for Windows uses third-party open-source components. This notice is informational and does not replace the license texts in `third_party/licenses`.

## Poppler and poppler-data

The CoverDrop 1.0.0 Windows installer bundles the Poppler command-line renderer and its required runtime libraries from:

- Package: `Release-26.02.0-0.zip`
- Package release: https://github.com/oschwartz10612/poppler-windows/releases/tag/v26.02.0-0
- Package SHA-256: `993E4A94376ED712FAFC7058D724EA0B943D118BBD2305CD9ED55174EB85CDA5`
- Bundled `pdftoppm.exe` SHA-256: `575A2F66073B256F69084C4F12F34427E6076B7854B2505CB09ECBDC9957FD7F`
- Poppler upstream: https://gitlab.freedesktop.org/poppler/poppler
- Poppler 26.02.0 source archive: https://poppler.freedesktop.org/poppler-26.02.0.tar.xz
- Windows packaging/build scripts: https://github.com/oschwartz10612/poppler-windows/tree/v26.02.0-0

The local renderer was verified byte-for-byte against the published Windows package above. Poppler identifies itself as GPL software, not LGPL software. The package also contains poppler-data files and runtime libraries with their own notices and license terms.

Distributors of the CoverDrop installer are responsible for satisfying all applicable obligations, including preserving copyright/license notices and making complete corresponding source available where required. Merely linking to a newer upstream source release may be insufficient; source must correspond to the distributed object code.

Included license texts:

- `third_party/licenses/POPPLER-GPL-2.0.txt`
- `third_party/licenses/POPPLER-GPL-3.0.txt`
- `third_party/licenses/POPPLER-DATA-COPYING.txt`
- `third_party/licenses/POPPLER-DATA-COPYING.adobe.txt`
- `third_party/licenses/POPPLER-DATA-COPYING.gpl2.txt`

## Rust and JavaScript dependencies

CoverDrop also uses Rust crates and npm packages listed in `src-tauri/Cargo.lock` and `package-lock.json`. Each dependency remains under its own license. Before redistributing a modified build, review the locked dependency set and retain all notices required by those licenses.

## Inter font

CoverDrop bundles the Inter typeface distributed by Google Fonts. Inter is licensed under the SIL Open Font License 1.1. The license text is retained at `third_party/licenses/INTER-OFL.txt`.

- Google Fonts specimen: https://fonts.google.com/specimen/Inter
- Google Fonts source: https://github.com/google/fonts/tree/main/ofl/inter
