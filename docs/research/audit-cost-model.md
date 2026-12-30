# Cost attribution

Decision record (getbauherr/bauherr#18).

- One gateway key per Workspace carries the budget. Exhaustion answers 429 `budget_exceeded`; the crossing request is still charged, so set the budget below the real limit.
- Run, Product, Ticket and stage travel as `x-bauherr-*` request headers into the gateway's request log. Headers are claims of the client; only the key is a trust boundary.
- Rejected: one key per run (key churn, split budgets) and one route per Product.
- The gateway has no log retention of its own; Bauherr prunes.

How cost is measured today: [gateway.md](../gateway.md#how-the-cost-of-a-run-is-measured).
