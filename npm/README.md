# @orbit-tools/formation

Run `npm install -g @orbit-tools/formation` to install the `formation` command, the [Formation](https://github.com/constellation-works/formation) CLI for coordinating AI coding sessions across workspaces.

This package is a thin proxy. It holds only a launcher and an installer, and the installer downloads the matching native binary from the project's GitHub Releases.

## Usage

You need Node.js 18 or newer, on macOS or Linux (see [Supported platforms](#supported-platforms)).

```sh
npm install -g @orbit-tools/formation
formation init      # install the skill and provider hooks
formation --version
```

`formation init` is the first command to run. It installs the Formation skill and hooks for each supported client whose configuration directory exists. It skips plugin-managed clients and can refuse unsafe paths or oversized plugin registries. It reports skips and refusals. For what to do next, read the [usage guide](https://github.com/constellation-works/formation/blob/HEAD/docs/usage.md#plugin-package).

To try it without a global install, run one command with `npx`:

```sh
npx -y @orbit-tools/formation group check --json < plan.json
```

The [example plan](https://github.com/constellation-works/formation/blob/HEAD/examples/plan.json) is a file you can feed to that command.

## How the install works

The package version always equals the Formation release it installs. For example, `npm install -g @orbit-tools/formation@0.1.0` installs Formation `v0.1.0`.

On install, a postinstall script does these steps:

1. It downloads `formation-checksums.txt` and its detached signature from the GitHub Release for the package version. It verifies the signature against the public key embedded in the package, requires exactly one matching release tag on the first line and reads the signed SHA-256 for the platform.
2. It downloads `formation-<target>`, checks its SHA-256 against that digest, and installs it as `binaries/formation` inside the package.
3. The `formation` wrapper forwards arguments and exit status to that binary.

The script retries a failed download up to three more times. It retries network errors, HTTP 429 and HTTP 5xx.

If any step fails, nothing is installed. That covers a missing asset, an invalid signature, a digest mismatch and an unsupported platform.

## Running `formation`

The `formation` command passes everything through to the native binary: all arguments, the standard streams, the exit status and a terminating signal.

## Update

Run `formation update` to upgrade. It never runs npm. It needs `curl` and `openssl` on `PATH`. It verifies the signed checksum list of the running version and of the target, checks that `binaries/formation` matches its own version's signed SHA-256, downloads the target binary, checks it against the target's signed SHA-256 and renames it over `binaries/formation`. Last, it refreshes the skill and the recorded hooks.

To see what would change without changing anything, run `formation update --check`.

After the update, `formation --version` shows the new release, but this package's `package.json`, wrapper and installer stay at the installed package version, so `npm ls -g` still shows that version. To move the package too, run `npm install -g @orbit-tools/formation@<version>` yourself. Until you do, `npm rebuild` or a reinstall of the same package version fetches that version's binary again.

A signed manifest without the requested tag, including the format through v0.5.0, stops installation or update. Keep the existing installation and use the [verified staging procedure](https://github.com/constellation-works/formation/blob/agent-main/RELEASING.md) with a current installer and a version-bound release.

If `binaries/formation` is not its version's signed release binary, for example a binary from a release without a signed checksum list, `formation update` changes nothing and prints a command that verifies the signed checksum list with `openssl` and installs the target into `binaries/`.

## Uninstall

Remove the skill and hooks while the CLI is still installed. Review the preview before confirming.

```sh
formation uninstall
formation uninstall --confirm
npm uninstall -g @orbit-tools/formation
```

Only unchanged files and hook groups recorded by `formation init` are removed. Your edits, other settings, groups, mail and duties stay on disk. See [Removing Formation](https://github.com/constellation-works/formation/blob/HEAD/docs/usage.md#removing-formation) for profiles, missing receipts and standalone installs.

## If the postinstall does not run

npm 12 and later block install scripts unless you approve them. The install still works without the script. The first `formation` command then downloads and verifies the binary the same way.

To move the download back to install time, approve this package's postinstall.

## Supported platforms

macOS and Linux, on arm64 or x64. Any other platform fails with `unsupported platform/arch`. Native Windows is not supported.

## Environment variables

| Variable | Effect |
|---|---|
| `FORMATION_BINARY` | Path to a local `formation` binary. Skips the download and trusts that path. |
| `FORMATION_SKIP_DOWNLOAD=1` | Skips the postinstall download. The first run then downloads and verifies the binary. |

Formation's own variables, such as `FORMATION_GROUP` and `FORMATION_HOME`, reach the binary unchanged.

## License

MIT.
