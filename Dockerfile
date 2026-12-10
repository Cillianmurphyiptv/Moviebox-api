FROM rust:1.100.1-slim-bookworm AS build
WORKDIR /app
COPY Cargo.toml Cargo.lock ./
COPY src ./src
RUN cargo build --release --locked -j 2

FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates && rm -rf /var/lib/apt/lists/* && useradd --create-home --uid 10001 app
COPY --from=build /app/target/release/moviebox-render-api /usr/local/bin/moviebox-render-api
USER app
ENV PORT=10000
EXPOSE 10000
CMD ["moviebox-render-api"]
