# Security

## Reporting a security issue

Please do not open a public GitHub issue for a security bug. Report it privately through [GitHub Security Advisories](https://github.com/elangrr/Dota2ModEnjoyer/security/advisories/new) on `github.com/elangrr/Dota2ModEnjoyer`.

Include what helps reproduce the problem, such as the app version, your Windows version, the steps to trigger it, and what happened. The maintainer will look into the report and prepare a fix before sharing details publicly.

## How updates are verified

The app checks `https://github.com/elangrr/Dota2ModEnjoyer/releases/latest/download/update.json` over HTTPS using Windows WinHTTP.

Every release manifest is signed with an Ed25519 private key kept offline by the maintainer. Before the app trusts a manifest, it checks that signature against the public key built into `Dota2ModEnjoyer.exe`.

When you click Update, the app downloads the new `Dota2ModEnjoyer.exe` over HTTPS and checks both its exact byte size and its SHA-256 hash against the signed manifest. If the signature, size, or hash does not match, the downloaded file is discarded and never run.

## Antivirus flags and VirusTotal

Both `Dota2ModEnjoyer.exe` and `dme.exe` are standalone native Windows executables compiled from Rust and are not signed with a paid code-signing certificate. Some antivirus learning models flag unsigned native programs by mistake, even when the code has not changed much between builds.

Every release is scanned on VirusTotal before it goes out, and the links to the full reports are listed in [README.md](README.md#virus-scans). A release is held back if Microsoft Defender flags either program. Never turn off Windows Defender to run the app. If a scanner flags a release, you can report the false positive to that vendor or build both programs from the public source code yourself.

## Privacy and network access

Dota 2 Mod Enjoyer sends no telemetry, analytics, or personal data. It never reads Steam logins or session files and never attaches to or reads the running Dota 2 process.

Its only network requests are HTTPS downloads from GitHub. The app asks GitHub whether a newer version is out, downloads the update when you click Update, and downloads the weekly `draft.json` and `builds.json` files when you open the Draft or Builds pages. While In-game shop builds is turned on, it also downloads `builds.json` without the Builds page being opened, such as when the app starts.

When you press Report, the app opens a pre-filled issue page on GitHub in your browser so you can review everything before posting. Your Windows profile path and account name are removed from the text before the browser opens.
