---
globs: ["**/*.rs", "**/*.ts", "**/*.tsx"]
applies: every Run that writes code
---

# No code comments

Source code has no comments, trailing ones included. Allowed: tool directives (`#!`, `// SAFETY`, `@ts-expect-error`, `/// <reference`, `eslint-disable*` with ` -- reason`, `@vite-ignore`), license headers, a doc comment on a public item whose name does not say what it does, and a link to an external dependency's issue that explains a forced workaround.
Encode the reason as a name, type, test or check instead.
