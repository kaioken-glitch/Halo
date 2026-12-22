# --- Build stage ---
FROM rust:bookworm AS builder
WORKDIR /app
COPY . .
RUN cargo build --release -p lb-server

# --- Runtime stage ---
FROM debian:bookworm-slim

# yt-dlp[default] pulls in yt-dlp-ejs, which YouTube's JS challenges need (with deno).
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates curl python3 python3-pip unzip \
    && pip3 install --no-cache-dir --break-system-packages -U "yt-dlp[default]" \
    && curl -fsSL https://deno.land/install.sh | DENO_INSTALL=/usr/local sh \
    && rm -rf /var/lib/apt/lists/*

COPY --from=builder /app/target/release/lb-server /usr/local/bin/lb-server

ENV PORT=10000 \
    LB_DATA=/tmp/lb-data \
    LB_DENO=/usr/local/bin/deno \
    RUST_LOG=lb_server=info,tower_http=info
EXPOSE 10000
CMD ["/usr/local/bin/lb-server"]
