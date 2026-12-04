[English](#en) | [العربية](#ar)

<a id="en"></a>

# 07 — GL-Link protocol and host tools

GL-Link is the byte-stream protocol between the host and the device over
UART, USB serial (CDC-ACM), or TCP. Any incompatible change to the frame
format or message set requires a version bump.

## 1. Framing

Every frame is encoded with **COBS** and terminated by the `0x00`
delimiter byte, so synchronization is recoverable after any corruption.

Frame content before encoding:

| Field | Size (bytes) | Description |
|---|---|---|
| `ver` | 1 | Protocol version |
| `type` | 1 | Message type (table below) |
| `chan` | 1 | Channel |
| `flags` | 1 | bit0 `ack_req`, bit1 `auth`, bit2 `compressed` |
| `seq` | 2 | Per-direction sequence number |
| `len` | 2 | Payload length |
| `payload` | len | Payload (default MTU 1024, negotiated) |
| `crc32c` | 4 | Over all preceding fields |

## 2. Channels

| Channel | Number | Use |
|---|---|---|
| control | 0 | Handshake, session, state, errors |
| console | 1 | Console bytes in both directions |
| log | 2 | Log events (`key=value`) |
| file | 3 | Image, profile, and session-package transfer |
| trace | 4 | I/O trace records |
| debug | 5 | gdb-remote tunnel |

## 3. Messages

| Type | Channel | Direction | Payload |
|---|---|---|---|
| `HELLO` | 0 | host->device | Max version, host caps, nonce |
| `HELLO_ACK` | 0 | device->host | Agreed version, device id, profile hash, maturity, caps, MTU |
| `PING` / `PONG` | 0 | both | Counter |
| `LINK_PARAM` | 0 | both | Negotiation (baud, MTU, window) |
| `SESSION_OPEN` | 0 | host->device | Settings: exposure, on_full, guard_levels, verify_scope, cmdline, session_id |
| `SESSION_STATE` | 0 | device->host | State (INIT/ARMED/...), stage, timestamp |
| `SESSION_CLOSE` | 0 | both | Reason |
| `ERROR` | 0 | both | Code + text |
| `CONSOLE_DATA` | 1 | both | Raw bytes |
| `LOG_EVENT` | 2 | device->host | Time, stage, level, text |
| `FILE_BEGIN` | 3 | host->device | `id`, `role` (kernel/dtb/initrd/profile/overlay/bundle), size, sha256 |
| `FILE_CHUNK` | 3 | host->device | `id`, `offset`, data |
| `FILE_END` | 3 | host->device | `id` |
| `FILE_ACK` / `FILE_NAK` | 3 | device->host | `id`, next offset or rejection reason |
| `FILE_CHUNK_Z` | 3 | host->device | `id`, `offset`, `raw_len`, LZ4 block |
| `FILE_SKIP` | 3 | device->host | `id` — file already staged with the same sha256 |
| `TRACE_RECORD` | 4 | device->host | Batch of I/O records |
| `DEBUG_PACKET` | 5 | both | gdb-remote packet |

Wire type numbers (assigned by the implementation):
`HELLO=0x01, HELLO_ACK=0x02, PING=0x03, PONG=0x04, LINK_PARAM=0x05,
SESSION_OPEN=0x10, SESSION_STATE=0x11, SESSION_CLOSE=0x12, ERROR=0x13,
CONSOLE_DATA=0x20, LOG_EVENT=0x21, FILE_BEGIN=0x30, FILE_CHUNK=0x31,
FILE_END=0x32, FILE_ACK=0x33, FILE_NAK=0x34, TRACE_RECORD=0x40,
DEBUG_PACKET=0x50`.

### 3.1 Control-payload encoding (little-endian)

All multi-byte fields are little-endian. Implemented in
`gl-link::payload`.

- `HELLO` (host->device, 21 bytes): `max_ver:u8 | caps:u32 | nonce[16]`.
- `HELLO_ACK` (device->host, 56 bytes): `ver:u8 | device_id[16] |
  profile_hash[32] | maturity:u8 | caps:u32 | mtu:u16`.
  - `device_id` is a UUIDv4; `profile_hash` is SHA-256 of the active
    `profile.glp`.
  - `maturity`: `0=experimental, 1=tested, 2=verified` (same order as
    `gl_profile::Maturity`).
  - `caps` bits: `bit0 console, bit1 file, bit2 trace, bit3 debug,
    bit4 auth, bit5 session`.
- `PING`/`PONG` (both, 4 bytes): `counter:u32` — echoed back.
- `LINK_PARAM` (both, 8 bytes): `baud:u32 | mtu:u16 | window:u16`.
  A `0` field keeps the current value; after both directions exchange,
  a proposed `baud` must match, and effective `mtu`/`window` are the
  smaller of the two proposals (0 = unbounded from that side).
- `ERROR` (both, variable): `code:u8` + UTF-8 `text` to end of payload.

### 3.2 Session and file payload encoding

Strings: `str16` = `len:u16` + bytes; `str8` = `len:u8` + bytes.

- `SESSION_OPEN` (host->device): `exposure:u8 | on_full:u8 |
  reserved:u8 | guard_count:u8 | verify_count:u8 | session_id[16] |
  cmdline:str16 | guard_levels[u8]* | verify_scope:str8*`.
  - `session_id` is the host-generated UUIDv4 echoed by the device in
    the `ghostloom,session` DTB node at handoff (protocol v2).
  - `exposure`: `0=M0, 1=M1, 2=M2`; `on_full`: `0=snapshot-abort,
    1=enospc, 2=compress, 3=spill-remote`; `guard_levels`: `0=G0 …
    3=G3`.
- `SESSION_STATE` (device->host): `state:u8 | stage:u8 | ts_ms:u64 |
  detail:str16`.
  - `state`: `0=INIT,1=ARMED,2=RUNNING,3=CRASHED,4=EXITED,5=FULL,
    6=VERIFY,7=CLEAN,8=TAMPERED,9=ABORT`; `stage`: `0=none, 1..7=S1..S7`.
- `SESSION_CLOSE` (both): `reason:u8 | text:str16`; `reason`:
  `0=normal,1=abort,2=error,3=timeout`.
  - On session end for any reason — including link loss — the device
    attempts the S8 handoff **if** a complete sha256-verified kernel
    image exists at `memory.image_addrs.kernel`; a partial or missing
    image means a safe corner. Incomplete segments are erased at
    `FILE_BEGIN` so they cannot look valid.
  - **Handoff marker `S8.handoff`:** before any raw output after close,
    the device emits a `LOG_EVENT` with text `S8.handoff`
    (`stage=S8`). After it the UART wire is raw guest output — no GL-Link
    frames — and `gl run` switches to passthrough immediately.
- `FILE_BEGIN` (host->device): `id:u32 | role:u8 | size:u64 |
  sha256[32]`; `role`: `0=kernel,1=dtb,2=initrd,3=profile,4=overlay,
  5=bundle`.
- `FILE_CHUNK` (host->device): `id:u32 | offset:u64 | data`.
- `FILE_END` (host->device): `id:u32`.
- `FILE_ACK` (device->host): `id:u32 | next_offset:u64`.
- `FILE_NAK` (device->host): `id:u32 | reason:u8 | text:str16`.
- `FILE_CHUNK_Z` (host->device): `id:u32 | offset:u64 | raw_len:u32 |
  lz4_block` — LZ4 **block** compression (not frame) covering
  `raw_len` uncompressed bytes at `offset`; may be mixed with
  `FILE_CHUNK` per segment.
- `FILE_SKIP` (device->host): `id:u32` — the device already completed a
  file with the same `id`+`sha256` in this session; the host must not
  send chunks for it.
- `LOG_EVENT` (device->host): `ts_us:u64 | stage:u8 | level:u8 |
  text:str16`; `level`: `0=trace,1=debug,2=info,3=warn,4=error`.

`CONSOLE_DATA`/`TRACE_RECORD`/`DEBUG_PACKET` payloads are passed through
raw (console = bytes, trace = I/O record batch, debug = gdb-remote
packet) — no internal layout in v1, except `DEBUG_PACKET` opcode 1 =
panic injection used by conformance check C-11.

## 4. Reliability

- `seq` per direction; duplicates are ignored.
- Retransmission after 200 ms without ACK, with backoff.
- Sliding window for file transfer (4 unacked chunks by default),
  negotiated via `LINK_PARAM`.
- After losing sync: ignore bytes until the next `0x00`.

## 5. Performance and transport

Moving large images over UART is slow: 20 MB at 115200 baud is about
11.5 KB/s theoretical (~29 minutes); at 921600 baud about 92 KB/s
(~3.6 minutes). Mitigations: baud negotiation (`LINK_PARAM`), host-side
compression (`flags.compressed`, LZ4), hash-based skip when the image
already exists in retained memory, and faster transports (USB/network)
where available.

## 6. Security

- v1 assumes a trusted local link (physical access).
- On a network: optional `auth` mode with a pre-shared key and a
  truncated HMAC per frame after `HELLO`. No encryption in v1; do not
  expose it on untrusted networks.
- No GL-Link command bypasses the guards (no "enable writes"); promote
  has its own confirmation path per
  [docs/09-security-model.md](09-security-model.md).

## 7. Versioning and compatibility

The host sends its max `ver`; the device picks the lowest common version
in `HELLO_ACK`. Unknown messages on non-control channels are ignored;
on control the device replies `ERROR(ENOTSUP)`.

- v1: payloads as first fixed.
- v2: `SESSION_OPEN` carries `session_id[16]` — an incompatible layout
  change, hence the version bump to 2.

## 8. Error codes

`EPROTO` (invalid frame), `ECRC`, `ENOTSUP`, `EBUSY` (session exists),
`ENOSPC` (no room for the image), `EPROFILE` (profile rejected),
`EGUARD` (guard activation failed), `EVERIFY`, `ETIMEOUT`.

## 9. Host transports

`--link` accepts three spec forms (implemented in
`gl_link::transport::open_link`):

| Spec | Meaning |
|---|---|
| `tcp:host:port` | TCP stream — used by QEMU `-serial tcp:` and by `gl-simdev` listeners |
| `uart:/dev/ttyX@baud` | Host UART at the given baud (termios raw via `stty`, reader thread) |
| `usb` | First `/dev/ttyACM*` device (CDC-ACM) |
| `usb:/dev/ttyACM0` or `usb:/dev/pts/N` | Explicit tty path; a PTY is electrically identical to a USB-serial cable, which is how the QEMU simulation works (`-serial pty` + `usb:/dev/pts/N`) |

A real USB gadget/controller on device is future work; the host side and
the full path are already exercised through the PTY simulation.

## 10. `gl.toml` project defaults

A `gl.toml` file (or `--config PATH`) supplies defaults for commands that
accept it. Only flat top-level string keys are read; TOML sections are
ignored with a warning. Recognized keys:

```
board = "qemu-virt-aarch64"
link = "tcp:127.0.0.1:4444"
kernel = "path/to/Image"
dtb = "path/to/dtb"
initrd = "path/to/initrd"
cmdline = "console=ttyAMA0"
exposure = "m0"
timeout = "120"
```

Explicit command-line flags always win over the file.

## 11. The `gl` command set

`gl` (crate `gl-cli`, binary `gl`) is the host CLI. `gl` with no
arguments prints the command table. Global notes: commands that talk to
a device need `--link <spec>` (or `gl.toml`); `--json` emits machine
readable output where noted; `--session-dir DIR` overrides the default
`sessions/` directory.

| Command | Function |
|---|---|
| `gl profile-lint <profile.yaml>` | Validate a profile against rules L-001…L-020 |
| `gl profile-build <profile.yaml> --out <profile.glp>` | Produce the binary `.glp` after a clean lint |
| `gl image-info <boot.img> [--vendor-boot <vendor_boot.img>]` | Decode an Android boot image and print its fields |
| `gl explain [<code>]` | Explain error codes and lint rules |
| `gl new-board <vendor>-<board>` | Scaffold a board package from the template |
| `gl device new <name> [--kind software\|qemu]` | Scaffold a full device (profile + sim-device + conformance) |
| `gl chaos-check <chaos.yaml>` | Validate a fault-injection plan before a session |
| `gl blackbox <region.bin>` | Extract and display Black Box records |
| `gl patterns <log.txt> [--patterns <dir>]` | Match a log against the failure-pattern library |
| `gl boot-prep <profile.yaml> --kernel K --dtb D --initrd I --out DIR --cmdline "..." [--session HEX]` | Prepare the guest DTB and boot plan (host-side dry artifacts) |
| `gl dry-run <profile.yaml> --kernel K --dtb D --initrd I --cmdline "..." [--session HEX]` | Show what would be activated without booting |
| `gl session ls\|show\|export\|replay` | Manage local `.ghost` session packages; `replay DIR --link SPEC` re-runs a recorded session |
| `gl console --link <spec> [--timeout SECS]` | Attach to GL-Link and stream console + logs |
| `gl run <board> --kernel K [--dtb D] [--initrd I] --cmdline "..." --link <spec>` | Open a session, upload images, close, then pass through to the raw guest console until `--timeout` |
| `gl doctor <board> [--link <spec>] [--json]` | Inspect a device, suggest profile values, show maturity |
| `gl policy list\|show\|check` | Ready-made policy packs: display and test a profile against them (`--dir` overrides `policies/`) |
| `gl companion <session-dir> [--watch SECS]` | Local companion view of a `.ghost` package: manifest + latest events |
| `gl gdb <host:port> read\|write\|regs\|step\|cont\|break\|status ...` | One-shot gdb-remote (RSP) client: memory/registers/exec |
| `gl wear [--partition GB] [--erase MB] [--pe N] [--wa F] [--rate MB/day]` | Flash wear estimate for three scenarios |
| `gl bisect --build "<cmd>" [ci options]` | git-bisect driver: builds each candidate and judges it with the `ci` patterns |
| `gl webconsole --link <spec> [--kernel K --dtb D --initrd I] [--port N]` | Web console on localhost: page + SSE + guest input |
| `gl advise <kernel> [--dtb D] [--cmdline C] [--profile P]` | Kernel config advisor: earlycon/initramfs/pstore checks |
| `gl passport <board> [--out PASSPORT.md]` | Generate a Board Passport from profile, lint, and conformance |
| `gl ci` | CI mode (see exit codes below) |
| `gl patch <stock.img> --out <img> [--stub S] [--main M] [--assets A]` | Inject the GLB stub+main+original kernel into a stock boot image (deterministic) |
| `gl install-plan <profile.yaml> --image <file> [--mode T\|I\|S\|R] [--partition P] [--locked] [--part-size N] [--stock-sha256 H] [--backup B]` | Dry-run install plan with the safety checks applied |
| `gl duel A B` | Compare two sessions (timeline and log) |

### `gl run` details

`gl run` accepts: positional board name; `--kernel` (required),
`--dtb`, `--initrd`, `--cmdline`, `--link`, `--exposure m0|m1|m2`,
`--timeout SECS` (0 = wait indefinitely), `--record DIR`, `--json`,
`--config PATH`. With `--json`, lifecycle events are emitted as JSONL on
**stderr** (`link_up`, `session_open`, `upload`, `session_close`,
`record`, `error`) while stdout stays the raw guest console. With
`--record DIR`, a replayable package is written: `manifest.yaml` +
`images/<name>` + `events.log` capturing the device's LOG_EVENT stream.

Session defaults used by `gl run`: `on_full=snapshot-abort`,
`guard_levels=[G0,G1]`, `verify_scope=[boot]`, exposure from
`--exposure`/`gl.toml` (default `m0`).

### `gl session` details

`gl session ls [dir] [--json]` lists recorded packages (JSON array with
`--json`); `gl session show <dir|manifest> [--json]` prints the manifest
(JSON object); `gl session export <src> <dst>` copies a package;
`gl session replay <dir> --link <spec>` replays it (handshake +
SESSION_OPEN + uploads + close).

### `gl ci` exit codes

| Code | Meaning |
|---|---|
| 0 | Session succeeded (success pattern seen) and verify CLEAN |
| 1 | Guest failure (fail pattern or boot timeout) |
| 2 | TAMPERED |
| 3 | Device or link error |
| 4 | Profile or pre-flight error |
| 5 | Overall timeout |

Inputs: `--success-pattern`, `--fail-pattern`, `--timeout`,
`--baseline`, `--junit`, `--json`. `gl bisect` maps these onto git-bisect
exit codes (0/1/125).

## 12. `.ghost` session packages

A `.ghost` package is a directory containing `manifest.yaml` (see
`examples/session-manifest.yaml`), `images/<name>` with sha256
hashes, `events.log`, and — when produced on device — Black Box, timeline,
and Crash Card data. Packages are used for sharing, reproduction
(`gl session replay`), and the `gl companion` viewer.

## 13. WebConsole

`gl webconsole` serves a localhost page (HTTP + SSE) that streams the
guest console and accepts input, working on every link `gl run` accepts
(`tcp:`, `uart:`, `usb:`). It is a development/inspection tool, not a
security boundary.

---

<div dir="rtl" lang="ar">

<a id="ar"></a>

## العربية

GL-Link هو بروتوكول التدفق البايتي بين المضيف والجهاز عبر UART أو USB
تسلسلي (CDC-ACM) أو TCP. أي تغيير غير متوافق في صيغة الإطار أو مجموعة
الرسائل يتطلب زيادة رقم الإصدار.

### 1. التأطير

كل إطار يُشفَّر بـ **COBS** ويُنهي بالبايت `0x00` فاصلًا، فيمكن استعادة
التزامن بعد أي فساد.

محتوى الإطار قبل الترميز:

| الحقل | الحجم (بايت) | الوصف |
|---|---|---|
| `ver` | 1 | إصدار البروتوكول |
| `type` | 1 | نوع الرسالة (الجدول أدناه) |
| `chan` | 1 | القناة |
| `flags` | 1 | bit0‏ `ack_req`، bit1‏ `auth`، bit2‏ `compressed` |
| `seq` | 2 | رقم تسلسل لكل اتجاه |
| `len` | 2 | طول الحمولة |
| `payload` | len | الحمولة (MTU افتراضي 1024، يُتفاوض) |
| `crc32c` | 4 | على كل الحقول السابقة |

### 2. القنوات

| القناة | الرقم | الاستخدام |
|---|---|---|
| control | 0 | مصافحة وجلسة وحالة وأخطاء |
| console | 1 | بايتات الكونسول في الاتجاهين |
| log | 2 | أحداث سجل (`key=value`) |
| file | 3 | نقل الصور والـ Profile وحزم الجلسة |
| trace | 4 | سجلات I/O Trace |
| debug | 5 | نفق gdb-remote |

### 3. الرسائل

| النوع | القناة | الاتجاه | الحمولة |
|---|---|---|---|
| `HELLO` | 0 | مضيف إلى جهاز | الإصدار الأقصى وقدرات المضيف وnonce |
| `HELLO_ACK` | 0 | جهاز إلى مضيف | الإصدار المتفق عليه ومعرّف الجهاز وبصمة الـ profile والنضج والقدرات وMTU |
| `PING` / `PONG` | 0 | كلا الاتجاهين | عدّاد |
| `LINK_PARAM` | 0 | كلا الاتجاهين | تفاوض (baud وMTU ونافذة) |
| `SESSION_OPEN` | 0 | مضيف إلى جهاز | الإعدادات: exposure وon_full وguard_levels وverify_scope وcmdline وsession_id |
| `SESSION_STATE` | 0 | جهاز إلى مضيف | الحالة (INIT/ARMED/…) والمرحلة والزمن |
| `SESSION_CLOSE` | 0 | كلا الاتجاهين | السبب |
| `ERROR` | 0 | كلا الاتجاهين | كود + نص |
| `CONSOLE_DATA` | 1 | كلا الاتجاهين | بايتات خام |
| `LOG_EVENT` | 2 | جهاز إلى مضيف | زمن ومرحلة ومستوى ونص |
| `FILE_BEGIN` | 3 | مضيف إلى جهاز | `id` و`role` (kernel/dtb/initrd/profile/overlay/bundle) والحجم وsha256 |
| `FILE_CHUNK` | 3 | مضيف إلى جهاز | `id` و`offset` وبيانات |
| `FILE_END` | 3 | مضيف إلى جهاز | `id` |
| `FILE_ACK` / `FILE_NAK` | 3 | جهاز إلى مضيف | `id` والإزاحة التالية أو سبب الرفض |
| `FILE_CHUNK_Z` | 3 | مضيف إلى جهاز | `id` و`offset` و`raw_len` وكتلة LZ4 |
| `FILE_SKIP` | 3 | جهاز إلى مضيف | `id` — الملف مُرحَّل مسبقًا بنفس sha256 |
| `TRACE_RECORD` | 4 | جهاز إلى مضيف | دفعة سجلات I/O |
| `DEBUG_PACKET` | 5 | كلا الاتجاهين | حزمة gdb-remote |

أرقام الأنواع على السلك (كما يعينها التنفيذ):
`HELLO=0x01, HELLO_ACK=0x02, PING=0x03, PONG=0x04, LINK_PARAM=0x05,
SESSION_OPEN=0x10, SESSION_STATE=0x11, SESSION_CLOSE=0x12, ERROR=0x13,
CONSOLE_DATA=0x20, LOG_EVENT=0x21, FILE_BEGIN=0x30, FILE_CHUNK=0x31,
FILE_END=0x32, FILE_ACK=0x33, FILE_NAK=0x34, TRACE_RECORD=0x40,
DEBUG_PACKET=0x50`.

#### 3.1 ترميز حمولات رسائل التحكم (little-endian)

كل الحقول متعددة البايت little-endian. التنفيذ في `gl-link::payload`.

- `HELLO` (مضيف إلى جهاز، 21 بايت): `max_ver:u8 | caps:u32 | nonce[16]`.
- `HELLO_ACK` (جهاز إلى مضيف، 56 بايت): `ver:u8 | device_id[16] |
  profile_hash[32] | maturity:u8 | caps:u32 | mtu:u16`.
  - `device_id` معرّف UUIDv4؛ و`profile_hash` هو SHA-256 لـ
    `profile.glp` النشط.
  - `maturity`: `0=experimental, 1=tested, 2=verified` (نفس ترتيب
    `gl_profile::Maturity`).
  - بتات `caps`: `bit0 console, bit1 file, bit2 trace, bit3 debug,
    bit4 auth, bit5 session`.
- `PING`/`PONG` (كلا الاتجاهين، 4 بايت): `counter:u32` — يُردّ بنفس القيمة.
- `LINK_PARAM` (كلا الاتجاهين، 8 بايت): `baud:u32 | mtu:u16 | window:u16`.
  القيمة `0` في حقل تعني «أبقِ الحالي»؛ وبعد تبادل الاتجاهين يجب أن
  يتطابق `baud` إن اقترحه الطرفان، وتكون `mtu`/`window` الفعّالان
  الأصغر بين المقترحين (0 = بلا حد من ذلك الطرف).
- `ERROR` (كلا الاتجاهين، متغير): `code:u8` + نص UTF-8 حتى نهاية الحمولة.

#### 3.2 ترميز حمولات الجلسة والملفات

السلاسل: `str16` = `len:u16` + بايتات؛ و`str8` = `len:u8` + بايتات.

- `SESSION_OPEN` (مضيف إلى جهاز): `exposure:u8 | on_full:u8 |
  reserved:u8 | guard_count:u8 | verify_count:u8 | session_id[16] |
  cmdline:str16 | guard_levels[u8]* | verify_scope:str8*`.
  - `session_id` هو UUIDv4 الذي يولّده المضيف ويردّده الجهاز في عقدة
    `ghostloom,session` بالـ DTB عند التسليم (protocol v2).
  - `exposure`: `0=M0, 1=M1, 2=M2`؛ و`on_full`: `0=snapshot-abort,
    1=enospc, 2=compress, 3=spill-remote`؛ و`guard_levels`: `0=G0 …
    3=G3`.
- `SESSION_STATE` (جهاز إلى مضيف): `state:u8 | stage:u8 | ts_ms:u64 |
  detail:str16`.
  - `state`: `0=INIT,1=ARMED,2=RUNNING,3=CRASHED,4=EXITED,5=FULL,
    6=VERIFY,7=CLEAN,8=TAMPERED,9=ABORT`؛ و`stage`: `0=none, 1..7=S1..S7`.
- `SESSION_CLOSE` (كلا الاتجاهين): `reason:u8 | text:str16`؛ و`reason`:
  `0=normal,1=abort,2=error,3=timeout`.
  - عند نهاية الجلسة لأي سبب — بما فيه فقد الرابط — يحاول الجهاز
    تسليم S8 **إذا** وُجدت صورة كيرنال مكتملة ومتحقق منها (sha256) في
    `memory.image_addrs.kernel`؛ صورة جزئية أو غائبة تعني ركنًا آمنًا.
    تُمحى المقاطع غير المكتملة عند `FILE_BEGIN` فلا تبدو صالحة.
  - **علامة التسليم `S8.handoff`:** قبل أي إخراج خام بعد الإغلاق،
    يبعث الجهاز `LOG_EVENT` بنص `S8.handoff` (`stage=S8`). بعدها يصبح
    سلك UART خامًا لمخرجات الضيف — لا إطارات GL-Link — ويتحول `gl run`
    إلى passthrough فورًا.
- `FILE_BEGIN` (مضيف إلى جهاز): `id:u32 | role:u8 | size:u64 |
  sha256[32]`؛ و`role`: `0=kernel,1=dtb,2=initrd,3=profile,4=overlay,
  5=bundle`.
- `FILE_CHUNK` (مضيف إلى جهاز): `id:u32 | offset:u64 | data`.
- `FILE_END` (مضيف إلى جهاز): `id:u32`.
- `FILE_ACK` (جهاز إلى مضيف): `id:u32 | next_offset:u64`.
- `FILE_NAK` (جهاز إلى مضيف): `id:u32 | reason:u8 | text:str16`.
- `FILE_CHUNK_Z` (مضيف إلى جهاز): `id:u32 | offset:u64 | raw_len:u32 |
  lz4_block` — ضغط LZ4 **block** (وليس frame) يغطي `raw_len` بايتًا
  غير مضغوطة عند `offset`؛ يجوز مزجه مع `FILE_CHUNK` لكل مقطع.
- `FILE_SKIP` (جهاز إلى مضيف): `id:u32` — أنهى الجهاز ملفًا بنفس
  `id`+`sha256` في الجلسة نفسها؛ على المضيف عدم إرسال مقاطعه.
- `LOG_EVENT` (جهاز إلى مضيف): `ts_us:u64 | stage:u8 | level:u8 |
  text:str16`؛ و`level`: `0=trace,1=debug,2=info,3=warn,4=error`.

حمولات `CONSOLE_DATA`/`TRACE_RECORD`/`DEBUG_PACKET` تُمرَّر خامًا
(الكونسول = بايتات، والسجل = دفعة I/O، والتصحيح = حزمة gdb-remote) —
لا تخطيط داخلي في v1، عدا عملية `DEBUG_PACKET` رقم 1 = حقن panic المستخدمة
في فحص المطابقة C-11.

### 4. الموثوقية

- `seq` لكل اتجاه؛ التكرارات تُهمل.
- إعادة إرسال بعد 200 ms دون ACK مع backoff.
- نافذة انزلاقية لنقل الملفات (4 قطع غير مؤكدة افتراضيًا) تُتفاوض.
- بعد فقد التزامن: تجاهل البايتات حتى `0x00` التالي.

### 5. الأداء والنقل

نقل صور كبيرة عبر UART بطيء: 20 MB عند 115200 baud ≈ 11.5 KB/s نظريًا
(نحو 29 دقيقة)؛ وعند 921600 baud ≈ 92 KB/s (نحو 3.6 دقيقة). لذلك:
تفاوض السرعة (`LINK_PARAM`)، وضغط على المضيف (`flags.compressed`،
LZ4)، وتخطي بالـ hash عندما تكون الصورة موجودة في ذاكرة محتفظ بها، ونقل
أسرع عبر USB/شبكة حيث تتوفر.

### 6. الأمان

- v1 يفترض رابطًا محليًا موثوقًا (وصول فيزيائي).
- على الشبكة: وضع `auth` اختياري بمفتاح مشترك (PSK) وHMAC مختصر في كل
  إطار بعد `HELLO`. لا تشفير في v1؛ لا يُعرَّض على شبكات غير موثوقة.
- لا أمر في GL-Link يتجاوز الحراس (لا «فعّل الكتابة»)؛ وللترقية مسار
  تأكيد مستقل وفق
  [docs/09-security-model.md](09-security-model.md).

### 7. الإصدارات والتوافق

يرسل المضيف `ver` الأقصى ويختار الجهاز الأدنى المشترك في `HELLO_ACK`.
الرسائل المجهولة على القنوات غير الأساسية تُهمل؛ وعلى control يُردّ
`ERROR(ENOTSUP)`.

- v1: الحمولات كما ثُبِّتت أولًا.
- v2: يحمل `SESSION_OPEN` حقل `session_id[16]` — تغيير تخطيط غير متوافق
  رفع الإصدار إلى 2.

### 8. أكواد الأخطاء

`EPROTO` (إطار غير صالح)، `ECRC`، `ENOTSUP`، `EBUSY` (جلسة قائمة)،
`ENOSPC` (لا مساحة للصورة)، `EPROFILE` (Profile مرفوض)، `EGUARD` (تعذّر
تفعيل حارس)، `EVERIFY`، `ETIMEOUT`.

### 9. وسائل نقل المضيف

يقبل `--link` ثلاث صيغ مواصفات (منفَّذة في
`gl_link::transport::open_link`):

| المواصفة | المعنى |
|---|---|
| `tcp:host:port` | تدفق TCP — تستخدمه `-serial tcp:` في QEMU ومستمعو `gl-simdev` |
| `uart:/dev/ttyX@baud` | UART مضيف عند baud المعطى (termios خام عبر `stty` وخيط قارئ) |
| `usb` | أول جهاز `/dev/ttyACM*`‏ (CDC-ACM) |
| `usb:/dev/ttyACM0` أو `usb:/dev/pts/N` | مسار tty صريح؛ الـ PTY مطابق كهربائيًا لكابل USB-serial، وهكذا تعمل محاكاة QEMU (`-serial pty` + `usb:/dev/pts/N`) |

متحكم/جهاز USB gadget حقيقي على الجهاز عمل مستقبلي؛ وجانب المضيف والمسار
كاملًا مُمارَسان بالفعل عبر محاكاة PTY.

### 10. افتراضيات المشروع `gl.toml`

يوفّر ملف `gl.toml` (أو `--config PATH`) افتراضيات للأوامر التي تقبلها.
تُقرأ مفاتيح نصية مسطّحة عليا فقط؛ تُتجاهل أقسام TOML مع تحذير.
المفاتيح المعروفة:

```
board = "qemu-virt-aarch64"
link = "tcp:127.0.0.1:4444"
kernel = "path/to/Image"
dtb = "path/to/dtb"
initrd = "path/to/initrd"
cmdline = "console=ttyAMA0"
exposure = "m0"
timeout = "120"
```

أعلام سطر الأوامر الصريحة تتقدم دائمًا على الملف.

### 11. مجموعة أوامر `gl`

`gl`‏ (crate `gl-cli`، ملف `gl` التنفيذي) هو CLI المضيف. `gl` بلا وسائط
يطبع جدول الأوامر. ملاحظات عامة: الأوامر التي تتحدث إلى جهاز تحتاج
`--link <spec>` (أو `gl.toml`)؛ و`--json` يُخرج مخرجات قابلة للقراءة
الآلية حيثما ذُكر؛ و`--session-dir DIR` يتجاوز مجلد `sessions/`
الافتراضي.

| الأمر | الوظيفة |
|---|---|
| `gl profile-lint <profile.yaml>` | التحقق من profile مقابل القواعد L-001…L-020 |
| `gl profile-build <profile.yaml> --out <profile.glp>` | إنتاج `.glp` الثنائي بعد lint نظيف |
| `gl image-info <boot.img> [--vendor-boot <vendor_boot.img>]` | فك صورة إقلاع Android وطباعة حقولها |
| `gl explain [<code>]` | شرح أكواد الأخطاء وقواعد lint |
| `gl new-board <vendor>-<board>` | هيكلة حزمة لوحة من القالب |
| `gl device new <name> [--kind software\|qemu]` | هيكلة جهاز كامل (profile + sim-device + conformance) |
| `gl chaos-check <chaos.yaml>` | التحقق من خطة حقن أعطال قبل الجلسة |
| `gl blackbox <region.bin>` | استخراج وعرض سجلات الصندوق الأسود |
| `gl patterns <log.txt> [--patterns <dir>]` | مطابقة سجل مع مكتبة أنماط الأعطال |
| `gl boot-prep <profile.yaml> --kernel K --dtb D --initrd I --out DIR --cmdline "..." [--session HEX]` | تجهيز DTB الضيف وخطة الإقلاع (قطع مضيف) |
| `gl dry-run <profile.yaml> --kernel K --dtb D --initrd I --cmdline "..." [--session HEX]` | عرض ما سيُفعَّل بلا إقلاع |
| `gl session ls\|show\|export\|replay` | إدارة حزم جلسات `.ghost` محليًا؛ و`replay DIR --link SPEC` يعيد تشغيل جلسة مسجلة |
| `gl console --link <spec> [--timeout SECS]` | الاتصال بـ GL-Link وبث الكونسول والسجلات |
| `gl run <board> --kernel K [--dtb D] [--initrd I] --cmdline "..." --link <spec>` | فتح جلسة ورفع الصور والإغلاق ثم passthrough إلى كونسول الضيف الخام حتى `--timeout` |
| `gl doctor <board> [--link <spec>] [--json]` | فحص الجهاز واقتراح قيم profile وعرض النضج |
| `gl policy list\|show\|check` | حزم سياسة جاهزة: عرض واختبار profile ضدها (`--dir` يتجاوز `policies/`) |
| `gl companion <session-dir> [--watch SECS]` | عارض مرافق محلي لحزمة `.ghost`: manifest + أحدث الأحداث |
| `gl gdb <host:port> read\|write\|regs\|step\|cont\|break\|status ...` | عميل gdb-remote (RSP) لأمر واحد: ذاكرة/سجلات/تنفيذ |
| `gl wear [--partition GB] [--erase MB] [--pe N] [--wa F] [--rate MB/day]` | تقدير بلى الفلاش لثلاثة سيناريوهات |
| `gl bisect --build "<cmd>" [خيارات ci]` | مشغّل git-bisect: يبني كل مرشح ويحكمه بأنماط `ci` |
| `gl webconsole --link <spec> [--kernel K --dtb D --initrd I] [--port N]` | كونسول ويب على localhost: صفحة + SSE + إدخال للضيف |
| `gl advise <kernel> [--dtb D] [--cmdline C] [--profile P]` | مستشار إعداد الكيرنال: فحوص earlycon/initramfs/pstore |
| `gl passport <board> [--out PASSPORT.md]` | توليد Board Passport من الـ profile والـ lint والمطابقة |
| `gl ci` | وضع CI (انظر أكواد الخروج أدناه) |
| `gl patch <stock.img> --out <img> [--stub S] [--main M] [--assets A]` | حقن stub+main+الكيرنال الأصلي في صورة إقلاع أصلية (حتمي) |
| `gl install-plan <profile.yaml> --image <file> [--mode T\|I\|S\|R] [--partition P] [--locked] [--part-size N] [--stock-sha256 H] [--backup B]` | خطة تثبيت تجريبية مع تطبيق فحوص السلامة |
| `gl duel A B` | مقارنة جلستين (timeline والسجل) |

#### تفاصيل `gl run`

يقبل `gl run`: اسم اللوحة الموضعي؛ و`--kernel` (إلزامي) و`--dtb` و
`--initrd` و`--cmdline` و`--link` و`--exposure m0|m1|m2` و
`--timeout SECS` (‏0 = انتظار غير منتهٍ) و`--record DIR` و`--json` و
`--config PATH`. مع `--json` تُبعث أحداث دورة الحياة كـ JSONL على
**stderr** (`link_up` و`session_open` و`upload` و`session_close` و
`record` و`error`) بينما يبقى stdout كونسول الضيف الخام. مع `--record
DIR` تُكتب حزمة قابلة لإعادة التشغيل: `manifest.yaml` + `images/<name>`
+ `events.log` يلتقط تدفق LOG_EVENT من الجهاز.

افتراضيات الجلسة التي يستخدمها `gl run`: `on_full=snapshot-abort` و
`guard_levels=[G0,G1]` و`verify_scope=[boot]` وexposure من
`--exposure`/`gl.toml` (الافتراضي `m0`).

#### تفاصيل `gl session`

`gl session ls [dir] [--json]` يسرد الحزم المسجلة (مصفوفة JSON مع
`--json`)؛ و`gl session show <dir|manifest> [--json]` يطبع الـ manifest
(كائن JSON)؛ و`gl session export <src> <dst>` ينسخ حزمة؛ و`gl session
replay <dir> --link <spec>` يعيد تشغيلها (مصافحة + SESSION_OPEN +
رفوعات + إغلاق).

#### أكواد خروج `gl ci`

| الكود | المعنى |
|---|---|
| 0 | الجلسة نجحت (ظهر نمط النجاح) والتحقق CLEAN |
| 1 | فشل الضيف (نمط فشل أو مهلة إقلاع) |
| 2 | TAMPERED |
| 3 | خطأ جهاز أو رابط |
| 4 | خطأ profile أو pre-flight |
| 5 | مهلة كلية |

المدخلات: `--success-pattern` و`--fail-pattern` و`--timeout` و
`--baseline` و`--junit` و`--json`. يحوّل `gl bisect` هذه إلى أكواد خروج
git-bisect‏ (0/1/125).

### 12. حزم جلسات `.ghost`

حزمة `.ghost` هي مجلد يحوي `manifest.yaml` (راجع
`examples/session-manifest.yaml`) و`images/<name>` بمجاميع sha256 و
`events.log` — وعند إنتاجها على الجهاز — بيانات الصندوق الأسود والـ
timeline وبطاقة العطل. تُستخدم الحزم للمشاركة وإعادة الإنتاج (`gl
session replay`) وعرّاض `gl companion`.

### 13. WebConsole

يقدّم `gl webconsole` صفحة على localhost (HTTP + SSE) تبث كونسول الضيف
وتقبل الإدخال، وتعمل على كل رابط يقبله `gl run` (`tcp:` و`uart:` و
`usb:`). هي أداة تطوير/فحص وليست حدًا أمنيًا.

</div>
