FROM rust:1.100-alpine3.23 AS build
RUN apk add --no-cache musl-dev pkgconfig openssl-dev
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY src ./src
COPY templates ./templates
RUN cargo build --locked --release

FROM alpine:3.23
RUN apk add --no-cache ca-certificates ttf-dejavu font-unifont tzdata
COPY --from=build /src/target/release/trmnl-studio /usr/local/bin/trmnl-studio
COPY templates /usr/share/trmnl-studio/templates
CMD ["/usr/local/bin/trmnl-studio"]
