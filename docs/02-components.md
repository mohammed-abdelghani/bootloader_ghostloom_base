[English](#en) | [العربية](#ar)

<a id="en"></a>

# 02 — Components

This document lists every crate, board, and host tool in the workspace
with its responsibility and main interfaces. The architecture and boot
stages are in [docs/01-architecture.md](01-architecture.md); the
profile fields are in
[docs/06-device-profile-reference.md](06-device-profile-reference.md).

## Firmware crates (`crates/`)

All firmware crates are `no_std` (with `alloc` where a heap exists) and
target `aarch64-unknown-none-softfloat` (and `riscv64gc-unknown-none-elf`
where supported). Crates marked "no unsafe" carry
`#![forbid(unsafe_code)]`.

### `gl-hal` — hardware abstraction layer

The contract between the core and the board. Defines the traits the rest
of the firmware uses: `Console`, `Timer`, `BlockRead` (and `BlockWrite`
behind the `write` feature), `MemoryMap`, `Sensor`, `Reset`, `ByteLink`,
`Framebuffer`, `KeyInput`, `TouchInput`, `Crc32c` (CRC-32C provider,
D-13), plus monitoring traits `Watchdog`, `Rng`, `Clock`,
`IrqController`. Also defines `DeviceCaps`
(device capability bitflags), `BspFacts`/`DeviceDesc` (per-board hardware
facts that have no profile field yet), and typed errors
(`BlkError`, `LinkError`, `SensorError`, `FbError`). Changing a trait
signature is an ABI change.

### `gl-fdt` — device tree handling

Parses and serializes flattened device trees: `parse` (FDT magic,
structure block, strings block), `edit` (set `status`, add
`reserved-memory`, update `/chosen`), and `ser` (re-serialization).
Used for guard G1 node disabling and S7 DTB patching.

### `gl-profile` — device profile

Types for `profile.yaml` (`types.rs`), the YAML loader (`yaml.rs`),
value helpers (`value.rs`), the binary `.glp` encoder/decoder (`glp.rs`,
TLV format with CRC32C trailer), `profile-lint` rules L-001 through
L-020 (`lint.rs`), `build.prop` parsing for host tools
(`build_prop.rs`), and `Maturity` levels. The firmware never parses
YAML; it reads the compiled `.glp` embedded in the image.

### `gl-ghost` — Ghost Layer

The copy-on-write block layer in front of the read-only backing device:
`layer.rs` (`GhostLayer` with `read`/`write`/`discard`/`flush`,
`checkpoint`/`rollback`/`branch`, `stats`, `promote_view`), `header.rs`
(region header, block map entries, flags), `crc32c.rs`, `chaos.rs`
(fault-injection `FaultyBlockRead` for host tests), `trace.rs` (I/O
trace record/replay core). `GhostLayer` is generic over `B: BlockRead`
only — the type system makes writes to the backing device impossible
inside this crate.

### `gl-guard` — guards and verification

`dtb.rs` applies `dtb_rules` (node disabling, aliases, reserved-memory)
for G1; `verify.rs` implements pre/post partition checksums
(`SessionVerify`); `stage2.rs` holds the stage-2 translation table
builder used by the GRM path (G3). Guard failures abort the session;
they are never silently downgraded.

### `gl-link` — GL-Link protocol

Framing (`frame.rs`: header, COBS encode/decode, CRC32C), channels and
message types (`msgs.rs`), session/file/log payload codecs
(`payload.rs`), handshake (`handshake.rs`: HELLO/HELLO_ACK negotiation),
file transfer with LZ4 block compression (`lz4.rs`), SHA-256
(`sha256.rs`), the device-side session (`device.rs`), and host
transports (`transport.rs`: `tcp:`, `uart:`, `usb:` specs). The protocol
specification is in
[docs/07-gl-link-and-host-tools.md](07-gl-link-and-host-tools.md).

### `gl-fs` — filesystem reader

A read-only FAT filesystem reader used by the guest-side kernel and by
tools that inspect FAT images.

### `gl-loader` — image loading and handoff prep

Parses Linux `Image` headers, prepares kernel/DTB/initrd placement per
the profile's `memory.image_addrs`, applies DTB patches, and performs
the cache/MMU teardown sequence before the kernel jump.

### `gl-diag` — diagnostics

`blackbox.rs` (ring buffer in reserved memory), `logger.rs` (leveled
key=value events), `timeline.rs` (boot stage timestamps), `crash.rs`
(Crash Card generation), `patterns.rs` (failure-pattern matching,
`contains` on device / regex on host), `memtest.rs` (walking-bits heap
test), `bounded.rs` (bounded waits), `heartbeat.rs` (dead-man switch
core). Host tools `gl blackbox`, `gl patterns`, `gl boot-prep`, and
`gl dry-run` consume this crate.

### `gl-core` — session core

`session.rs` (session state machine: INIT/ARMED/RUNNING/CRASHED/EXITED/
FULL/VERIFY/CLEAN/TAMPERED/ABORT), `manifest.rs` (`.ghost` package
manifest), `state.rs`, `id.rs` (UUIDv4 session ids), `boot.rs`,
`error.rs`. Used by both the firmware and the host tools.

### `gl-drivers` — hardware drivers

`unsafe` confined to MMIO access through `mmio.rs`/`allowlist.rs`:
`pl011.rs` and `ns16550.rs` (UART consoles), `sdhci.rs` (SD/eMMC read),
`virtio_blk.rs` (virtio-mmio block device), `timer.rs`. Every register
access passes the `hw_touch_allowlist` check from the profile.

### `gl-runtime` — firmware runtime

Entry point and main loop: `arch.rs`/`boot.rs` (S1/S2), `bump.rs`
(allocator), `mmu.rs` (identity-map primitives, unused by default),
`panic.rs`, `link.rs`/`link_session.rs` (GL-Link bring-up on device),
`ghost.rs`/`grm.rs`/`stage2.rs` (Ghost Layer wiring and the EL2 monitor
path), `verify.rs` (pre/post verify), `handoff.rs`/`guest_handoff.rs`
(S7/S8 register and cache teardown, kernel jump). Board binaries link
this crate; it carries no device constants.

### `gl-stub` — boot-key stub

The small position-independent image used for the injected-boot flow:
`layout.rs` (single source of truth for the combined image layout),
`window.rs`/`draw.rs`/`message.rs` (boot-key window rendering with
pre-rendered per-language message bitmaps), `config.rs` (window
settings block), `passthrough.rs` (transparent pass-through to the
original kernel), `crc32c.rs`. Assembled into `glb-stub.bin` by
`cargo xtask build-stub`.

### `gl-ui` — device UI

Software renderer (`surface.rs`, `screen.rs`, `widgets.rs`, `symbols.rs`
pixel glyphs), text layout with a small built-in Arabic shaper
(`text.rs`), themes (`theme.rs`), flex-like layout with RTL support
(`layout.rs`), input (`input.rs`), and the host simulator (`sim.rs`)
used by `cargo xtask ui-sim` and `gl ui-sim`-style screenshot tests.
The shaped font atlas `ui-font.glf` is embedded at build time by
`build.rs` from `assets/fonts/`.

### `gl-bootimg` — Android boot images

Parses and rebuilds Android `boot.img`/`vendor_boot.img`/`init_boot.img`
headers (versions 0-4) and SHA-1/footer handling (`sha1.rs`). Used by
`gl image-info` and `gl patch`.

## Boards (`boards/`)

A device is one folder. `profile.yaml` is the data-only contract;
`sim-device.yaml` describes the host simulator model; `tests/
conformance.yaml` documents per-device conformance skips;
`build.prop` carries host-side display geometry and product identity;
`HARDWARE.md` records measured hardware facts; `Cargo.toml`/`src/`/
`linker.ld` exist only for firmware (QEMU) boards and hold the BSP glue.

| Board | Kind | Notes |
|---|---|---|
| `qemu-virt-aarch64` | qemu | Reference CI board: QEMU `virt`, Cortex-A57, PL011 UART, virtio-blk storage |
| `qemu-riscv64-virt` | qemu | RISC-V `virt`, OpenSBI boot, ns16550 UART |
| `ghost-port-proof` | qemu | Porting proof: QEMU `raspi4b` (BCM2711), EL3 entry, SDHCI SD card, no FDT — added without touching `crates/` |
| `xlnx-versal-virt` | qemu | Xilinx Versal virtual platform |
| `sim-usb-cdc` | software | `gl-simdev` model: USB-CDC-class link over TCP, no console — exercises capability degradation |
| `_template` | — | Scaffold source for `gl new-board` / `gl device new` |

## Host tools (`host/`)

### `gl-cli` — the `gl` binary

Command modules in `src/`: `main.rs` (dispatch + usage), `link_client.rs`
(GL-Link session client), `gltoml.rs` (`gl.toml` defaults), `session_cmd.rs`
(`.ghost` packages, replay), `doctor.rs`, `bisect` support inside
`main.rs`/`ci`, `webconsole.rs` (localhost HTTP+SSE console),
`advise.rs` (kernel config advisor), `passport` via `main.rs`,
`policy.rs` (policy packs), `companion.rs` (`.ghost` viewer),
`gdb.rs` (gdb-remote client), `wear.rs` (flash wear estimator),
`chaos_cmd.rs`, `device_new.rs`, `new_board.rs`, `explain.rs`, `ui.rs`
(terminal formatting). The full command reference is in
[docs/07-gl-link-and-host-tools.md](07-gl-link-and-host-tools.md).

### `gl-simdev` — software device model

`gl-simdev --device <name>` reads `sim-device.yaml` + `profile.yaml`,
builds in-memory HAL services, and runs the real device logic
(`gl_link::device::DeviceSession` + `gl_core`) on the host, exposing
GL-Link on a TCP endpoint so `gl run`/`gl console` work unchanged.
Configurable faults (timeouts, corrupt images, disconnects, storage
errors, partial writes, boot loops) are declared in `sim-device.yaml`.

### `xtask` — build and test driver

`cargo xtask` subcommands: `build` (payload image per board), `qemu`
(integration suite; `--stub` pass-through suite, `--mmu-bench` MMU
measurement, `--el2` GRM/stage-2 suite, `--link`/`--link-secs` expose
the serial link), `ui-sim` (host UI screenshots), `build-stub`
(`glb-stub.bin`), `assets` (binary assets within budgets),
`conformance` (the C-01…C-11 suite per device).

## Supporting trees

- `arch/aarch64`, `arch/riscv64`: assembly entry, linker scripts,
  exception vectors.
- `guest/ghost-kernel`: a small guest kernel used by the ghost-blk
  end-to-end tests.
- `patterns/core.yaml`: community failure-pattern rules (data).
- `policies/*.yaml`: ready-made policy packs for `gl policy`.
- `schemas/profile.schema.json`: JSON schema for `profile.yaml`.
- `examples/`: annotated example files (profiles, session manifest,
  chaos plan, failure pattern, dtb rules, build.prop).
- `keys/`: throwaway test signing material for CI only.
- `assets/`: fonts (Noto Sans Arabic, OFL-1.1), icons, strings, and
  `LICENSES.md`.
- `scripts/`: repository check scripts (`check-deps.sh`,
  `check-write-paths.sh`, `check-spec-refs.sh`, `check-assets.sh`,
  `check-docs.sh`, `accept.sh`) and the font-atlas build script.
- `scripts/closure/`: internal task/status tracking consumed by
  `scripts/accept.sh`; not user documentation.

---

<div dir="rtl" lang="ar">

<a id="ar"></a>

## العربية

تسرد هذه الوثيقة كل crate وكل board وكل أداة مضيف في الـ workspace مع
مسؤوليته وواجهاته الرئيسية. المعمارية ومراحل الإقلاع في
[docs/01-architecture.md](01-architecture.md)؛ وحقول الـ profile في
[docs/06-device-profile-reference.md](06-device-profile-reference.md).

### crates الـ firmware (`crates/`)

كل crates الـ firmware هي `no_std` (مع `alloc` حيث توجد ذاكرة heap)
وتستهدف `aarch64-unknown-none-softfloat` (و`riscv64gc-unknown-none-elf`
حيثما يدعم). الـ crates الموسومة «بلا unsafe» تحمل
`#![forbid(unsafe_code)]`.

- **`gl-hal` — طبقة تجريد العتاد:** العقد بين الـ core واللوحة. يعرّف
  الـ traits التي يستخدمها باقي الـ firmware: `Console` و`Timer` و
  `BlockRead` (و`BlockWrite` خلف ميزة `write`) و`MemoryMap` و`Sensor` و
  `Reset` و`ByteLink` و`Framebuffer` و`KeyInput` و`TouchInput` و`Crc32c` (مزوّد CRC-32C،
  D-13)، إضافة إلى traits المراقبة `Watchdog` و`Rng` و`Clock` و`IrqController`. كما
  يعرّف `DeviceCaps` (بتات قدرات الجهاز) و`BspFacts`/`DeviceDesc` (حقائق
  عتاد لكل لوحة بلا حقل في الـ profile بعد) وأخطاء مُنمَّطة
  (`BlkError` و`LinkError` و`SensorError` و`FbError`). تغيير توقيع trait
  هو تغيير ABI.
- **`gl-fdt` — معالجة شجرة الأجهزة:** تحليل وتسلسل device trees مسطّحة:
  `parse` و`edit` (تعيين `status` وإضافة `reserved-memory` وتحديث
  `/chosen`) و`ser`. يُستخدم لتعطيل العقد في G1 وتعديل DTB في S7.
- **`gl-profile` — ملف تعريف الجهاز:** أنواع `profile.yaml`
  (`types.rs`) ومحمّل YAML (`yaml.rs`) ومساعدات القيم (`value.rs`) و
  مُرمّز/فاكك `.glp` الثنائي (`glp.rs` بصيغة TLV مع لاحقة CRC32C) وقواعد
  `profile-lint` L-001 إلى L-020 (`lint.rs`) ومحلل `build.prop`
  (`build_prop.rs`) ومستويات `Maturity`. الـ firmware لا يحلّل YAML أبدًا؛
  يقرأ `.glp` المترجم المضمّن في الصورة.
- **`gl-ghost` — طبقة Ghost:** طبقة النسخ عند الكتابة أمام جهاز الـ
  backing للقراءة فقط: `layer.rs` (`GhostLayer` مع `read`/`write`/
  `discard`/`flush` و`checkpoint`/`rollback`/`branch` و`stats` و
  `promote_view`) و`header.rs` (ترويسة المنطقة ومدخلات Block Map
  والأعلام) و`crc32c.rs` و`chaos.rs` (`FaultyBlockRead` لحقن الأعطال في
  اختبارات المضيف) و`trace.rs` (نواة تسجيل/إعادة تشغيل I/O Trace).
  `GhostLayer` عامّ على `B: BlockRead` فقط — نظام الأنواع يجعل الكتابة
  على جهاز الـ backing مستحيلة داخل هذا الـ crate.
- **`gl-guard` — الحراس والتحقق:** `dtb.rs` يطبّق `dtb_rules` (تعطيل
  العقد والـ aliases وreserved-memory) لـ G1؛ `verify.rs` يطبّق مجاميع
  تحقق الأقسام القبلية واللاحقة (`SessionVerify`)؛ `stage2.rs` يحمل بناء
  جداول ترجمة Stage-2 المستخدمة في مسار GRM‏ (G3). فشل الحارس يُجهض
  الجلسة ولا يُخفَّض بصمت أبدًا.
- **`gl-link` — بروتوكول GL-Link:** التأطير (`frame.rs`: الترويسة
  وCOBS وCRC32C) والقنوات وأنواع الرسائل (`msgs.rs`) ومُرمّزات حمولات
  الجلسة/الملفات/السجل (`payload.rs`) والمصافحة (`handshake.rs`:
  تفاوض HELLO/HELLO_ACK) ونقل الملفات بضغط LZ4 (`lz4.rs`) وSHA-256
  (`sha256.rs`) وجلسة الجهاز (`device.rs`) ووسائط النقل على المضيف
  (`transport.rs`: مواصفات `tcp:` و`uart:` و`usb:`). مواصفة البروتوكول
  في [docs/07-gl-link-and-host-tools.md](07-gl-link-and-host-tools.md).
- **`gl-fs` — قارئ نظام ملفات:** قارئ FAT للقراءة فقط يستخدمه كيرنال
  الضيف وأدوات تفحص صور FAT.
- **`gl-loader` — تحميل الصور وتجهيز التسليم:** يحلّل ترويسات Linux
  `Image`، ويجهّز مواضع kernel/DTB/initrd وفق `memory.image_addrs` في
  الـ profile، ويطبّق تعديلات DTB، وينفّذ تسلسل إسقاط الـ cache/MMU قبل
  قفز الكيرنال.
- **`gl-diag` — التشخيص:** `blackbox.rs` (حلقة في ذاكرة محجوزة) و
  `logger.rs` (أحداث key=value بمستويات) و`timeline.rs` (أزمنة مراحل
  الإقلاع) و`crash.rs` (توليد بطاقة العطل) و`patterns.rs` (مطابقة أنماط
  الأعطال: `contains` على الجهاز وregex على المضيف) و`memtest.rs`
  (اختبار walking-bits على الـ heap) و`bounded.rs` (انتظارات محدودة
  زمنيًا) و`heartbeat.rs` (نواة مفتاح انقطاع المضيف). أدوات المضيف `gl
  blackbox` و`gl patterns` و`gl boot-prep` و`gl dry-run` تستهلك هذا الـ
  crate.
- **`gl-core` — نواة الجلسة:** `session.rs` (آلة حالات الجلسة:
  INIT/ARMED/RUNNING/CRASHED/EXITED/FULL/VERIFY/CLEAN/TAMPERED/ABORT)
  و`manifest.rs` (ملف `.ghost` الوصفي) و`state.rs` و`id.rs` (معرّفات
  جلسة UUIDv4) و`boot.rs` و`error.rs`. يستخدمه الـ firmware وأدوات
  المضيف معًا.
- **`gl-drivers` — مشغّلات العتاد:** الـ `unsafe` محصور في وصول MMIO عبر
  `mmio.rs`/`allowlist.rs`: `pl011.rs` و`ns16550.rs` (كونسولات UART) و
  `sdhci.rs` (قراءة SD/eMMC) و`virtio_blk.rs` (جهاز كتل virtio-mmio) و
  `timer.rs`. كل وصول للسجلات يمر عبر فحص `hw_touch_allowlist` من الـ
  profile.
- **`gl-runtime` — بيئة الـ firmware:** نقطة الدخول والحلقة الرئيسية:
  `arch.rs`/`boot.rs` (‏S1/S2) و`bump.rs` (المخصص) و`mmu.rs` (بدائيات
  الخريطة المطابقة غير المفعّلة افتراضيًا) و`panic.rs` و`link.rs`/
  `link_session.rs` (إقامة GL-Link على الجهاز) و`ghost.rs`/`grm.rs`/
  `stage2.rs` (ربط طبقة Ghost ومسار مراقب EL2) و`verify.rs` (التحقق
  القبلي واللاحق) و`handoff.rs`/`guest_handoff.rs` (إسقاط S7/S8 للقفز
  بالكيرنال). ملفات الـ bins في اللوحات تربط هذا الـ crate؛ ولا يحمل
  ثوابت أجهزة.
- **`gl-stub` — الـ stub لمفتاح الإقلاع:** الصورة الصغيرة مستقلة الموضع
  المستخدمة في تدفق الإقلاع المحقون: `layout.rs` (مصدر الحقيقة الوحيد
  لتخطيط الصورة المدمجة) و`window.rs`/`draw.rs`/`message.rs` (رسم نافذة
  المفتاح بخرائط رسائل جاهزة لكل لغة) و`config.rs` (كتلة إعدادات النافذة)
  و`passthrough.rs` (التمرير الشفاف للكيرنال الأصلي) و`crc32c.rs`. تُجمَّع
  في `glb-stub.bin` عبر `cargo xtask build-stub`.
- **`gl-ui` — واجهة الجهاز:** رندرر برمجي (`surface.rs` و`screen.rs` و
  `widgets.rs` و`symbols.rs` رسوماً بكسلية) وتخطيط نصوص بمُشكِّل عربي
  مدمج صغير (`text.rs`) وثيمات (`theme.rs`) وتخطيط مرن يدعم RTL
  (`layout.rs`) وإدخال (`input.rs`) ومحاكي المضيف (`sim.rs`) المستخدم في
  `cargo xtask ui-sim` واختبارات اللقطات. أطلس الخط المُشكَّل `ui-font.glf`
  يُضمَّن وقت البناء عبر `build.rs` من `assets/fonts/`.
- **`gl-bootimg` — صور إقلاع Android:** تحليل وإعادة بناء ترويسات
  `boot.img`/`vendor_boot.img`/`init_boot.img` في أندرويد (الإصدارات
  0-4) والتعامل مع SHA-1 والتذييل (`sha1.rs`). يستخدمه `gl image-info`
  و`gl patch`.

### الألواح (`boards/`)

الجهاز هو مجلد واحد. ‏`profile.yaml` هو العقد التصريحي البحت؛
`sim-device.yaml` يصف نموذج المحاكي على المضيف؛ `tests/conformance.yaml`
يوثّق تخطيات المطابقة لكل جهاز؛ `build.prop` يحمل أبعاد العرض وهوية
المنتج لأدوات المضيف؛ `HARDWARE.md` يسجّل حقائق العتاد المقيسة؛ وتوجد
`Cargo.toml`/`src/`/`linker.ld` فقط لألواح الـ firmware‏ (QEMU) وتحمل
غراء الـ BSP.

| اللوحة | النوع | ملاحظات |
|---|---|---|
| `qemu-virt-aarch64` | qemu | اللوحة المرجعية للـ CI: QEMU `virt` بمعالج Cortex-A57 وكونسول PL011 وتخزين virtio-blk |
| `qemu-riscv64-virt` | qemu | معمارية RISC-V `virt` وإقلاع عبر OpenSBI وكونسول ns16550 |
| `ghost-port-proof` | qemu | برهان النقل: QEMU `raspi4b`‏ (BCM2711) ودخول EL3 وبطاقة SD عبر SDHCI وبلا FDT — أُضيف دون لمس `crates/` |
| `xlnx-versal-virt` | qemu | المنصة الافتراضية Xilinx Versal |
| `sim-usb-cdc` | software | نموذج `gl-simdev`: رابط بمنزلة USB-CDC عبر TCP وبلا كونسول — يمارس تدهور القدرات |
| `_template` | — | مصدر الهيكلة لـ `gl new-board` و`gl device new` |

### أدوات المضيف (`host/`)

- **`gl-cli` — ملف `gl` التنفيذي:** وحدات الأوامر في `src/`:
  `main.rs` (التوجيه وشاشة الاستخدام) و`link_client.rs` (عميل جلسة
  GL-Link) و`gltoml.rs` (افتراضيات `gl.toml`) و`session_cmd.rs` (حزم
  `.ghost` وإعادة التشغيل) و`doctor.rs` و`webconsole.rs` (كونسول ويب
  على localhost بـ HTTP+SSE) و`advise.rs` (مستشار إعداد الكيرنال) و
  `policy.rs` (حزم السياسة) و`companion.rs` (عارض `.ghost`) و`gdb.rs`
  (عميل gdb-remote) و`wear.rs` (مقدّر بلى الفلاش) و`chaos_cmd.rs` و
  `device_new.rs` و`new_board.rs` و`explain.rs` و`ui.rs` (تنسيق الطرفية).
  مرجع الأوامر الكامل في
  [docs/07-gl-link-and-host-tools.md](07-gl-link-and-host-tools.md).
- **`gl-simdev` — نموذج الجهاز البرمجي:** يشغّل
  `gl-simdev --device <name>` قراءة `sim-device.yaml` و`profile.yaml`،
  ويبني خدمات HAL في الذاكرة، ويشغّل منطق الجهاز الحقيقي
  (`gl_link::device::DeviceSession` + `gl_core`) على المضيف، ويعرض
  GL-Link على نقطة TCP بحيث تعمل `gl run` و`gl console` دون تغيير.
  الأعطال القابلة للتهيئة (مهلات وصور فاسدة وانقطاعات وأخطاء تخزين
  وكتابات جزئية وحلقات إقلاع) تُصرَّح في `sim-device.yaml`.
- **`xtask` — مشغّل البناء والاختبار:** أوامر `cargo xtask` الفرعية:
  `build` (صورة الحمولة لكل لوحة) و`qemu` (حزمة التكامل؛ `--stub`
  لحزمة التمرير الشفاف و`--mmu-bench` لقياس MMU و`--el2` لحزمة GRM/
  Stage-2 و`--link`/`--link-secs` لكشف الرابط التسلسلي) و`ui-sim`
  (لقطات واجهة المضيف) و`build-stub` (`glb-stub.bin`) و`assets` (الأصول
  الثنائية ضمن الميزانيات) و`conformance` (مجموعة C-01…C-11 لكل جهاز).

### أشجار داعمة

- `arch/aarch64` و`arch/riscv64`: دخول assembly وسكربتات الربط ومتجهات
  الاستثناء.
- `guest/ghost-kernel`: كيرنال ضيف صغير تستخدمه اختبارات ghost-blk
  من طرف إلى طرف.
- `patterns/core.yaml`: قواعد أنماط أعطال مجتمعية (بيانات).
- `policies/*.yaml`: حزم سياسات جاهزة لـ `gl policy`.
- `schemas/profile.schema.json`: مخطط JSON لـ `profile.yaml`.
- `examples/`: ملفات أمثلة مشروحة (profiles وmanifest جلسة وخطة chaos
  ونمط فشل وقواعد dtb وbuild.prop).
- `keys/`: مفاتيح توقيع اختبارية تُرمى بعد الاستخدام لاختبارات CI فقط.
- `assets/`: خطوط (Noto Sans Arabic برخصة OFL-1.1) وأيقونات ونصوص
  و`LICENSES.md`.
- `scripts/`: سكربتات فحص المستودع (`check-deps.sh` و
  `check-write-paths.sh` و`check-spec-refs.sh` و`check-assets.sh` و
  `check-docs.sh` و`accept.sh`) وسكربت بناء أطلس الخط.
- `scripts/closure/`: تتبع داخلي للمهام والحالة تستهلكه
  `scripts/accept.sh`؛ وليس توثيقًا للمستخدم.

</div>
