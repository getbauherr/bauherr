FROM node:24-slim
COPY --from=oven/bun:1.4.5-debian@sha256:3dddea58e1f8f2240eca906b023fedb944f9a8352515a35309fd0c879fe00aaa /usr/local/bin/bun /usr/local/bin/bun
RUN ln -s bun /usr/local/bin/bunx
RUN apt-get update && apt-get install -y --no-install-recommends git ca-certificates procps && rm -rf /var/lib/apt/lists/*
# Each concurrent Run drops to its own user of this pool (uid = gid = FIRST_RUN_UID + slot, RUN_SLOTS in packages/runner/src/identity.ts) for the agent, its git and its proof commands.
RUN for i in $(seq 0 31); do groupadd --gid $((10001+i)) runner$i && useradd --uid $((10001+i)) --gid $((10001+i)) --no-create-home --shell /usr/sbin/nologin runner$i; done
WORKDIR /repo
# Manifests first: the install layer is reused until a manifest or the lockfile changes.
COPY package.json bun.lock ./
COPY apps/server/package.json apps/server/
COPY packages/adapters/package.json packages/adapters/
COPY packages/cli/package.json packages/cli/
COPY packages/runner/package.json packages/runner/
RUN --mount=type=cache,id=bun-cache,target=/root/.bun/install/cache bun install --frozen-lockfile
COPY . .
# `.next/cache` persists between local builds (a cache mount; CI keeps only the layer cache, no extra action is allow-listed).
RUN --mount=type=cache,id=next-cache,target=/repo/apps/server/.next/cache bun run build:packages && PAYLOAD_SECRET=build ENCRYPTION_KEY=build bun run --filter server build
# Last, so a new version, revision or build date does not bust the build layers; read at runtime (`appVersion()`), never at build time.
ARG BAUHERR_VERSION=dev
ARG BAUHERR_REVISION=
ARG BAUHERR_BUILD_DATE=
ENV BAUHERR_VERSION=$BAUHERR_VERSION BAUHERR_REVISION=$BAUHERR_REVISION BAUHERR_BUILD_DATE=$BAUHERR_BUILD_DATE
WORKDIR /repo/apps/server
ENV NODE_ENV=production PORT=3000 HOSTNAME=0.0.0.0
EXPOSE 3000
CMD ["node_modules/.bin/next", "start"]
