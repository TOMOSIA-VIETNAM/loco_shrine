FROM rust:1-slim-bookworm AS builder
RUN apt-get update && apt-get install -y --no-install-recommends pkg-config libssl-dev && rm -rf /var/lib/apt/lists/*
WORKDIR /app
# build context is the repository root: the app depends on the library by path
COPY Cargo.toml ./
COPY src src
WORKDIR /app/examples/todo_app
COPY examples/todo_app/Cargo.toml examples/todo_app/Cargo.lock ./
COPY examples/todo_app/.cargo .cargo
COPY examples/todo_app/migration migration
COPY examples/todo_app/src src
COPY examples/todo_app/assets assets
COPY examples/todo_app/examples examples
RUN cargo build --release --bin todo_app-cli

FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates libssl3 && rm -rf /var/lib/apt/lists/* \
    && useradd --system --create-home --home-dir /app app
WORKDIR /app
COPY --from=builder /app/examples/todo_app/target/release/todo_app-cli /app/todo_app-cli
COPY examples/todo_app/config config
RUN mkdir -p /data && chown app:app /data
USER app
ENV LOCO_ENV=production PORT=5150 BINDING=0.0.0.0
EXPOSE 5150
CMD ["/app/todo_app-cli", "start"]
