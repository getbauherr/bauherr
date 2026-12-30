# e2e-seed

Fixed defects:

- `seed/engine/work.rs`: the old seed ran the engine with `verifyRounds: 2`, the Rust seed with 3, so "Review rounds used up" and "Tag filter keeps failing" waited on agents; the seed now records `question.asked` (`verify-rounds`) after the second `verify.changes` (`tests/seed_e2e.rs`). Production caps unchanged.
- `seed/fake.rs#load`, `main.rs#start`: the server's fake forge did not hold the seeded tickets' issues; with `BAUHERR_E2E_FAKE_FORGE` it takes the `mirror_items` issues at start (`FakeForge::put_issue`, new hook). The old fake did not hold them either (`apps/server/src/lib/fake-forge.ts#build`), so no pull requests were added.

Old caps checked: `reporterRounds`, `failedRuns` equal the production values; `riskAreas: ['security']` affects no seeded brief (areas are none or `export`).

Tickets of several Workspaces share `acme/app` numbers: the first mirrored row gives the fake issue its title.
