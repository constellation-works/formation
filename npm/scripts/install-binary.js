#!/usr/bin/env node
'use strict';

const fs = require('node:fs');
const path = require('node:path');
const https = require('node:https');
const crypto = require('node:crypto');

const PKG = require('../package.json');
const BINARY_REPO = PKG.config.formation.binaryRepo;
// The npm version equals the Formation release tag without its `v`: `0.1.0`
// installs the binaries of `v0.1.0`. A tag is never resolved any other way.
const BINARY_VERSION = `v${PKG.version}`;
const PKG_ROOT = path.resolve(__dirname, '..');
const BIN_DIR = path.join(PKG_ROOT, 'binaries');

const TARGETS = Object.freeze({
  'darwin-arm64': 'aarch64-apple-darwin',
  'darwin-x64': 'x86_64-apple-darwin',
  'linux-arm64': 'aarch64-unknown-linux-gnu',
  'linux-x64': 'x86_64-unknown-linux-gnu',
});
const MAX_BINARY_BYTES = 256 * 1024 * 1024;
const MAX_CHECKSUM_BYTES = 16 * 1024;
const MANIFEST = 'formation-checksums.txt';
// Keep this trust anchor in sync with release-signing.pub.
const RELEASE_KEY = `-----BEGIN PUBLIC KEY-----
MIIBojANBgkqhkiG9w0BAQEFAAOCAY8AMIIBigKCAYEAoVIRPEj4rzgBViTkdNhD
iUWbU+0sgVPb0vXyqZcSAO59ZU2HMgc0Hc4wPt2MZJbK48FUkV/nFWxp4DXTji8b
u0zLtCxWyu0Bpu67zRZkEJqpxot3H+lA9Q6KgKKG2Tp9qGSl5PgfxIXuf3zSKbMC
8UHbMrwH4FfjdFidoNsdNh/nReUuynk4twZGv6HY75Oyj2i407YIJrosdGYJ3/gr
LVTOYtUex5krgAnkb2msUagyPw2FWf4fHU+FH9LfOhwjaQBtHfP21gmWAy8xZjS1
mksa0Qbi1UuZCjDbhLkpYNdHWcj+oQmOXA2U5uYo7wPPDeE3fK0BD2posd2UlFiF
bI63vg/INyR4K9mS99dem3aYoE0WoclXTaXDoLcQlwYCZeWFjW67aJgJ3BsduBJX
xLDqhOWA8WJSRp8lq0numb51RgEGWguHHYgYy4vA/dOrkVj77Cdwfx+9EbVOJoCc
DVb8xb/uo3Tz6OsmXwvcX0N6/ydw2SCRztTxlQemoqj5AgMBAAE=
-----END PUBLIC KEY-----
`;
const RETRY_DELAYS_MS = [4000, 8000, 16000];
const MAX_REDIRECTS = 5;
const SOCKET_TIMEOUT_MS = 30000;

function log(msg) {
  process.stderr.write(`formation (npm): ${msg}\n`);
}

function fail(msg) {
  log(msg);
  process.exit(1);
}

function resolveTarget(platform, arch) {
  const target = TARGETS[`${platform}-${arch}`];
  if (!target) {
    throw new Error(
      `unsupported platform/arch: ${platform}-${arch}. Supported: ${Object.keys(TARGETS).join(', ')}`
    );
  }
  return target;
}

function releaseUrls(repo, version, target) {
  const asset = `formation-${target}`;
  const base = `https://github.com/${repo}/releases/download/${version}`;
  return {
    asset,
    binaryUrl: `${base}/${asset}`,
    checksumUrl: `${base}/${MANIFEST}`,
    signatureUrl: `${base}/${MANIFEST}.sig`,
  };
}

function fetchAttempt(url, maxBytes, redirectsLeft = MAX_REDIRECTS) {
  return new Promise((resolve, reject) => {
    const failure = (err, retryable) => reject(Object.assign(err, { retryable }));
    const request = https
      .get(url, { headers: { 'user-agent': 'formation npm installer' } }, (res) => {
        if (res.statusCode >= 300 && res.statusCode < 400 && res.headers.location) {
          res.resume();
          if (redirectsLeft <= 0) return failure(new Error(`too many redirects fetching ${url}`), false);
          let next;
          try {
            next = new URL(res.headers.location, url);
          } catch (err) {
            return failure(err, false);
          }
          if (next.protocol !== 'https:') {
            return failure(new Error('release download redirected to a non-HTTPS URL'), false);
          }
          return resolve(fetchAttempt(next, maxBytes, redirectsLeft - 1));
        }
        if (res.statusCode !== 200) {
          res.resume();
          const retryable = res.statusCode === 429 || (res.statusCode >= 500 && res.statusCode <= 599);
          return failure(
            Object.assign(new Error(`HTTP ${res.statusCode} fetching ${url}`), { statusCode: res.statusCode }),
            retryable
          );
        }
        const chunks = [];
        let size = 0;
        res.on('data', (chunk) => {
          size += chunk.length;
          if (size > maxBytes) {
            res.destroy();
            return failure(new Error(`${url} is larger than ${maxBytes} bytes`), false);
          }
          chunks.push(chunk);
        });
        res.on('end', () => resolve(Buffer.concat(chunks)));
        res.on('error', (err) => failure(err, true));
      })
      .on('error', (err) => failure(err, true));
    request.setTimeout(SOCKET_TIMEOUT_MS, () => request.destroy(new Error(`download timed out fetching ${url}`)));
  });
}

