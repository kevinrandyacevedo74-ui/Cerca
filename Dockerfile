FROM rust:1-slim-bookworm AS build
WORKDIR /app
COPY Cargo.toml Cargo.lock ./
COPY core core
COPY server server
COPY android/activity android/activity
COPY src src
RUN cargo build --locked --release -p cerca-server

FROM debian:bookworm-slim
COPY --from=build /app/target/release/cerca-server /usr/local/bin/cerca-server
ENV CERCA_BIND=0.0.0.0 CERCA_DATABASE=/data/cerca.sqlite PORT=8080
EXPOSE 8080
CMD ["cerca-server"]
