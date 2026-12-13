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

`formation init` is the first command to run. It installs the Formation skill and hooks for each supported client whose configuration directory exists, except a client whose Formation plugin is already installed or whose directory or a target file (for example `.codex/hooks.json`) is writable by group or other users. A refused client is reported as skipped while other clients still install, or `init` fails naming each refusal when no client can install. Its report gives the reason for each skip. For what to do next, read the [usage guide](https://github.com/constellation-works/formation/blob/HEAD/docs/usage.md#plugin-package).

To try it without a global install, run one command with `npx`:

```sh
npx -y @orbit-tools/formation roster check --json < roster.json
```

The [example roster](https://github.com/constellation-works/formation/blob/HEAD/examples/roster.json) is a file you can feed to that command.

## How the install works

The package version always equals the Formation release it installs. For example, `npm install -g @orbit-tools/formation@0.1.0` installs Formation `v0.1.0`.

On install, a postinstall script does these steps:

1. It downloads the **sidecar**, the file `formation-<target>.sha256` that holds the binary's SHA-256 digest, from the GitHub Release whose tag is `v` plus this package's version. The target names your platform, such as `aarch64-apple-darwin`. It checks that the sidecar is a bare lowercase SHA-256 digest before it fetches the binary.
2. It downloads `formation-<target>` from the same release.
3. It checks the binary's SHA-256 digest against the sidecar.
4. It installs the binary and exposes it as the `formation` command.

The script retries a failed download up to three more times. It retries network errors, HTTP 429 and HTTP 5xx.

If any step fails, nothing is installed. That covers a missing asset, an invalid sidecar, a digest mismatch and an unsupported platform.

## Running `formation`

The `formation` command passes everything through to the native binary: all arguments, the standard streams, the exit status and a terminating signal.

## Update

Run `formation update` to upgrade. For an npm install, it runs `npm install -g @orbit-tools/formation@<version>`. Then it checks that the package reports the target binary version. Last, it refreshes the skill and the recorded hooks.

To see what would change without changing anything, run `formation update --check`.

### If the update stops partway

When the binary check fails after the install, `formation update` exits nonzero and reports that convergence is pending. The skill and hooks are not yet refreshed. Recover in three steps:

1. Run the npm install command that `update` reported, to repair the package.
2. Run `formation --version` and check it prints the target version.
3. Run `formation update --version <target>`, with the target `update` reported, to refresh the skill and hooks.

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

Formation's own variables, such as `FORMATION_ROOM` and `FORMATION_HOME`, reach the binary unchanged.

## License

MIT.
