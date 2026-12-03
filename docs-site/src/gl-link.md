# GL-Link Protocol

Byte-stream protocol over UART/USB-CDC/TCP (`docs/10`): COBS framing,
CRC32C, channels (control/console/log/file/trace/debug), stop-and-wait
file transfer with sha256 verify, optional per-chunk LZ4 compression and
hash-skip (P3-14), gdb-remote debugging via `gl gdb` (P3-18).
