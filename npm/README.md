# @orbit-tools/formation

npm proxy for the [Formation](https://github.com/constellation-works/formation) CLI.

On install, it downloads the `formation-<target>` binary from the GitHub Release whose tag is `v` plus this package's version, checks it against the release's `formation-<target>.sha256` sidecar and exposes it as the `formation` command. A missing asset, an invalid sidecar or a digest mismatch fails the install and installs nothing.

## Usage

```sh
npm install -g @orbit-tools/formation
formation init      # install the skill and provider hooks
formation --version

# One-shot, without a global install
npx -y @orbit-tools/formation roster check --json < roster.json
```

All arguments, standard streams, the exit status and a terminating signal pass through to the native binary. The package version always equals the Formation release it installs, so `npm install -g @orbit-tools/formation@0.1.0` installs Formation `v0.1.0`.

`formation update` upgrades an npm install by running `npm install -g @orbit-tools/formation@<version>`, verifies the package wrapper reports the target binary version, then refreshes the skill and recorded hooks. If binary verification fails after installation, update exits nonzero and reports that convergence is pending. Repair the package with the reported npm install command, check `formation --version`, and rerun `formation update --version <target>` with the reported target to refresh the skill and hooks.

npm 12 and later block install scripts unless you approve them. If the postinstall does not run, the first `formation` command downloads and verifies the binary the same way, so the install still works; approve the package's postinstall to move the download to install time.

## Supported platforms

macOS and Linux on arm64 or x64. Other platforms fail with `unsupported platform/arch`; native Windows is not supported.

## Environment variables

| Variable | Effect |
|---|---|
| `FORMATION_BINARY` | Path to a local `formation` binary. Skips the download and trusts that path. |
| `FORMATION_SKIP_DOWNLOAD=1` | Skips the postinstall download. The first run then downloads and verifies the binary. |

Formation's own variables, such as `FORMATION_ROOM` and `FORMATION_HOME`, reach the binary unchanged.

## License

MIT.
