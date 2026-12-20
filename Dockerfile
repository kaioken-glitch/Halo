# --- Build stage ---
FROM rust:1.85-bookworm AS builder
WORKDIR /app

# Copy workspace manifests and source
COPY . .

# Build only the server binary in release mode
RUN cargo build --release -p lb-server

# --- Runtime stage ---
FROM debian:bookworm-slim
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/*

COPY --from=builder /app/target/release/lb-server /usr/local/bin/lb-server

ENV PORT=10000
EXPOSE 10000
CMD ["/usr/local/bin/lb-server"]