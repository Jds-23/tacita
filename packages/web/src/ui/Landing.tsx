import { useState } from "react";
import { testRunLinks } from "../config";
import type { Disclosure } from "../disclosure";
import { messageOf } from "../errors";
import type { Session } from "../session";
import { Envelope } from "./Envelope";
import { CreateWallet, RestoreWallet } from "./Onboarding";
import { Problem } from "./common";

const EXAMPLE: Disclosure = {
  headline: "Example: a swap in this pool",
  visible: [
    { label: "Sold", value: "25 XLM" },
    { label: "Bought", value: "9.81 TUSDC" },
    { label: "Time", value: "A ledger number" },
  ],
  hidden: [
    { label: "Who traded", value: "Not on chain" },
    { label: "Who owns the output", value: "Not on chain" },
    { label: "What they have left", value: "Not on chain" },
  ],
  caution: undefined,
};

const POINTS = [
  {
    title: "One transaction, start to finish",
    text: "Your sealed note is spent, traded on Soroswap and sealed again in a single transaction. The proceeds never touch a public account.",
  },
  {
    title: "The proof is made here",
    text: "A web worker in your browser builds a hash-based proof. The pool proof uses no elliptic curve and needs no trusted setup. Your keys do not leave this device.",
  },
  {
    title: "The seed is enough",
    text: "Your notes are rebuilt from public chain data with your seed. No service holds an account for you.",
  },
] as const;

export function Landing({ session }: { session: Session }) {
  const [seed, setSeed] = useState<string>();
  const [isRestoring, setIsRestoring] = useState(false);
  const [problem, setProblem] = useState<string>();
  if (seed) return <CreateWallet session={session} seed={seed} onCancel={() => setSeed(undefined)} />;
  if (isRestoring) return <RestoreWallet session={session} onCancel={() => setIsRestoring(false)} />;
  const create = (): void => {
    session.newSeed().then(setSeed, (error: unknown) => setProblem(messageOf(error)));
  };
  return (
    <>
      <section className="hero">
        <div className="hero-text">
          <h1>Everyone sees the trade. Nobody sees the trader.</h1>
          <p className="lead">Swap tokens on Stellar testnet from a sealed balance. Assets, amounts and time are public. The person behind them is not.</p>
          <div className="row">
            <button type="button" className="primary" onClick={create}>
              Create a wallet
            </button>
            <button type="button" className="secondary" onClick={() => setIsRestoring(true)}>
              Restore from a seed
            </button>
          </div>
          {problem && <Problem>{problem}</Problem>}
        </div>
        <Envelope disclosure={EXAMPLE} seed="0301" />
      </section>
      <section className="points">
        {POINTS.map(({ title, text }) => (
          <div key={title}>
            <h2>{title}</h2>
            <p>{text}</p>
          </div>
        ))}
      </section>
      <section className="evidence" aria-label="Transactions from our own test run">
        <span className="field-label">From our own test run on testnet:</span>
        <a href={testRunLinks.swap} target="_blank" rel="noreferrer noopener">
          A private swap
        </a>
        <a href={testRunLinks.tampered} target="_blank" rel="noreferrer noopener">
          The same proof with its output redirected, refused by the pool
        </a>
      </section>
    </>
  );
}
