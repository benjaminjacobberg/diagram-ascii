FROM rust:1.98.1-bookworm AS build
WORKDIR /build
COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
RUN cargo build --locked --release -p diagram-ascii-mcp

FROM debian:bookworm-slim
COPY --from=build /build/target/release/diagram-ascii-mcp /usr/local/bin/
USER 65534:65534
ENV MCP_BIND=0.0.0.0:8080
EXPOSE 8080
ENTRYPOINT ["diagram-ascii-mcp"]
CMD ["--http"]
