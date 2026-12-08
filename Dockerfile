# Ferrite container image: builds the binaries, then runs the foreground
# process manager as PID 1 with the app baked in.
#
#   docker build -t myapp .
#   docker run -p 3000:3000 myapp

FROM rust:1-slim AS builder
WORKDIR /src
COPY . .
RUN cargo build --release --workspace

FROM debian:stable-slim
RUN apt-get update \
 && apt-get install -y --no-install-recommends ca-certificates \
 && rm -rf /var/lib/apt/lists/*

COPY --from=builder /src/target/release/fe /usr/local/bin/fe
COPY --from=builder /src/target/release/fe-daemon /usr/local/bin/fe-daemon
COPY --from=builder /src/target/release/fe-runtime /usr/local/bin/fe-runtime

# Your application and its ecosystem file.
WORKDIR /app
COPY ecosystem.config.json ./
COPY app ./app

ENV FERRITE_HOME=/var/lib/ferrite
RUN mkdir -p "$FERRITE_HOME"

# fe-runtime stays in the foreground, forwards SIGTERM/SIGINT, reaps orphans
# as PID 1 and exits 0 when every app has stopped.
ENTRYPOINT ["fe-runtime"]
CMD ["ecosystem.config.json", "--auto-exit"]
