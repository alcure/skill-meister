# Multi-stage build for Skill Meister by Alcure (Ubuntu/Debian glibc runtime).
FROM rust:1.97-slim-bookworm AS builder

RUN apt-get update && apt-get install -y --no-install-recommends \
    pkg-config \
    libssl-dev \
    perl \
    make \
    ca-certificates \
    && rm -rf /var/lib/apt/lists/*

WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
COPY assets ./assets

RUN cargo build --release --bin skill-meister

FROM debian:bookworm-slim AS runtime

RUN apt-get update && apt-get install -y --no-install-recommends \
    ca-certificates \
    git \
    curl \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --system --create-home --home-dir /data --uid 10001 skillmeister

COPY --from=builder /src/target/release/skill-meister /usr/local/bin/skill-meister

ENV SKILL_MEISTER_DATA_DIR=/data
ENV SKILL_MEISTER_BIND=0.0.0.0:49400
EXPOSE 49400

USER skillmeister
WORKDIR /data

HEALTHCHECK --interval=30s --timeout=5s --start-period=10s --retries=3 \
    CMD curl -fsS http://127.0.0.1:49400/healthz || exit 1

ENTRYPOINT ["/usr/local/bin/skill-meister"]
CMD ["serve", "--bind", "0.0.0.0:49400", "--enable-mcp"]
