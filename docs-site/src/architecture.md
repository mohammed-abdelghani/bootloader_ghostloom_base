# Architecture

Core crates are device-agnostic (`crates/`): `gl-hal` traits, `gl-link`
protocol (COBS+CRC32C frames), `gl-ghost` COW layer, `gl-profile` schema,
`gl-fs`/`gl-bootimg`/`gl-diag`/`gl-guard`/`gl-ui`. Devices are Board
Packages under `boards/<name>/` (profile.yaml + sim-device.yaml + BSP).
Host tools live in `host/` (`gl-cli`, `gl-simdev`, `xtask`).
