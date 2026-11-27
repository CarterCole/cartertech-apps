# syntax=docker/dockerfile:1
# Build (until Kith's openworkplace-phase1 branch is published, its worktree is a named context):
#   docker build --build-context kith=../../kith-openworkplace -t openworkplace:dev .
FROM rust:1.100-alpine3.24 AS build
RUN apk add --no-cache build-base
# Use the image's own toolchain, so rust-toolchain.toml does not download another.
ENV RUSTUP_TOOLCHAIN=1.100.0
# The workspace reaches Kith at ../../kith-openworkplace, so keep the same layout.
WORKDIR /src/ai/openworkplace
COPY --from=kith Cargo.toml Cargo.lock /src/kith-openworkplace/
COPY --from=kith crates /src/kith-openworkplace/crates
COPY . .
RUN cargo build --release --locked -p openworkplace-server --features embedded-hub \
  && cp target/release/openworkplace /openworkplace
RUN mkdir -p /var-lib/openworkplace/blobs

FROM gcr.io/distroless/static-debian13:nonroot
LABEL org.opencontainers.image.title="OpenWorkplace" \
      org.opencontainers.image.licenses="Apache-2.0" \
      org.opencontainers.image.source="https://github.com/CarterCole/openworkplace"
COPY --from=build /openworkplace /usr/local/bin/openworkplace
COPY --from=build --chown=65532:65532 /var-lib/openworkplace /var/lib/openworkplace
USER 65532:65532
ENV OPENWORKPLACE_BLOB_DIR=/var/lib/openworkplace/blobs
VOLUME ["/var/lib/openworkplace"]
ENTRYPOINT ["/usr/local/bin/openworkplace"]
CMD ["serve"]
