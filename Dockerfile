# Multi-stage Dockerfile for the self-hostable zero-knowledge Orbidesk relay server
FROM rust:1.85-slim AS builder

WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY crates ./crates

RUN cargo build --release --locked -p orbidesk-relay

FROM debian:bookworm-slim AS runtime

RUN useradd --system --uid 10001 --no-create-home --shell /usr/sbin/nologin orbidesk
COPY --from=builder /src/target/release/orbidesk-relay /usr/local/bin/orbidesk-relay

USER orbidesk
EXPOSE 21116

ENTRYPOINT ["/usr/local/bin/orbidesk-relay"]
CMD ["--bind", "0.0.0.0:21116"]
