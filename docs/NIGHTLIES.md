# Signed Linux nightlies

The [nightly workflow](../.github/workflows/nightly.yml) publishes the Linux x86_64 AppImage from `main` at 13:17 UTC when the commit has changed. A manual run builds even if the commit is unchanged. It runs web and Rust tests before packaging. Versions use `0.2.0-nightly.YYYYMMDDhhmmss` so each build sorts above 0.1.0. Advance the nightly version prefix before releasing 0.2.0 stable.

## Enable publication

1. Use the signing key corresponding to the public key in [tauri.conf.json](../web/src-tauri/tauri.conf.json). Keep the private key outside the checkout and back it up securely. Losing it requires manually distributing a new trusted build.
2. Set the Actions secret `TAURI_SIGNING_PRIVATE_KEY` to the contents of the private key file. For an encrypted key also set `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`. Never put these values in source control or build logs.
3. Put the workflow on `main`, allow Actions to write releases, and run **Controlled nightly** once. The private repository stays private. On each client, install GitHub CLI and run `gh auth login` with an account that can read the repository. The rolling `nightly` prerelease must allow asset replacement.

Controlled uses `gh release download` to fetch only `latest.json` and `Controlled-x86_64.AppImage` from the fixed `nightly` release. GitHub CLI handles authentication. The workflow uploads the AppImage before replacing the manifest. The client checks for a higher version, then verifies both the artifact and its signed version before replacing the AppImage. An incomplete upload or an invalid signature leaves the installed copy in place.

For a fork, change the repository in `release_asset` and the configuration URL and create a fresh key pair from the web directory with `npx tauri signer generate -w /secure/path/nightly.key`. Copy the generated public file's contents into `plugins.updater.pubkey` before distributing the initial AppImage. An existing install only accepts releases signed by its own trusted key.
