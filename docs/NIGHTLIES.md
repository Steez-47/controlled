# Signed Linux releases

The [Controlled releases workflow](../.github/workflows/nightly.yml) tests the web and Rust workspaces and packages the Linux x86_64 AppImage from `main`.

## Stable releases

1. Set the same stable version in the workspace and web package, update both lockfiles and push the tested commit to `main`.
2. Run **Controlled releases** on `main` with **Create a draft stable release** checked, or run `gh workflow run nightly.yml --ref main -f stable=true`.
3. Check the draft's commit, AppImage, signature, SHA256SUMS and latest.json. Add release notes, then publish as the latest release. Each stable tag must be unique, such as `v0.2.0`.

Clients fetch [the latest stable manifest](https://github.com/Steez-47/controlled/releases/latest/download/latest.json). Each manifest points to the AppImage under its exact version tag so a new release cannot change the download mid-update.

## Nightlies

The workflow runs at 13:17 UTC when the commit has changed. A manual run without the stable option rebuilds even if the commit is unchanged. The nightly version increments the stable patch number and appends a UTC timestamp, for example `0.2.1-nightly.20261215131700` after `0.2.0`.

The rolling `nightly` prerelease must allow asset replacement. The workflow uploads the AppImage before replacing [the nightly manifest](https://github.com/Steez-47/controlled/releases/download/nightly/latest.json). A temporary mismatch fails signature verification and leaves the installed copy in place.

## Signing

Use the key corresponding to the public key in [tauri.conf.json](../web/src-tauri/tauri.conf.json). Keep the private key outside the checkout and back it up securely. Losing it requires manually distributing a new trusted build.

Set the Actions secret `TAURI_SIGNING_PRIVATE_KEY` to the private key file contents. For encrypted keys also set `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`. Never put these values in source control or build logs. Allow Actions to write releases.

Controlled checks for a higher version, restricts downloads to the selected GitHub release and verifies the signature and signed version before replacing the AppImage. Both feeds use public HTTPS downloads. For a fork, change the repository URLs in the desktop Rust code and Tauri configuration, generate a new key pair with `npx tauri signer generate -w /secure/path/updater.key` in the web directory and set `plugins.updater.pubkey` before distributing the initial build.
