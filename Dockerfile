# Ankurit v9 — Rust server.   docker build -t ankurit . && docker run -p 3000:3000 --env-file .env ankurit
# ---- 1. build ----
FROM rust:1-slim-bookworm AS build
WORKDIR /src
COPY Cargo.toml Cargo.lock build.rs ./
COPY src ./src
COPY api ./api
COPY lib ./lib
COPY public ./public
RUN cargo build --release --bin ankurit

# ---- 2. small image that only runs it ----
FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends wget && rm -rf /var/lib/apt/lists/* && mkdir -p /app && chown nobody /app
WORKDIR /app
COPY --from=build /src/target/release/ankurit /app/ankurit
COPY public ./public
ENV PORT=3000
EXPOSE 3000
USER nobody
HEALTHCHECK --interval=30s --timeout=5s CMD wget -qO- http://127.0.0.1:${PORT}/api/status || exit 1
CMD ["/app/ankurit"]

# The old Node.js server is still in the project. To build that instead, use:
#   FROM node:22-alpine / WORKDIR /app / COPY package.json server.js ./ / COPY lib ./lib / COPY public ./public / CMD ["node", "server.js"]
