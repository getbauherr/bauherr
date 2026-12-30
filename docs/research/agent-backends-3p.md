# Bedrock, Vertex and Foundry

Decision record (getbauherr/bauherr#59).

Third-party model providers are configured on the gateway, not in the agent. The agent speaks the Anthropic Messages API to the Runner's proxy; the gateway holds the cloud credential and converts.

Rejected: giving the agent the cloud credentials and using Claude Code's native Bedrock, Vertex or Foundry modes. The agent could read them, and the traffic would bypass budgets and request logs.

No cloud call was made while deciding: behaviour against AWS, GCP and Azure is not verified.

Code: `crates/server/src/gateway/providers`.
