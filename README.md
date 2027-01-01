<p align="center"><img src="docs/images/banner.svg" width="100%" alt="Rusty Bench: Recognize and format development data offline"></p>
<h1 align="center"><img src="docs/images/icon.svg" width="40" height="40" align="middle" alt=""> Rusty Bench</h1>
<p align="center">
  <a href="https://github.com/rusty-win-tools/Bench/actions/workflows/windows.yml"><img src="https://github.com/rusty-win-tools/Bench/actions/workflows/windows.yml/badge.svg?branch=main" alt="Windows CI and release"></a>
  <a href="https://github.com/rusty-win-tools/Bench/actions/workflows/security.yml"><img src="https://github.com/rusty-win-tools/Bench/actions/workflows/security.yml/badge.svg?branch=main" alt="Repository security"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue" alt="MIT license"></a>
</p>
<p align="center"><a href="#windows-downloads">Install</a> &middot; <a href="#work-with-a-sample">Work with a sample</a> &middot; <a href="#privacy">Privacy</a> &middot; <a href="#build-and-tests">Build</a> &middot; <a href="https://github.com/rusty-win-tools/Bench/blob/main/docs/images/icon.ico?raw=true">Windows icon</a></p>

Inspect small JSON, CSV and URL samples offline on Windows. Paste a sample, review the detected format and preview a transformation before copying or exporting the result.

## Windows downloads

Choose the download that matches **Settings > System > About > System type**. No GitHub account is required.

