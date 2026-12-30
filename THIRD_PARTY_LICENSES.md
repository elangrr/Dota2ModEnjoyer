# Third-party licenses

Dota 2 Mod Enjoyer is licensed under the GNU General Public License, version 3 or later ([LICENSE](LICENSE)). The app (`Dota2ModEnjoyer.exe`) and the command-line tool (`dme.exe`) bundle one open-source font and open-source Rust libraries, all compatible with GPL-3.0-or-later.

## Font

`Dota2ModEnjoyer.exe` embeds the Inter typeface (Copyright (c) 2016 The Inter Project Authors, `https://github.com/rsms/inter`), licensed under the SIL Open Font License, Version 1.1 (`SIL OFL 1.1`). The full license text and copyright notice are in [assets/fonts/Inter-LICENSE.txt](assets/fonts/Inter-LICENSE.txt).

## Rust libraries

Both Windows programs are compiled from Rust crates pinned in [Cargo.lock](Cargo.lock). Direct dependencies include `eframe`, `fastrand`, `clap`, `anyhow`, `serde`, `serde_json`, `thiserror`, `ed25519-compact`, `sha1`, `sha2`, `md-5`, `crc32fast`, `memchr`, `miniz_oxide`, `png`, `raw-window-handle`, `windows-sys`, and `winreg` (with `tempfile` for tests).

The table below lists the license families used by the third-party crates compiled into the Windows binaries.

| License | Crates |
|---|---|
| MIT and Apache-2.0 | Most dependencies, including `eframe`, `egui`, `epaint`, `winit`, `glutin`, `clap`, `anyhow`, `serde`, `serde_json`, `thiserror`, `ed25519-compact`, `sha1`, `sha2`, `md-5`, `crc32fast`, `png`, `windows-sys`, `winreg`, `dpi` (`Apache-2.0 AND MIT`), `adler2` (`0BSD OR MIT OR Apache-2.0`), `byteorder-lite` and `memchr` (`Unlicense OR MIT`), and `self_cell` (`Apache-2.0 OR GPL-2.0-only`, used under `Apache-2.0`) |
| BSD-2-Clause | `zerocopy` and `zerocopy-derive` (dual-licensed under `BSD-2-Clause OR Apache-2.0 OR MIT`) |
| BSD-3-Clause | `moxcms` and `pxfm` (dual-licensed under `BSD-3-Clause OR Apache-2.0`) |
| ISC | `libloading` |
| BSL-1.0 | `clipboard-win` and `error-code` |
| Zlib | `foldhash`, `zlib-rs`, and multi-licensed crates including `bytemuck`, `bytemuck_derive`, `cursor-icon`, `glow`, `miniz_oxide`, `raw-window-handle`, `zune-core`, and `zune-jpeg` |
| Unicode-3.0 | `unicode-ident` and `unicode-properties` (alongside `MIT OR Apache-2.0`) |

## Additional notices

The `cfg_aliases` crate (MIT License) uses macro code adapted from `tectonic_cfg_support::target_cfg!` from the Tectonic project (`https://github.com/tectonic-typesetting/tectonic`), under the following MIT License notice.

```text
tectonic_cfg_support is licensed under the MIT License.

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```
