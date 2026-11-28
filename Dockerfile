# syntax=docker/dockerfile:1
# Build (until Kith's openworkplace-phase1 branch is published, its worktree is a named context):
#   docker build --build-context kith=../../kith-openworkplace -t openworkplace:dev .
FROM rust:1.100-alpine3.24 AS build
RUN apk add --no-cache build-base
# Use the image's own toolchain, so rust-toolchain.toml does not download another.
ENV RUSTUP_TOOLCHAIN=1.100.0
# The web client: the wasm32 target, and the wasm-bindgen command of the version
# Cargo.lock names, which must match the library it is built with.
RUN rustup target add wasm32-unknown-unknown
COPY Cargo.lock /tmp/Cargo.lock
RUN version=$(awk '/^name = "wasm-bindgen"$/ { getline; gsub(/version = |"/, ""); print; exit }' /tmp/Cargo.lock) \
  && cargo install wasm-bindgen-cli --version "$version" --locked
# The workspace reaches Kith at ../../kith-openworkplace, so keep the same layout.
WORKDIR /src/ai/openworkplace
COPY --from=kith Cargo.toml Cargo.lock /src/kith-openworkplace/
COPY --from=kith crates /src/kith-openworkplace/crates
COPY . .
RUN cargo build --release --locked -p openworkplace-server --features embedded-hub \
  && cp target/release/openworkplace /openworkplace
# Also puts the PDF preview's frame and the vendored PDF.js (checked against its
# checksums; nothing is downloaded) under /web/pdfjs.
RUN sh scripts/build-web.sh /web
RUN mkdir -p /var-lib/openworkplace/blobs

FROM gcr.io/distroless/static-debian13:nonroot
LABEL org.opencontainers.image.title="OpenWorkplace" \
      org.opencontainers.image.licenses="Apache-2.0" \
      org.opencontainers.image.source="https://github.com/CarterCole/openworkplace"
COPY --from=build /openworkplace /usr/local/bin/openworkplace
COPY --from=build /web /usr/share/openworkplace/web
COPY --from=build --chown=65532:65532 /var-lib/openworkplace /var/lib/openworkplace
USER 65532:65532
# `serve` answers it; there is no shell or HTTP client in the image. Containers of this
# image that run another command and end, such as `migrate`, are not affected.
HEALTHCHECK --interval=30s --timeout=10s --start-period=30s --start-interval=2s --retries=3 \
  CMD ["/usr/local/bin/openworkplace", "healthcheck"]
ENV OPENWORKPLACE_BLOB_DIR=/var/lib/openworkplace/blobs \
    OPENWORKPLACE_WEB_DIR=/usr/share/openworkplace/web
VOLUME ["/var/lib/openworkplace"]
ENTRYPOINT ["/usr/local/bin/openworkplace"]
CMD ["serve"]
