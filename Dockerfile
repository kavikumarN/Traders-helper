# The React app.
FROM node:22-slim AS web
WORKDIR /app
COPY apps/web/package.json apps/web/package-lock.json ./
RUN npm ci
COPY apps/web ./
RUN npm run build

# The Rust server. The cache mounts keep later builds short.
FROM rust:1.100-slim-trixie AS server
WORKDIR /app
COPY Cargo.toml Cargo.lock ./
COPY crates crates
ARG CARGO_BUILD_JOBS=default
RUN --mount=type=cache,target=/usr/local/cargo/registry --mount=type=cache,target=/app/target \
    cargo build --release --locked -p server && cp target/release/traders-helper /usr/local/bin/

FROM debian:trixie-slim
# Needed to check the certificates of Alice Blue and the news service.
COPY --from=server /etc/ssl/certs/ca-certificates.crt /etc/ssl/certs/
RUN useradd --uid 10001 --no-create-home trader && install -d -o trader -g trader -m 700 /data
COPY --from=server /usr/local/bin/traders-helper /usr/local/bin/
COPY --from=web /app/dist /web
ENV DATA_DIR=/data WEB_DIR=/web BIND_ADDRESS=0.0.0.0
USER trader
VOLUME /data
EXPOSE 8787
# The server shuts down cleanly on the same signal as Ctrl+C.
STOPSIGNAL SIGINT
CMD ["traders-helper"]
