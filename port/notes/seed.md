# seed

## What exists
- `bauherr seed` (`--dir`, `--anthropic-key-file`, `--admin-password-file`): runs `bauherr seed admin` in the app container, as the npm CLI's `seed` did.
- `bauherr seed admin`: the port of `seed-workspace0.ts` (`ANTHROPIC_API_KEY[_FILE]`, `BAUHERR_ADMIN_PASSWORD[_FILE]`, `BAUHERR_ADMIN_EMAIL`, `GITHUB_TOKEN`).
- With `fake-forge`: `bauherr seed e2e|bulk` (`E2E_EMAIL`, `E2E_PASSWORD_FILE`), the shared fake forge, scripted models, `GET /api/fake-forge`.

## Deviations
- Admin seed reads all four inputs before writing; the script failed on a missing `GITHUB_TOKEN` after creating Admin and Workspace.
- The Workspace is created as the settings page does it, so the Admin also gets a membership.
- `productionGate` is not written: the schema has no such column.
- `/api/fake-forge` only reads (api.md); tests drive issues through the fake's hooks.
- Seeded `verify.changes` carry `runId` and `patchId`, and bulk records their full data, so strict parsers accept them.
- Forge calls are counted since the fake was built.
- `flate2` added for the seeded PNGs.

## Dropped
- Scripted commits of `acme/checks` (`set_commits`): the Rust fake has no commit list.

## Defects
- Admin seed resets the password of an existing Admin on every run (as the script did).
- Admin seed does not clear a sign-in lock.

## Reduce later
- `bauherr seed bulk` on its own: only `seed e2e` calls it.
