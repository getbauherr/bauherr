# Runner execution model

Decision record. The earlier research on the Claude Agent SDK is obsolete: the Runner drives the pinned `claude` CLI.

- One run is one `claude -p` process with stream-json input and output, in a shallow clone, under its own system user.
- The agent gets a short environment and reaches models only through a local proxy that adds the Workspace's gateway key and the `x-bauherr-*` headers.
- Guards run as the CLI's pre-tool-use hook (`bauherr hook pre-tool-use`). Deny rules on shell commands are a help, not a boundary; the user separation and the missing credentials are.

Code: `crates/runner`. Isolation: [runner-isolation.md](../runner-isolation.md).
