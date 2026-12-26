FROM rust:1.85-alpine AS build
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY src ./src
RUN cargo build --release

FROM alpine:3.21
COPY --from=build /src/target/release/undrift /usr/local/bin/undrift
ENTRYPOINT ["undrift"]
