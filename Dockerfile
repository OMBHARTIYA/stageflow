# Builds the public showcase (`stageflow showcase`) for a web host such as Vercel or Render.
# Everything in it comes from this repository: the example data is made here, by stageflow
# itself, so no data file is ever copied in. See .dockerignore for what may go along.

FROM rust:1.100-bookworm AS build
WORKDIR /src
# the 3D viewer is compiled for the browser; the version matches Cargo.lock
RUN rustup target add wasm32-unknown-unknown && cargo install wasm-bindgen-cli --version 0.2.130 --locked
COPY Cargo.toml Cargo.lock ./
COPY viewer/Cargo.toml viewer/
COPY viewer/src viewer/src
COPY src src
COPY showcase showcase
RUN cargo build --release --locked
RUN cargo build --release --locked -p viewer --target wasm32-unknown-unknown \
 && wasm-bindgen --target web --no-typescript --out-dir viewer/pkg target/wasm32-unknown-unknown/release/viewer.wasm
WORKDIR /app
RUN cp /src/target/release/stageflow . && mkdir viewer && cp -r /src/viewer/pkg viewer/
COPY configs/office.toml configs/office_brackets.toml configs/steel.toml configs/batches.toml configs/
RUN ./stageflow generate --dataset office && ./stageflow generate --dataset steel && ./stageflow generate --dataset batches

FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends libssl3 && rm -rf /var/lib/apt/lists/*
WORKDIR /app
COPY --from=build /app .
USER nobody
ENV PORT=80
CMD ["sh", "-c", "exec ./stageflow showcase --host 0.0.0.0 --port ${PORT:-80}"]
