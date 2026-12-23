# kontod and the Kundenportal as one image: `docker build -t kontod .`
# The bank channel, apart from kontod: `docker build --target ebicsd -t ebicsd .`
# Base images are pinned by digest; the Rust image follows rust-toolchain.toml.

FROM rust:1.100-trixie@sha256:df62ac7989cb1de3fe91497ed50fdb5148534baafcb75bdabef0a5f7b965f7a2 AS source
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
COPY services ./services
COPY web/konto-wasm ./web/konto-wasm

# The module the portal recomputes a bill with.
FROM source AS wasm
RUN rustup target add wasm32-unknown-unknown
RUN --mount=type=cache,target=/usr/local/cargo/registry,sharing=locked \
    --mount=type=cache,target=/src/target,id=konto-wasm \
    cargo build --locked -p konto-wasm --profile wasm --target wasm32-unknown-unknown \
 && cp target/wasm32-unknown-unknown/wasm/konto_wasm.wasm /

FROM node:26-trixie-slim@sha256:d1bc497dd8ceb2b022365a924f667bca16d1cfe64079911ede70f426a8346818 AS portal
WORKDIR /src/web
COPY web/package.json web/package-lock.json ./
RUN npm ci --no-audit --no-fund
COPY web ./
# demo.html is the page the website frames; a company's portal has no use for it.
RUN npm run build && rm dist/demo.html dist/assets/demo-*.js
COPY --from=wasm /konto_wasm.wasm dist/

FROM source AS build
RUN --mount=type=cache,target=/usr/local/cargo/registry,sharing=locked \
    --mount=type=cache,target=/src/target,id=konto-build \
    cargo build --locked --release -p kontod \
 && cp target/release/kontod /

# The energy community's two months for the demo (deploy/demo): never part of kontod's image.
FROM source AS seed-build
RUN --mount=type=cache,target=/usr/local/cargo/registry,sharing=locked \
    --mount=type=cache,target=/src/target,id=konto-seed \
    CARGO_PROFILE_DEV_DEBUG=0 cargo build --locked -p kontod --example community \
 && cp target/debug/examples/community /

FROM gcr.io/distroless/cc-debian13:nonroot@sha256:147226966a55b5d45e282d5c504872f2b0abcc2ef2a3a7eba44f8e175f872bdd AS seed
COPY --from=seed-build /community /usr/local/bin/
USER nonroot:nonroot
ENTRYPOINT ["/usr/local/bin/community"]

FROM source AS ebicsd-build
RUN --mount=type=cache,target=/usr/local/cargo/registry,sharing=locked \
    --mount=type=cache,target=/src/target,id=konto-ebicsd \
    cargo build --locked --release -p ebicsd \
 && cp target/release/ebicsd /

# Holds the bank keys: mount the keyring read-only and the quarantine as a volume.
FROM gcr.io/distroless/cc-debian13:nonroot@sha256:147226966a55b5d45e282d5c504872f2b0abcc2ef2a3a7eba44f8e175f872bdd AS ebicsd
COPY --from=ebicsd-build /ebicsd /usr/local/bin/
ENV EBICSD_QUARANTINE=/home/nonroot/quarantine
USER nonroot:nonroot
ENTRYPOINT ["/usr/local/bin/ebicsd"]

# The default target, last.
FROM gcr.io/distroless/cc-debian13:nonroot@sha256:147226966a55b5d45e282d5c504872f2b0abcc2ef2a3a7eba44f8e175f872bdd AS kontod
COPY --from=build /kontod /usr/local/bin/
COPY --from=portal /src/web/dist /usr/share/konto/portal
ENV KONTO_BIND=0.0.0.0:8080 \
    KONTO_PORTAL=/usr/share/konto/portal
EXPOSE 8080
# Probes and metrics stay on 127.0.0.1:9090 inside the container unless KONTO_OPS_BIND says
# otherwise. The image has no shell: the binary asks itself.
HEALTHCHECK --interval=10s --timeout=5s --start-period=10s --retries=3 \
    CMD ["/usr/local/bin/kontod", "healthcheck"]
USER nonroot:nonroot
ENTRYPOINT ["/usr/local/bin/kontod"]
