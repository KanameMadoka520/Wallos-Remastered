# Build tools and test data never enter the application image.
ARG GO_IMAGE=golang:1.27.5-alpine@sha256:8a75a689dd0c842764e6df05ff6d8a06fd2c2824f3668352f747bef28e6b39fa
FROM --platform=$BUILDPLATFORM $GO_IMAGE AS deps
ENV CGO_ENABLED=0 GOTOOLCHAIN=local
WORKDIR /src/core
COPY core/go.mod core/go.sum ./
RUN go mod download && go mod verify

FROM deps AS build
COPY core/ ./
COPY tests/fixtures/agent_schema.sql tests/fixtures/upstream-v1.json /src/tests/fixtures/
RUN --network=none go test -mod=readonly -trimpath ./...
ARG TARGETARCH
ARG TARGETOS
RUN --network=none GOOS="$TARGETOS" GOARCH="$TARGETARCH" go build -mod=readonly -trimpath -buildvcs=false -ldflags="-s -w" -o /out/wallos .

FROM --platform=$BUILDPLATFORM $GO_IMAGE AS site
WORKDIR /site
COPY robots.txt service-worker.js LICENSE.md ./
COPY images/ ./images/
COPY scripts/ ./scripts/
COPY styles/ ./styles/
COPY webfonts/ ./webfonts/

FROM --platform=$BUILDPLATFORM $GO_IMAGE AS base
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
