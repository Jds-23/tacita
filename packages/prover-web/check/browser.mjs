import { readFile, writeFile } from "node:fs/promises";
import { createServer } from "node:http";
import { extname, join, normalize } from "node:path";
import { chromium } from "playwright-core";

const REPETITIONS = 7;
const CONTENT_TYPES = { ".html": "text/html", ".js": "text/javascript", ".wasm": "application/wasm" };
const NO_ENTROPY = 'crypto.getRandomValues = () => { throw new Error("no entropy"); };';
const [distribution, fixtures] = process.argv.slice(2);

const virtual = {
  "/": "<!doctype html><title>prover check</title>",
  "/broken/no-entropy.js": NO_ENTROPY,
  "/broken/worker.js": 'import "./no-entropy.js"; import "/dist/worker.js";',
};

async function content(path) {
  if (path in virtual) return virtual[path];
  if (path === "/broken/index.js") return readFile(join(distribution, "index.js"));
  return readFile(join(distribution, normalize(path.replace(/^\/dist\//, ""))));
}

const server = createServer(async (request, response) => {
  try {
    const path = new URL(request.url, "http://localhost").pathname;
    const body = await content(path);
    response.writeHead(200, { "content-type": CONTENT_TYPES[extname(path)] ?? "text/html" }).end(body);
  } catch {
    response.writeHead(404).end();
  }
});
await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));

const browser = await chromium.launch({ channel: "chrome", headless: true });
try {
  const page = await browser.newPage();
  await page.goto(`http://127.0.0.1:${server.address().port}/`);
  const witnesses = {};
  for (const name of ["spend", "transfer"]) {
    witnesses[name] = JSON.parse(await readFile(join(fixtures, `${name}.json`), "utf8"));
  }
  const result = await page.evaluate(run, { witnesses, repetitions: REPETITIONS });
  for (const [name, { proof, publicValues, ...measured }] of Object.entries(result.accepted)) {
    await writeFile(join(fixtures, `browser-${name}.proof.hex`), proof);
    await writeFile(join(fixtures, `browser-${name}.public.hex`), publicValues);
    console.log(`browser ${name}: ${JSON.stringify(measured)}`);
  }
  for (const [name, message] of Object.entries(result.rejected)) console.log(`browser rejects ${name}: ${message}`);
  console.log(`browser ${browser.version()} longest_main_thread_gap_ms=${result.longestGap}`);
  if (!result.isResponsive) throw new Error("proving blocked the page");
} finally {
  await browser.close();
  server.close();
}

async function run({ witnesses, repetitions }) {
  const { Prover, ProverError } = await import("/dist/index.js");
  const broken = await import("/broken/index.js");
  const bytes = (text) => Uint8Array.from(text.match(/../g), (pair) => Number.parseInt(pair, 16));
  const hex = (values) => Array.from(values, (value) => value.toString(16).padStart(2, "0")).join("");
  const note = (input) => ({
    ...input,
    spendKey: bytes(input.spendKey),
    nullifierKey: bytes(input.nullifierKey),
    blinding: bytes(input.blinding),
    value: BigInt(input.value),
    siblings: input.siblings.map(bytes),
  });
  const parse = (witness) => ({
    inputs: witness.inputs.map((input) => (input.kind === "note" ? note(input) : input)),
    outputs: witness.outputs.map(({ owner, value, blinding }) => ({
      owner: bytes(owner),
      value: BigInt(value),
      blinding: bytes(blinding),
    })),
    root: bytes(witness.root),
    withdrawal: BigInt(witness.withdrawal),
    asset: witness.asset,
    binding: bytes(witness.binding),
  });
  let longestGap = 0;
  let previous = performance.now();
  const timer = setInterval(() => {
    const now = performance.now();
    longestGap = Math.max(longestGap, now - previous);
    previous = now;
  }, 5);
  const timed = async (action) => {
    const started = performance.now();
    const value = await action();
    return [value, Math.round(performance.now() - started)];
  };
  const prover = new Prover();
  const accepted = {};
  for (const [name, text] of Object.entries(witnesses)) {
    const witness = parse(text);
    const proveMilliseconds = [];
    const proofs = [];
    for (let repetition = 0; repetition < repetitions; repetition += 1) {
      const [proof, elapsed] = await timed(() => prover.prove(witness));
      proveMilliseconds.push(elapsed);
      proofs.push(proof);
    }
    const [first, second] = proofs;
    if (hex(first.proof) === hex(second.proof)) throw new Error("two proofs of one witness are equal");
    const [, verifyMilliseconds] = await timed(() => prover.verify(first.publicValues, first.proof));
    accepted[name] = {
      proveMilliseconds,
      verifyMilliseconds,
      proofBytes: first.proof.length,
      publicAsset: first.publicAsset,
      proof: hex(first.proof),
      publicValues: hex(first.publicValues),
    };
  }
  clearInterval(timer);
  const spend = parse(witnesses.spend);
  const [proof, publicValues] = [bytes(accepted.spend.proof), bytes(accepted.spend.publicValues)];
  proof[Math.floor(proof.length / 2)] ^= 1;
  const failures = {
    "tampered proof": () => prover.verify(publicValues, proof),
    "unbalanced witness": () => prover.prove({ ...spend, withdrawal: spend.withdrawal + 1n }),
    "short root": () => prover.prove({ ...spend, root: spend.root.slice(1) }),
    "missing randomness": () => new broken.Prover().prove(spend),
  };
  const rejected = {};
  for (const [name, action] of Object.entries(failures)) {
    try {
      await action();
    } catch (error) {
      if (!(error instanceof ProverError) && !(error instanceof broken.ProverError)) throw error;
      rejected[name] = error.message;
      continue;
    }
    throw new Error(`${name} was accepted`);
  }
  await prover.verify(bytes(accepted.spend.publicValues), bytes(accepted.spend.proof));
  prover.close();
  return { accepted, rejected, longestGap: Math.round(longestGap), isResponsive: longestGap < 100 };
}
