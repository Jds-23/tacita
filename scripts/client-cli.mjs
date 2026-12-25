import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { chmodSync, mkdtempSync, readFileSync, readdirSync, rmSync, statSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const [binary, deployment] = process.argv.slice(2);
const root = mkdtempSync(join(tmpdir(), "pqswap-check-"));
const PRIVATE_FILE = 0o600;
const PRIVATE_DIRECTORY = 0o700;
const UNREACHABLE = "http://127.0.0.1:9";

const secret = (name, text, mode = PRIVATE_FILE) => {
  const path = join(root, name);
  writeFileSync(path, text);
  chmodSync(path, mode);
  return path;
};
const passphrase = secret("passphrase", "a long enough passphrase\n");
const other = secret("other", "another long passphrase\n");
const exposed = secret("exposed", "a long enough passphrase\n", 0o644);

const run = (wallet, file, ...rest) =>
  spawnSync(
    binary,
    ["--deployment", deployment, "--wallet", join(root, wallet), "--passphrase-file", file, "--rpc", UNREACHABLE, ...rest],
    { encoding: "utf8" },
  );
const passes = (...call) => {
  const result = run(...call);
  assert.equal(result.status, 0, result.stderr);
  return result.stdout;
};
const fails = (pattern, ...call) => {
  const result = run(...call);
  assert.equal(result.status, 1, `${call} gave ${result.status}: ${result.stderr}`);
  assert.match(result.stderr, pattern);
  assert.doesNotMatch(result.stderr, /panicked/);
};

try {
  const created = passes("first", passphrase, "init", "--show-seed");
  const seed = created.match(/pqseed1\w+/)[0];
  const address = passes("first", passphrase, "address");
  assert.ok(created.includes(address.match(/address id +(\w+)/)[1]));
  const viewing = passes("first", passphrase, "export-viewing-key");
  assert.match(viewing, /^pqview1\w+\n$/);

  const directory = join(root, "first");
  assert.equal(statSync(directory).mode & 0o777, PRIVATE_DIRECTORY);
  for (const name of readdirSync(directory)) {
    assert.equal(statSync(join(directory, name)).mode & 0o777, PRIVATE_FILE, name);
    assert.ok(!readFileSync(join(directory, name), "utf8").includes(seed));
  }

  fails(/already holds a wallet/, "first", passphrase, "init");
  fails(/passphrase|decrypt/i, "first", other, "address");
  fails(/exposed|permission|readable|users/i, "first", exposed, "address");
  fails(/wallet/i, "missing", passphrase, "address");
  fails(/./, "first", passphrase, "sync");
  const key = secret("key", "not a key\n");
  fails(/secret key/, "first", passphrase, "deposit", "XLM", "1", "--account-key", key);
  for (const amount of ["0.00000001", "abc", "1e5", "99999999999999999999"]) {
    fails(/amount|decimal|large|number/i, "first", passphrase, "deposit", "XLM", amount, "--account-key", key);
  }
  fails(/asset/i, "first", passphrase, "deposit", "NOPE", "1", "--account-key", key);
  fails(/address/i, "first", passphrase, "send", "XLM", "1", "--to", "AAAA", "--account-key", key);

  const seedFile = secret("seed", seed);
  fails(/./, "second", passphrase, "recover", "--seed-file", seedFile);
  assert.equal(passes("second", passphrase, "address"), address);
  assert.equal(passes("second", passphrase, "export-viewing-key"), viewing);

  const vault = join(directory, "vault.json");
  const sealed = JSON.parse(readFileSync(vault, "utf8"));
  const flipped = (sealed.ciphertext[0] === "0" ? "1" : "0") + sealed.ciphertext.slice(1);
  writeFileSync(vault, JSON.stringify({ ...sealed, ciphertext: flipped }));
  fails(/passphrase|decrypt/i, "first", passphrase, "address");
  writeFileSync(vault, "{}");
  fails(/./, "first", passphrase, "address");
  console.log("ok cli: vault, permissions and input errors");
} finally {
  rmSync(root, { recursive: true });
}
