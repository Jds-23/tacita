FROM rust:1.100.1-slim-trixie@sha256:ad7ede69a91f2774ba938f9beeb7971568f056854f269b7be7b27cfb4d72062e AS services-build
WORKDIR /app
COPY Cargo.toml Cargo.lock ./
COPY contracts contracts
COPY crates crates
RUN cargo build --release --locked --package indexer --package relayer --package faucet \
  && install -D --target-directory /out target/release/indexer target/release/relayer target/release/faucet \
  && rm -rf target "$CARGO_HOME/registry" "$CARGO_HOME/git"

FROM rust:1.100.1-slim-trixie@sha256:ad7ede69a91f2774ba938f9beeb7971568f056854f269b7be7b27cfb4d72062e AS wasm-build
RUN apt-get update \
  && apt-get install --yes --no-install-recommends jq \
  && rm -rf /var/lib/apt/lists/* \
  && rustup target add wasm32-unknown-unknown
WORKDIR /app
COPY Cargo.lock ./
RUN version="$(sed -n '/^name = "wasm-bindgen"$/{n;s/^version = "\(.*\)"$/\1/p;}' Cargo.lock)" \
  && cargo install --locked --root target/tools --target-dir /tmp/tools-build --version "${version:?}" wasm-bindgen-cli \
  && rm -rf /tmp/tools-build "$CARGO_HOME/registry" "$CARGO_HOME/git"
COPY Cargo.toml ./
COPY contracts contracts
COPY crates crates
COPY scripts/build-client-web scripts/build-client-web
RUN scripts/build-client-web web /out \
  && rm -rf target/release target/wasm32-unknown-unknown "$CARGO_HOME/registry" "$CARGO_HOME/git"

FROM oven/bun:1.2.21-slim@sha256:9759e7229cd7c2939d960420bdb8dc5dc3b3dda0285f8601226606e5fd97dfdf AS bun

FROM node:23.11.1-slim@sha256:86191b94d2a163be41f3dc7fe5e5fcaca8ba2f1be7275d98a06343483c17414a AS web-build
COPY --from=bun /usr/local/bin/bun /usr/local/bin/bun
WORKDIR /app/packages/web
COPY packages/web/package.json packages/web/bun.lock ./
RUN bun install --frozen-lockfile && rm -rf /root/.bun
COPY deployments /app/deployments
COPY packages/web ./
COPY packages/connect/src /app/packages/connect/src
COPY --from=wasm-build /out src/wasm
ARG SITE_URL
RUN WEB_INDEXER_URL="${SITE_URL:?}" WEB_RELAYER_URL="$SITE_URL" WEB_FAUCET_URL="$SITE_URL" bun run build --logLevel warn

FROM debian:trixie-slim@sha256:faa19aad47c2bab02ff384beff2e98af8a452d6a089015a639b502e123d48979 AS services
RUN apt-get update \
  && apt-get install --yes --no-install-recommends ca-certificates curl jq \
  && rm -rf /var/lib/apt/lists/* \
  && groupadd --gid 10001 tacita \
  && useradd --uid 10001 --gid 10001 --home-dir /data --no-create-home --shell /usr/sbin/nologin tacita \
  && install --directory --owner 10001 --group 10001 --mode 0700 /data
WORKDIR /app
COPY --from=services-build /out/indexer /out/relayer /out/faucet /usr/local/bin/
COPY deployments/testnet.json deployments/testnet.json
COPY deploy/compose.yml deploy/relayer-policy.json deploy/faucet-policy.json deploy/
COPY --chmod=0755 deploy/start-relayer deploy/start-relayer
USER 10001:10001

FROM caddy:2.11.9-alpine@sha256:003a97808e781aa9f7e75cc2f43d34d461099031faf5e20faefb9f61126836f0 AS web
RUN chown -R 10001:10001 /data /config
COPY deploy/Caddyfile /etc/caddy/Caddyfile
COPY --from=web-build /app/packages/web/dist /srv/app
USER 10001:10001