| Your PC | Installer | Portable |
| --- | --- | --- |
| Intel or AMD (x64) | [Install x64](https://github.com/rusty-win-tools/Bench/releases/latest/download/Bench-windows-x64.msi) | [x64 ZIP](https://github.com/rusty-win-tools/Bench/releases/latest/download/Bench-windows-x64.zip) |
| Windows on Arm (ARM64) | [Install ARM64](https://github.com/rusty-win-tools/Bench/releases/latest/download/Bench-windows-arm64.msi) | [ARM64 ZIP](https://github.com/rusty-win-tools/Bench/releases/latest/download/Bench-windows-arm64.zip) |

- **Installer:** Close the app before updating. Run the MSI, then open **Rusty Bench** from Start. It installs for your account only. Uninstall in **Settings > Apps** without removing your data or portable copies.
- **Portable:** Extract the **entire ZIP** into a new folder and run `Bench.exe`. Keep `rusty-bench-engine.exe`, the runtime, resources and subfolders together.

Both formats contain the WinUI 3 app, its local Rust engine, .NET and the Windows App SDK.
`Bench.exe` alone is not a portable copy. To check the download in PowerShell, run
`Get-FileHash .\Bench-windows-x64.msi -Algorithm SHA256`, replacing the filename with your MSI or ZIP.
Compare the hash with the entry in [SHA256SUMS.txt](https://github.com/rusty-win-tools/Bench/releases/latest/download/SHA256SUMS.txt) from the same release.

## Work with a sample

1. Type or paste into **Input**, drop one UTF-8 file, or use **Open file** (`Ctrl+O`). Input is limited to 256 KiB. A UTF-8 file BOM is removed. Binary and UTF-16 files are not supported.
2. **Auto-detect** analyzes locally after a short pause. `Ctrl+Enter` requests immediate analysis. Select a sidebar format to override the guess without changing the input. Invalid structured input shows an error rather than a stale result.
3. **Preview** shows a structured table. Click a cell to copy its value, including any original line breaks. Select a transformation to read its output. **Copy** (`Ctrl+Shift+C`) and **Export** (`Ctrl+S`) use the complete named output shown beside the buttons. In Preview this defaults to the first transformation, not a rendering of the table.
4. Export writes UTF-8 without a BOM to a **new** `.txt`, `.json` or `.csv` file. Existing files are never overwritten. **Clear** discards the workspace and editor undo history after confirmation.

Tables show up to 500 rows and 32 columns; JSON subtrees whose pointer exceeds 4 KiB are omitted from the table. Hover over clipped cells for more detail. Text previews show up to 32 KiB or 500 lines. Preview limits do not truncate exports or full-output copies. Pasting can normalize CRLF to LF; open a file to preserve input line endings. `Ctrl+B` toggles the sidebar.

## Formats and decisions

- **JSON** — preview paths use JSON Pointer escaping (`~0`, `~1`). Format and Compact adjust whitespace outside strings while preserving order, escape sequences and number tokens. Duplicate keys in one object are rejected instead of silently lost. A top-level JSON string also offers **Unescape**. Parser depth and a 4 MiB indented-output limit apply.
- **CSV** — comma-separated fields, doubled quotes, quoted commas and embedded line breaks are supported. Records must have the same number of fields. All rows are data, including the first. Format quotes every field; Compact quotes only as needed. Both use CRLF between records. JSON rows returns arrays of strings. Limit: 4,096 columns and 100,000 cells. Spreadsheet formulas are not executed or sanitized; check untrusted values before opening exports in spreadsheet software.
- **URL & query** — inspect an absolute URL, `?name=value` or a bare query. Format exports component JSON with ordered query pairs, including duplicate keys. Compact returns a normalized URL or canonical form query. Query `+` means space; path `+` is literal. Query-only flags become empty values. Encode treats the whole input as a single component. No links are opened or fetched. Remove embedded URL credentials first. Limit: 8,192 query pairs.
- **Percent coding** — decode one layer of `%HH` bytes as strict UTF-8 or encode a component with only `A–Z a–z 0–9 - . _ ~` left unescaped. Use **Literal input** to encode a literal percent sign. Enable **Form style** to use `+` for spaces.
- **Timestamp** — preview UTC, Unix seconds and Unix milliseconds. Auto recognizes common 9–10 digit seconds, 12–13 digit milliseconds, epoch zero and RFC 3339 dates with an explicit time zone. Choose seconds or milliseconds manually for ambiguous values such as `-1`. Fractions are exact to nanoseconds, including before 1970. Format returns RFC 3339 UTC; Compact returns basic ISO 8601 UTC. Years 0000–9999; no leap seconds or implicit local time.
- **Plain text** — inspect UTF-8 size and counts. Format changes line endings to LF. Compact trims and collapses whitespace. Encode treats the text as a URL component.
- **Escape**, in every format, produces a JSON string literal of the original input, not the current transformation.

Auto-detection is heuristic: a comma in prose can look like CSV, a number like a timestamp or a percent sign like encoded data. Override using the sidebar.

## Privacy

Apart from optional update checks, Bench makes no network requests, does not watch the clipboard, collect credentials, execute inputs or retain input history on disk. Use synthetic or redacted data, not secrets. Processing and editor undo are in memory; clearing is not a secure memory wipe. Appearance settings, optional update preferences and the shell lock live under `%LOCALAPPDATA%\Rusty\Bench.WinUI`. Windows dialogs may remember file paths. System clipboard history/sync and exported files are outside Bench; choose a private local destination. Clipboard text cannot contain NUL; export such output instead.

## App updates

**App updates > Check for updates** compares this copy with the latest stable release on GitHub.
Turn on **Check automatically** for daily checks while the app is open and an in-app notice for each new version.
Checks are optional and off by default. They request only this app's public release address, never upload
your files or install anything. Check preferences and results are saved locally.

## Worksets and offline guide

Open **Worksets** from the sidebar or press **Ctrl+Alt+J**. Search page names,
saved worksets and the built-in guide. Press Enter to open the first matching page.
Choose **Build**, add pages in the order you use them, rearrange the steps and
save a named workset. Reopen it under **Saved** and choose a step to go there.
Press **Ctrl+Alt+J** again to pick up at the next step. A step changes the view;
it never automatically runs a command. Up to 24 worksets are stored locally in
`worksets.txt` alongside appearance settings.

To reuse inputs, drop them into the app first. **Attach last drop** adds up to
64 local paths to a draft. Saving records the paths in plain text, not the files
or unsaved changes. Review the list and use **Open inputs in this view** to send
it through the normal drop handler. Existing format and item limits still apply.
Removing a workset never removes source files.

From Hub or a shortcut, `Bench.exe --handoff "C:\Example\input"` routes local
paths through the same import flow at startup. Use supported input types only.

## WinUI 3 and local builds

The Windows downloads use WinUI 3 and a local Rust engine. Settings and
Worksets live in `%LOCALAPPDATA%\Rusty\Bench.WinUI`, separate from the classic app.

For a framework-dependent build, use the .NET 10 SDK, Windows App Runtime 2, stable Rust
for MSVC, Visual C++ tools and the Windows SDK:

```powershell
dotnet build .\winui\RustyBench.csproj -c Release -r win-x64 -p:Platform=x64
cargo test --locked --release --manifest-path .\winui\engine\Cargo.toml
```

Open `Bench.exe` in the build output. Keep `rusty-bench-engine.exe` and
the other output files beside it. Press **Ctrl+Alt+J** for Worksets and help.

For a self-contained build, run `.\release.ps1` from the repository root.
It checks the Rust engine, publishes the WinUI project and verifies the ZIP
under `dist`. The root Cargo project also contains the classic interface.
GitHub Actions builds x64 and ARM64, checks the installers against the ZIPs,
and publishes both formats and checksums only for the PR merge at the tip of `main`.

## Build and tests

Use current stable Rust with the MSVC toolchain, Windows SDK, Visual Studio C++ build tools and PowerShell on Windows x64 or ARM64. The vendored `pulse_ui` uses eframe/egui with OpenGL. Parsing uses `serde_json`, `url`, `percent-encoding`, `chrono` and a strict CSV reader. `rfd` supplies native dialogs. No runtime service or account is needed.

```powershell
cargo test --locked
cargo clippy --locked --all-targets -- -D warnings
.\release.ps1
```

Tests use synthetic data and an isolated, self-cleaning file for the no-overwrite export check. The release script validates the project and creates the Windows distribution in `dist`.

### Build the Windows installer

From the repository root in PowerShell 7.3 or later, with the .NET 10 SDK:

```powershell
.\release.ps1 -Architecture x64
.\installer\build.ps1 -Architecture x64
```

Use `arm64` in both commands for Windows on Arm. The installer script restores WiX 5.0.2
in a temporary folder and checks every installed file against the ZIP before writing
the MSI to `dist`.
