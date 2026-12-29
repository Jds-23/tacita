import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { resolve } from "node:path";

const [modulePath, fixturePath] = process.argv.slice(2);
const wasm = createRequire(import.meta.url)(resolve(modulePath));
const fixture = JSON.parse(readFileSync(fixturePath, "utf8"));
const ENVELOPE_HEX = 2 * 1217;
const DEPOSIT_GAP = 256;
const OLD_ADDRESS = "A".repeat(1675);
const fails = (action) => assert.throws(action, Error);
const failsWith = (code, action) => assert.throws(action, (error) => error instanceof Error && error.code === code);

const wallet = wasm.Wallet.fromSeed(fixture.config, fixture.seed);
assert.equal(wallet.address, fixture.address);
assert.equal(wallet.addressId, fixture.address_id);
assert.equal(wallet.exportViewingKey(), fixture.viewing_key);
assert.equal(wasm.addressId(fixture.config, fixture.address), fixture.address_id);
failsWith("wrong_pool", () => wasm.addressId(fixture.other_config, fixture.address));
failsWith("old_address", () => wasm.addressId(fixture.config, OLD_ADDRESS));
failsWith("invalid_address", () => wasm.addressId(fixture.config, fixture.address.slice(0, -1)));
fails(() => wallet.apply({ ...fixture.batch, root: "00".repeat(32) }));
assert.equal(wallet.nextIndex, 0);
wallet.apply(fixture.batch);
assert.equal(wallet.nextIndex, fixture.batch.next_index);
assert.deepEqual(wallet.balances(), fixture.balances);
assert.deepEqual(
  wallet.history().map((entry) => entry.kind),
  ["deposited", "deposited", "deposited", "sent", "swapped"],
);

const accountSecret = (config, seed, index) => Buffer.from(wasm.Accounts.fromSeed(config, seed).secret(index)).toString("hex");
const firstAccount = accountSecret(fixture.config, fixture.seed, 0);
assert.equal(firstAccount.length, 64);
assert.equal(accountSecret(fixture.other_config, fixture.seed, 0), firstAccount);
assert.notEqual(accountSecret(fixture.config, fixture.seed, 1), firstAccount);
assert.notEqual(accountSecret(fixture.config, fixture.receiver_seed, 0), firstAccount);
fails(() => wasm.Accounts.fromSeed(fixture.config, fixture.viewing_key));

const receiver = wasm.Wallet.fromSeed(fixture.config, fixture.receiver_seed);
receiver.apply(fixture.batch);
assert.deepEqual(receiver.balances(), [{ asset: 1, available: "420", pending: "0" }]);
assert.equal(receiver.history()[0].memo, "hello");

const terms = { relayer: fixture.relayer, fee: "0", expiry_ledger: fixture.batch.ledger + 10 };
const units = fixture.balances[0].available;
assert.deepEqual(wallet.funding(1, units), { kind: "ready" });
assert.equal(wallet.funding(1, "18446744073709551615").kind, "insufficient");
const transfer = wallet.prepareTransfer(fixture.receiver, 1, units, "memo", terms).callWithoutProof();
assert.equal(transfer.operation, "transfer");
assert.deepEqual(transfer.envelopes.map((envelope) => envelope.length), [ENVELOPE_HEX, ENVELOPE_HEX]);
const again = wallet.prepareTransfer(fixture.receiver, 1, units, "memo", terms).callWithoutProof();
assert.notDeepEqual(again.envelopes, transfer.envelopes);
const withdraw = wallet.prepareWithdraw(fixture.recipient, 1, "50", { ...terms, fee: "1" }).callWithoutProof();
assert.equal(withdraw.spend.withdrawal, "50");
const order = { adapter: fixture.adapter, asset_out: 2, minimum_out: "1", route: "00" };
assert.equal(wallet.prepareSwap(order, 1, "50", terms).callWithoutProof().order.asset_out, 2);
const kept = wallet.reserveSpend(withdraw);
assert.deepEqual(wallet.pending.spends, [kept]);
assert.deepEqual(wallet.unresolved, [kept]);
assert.deepEqual(wallet.spendStatus(kept), { kind: "unresolved", expiry_ledger: terms.expiry_ledger });
failsWith("unresolved", () => wallet.prepareTransfer(fixture.receiver, 1, "5", "", terms));
failsWith("unknown_retry", () =>
  wallet.prepareTransfer(fixture.receiver, 1, "5", "", { ...terms, intent: { kind: "retry", id: "00".repeat(32) } }),
);
const retry = { ...terms, intent: { kind: "retry", id: kept.id } };
const retried = wallet.prepareTransfer(fixture.receiver, 1, "5", "", retry).callWithoutProof();
assert.ok(retried.spend.nullifiers.includes(kept.id));
const reopened = wasm.Wallet.fromSeed(fixture.config, fixture.seed);
reopened.restorePending(wallet.pending);
reopened.apply(fixture.batch);
assert.deepEqual(reopened.pending, wallet.pending);
wallet.discardUnsent(kept);
assert.equal(wallet.pending.spends.length, 0);
const distant = { ...terms, expiry_ledger: fixture.batch.ledger + wasm.maximumExpiryLedgers() + 1 };
failsWith("expiry_too_far", () => wallet.prepareTransfer(fixture.receiver, 1, "5", "", distant));
const { counter } = wallet.prepareDeposit(1, "5");
const deposits = fixture.batch.events.filter(({ operation }) => operation === "deposit").length;
assert.ok(counter >= deposits && counter < (deposits + 1) * DEPOSIT_GAP);

const restored = wasm.Wallet.fromSeed(fixture.config, fixture.seed);
restored.apply(fixture.batch);
restored.markRestored();
restored.apply({ ...fixture.batch, events: [] });
assert.equal(restored.pending.hold.kind, "until");
failsWith("restored", () => restored.prepareTransfer(fixture.receiver, 1, "5", "", terms));
restored.restart();
assert.equal(restored.nextIndex, 0);
assert.equal(restored.pending.hold.kind, "until");
restored.apply(fixture.batch);
assert.deepEqual(restored.balances(), fixture.balances);

const start = performance.now();
const proved = wallet.prepareTransfer(fixture.receiver, 1, units, "memo", terms).prove();
const milliseconds = Math.round(performance.now() - start);
assert.ok(proved.spend.proof.length > 0);
assert.equal(proved.spend.root, fixture.batch.root);

const watcher = wasm.Wallet.fromViewingKey(fixture.config, fixture.viewing_key);
watcher.apply(fixture.batch);
assert.deepEqual(watcher.balances(), fixture.balances);
assert.equal(watcher.canSpend, false);
fails(() => watcher.prepareWithdraw(fixture.recipient, 1, "50", terms));

for (const units of ["", "-1", "1.5", "01", "18446744073709551616"]) fails(() => wallet.prepareDeposit(1, units));
fails(() => wasm.Wallet.fromSeed(fixture.config, "pqseed1"));
fails(() => wasm.Wallet.fromSeed({}, fixture.seed));
fails(() => wasm.addressId(fixture.config, "AAAA"));
assert.notEqual(wasm.generateSeed(), wasm.generateSeed());
console.log(`ok wasm client, one proof of ${proved.spend.proof.length / 2} bytes in ${milliseconds} ms`);
