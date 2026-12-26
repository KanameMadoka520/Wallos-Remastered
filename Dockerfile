# BuildKit. Only the dependency fetch uses the network. Compile and test on
# the requested Linux architecture. Neither Cargo nor test data ships.
ARG RUST_IMAGE=rust:1.100.1-alpine3.25@sha256:1906bb6dd3d6de828a5b0707f06fb35c1f1de4e79c3bceb0193df54e7caa6d32
FROM $RUST_IMAGE AS deps
WORKDIR /src/core
ENV CARGO_BUILD_JOBS=4 CARGO_NET_RETRY=4
COPY core/Cargo.toml core/Cargo.lock ./
RUN mkdir -p src && touch src/main.rs && cargo fetch --locked && rm -r src

FROM deps AS build
COPY core/ ./
COPY tests/fixtures/upstream-v1.json /src/tests/fixtures/
RUN --mount=type=cache,id=wallos-rust-1.100,target=/src/core/target,sharing=locked --network=none \
    cargo clean --frozen --release -p wallos && \
    cargo test --frozen --release && cargo build --frozen --release && \
    mkdir /out && cp target/release/wallos /out/wallos && \
    readelf -d /out/wallos > /tmp/linked.txt && ! grep -q NEEDED /tmp/linked.txt

FROM --platform=$BUILDPLATFORM $RUST_IMAGE AS site
WORKDIR /site
COPY robots.txt service-worker.js LICENSE.md ./
COPY images/ ./images/
COPY scripts/ ./scripts/
COPY styles/ ./styles/
COPY webfonts/ ./webfonts/

FROM --platform=$BUILDPLATFORM $RUST_IMAGE AS base
RUN --network=none set -eu; \
    mkdir -p /rootfs/etc/ssl/certs /rootfs/tmp /rootfs/usr/local/bin; \
    cp /etc/ssl/certs/ca-certificates.crt /rootfs/etc/ssl/certs/; \
    chmod 1777 /rootfs/tmp; \
    for dir in db backups images/uploads/logos; do \
        path=/rootfs/var/www/html/$dir; mkdir -p "$path"; chown 82:82 "$path"; chmod 0700 "$path"; \
    done

FROM scratch AS runtime
COPY --from=base /rootfs/ /
WORKDIR /var/www/html
USER 82:82
EXPOSE 8282
STOPSIGNAL SIGTERM
ENTRYPOINT ["/usr/local/bin/wallos"]
HEALTHCHECK --interval=30s --timeout=6s --start-period=60s --start-interval=3s --retries=3 \
    CMD ["/usr/local/bin/wallos","health"]

FROM runtime AS release
COPY --from=site /site/ /var/www/html/
COPY --from=build /out/wallos /usr/local/bin/wallos
ARG RELEASE_ID=local
LABEL local.release.id=$RELEASE_ID