// Four attempts per URL. Only network errors, HTTP 429 and 5xx are retried.
async function fetchBuffer(url, maxBytes, sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms))) {
  for (let attempt = 0; ; attempt += 1) {
    try {
      return await fetchAttempt(url, maxBytes);
    } catch (err) {
      if (!err.retryable || attempt >= RETRY_DELAYS_MS.length) throw err;
      const delay = RETRY_DELAYS_MS[attempt];
      log(`download failed (${err.message}); retrying in ${delay / 1000}s...`);
      await sleep(delay);
    }
  }
}

function sha256(buf) {
  return crypto.createHash('sha256').update(buf).digest('hex');
}

function parseChecksum(text, asset) {
  const entries = text.split('\n').filter((line) => line.slice(64) === `  ${asset}`);
  const digest = entries[0]?.slice(0, 64);
  if (entries.length !== 1 || !/^[0-9a-f]{64}$/.test(digest)) {
    throw new Error(`missing or invalid signed SHA-256 for ${asset}`);
  }
  return digest;
}

function verifyBinary(asset, binary, expected) {
  const actual = sha256(binary);
  if (actual !== expected) {
    throw new Error(`SHA-256 mismatch for ${asset}: expected ${expected}, got ${actual}`);
  }
}

// Stage the binary beside `destPath` and rename it into place so `destPath`
// only ever holds a complete, executable file. The bin shim treats an existing
// file as installed, so a partial write (ENOSPC, kill) must never land there.
function installBinary(contents, destPath, fsImpl = fs) {
  const tempPath = path.join(
    path.dirname(destPath),
    `.${path.basename(destPath)}.${process.pid}.${crypto.randomBytes(4).toString('hex')}.tmp`
  );
  try {
    fsImpl.writeFileSync(tempPath, contents, { flag: 'wx', mode: 0o755 });
    fsImpl.chmodSync(tempPath, 0o755);
    fsImpl.renameSync(tempPath, destPath);
  } catch (err) {
    fsImpl.rmSync(tempPath, { force: true });
    throw err;
  }
}

function describeFetchError(err, url, asset) {
  if (err.statusCode === 404) {
    return `release asset ${asset} was not found at ${url}; check that the release is published with its assets`;
  }
  return `failed to download ${url}: ${err.message}`;
}

// Downloads, verifies and installs one platform binary. Every input is a
// parameter so tests can drive all four platforms without a network.
async function install({
  platform = process.platform,
  arch = process.arch,
  version = BINARY_VERSION,
  repo = BINARY_REPO,
  binDir = BIN_DIR,
  fetch = fetchBuffer,
  publicKey = RELEASE_KEY,
} = {}) {
  if (!/^v(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)$/.test(version)) {
    throw new Error(`invalid release version: ${version}`);
  }
  const target = resolveTarget(platform, arch);
  const { asset, binaryUrl, checksumUrl, signatureUrl } = releaseUrls(repo, version, target);
  log(`installing formation ${version} for ${target}...`);

  async function fetchMetadata(url, name) {
    try {
      return await fetch(url, MAX_CHECKSUM_BYTES);
    } catch (err) {
      throw new Error(describeFetchError(err, url, name));
    }
  }

  const manifest = await fetchMetadata(checksumUrl, MANIFEST);
  const signature = await fetchMetadata(signatureUrl, `${MANIFEST}.sig`);
  if (!crypto.verify('sha256', manifest, {
    key: publicKey, padding: crypto.constants.RSA_PKCS1_PADDING,
  }, signature)) {
    throw new Error(`invalid release checksum signature for ${version}`);
  }
  const text = manifest.toString('utf8');
  const [header, ...rows] = text.split('\n');
  if (header !== '# release ' + version || rows.some(row => row.startsWith('# release '))) {
    throw new Error('invalid signed release identity for ' + version);
  }
  const expected = parseChecksum(text, asset);

  let binary;
  try {
    binary = await fetch(binaryUrl, MAX_BINARY_BYTES);
  } catch (err) {
    throw new Error(describeFetchError(err, binaryUrl, asset));
  }
  verifyBinary(asset, binary, expected);

  fs.mkdirSync(binDir, { recursive: true });
  const destPath = path.join(binDir, 'formation');
  installBinary(binary, destPath);
  log(`installed formation binary at ${destPath}`);
  return destPath;
}

async function main() {
  if (process.env.FORMATION_SKIP_DOWNLOAD === '1') {
    log('FORMATION_SKIP_DOWNLOAD=1 set; skipping binary download.');
    return;
  }
  if (process.env.FORMATION_BINARY) {
    log(`FORMATION_BINARY=${process.env.FORMATION_BINARY} set; skipping download (bin shim will use it directly).`);
    return;
  }
  await install();
}

if (require.main === module) {
  main().catch((err) => fail(err && err.message ? err.message : String(err)));
}

module.exports = {
  BINARY_VERSION,
  TARGETS,
  install,
  installBinary,
  parseChecksum,
  releaseUrls,
  resolveTarget,
  sha256,
  verifyBinary,
};
