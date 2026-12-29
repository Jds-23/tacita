# House rules

- No comments or doc comments. Names carry the meaning.
- Named constants, bounded loops, assertions for invariants, typed errors for bad input. Never panic on input.
- No unit tests, `#[test]`, test directories or tests in CI. One deploy workflow is allowed. Correctness lives in `scripts/check*`.
- `crates/spec` is frozen. Only the coordinator changes it. Never copy its constants or formulas.
- Commits: one line `type(scope): summary`, no body, no trailers. Rebase on master, never force. Never push to a remote.
- Work in your own git worktree under `.worktrees/<name>`, merge to local master in small steps, keep master building.
- Testnet only. Never commit secrets.
- Report measured numbers apart from estimates.
