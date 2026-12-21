# GhostLoom demo image — runs `make demo` (cargo xtask demo) inside Docker.
# Build from the repo root:  make demo-docker
# The rust:bookworm base ships rustup; rust-toolchain.toml pins the exact
# toolchain, which rustup fetches on first use. QEMU provides the simulator.
FROM rust:bookworm

# The demo only boots qemu-virt-aarch64 — qemu-system-arm is enough
# (Debian bookworm has no qemu-system-riscv package; riscv lives in misc).
RUN apt-get update \
    && apt-get install -y --no-install-recommends \
        qemu-system-arm \
        make \
        procps \
        python3 \
        ca-certificates \
    && rm -rf /var/lib/apt/lists/*

WORKDIR /src
COPY . .

# Warm the cargo cache so `docker run` starts at the build, not the fetch.
RUN cargo fetch --locked

CMD ["make", "demo"]
