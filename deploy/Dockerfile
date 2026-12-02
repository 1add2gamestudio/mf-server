# Builds the hbbs and hbbr binaries from this repository. Not verified (no docker here).
FROM rust:1-bookworm AS builder
WORKDIR /src
COPY . .
RUN cargo build --release --bins

FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/*
COPY --from=builder /src/target/release/hbbs /usr/local/bin/hbbs
COPY --from=builder /src/target/release/hbbr /usr/local/bin/hbbr
WORKDIR /data
EXPOSE 21115 21116 21116/udp 21117 21118 21119
