FROM oven/bun:1.4.5-debian@sha256:3dddea58e1f8f2240eca906b023fedb944f9a8352515a35309fd0c879fe00aaa AS web
WORKDIR /repo
# Manifests first: the install layer is reused until a manifest or the lockfile changes.
COPY package.json bun.lock ./
COPY web/package.json web/
RUN --mount=type=cache,id=bun-cache,target=/root/.bun/install/cache bun install --frozen-lockfile
COPY tsconfig.base.json ./
COPY docs/design/tokens.json docs/design/
COPY web web
RUN bun run build

FROM node:24-slim AS claude
# The CLI the Runner drives (the version of the bundled binary of @anthropic-ai/claude-agent-sdk 0.3.312 that the TypeScript image shipped), pinned by version and by the sha512 of the registry tarball.
ARG CLAUDE_CODE_VERSION=2.1.312
ARG CLAUDE_CODE_SHA512_X64=sha512-oj55HL9uasLWzym5eZNgC8xyk0N0H4hw8WdN0DeDuAlquhs2d4hhkQVZcRKvJarBB37IU9bbEGXZwtuhsex6EQ==
ARG CLAUDE_CODE_SHA512_ARM64=sha512-2BYrAYcr5q9mG/7qD8NN8Mnh8YLvW1cj6O9WjLXHh4OoraA+vjwAYkP7dMyGXQ/nQW/ydw483j8G91dmsMBXPA==
ARG TARGETARCH
RUN if [ "$TARGETARCH" = arm64 ]; then arch=arm64; want=$CLAUDE_CODE_SHA512_ARM64; else arch=x64; want=$CLAUDE_CODE_SHA512_X64; fi \
    && mkdir /cc && cd /cc \
    && npm pack --silent "@anthropic-ai/claude-code-linux-$arch@$CLAUDE_CODE_VERSION" \
    && got="sha512-$(node -e 'process.stdout.write(require("crypto").createHash("sha512").update(require("fs").readFileSync(process.argv[1])).digest("base64"))' ./*.tgz)" \
    && [ "$got" = "$want" ] || { echo "claude-code tarball hash mismatch: $got"; exit 1; } \
    && tar xzf ./*.tgz \
    && install -m 0755 package/claude /usr/local/bin/claude

FROM rust:1.99-trixie AS build
WORKDIR /repo
COPY Cargo.toml Cargo.lock ./
COPY crates/core/Cargo.toml crates/core/
COPY crates/forge/Cargo.toml crates/forge/
COPY crates/runner/Cargo.toml crates/runner/
COPY crates/server/Cargo.toml crates/server/
# Dependencies first, built from empty crates: this layer is reused until a Cargo.toml or the lockfile changes.
RUN for c in core forge runner server; do mkdir -p crates/$c/src && touch crates/$c/src/lib.rs; done \
    && echo 'fn main() {}' > crates/server/src/main.rs \
    && cargo build --release --locked -p bauherr-server
ARG BAUHERR_FEATURES=
COPY crates crates
COPY deploy deploy
# The empty crates above are newer than the copied sources; without this cargo would keep them.
RUN find crates -name '*.rs' -exec touch {} + \
    && cargo build --release --locked -p bauherr-server ${BAUHERR_FEATURES:+--features $BAUHERR_FEATURES}


FROM debian:trixie-slim
# procps: the Runner ends a Run with `kill -KILL -1` as the run user. docker-cli and the compose plugin: `bauherr init`, `up`, `down`, `status` and `upgrade` drive the host's Docker (socket mounted) when run from this image.
RUN apt-get update && apt-get install -y --no-install-recommends git ca-certificates procps docker-cli docker-compose && rm -rf /var/lib/apt/lists/*
# Each concurrent Run drops to its own user of this pool (uid = gid = FIRST_RUN_UID + slot, 32 slots) for the agent, its git and its proof commands.
RUN for i in $(seq 0 31); do groupadd --gid $((10001+i)) runner$i && useradd --uid $((10001+i)) --gid $((10001+i)) --no-create-home --shell /usr/sbin/nologin runner$i; done
COPY --from=claude /usr/local/bin/claude /usr/local/bin/claude
COPY --from=build /repo/target/release/bauherr /usr/local/bin/bauherr
WORKDIR /app
COPY --from=web /repo/web/dist web/dist
COPY pack pack
COPY CONTEXT.md ./
# Last, so a new version, revision or build date does not bust the build layers; read at runtime, never at build time.
ARG BAUHERR_VERSION=dev
ARG BAUHERR_REVISION=
ARG BAUHERR_BUILD_DATE=
ENV BAUHERR_VERSION=$BAUHERR_VERSION BAUHERR_REVISION=$BAUHERR_REVISION BAUHERR_BUILD_DATE=$BAUHERR_BUILD_DATE PORT=3000
EXPOSE 3000
HEALTHCHECK --interval=10s --timeout=5s --start-period=30s --retries=12 CMD ["bauherr", "healthcheck"]
# No USER line, on purpose: the worker claims a run user with setuid/setgid/chown and the app writes the root-owned 0700 gateway volume, so both start as root (the worker drops its capabilities in compose and every Run's agent runs as an unprivileged runner user).
CMD ["bauherr", "serve"]
