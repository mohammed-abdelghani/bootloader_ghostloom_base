[English](#english) | [العربية](#arabic)

<a id="english"></a>

# GhostLoom

GhostLoom is an open-source bootloader payload written in Rust (`no_std`).
It is loaded into memory by a previous boot stage, inherits the hardware
state it finds, prepares a guarded session, and hands control to a guest
kernel. The repository also contains the host-side toolchain: the `gl`
command-line tool, the `gl-simdev` device simulator, and the `xtask`
build orchestrator.

[![License](https://img.shields.io/badge/license-Apache--2.0-blue.svg)](LICENSE)
![Tested on](https://img.shields.io/badge/tested%20on-QEMU-ff6600?logo=qemu&logoColor=white)

## Demo

One command boots the QEMU device at EL2, uploads the ghost-kernel guest
over GL-Link, and shows the core promise live: the guest writes a block,
rolls back to its checkpoint, and reads the original bytes back.

```sh
make demo            # or: cargo xtask demo
make demo-docker     # the same, inside Docker (docker/demo.Dockerfile)
```

Recording of a real run: [docs/demo.cast](docs/demo.cast) — play it with
`asciinema play docs/demo.cast` (or any asciinema-compatible player).

## About

Modern devices chain several boot stages before an operating system
starts: boot ROM, device firmware, a vendor bootloader, then the kernel.
Each stage reinitializes hardware it does not own, which makes failures
hard to attribute and experiments hard to repeat. GhostLoom occupies the
slot after the stock bootloader: it verifies what it inherits, records
everything relevant to a failure, and can roll a guarded session back to
a checkpoint — all inside RAM, without touching storage unless a session
explicitly asks it to.

**The problem, in one sentence:** experimenting on a device's boot chain
is risky — a bad kernel, DTB, or experiment can leave the device
unbootable; GhostLoom makes every experiment reversible by booting the
stock images by default and running experiments inside guarded,
checkpointed sessions that roll back cleanly.

It targets developers and researchers who bring up or experiment on
embedded and mobile boot chains and need deterministic, replayable,
inspectable boots rather than a black-box bootloader.

## Status and verification scope

All verification to date was performed on simulators: QEMU machine
models, the Xilinx Versal virtual platform, and host-side software
models. **No physical device has been tested.** Hardware facts recorded
in the board packages are marked `UNVERIFIED` until measured on real
silicon; the procedure for closing each one is in
[docs/08-hardware-bring-up.md](docs/08-hardware-bring-up.md).

## Features

- Bounded-wait session core with leveled diagnostics, a Black Box crash
  log, and a heartbeat dead-man switch
  ([docs/02-components.md](docs/02-components.md)).
- Ghost layer: RAM-only checkpoints, rollback, and I/O trace & replay
  ([docs/01-architecture.md](docs/01-architecture.md)).
- Guard layer: Device Tree blob filtering and pre/post-verify of declared
  storage regions ([docs/09-security-model.md](docs/09-security-model.md)).
- Device profiles: a board is described as data in `profile.yaml`,
  compiled to a binary `.glp`, and consumed by the firmware
  ([docs/06-device-profile-reference.md](docs/06-device-profile-reference.md)).
- GL-Link protocol: COBS-framed, CRC32C-protected messages over UART,
  USB CDC, or TCP, driven by the `gl` host tool
  ([docs/07-gl-link-and-host-tools.md](docs/07-gl-link-and-host-tools.md)).
- Conformance suite: the same C-01…C-11 checks run against every
  simulated device ([docs/04-development.md](docs/04-development.md)).

## Architecture
 
```mermaid
flowchart LR
    subgraph HOST["HOST"]
        direction TB
        GL["<b>gl</b><br/>CLI"]
        SIM["<b>gl-simdev</b><br/>Device simulator"]
        XT["<b>xtask</b><br/>Build automation"]
    end
 
    subgraph DEVICE["DEVICE · GhostLoom payload (runs in RAM)"]
        direction TB
        CORE["<b>core</b><br/>session · diag"]
        GG["<b>ghost + guard</b>"]
        LD["<b>loader</b><br/>Image / boot.img"]
        HAL["<b>HAL traits</b>"]
        DRV["<b>drivers + board package</b>"]
        RT["<b>runtime</b><br/>arch · mmu · alloc"]
 
        CORE --> GG --> LD --> HAL --> DRV --> RT
    end
 
    GUEST(["<b>GUEST</b><br/>Kernel / OS"])
 
    HOST <== "<b>GL-Link</b><br/>UART · USB · TCP" ==> DEVICE
    DEVICE == "<b>handoff</b><br/>x0 = DTB" ==> GUEST
 
    classDef host fill:#dbeafe,stroke:#2563eb,stroke-width:1.5px,color:#1e3a8a;
    classDef core fill:#ede9fe,stroke:#7c3aed,stroke-width:1.5px,color:#4c1d95;
    classDef safety fill:#fee2e2,stroke:#dc2626,stroke-width:1.5px,color:#7f1d1d;
    classDef boot fill:#fef3c7,stroke:#d97706,stroke-width:1.5px,color:#78350f;
    classDef hw fill:#dcfce7,stroke:#16a34a,stroke-width:1.5px,color:#14532d;
    classDef guest fill:#f1f5f9,stroke:#475569,stroke-width:2px,color:#0f172a;
 
    class GL,SIM,XT host;
    class CORE core;
    class GG safety;
    class LD boot;
    class HAL,DRV,RT hw;
    class GUEST guest;
 
    style HOST fill:#eff6ff,stroke:#2563eb,stroke-width:2px,color:#1e3a8a
    style DEVICE fill:#faf5ff,stroke:#7c3aed,stroke-width:2px,color:#4c1d95
```


The firmware side is layered: `gl-core` holds device-agnostic session
logic; `gl-hal` defines the hardware traits; `gl-drivers` and the board
package under `boards/` implement them for one device; `gl-runtime` and
`arch/` provide the machine-level pieces (MMU, allocator, entry code).
The device profile (`profile.yaml` compiled to `.glp`) supplies every concrete
address and capability, so no board constant lives in a core crate.
Details: [docs/01-architecture.md](docs/01-architecture.md).

## Verified devices

Rows below are taken from the `profile.yaml` of each board package.
"Hardware status" records whether the device itself was exercised; all
entries are simulator-verified only.

| Device | Architecture | UART | Storage | Verification | Real hardware |
|---|---|---|---|---|---|
| qemu-virt-aarch64 | aarch64 | pl011 | virtio-mmio | QEMU | not tested |
| qemu-riscv64-virt | riscv64 | ns16550 | virtio-mmio | QEMU | not tested |
| xlnx-versal-virt | aarch64 | pl011 | virtio-mmio | QEMU (Xilinx Versal virt) | not tested |
| ghost-port-proof | aarch64 (bcm2711) | pl011 | SD (sdhci) | QEMU (raspi4b machine) | not tested |
| sim-usb-cdc | aarch64 (sim) | none (usb-cdc link) | none | host software model | n/a |

## Quick start

Requirements, as tested on the reference machine: Rust `1.99.1` pinned by
`rust-toolchain.toml`, Python 3 (for the font-atlas asset script), and
QEMU (`qemu-system-arm`, `qemu-system-misc`, `qemu-system-riscv`) for the
simulator suites.

```sh
make demo                                        # the demo above, end to end
cargo xtask build --board qemu-virt-aarch64      # builds target/.../payload
cargo xtask qemu --board qemu-virt-aarch64       # QEMU suite; prints "GhostLoom payload up"
cargo test --workspace                          # unit + integration tests
cargo xtask conformance --device qemu-virt-aarch64   # C-01..C-11 checks
cargo run -p gl-cli --bin gl -- --help          # host CLI help
```

Expected results: `xtask build` ends with `xtask build: OK`; the QEMU
suite exits 0 after printing the payload banner and stage markers;
`cargo test` reports all tests passed; `conformance` reports PASS for
each check. Full instructions and troubleshooting:
[docs/03-building.md](docs/03-building.md).

## Repository layout

```
crates/     firmware libraries (core, ghost, guard, hal, drivers, ...)
host/       host tools: gl-cli (gl), gl-simdev, xtask
boards/     board packages: profile.yaml, linker scripts, payload glue
arch/       architecture-specific assembly and entry code
guest/      the ghost-kernel guest image used by e2e tests
assets/     licensed font and message sources for baked bitmaps
examples/   profile, chaos, DTB-rules and manifest templates
schemas/    profile.schema.json — the profile.yaml schema
docs/       the documentation set (+ demo.cast, the demo recording)
scripts/    check-*.sh gates, accept.sh, asset and SBOM generators
docker/     demo.Dockerfile — container image for `make demo-docker`
Makefile    developer entry points (`make demo`, `make demo-docker`)
```

## Porting to a new device

A new device is added as a directory under `boards/` containing a
`profile.yaml` (hardware facts), a linker script, and thin payload glue.
`gl device new <name>` scaffolds the package; `cargo xtask conformance`
then scores it against the same checks every device must pass. The full
procedure is in [docs/05-device-porting.md](docs/05-device-porting.md),
and every profile field is specified in
[docs/06-device-profile-reference.md](docs/06-device-profile-reference.md).

## Host tools

The `gl` CLI drives a running device over GL-Link. Main commands
(full reference: [docs/07-gl-link-and-host-tools.md](docs/07-gl-link-and-host-tools.md)):

| Command | Purpose |
|---|---|
| `gl run` | open a GL-Link session, upload images, follow the console |
| `gl console` | attach to a live GL-Link console and log stream |
| `gl session` | list, show, and export `.ghost` session bundles |
| `gl replay` | replay a recorded I/O trace against a backing image |
| `gl doctor` | probe a device and suggest profile values |
| `gl bisect` | git-bisect style search using CI-style measurements |
| `gl webconsole` | local web console for a session |
| `gl advise` | boot advice for a kernel/DTB/cmdline combination |
| `gl passport` | emit a Board Passport document for a board |
| `gl profile-lint` / `gl profile-build` | validate / compile a `profile.yaml` to `.glp` |
| `gl device new` | scaffold a new device package |

## Known limitations

- No physical device has been exercised; every board package carries
  `UNVERIFIED` hardware facts pending measurement
  ([docs/08-hardware-bring-up.md](docs/08-hardware-bring-up.md)).
- The guest kernel path is validated end-to-end only on QEMU; phone-class
  Android boot flows are designed but unproven on hardware
  ([docs/05-device-porting.md](docs/05-device-porting.md)).
- Several guard and wear-model parameters are placeholders pending real
  measurements ([docs/09-security-model.md](docs/09-security-model.md)).
- The Arabic UI font pipeline exists, but on-device rendering quality is
  unverified without hardware
  ([docs/02-components.md](docs/02-components.md)).

## Safety and disclaimer

GhostLoom writes to storage only through explicitly verified, guarded
paths, and its install flow requires explicit confirmation. Running a
bootloader payload on a real device can still erase or corrupt firmware
partitions if hardware assumptions are wrong. No warranty is provided;
use on physical hardware is at your own risk. See
[SECURITY.md](SECURITY.md) for reporting issues.

## Documentation index

| Document | Description |
|---|---|
| [GhostLoom](docs/index.md) | Project landing page |
| [01 — Architecture](docs/01-architecture.md) | Boot stages, layer boundaries, payload model |
| [02 — Components](docs/02-components.md) | Every crate, board package, and host tool |
| [03 — Building and running](docs/03-building.md) | Requirements, per-board builds, simulators |
| [04 — Development](docs/04-development.md) | Repo layout, workflow, tests, CI, code style |
| [05 — Device porting](docs/05-device-porting.md) | Porting to a new device, step by step |
| [06 — Device profile reference](docs/06-device-profile-reference.md) | Profile fields and validation rules |
| [07 — GL-Link protocol and host tools](docs/07-gl-link-and-host-tools.md) | GL-Link protocol and `gl` command reference |
| [08 — Hardware bring-up checklist](docs/08-hardware-bring-up.md) | Verifying unverified assumptions on real hardware |
| [09 — Security model](docs/09-security-model.md) | Threat model, verification, guarantee limits |
| [10 — Design decisions](docs/10-design-decisions.md) | Design decisions: context, choice, consequences |
| [11 — Licensing](docs/11-licensing.md) | Apache-2.0 and trademark policy in plain terms |
| [12 — Glossary](docs/12-glossary.md) | Bilingual glossary |
| [Contributing](CONTRIBUTING.md) | How to contribute |
| [Security Policy](SECURITY.md) | How to report a security issue |
| [Trademark Policy — GhostLoom](TRADEMARK.md) | Project name and logo policy |
| [NOTICE](NOTICE) | Copyright and attribution notices |
| [Asset licenses (docs/03-building.md rule 4)](assets/LICENSES.md) | Third-party licenses for baked binary assets |
| [HARDWARE.md — ghost-port-proof (QEMU `raspi4b` / Raspberry Pi 4B)](boards/ghost-port-proof/HARDWARE.md) | Hardware facts and verification notes for the ghost-port-proof board |
| [keys/ — test-only signing material](keys/README.md) | Test-only signing keys, not for production use |
| [STATUS.md — حالة المشروع (ملف متتبَّع في git)](scripts/closure/STATUS.md) | Tracked project status file used by the local acceptance gate |

## Contributing and security

Contributions are welcome; see [CONTRIBUTING.md](CONTRIBUTING.md) for the
workflow, code style, and the documentation rules enforced by
`scripts/check-docs.sh`. To report a security vulnerability privately,
follow [SECURITY.md](SECURITY.md).

## License and trademark

The code is licensed under the Apache License, Version 2.0 — see
[LICENSE](LICENSE) and [docs/11-licensing.md](docs/11-licensing.md). The
project name "GhostLoom" and its logo are **not** covered by the license;
[TRADEMARK.md](TRADEMARK.md) states what modified versions may and may
not do, and [NOTICE](NOTICE) lists copyright and attribution.
Third-party attributions are in [assets/LICENSES.md](assets/LICENSES.md)
(e.g. the Noto Sans Arabic font, OFL-1.1).

## Acknowledgments

GhostLoom builds on the Rust ecosystem (`core`/`alloc` only in firmware
code), the `postcard`/`serde` serialization model for profiles, LZ4 for
payload compression, and QEMU for all simulator verification.

<a id="arabic"></a>

<div dir="rtl" lang="ar">

# GhostLoom

GhostLoom هو حِمل إقلاع (bootloader payload) مفتوح المصدر مكتوب بلغة Rust
(`no_std`). يُحمَّل في الذاكرة بواسطة مرحلة إقلاع سابقة، فيرث حالة العتاد
التي يجدها، ويُعدّ جلسة محروسة، ثم يسلّم التحكم إلى نواة الضيف. ويحتوي
المستودع أيضًا على سلسلة أدوات المضيف: أداة سطر الأوامر `gl`، ومحاكي
الجهاز `gl-simdev`، ومنسّق البناء `xtask`.

[![license](https://img.shields.io/badge/license-Apache--2.0-blue.svg)](LICENSE)
![Tested on](https://img.shields.io/badge/tested%20on-QEMU-ff6600?logo=qemu&logoColor=white)

## العرض التجريبي

أمر واحد يقلع الجهاز على QEMU في EL2، ويرفع ضيف ghost-kernel عبر
GL-Link، ويُظهر الوعد الأساسي مباشرة: الضيف يكتب كتلة، ثم يتراجع إلى
نقطة الحفظ، ثم يقرأ البايتات الأصلية من جديد.

```sh
make demo            # أو: cargo xtask demo
make demo-docker     # نفسه داخل Docker (docker/demo.Dockerfile)
```

تسجيل لتشغيلة حقيقية: [docs/demo.cast](docs/demo.cast) — شغّله بـ
`asciinema play docs/demo.cast` (أو أي مشغّل متوافق مع asciinema).

## نبذة عن المشروع

تسلسل إقلاع الأجهزة الحديثة يمر بعدة مراحل قبل بدء نظام التشغيل: ROM
الإقلاع، ثمبرنامج الجهاز الثابت، ثم محمّل الإقلاع الأصلي، ثم النواة. كل
مرحلة تعيد تهيئة عتاد لا تملكه، مما يجعل الأعطال صعبة الإسناد
والتجارب صعبة التكرار. يشغل GhostLoom الموضع التالي لمحمّل الإقلاع
الأصلي: يتحقق مما يرثه، ويسجّل كل ما يتعلق بالفشل، ويمكنه إعادة الجلسة
المحروسة إلى نقطة حفظ — وكل ذلك داخل الذاكرة العشوائية، ودون المساس
بالتخزين إلا إذا طلبت الجلسة ذلك صراحة.

**المشكلة في جملة واحدة:** التجريب على سلسلة إقلاع الجهاز مخاطرة —
نواة أو DTB أو تجربة سيئة قد تترك الجهاز غير قابل للإقلاع؛ يجعل
GhostLoom كل تجربة قابلة للتراجع عبر الإقلاع بالصور الأصلية افتراضيًا
وتشغيل التجارب داخل جلسات محروسة بنقاط حفظ تتراجع نظيفًا عند الفشل.

يستهدف GhostLoom المطورين والباحثين الذين يعملون على إقلاع الأجهزة
المضمّنة (embedded) والجوالة ويحتاجون إقلاعات حتمية وقابلة لإعادة التشغيل
والفحص بدل محمّل إقلاع صندوق أسود.

## حالة المشروع ونطاق التحقق

تم كل التحقق حتى الآن على المحاكيات: نماذج أجهزة QEMU، ومنصة Xilinx
Versal الافتراضية، ونماذج برمجية على المضيف. **لم يُختبر أي جهاز فعلي
بعد.** حقائق العتاد المسجلة في حزم اللوحات موسومة `UNVERIFIED` حتى تُقاس
على السيليكون الحقيقي؛ وإجراء إغلاق كل منها في
[docs/08-hardware-bring-up.md](docs/08-hardware-bring-up.md).

## المزايا

- نواة جلسة بمهل محدودة (bounded waits) وسجلات تشخيص بمستويات، وسجل
  Black Box للأعطال، ومفتاح إنذار ميت (heartbeat dead-man switch)
  ([docs/02-components.md](docs/02-components.md)).
- طبقة Ghost: نقاط حفظ واسترجاع وارتداد (checkpoint/rollback) في الذاكرة
  فقط، وتسجيل وإعادة تشغيل الإدخال والإخراج
  ([docs/01-architecture.md](docs/01-architecture.md)).
- طبقة Guard: ترشيح شجرة الأجهزة (DTB) والتحقق المسبق واللاحق من مناطق
  التخزين المعلنة ([docs/09-security-model.md](docs/09-security-model.md)).
- ملفات تعريف الجهاز: تُوصف اللوحة بيانات في `profile.yaml`، وتُترجم إلى
  ملف `.glp` ثنائي تستهلكه البرنامج الثابت
  ([docs/06-device-profile-reference.md](docs/06-device-profile-reference.md)).
- بروتوكول GL-Link: رسائل مؤطّرة بـ COBS ومحمية بـ CRC32C عبر UART أو
  USB CDC أو TCP، تقودها أداة `gl` على المضيف
  ([docs/07-gl-link-and-host-tools.md](docs/07-gl-link-and-host-tools.md)).
- حزمة التوافقية: الفحوص نفسها C-01…C-11 تعمل على كل جهاز محاكى
  ([docs/04-development.md](docs/04-development.md)).

## المعمارية

 
```mermaid
flowchart LR
    subgraph HOST["HOST"]
        direction TB
        GL["<b>gl</b><br/>CLI"]
        SIM["<b>gl-simdev</b><br/>Device simulator"]
        XT["<b>xtask</b><br/>Build automation"]
    end
 
    subgraph DEVICE["DEVICE · GhostLoom payload (runs in RAM)"]
        direction TB
        CORE["<b>core</b><br/>session · diag"]
        GG["<b>ghost + guard</b>"]
        LD["<b>loader</b><br/>Image / boot.img"]
        HAL["<b>HAL traits</b>"]
        DRV["<b>drivers + board package</b>"]
        RT["<b>runtime</b><br/>arch · mmu · alloc"]
 
        CORE --> GG --> LD --> HAL --> DRV --> RT
    end
 
    GUEST(["<b>GUEST</b><br/>Kernel / OS"])
 
    HOST <== "<b>GL-Link</b><br/>UART · USB · TCP" ==> DEVICE
    DEVICE == "<b>handoff</b><br/>x0 = DTB" ==> GUEST
 
    classDef host fill:#dbeafe,stroke:#2563eb,stroke-width:1.5px,color:#1e3a8a;
    classDef core fill:#ede9fe,stroke:#7c3aed,stroke-width:1.5px,color:#4c1d95;
    classDef safety fill:#fee2e2,stroke:#dc2626,stroke-width:1.5px,color:#7f1d1d;
    classDef boot fill:#fef3c7,stroke:#d97706,stroke-width:1.5px,color:#78350f;
    classDef hw fill:#dcfce7,stroke:#16a34a,stroke-width:1.5px,color:#14532d;
    classDef guest fill:#f1f5f9,stroke:#475569,stroke-width:2px,color:#0f172a;
 
    class GL,SIM,XT host;
    class CORE core;
    class GG safety;
    class LD boot;
    class HAL,DRV,RT hw;
    class GUEST guest;
 
    style HOST fill:#eff6ff,stroke:#2563eb,stroke-width:2px,color:#1e3a8a
    style DEVICE fill:#faf5ff,stroke:#7c3aed,stroke-width:2px,color:#4c1d95
```

جانب البرنامج الثابت مُطبَّق على طبقات: يحوي `gl-core` منطق الجلسة
المستقل عن الجهاز؛ وتعرّف `gl-hal` سمات العتاد (traits)؛ وتنفذها
`gl-drivers` وحزمة اللوحة تحت `boards/` لجهاز واحد؛ وتوفر `gl-runtime`
و`arch/` القطع على مستوى الآلة (MMU والموزّع وكود الدخول). ويزوّد ملف
تعريف الجهاز (`profile.yaml` المُترجَم إلى `.glp`) كل عنوان وقدرة ملموسة، فلا يوجد
أي ثابت خاص بلوحة داخل حزمة أساسية. التفاصيل:
[docs/01-architecture.md](docs/01-architecture.md).

## الأجهزة المتحقق منها

الصفوف أدناه مأخوذة من `profile.yaml` لكل حزمة لوحة. يعكس عمود "حالة
العتاد" ما إذا كان الجهاز نفسه قد شُغِّل؛ وجميع الإدخالات محققة على
المحاكيات فقط.

| الجهاز | المعمارية | UART | التخزين | التحقق | العتاد الفعلي |
|---|---|---|---|---|---|
| qemu-virt-aarch64 | aarch64 | pl011 | virtio-mmio | QEMU | لم يُختبر |
| qemu-riscv64-virt | riscv64 | ns16550 | virtio-mmio | QEMU | لم يُختبر |
| xlnx-versal-virt | aarch64 | pl011 | virtio-mmio | QEMU (Xilinx Versal virt) | لم يُختبر |
| ghost-port-proof | aarch64 (bcm2711) | pl011 | SD (sdhci) | QEMU (raspi4b machine) | لم يُختبر |
| sim-usb-cdc | aarch64 (محاكاة) | لا يوجد (وصلة usb-cdc) | لا يوجد | نموذج برمجي على المضيف | غير منطبق |

## البدء السريع

المتطلبات كما اختُبرت على جهاز التطوير المرجعي: Rust `1.99.1` مثبتة عبر
`rust-toolchain.toml`، وPython 3 (لسكربت توليد خط النص)، وQEMU
(‏`qemu-system-arm`‏ و`qemu-system-misc`‏ و`qemu-system-riscv`) لمجموعات
المحاكاة.

```sh
make demo                                        # العرض التجريبي أعلاه من طرف إلى طرف
cargo xtask build --board qemu-virt-aarch64      # يبني target/.../payload
cargo xtask qemu --board qemu-virt-aarch64       # مجموعة QEMU؛ يطبع "GhostLoom payload up"
cargo test --workspace                          # اختبارات الوحدة والتكامل
cargo xtask conformance --device qemu-virt-aarch64   # الفحوص C-01..C-11
cargo run -p gl-cli --bin gl -- --help          # مساعدة أداة سطر الأوامر
```

النتائج المتوقعة: ينتهي `xtask build` بسطر `xtask build: OK`؛ وتخرج مجموعة
QEMU برمز 0 بعد طباعة لافتة الحمولة وعلامات المراحل؛ ويبلّغ `cargo test`
عن نجاح كل الاختبارات؛ ويبلّغ `conformance` عن PASS لكل فحص. التعليمات
الكاملة واستكشاف الأخطاء: [docs/03-building.md](docs/03-building.md).

## هيكل المستودع

```
crates/     مكتبات البرنامج الثابت (core وghost وguard وhal وdrivers وغيرها)
host/       أدوات المضيف: gl-cli (gl) وgl-simdev وxtask
boards/     حزم اللوحات: profile.yaml وسكربتات الربط وغراء الحمولة
arch/       التجميع وكود الدخول الخاص بكل معمارية
guest/      صورة ghost-kernel الضيفة المستخدمة في اختبارات النهاية
assets/     مصادر الخط المرخّص ونصوص الرسائل للخرائط المخبوزة
examples/   قوالب profile وchaos وdtb-rules وmanifest
schemas/    profile.schema.json — مخطط profile.yaml
scripts/    بوابات check-*.sh وaccept.sh ومولّدات الأصول وSBOM
docs/       مجموعة الوثائق (+ demo.cast تسجيل العرض التجريبي)
docker/     demo.Dockerfile — صورة حاوية لـ `make demo-docker`
Makefile    نقاط دخول المطور (`make demo` و`make demo-docker`)
```

## تخصيص المشروع لجهاز جديد

يُضاف الجهاز الجديد كمجلد تحت `boards/` يحتوي `profile.yaml` (حقائق
العتاد) وسكربت ربط وغراء حمولة خفيفًا. ينشئ `gl device new <name>` الحزمة؛
ثم يقيّمها `cargo xtask conformance` بالفحوص نفسها التي يجب أن تجتازها كل
جهاز. الإجراء الكامل في
[docs/05-device-porting.md](docs/05-device-porting.md)، ويحدد مرجع
الملف كل حقل في
[docs/06-device-profile-reference.md](docs/06-device-profile-reference.md).

## أدوات المضيف

تقود أداة `gl` الجهاز العامل عبر GL-Link. الأوامر الرئيسية (المرجع الكامل:
[docs/07-gl-link-and-host-tools.md](docs/07-gl-link-and-host-tools.md)):

| الأمر | الغرض |
|---|---|
| `gl run` | فتح جلسة GL-Link ورفع الصور ومتابعة الكونسول |
| `gl console` | الارتباط بكونسول GL-Link حي وبث السجلات |
| `gl session` | سرد حزم جلسات `.ghost` وعرضها وتصديرها |
| `gl replay` | إعادة تشغيل تتبع إدخال/إخراج مسجل على صورة أساسية |
| `gl doctor` | فحص الجهاز واقتراح قيم للـ profile |
| `gl bisect` | بحث بنمط git-bisect بقياسات على نمط CI |
| `gl webconsole` | كونسول ويب محلي للجلسة |
| `gl advise` | نصيحة إقلاع لتركيبة kernel/DTB/cmdline |
| `gl passport` | إصدار وثيقة Board Passport للوحة |
| `gl profile-lint` / `gl profile-build` | التحقق من `profile.yaml` / ترجمته إلى `.glp` |
| `gl device new` | إنشاء هيكل حزمة جهاز جديدة |

## القيود المعروفة

- لم يُشغَّل أي جهاز فعلي؛ وتحمل كل حزمة لوحة حقائق عتاد موسومة `UNVERIFIED`
  بانتظار القياس ([docs/08-hardware-bring-up.md](docs/08-hardware-bring-up.md)).
- مسار نواة الضيف محقق طرفًا لطرف على QEMU فقط؛ وتدفقات إقلاع Android
  لهواتف الفئة مُصمَّمة لكنها غير مثبتة على عتاد
  ([docs/05-device-porting.md](docs/05-device-porting.md)).
- عدة معاملات للحماية ونموذج البلى هي قيم مؤقتة بانتظار قياسات حقيقية
  ([docs/09-security-model.md](docs/09-security-model.md)).
- خط واجهة المستخدم العربي موجود، لكن جودة العرض على الجهاز غير محققة
  دون عتاد ([docs/02-components.md](docs/02-components.md)).

## السلامة وإخلاء المسؤولية

يكتب GhostLoom على التخزين فقط عبر مسارات محروسة ومتحقق منها صراحة، ويتطلب
مسار التثبيت تأكيدًا صريحًا. ومع ذلك، فإن تشغيل حِمل إقلاع على جهاز فعلي
قد يمحو أو يفسد أقسام البرنامج الثابت إذا كانت افتراضات العتاد خاطئة. لا
يُقدَّم أي ضمان؛ والاستخدام على عتاد فعلي على مسؤوليتك الخاصة. راجع
[SECURITY.md](SECURITY.md) للإبلاغ عن المشكلات.

## فهرس الوثائق

| الوثيقة | الوصف |
|---|---|
| [GhostLoom](docs/index.md) | صفحة هبوط المشروع |
| [01 — Architecture](docs/01-architecture.md) | مراحل الإقلاع وحدود الطبقات ونموذج الحمولة |
| [02 — Components](docs/02-components.md) | كل حزمة ولوحة وأداة مضيف |
| [03 — Building and running](docs/03-building.md) | المتطلبات والبناء لكل لوحة والمحاكيات |
| [04 — Development](docs/04-development.md) | بنية المستودع وسير العمل والاختبارات وCI وأسلوب الكود |
| [05 — Device porting](docs/05-device-porting.md) | النقل إلى جهاز جديد خطوة بخطوة |
| [06 — Device profile reference](docs/06-device-profile-reference.md) | حقول ملف التعريف وقواعد التحقق |
| [07 — GL-Link protocol and host tools](docs/07-gl-link-and-host-tools.md) | بروتوكول GL-Link ومرجع أوامر `gl` |
| [08 — Hardware bring-up checklist](docs/08-hardware-bring-up.md) | التحقق من الافتراضات غير المتحقق منها على عتاد حقيقي |
| [09 — Security model](docs/09-security-model.md) | نموذج التهديد والتحقق وحدود الضمانات |
| [10 — Design decisions](docs/10-design-decisions.md) | القرارات التصميمية: السياق والاختيار والعواقب |
| [11 — Licensing](docs/11-licensing.md) | شرح Apache-2.0 وسياسة العلامة التجارية بلغة بسيطة |
| [12 — Glossary](docs/12-glossary.md) | مسرد المصطلحات ثنائي اللغة |
| [Contributing](CONTRIBUTING.md) | كيفية المساهمة |
| [Security Policy](SECURITY.md) | كيفية الإبلاغ عن ثغرة أمنية |
| [Trademark Policy — GhostLoom](TRADEMARK.md) | سياسة اسم المشروع والشعار |
| [NOTICE](NOTICE) | إشعارات حقوق النشر والنسبة |
| [Asset licenses (docs/03-building.md rule 4)](assets/LICENSES.md) | تراخيص المكونات الخارجية للأصول الثنائية المخبوزة |
| [HARDWARE.md — ghost-port-proof (QEMU `raspi4b` / Raspberry Pi 4B)](boards/ghost-port-proof/HARDWARE.md) | حقائق العتاد وملاحظات التحقق للوحة ghost-port-proof |
| [keys/ — test-only signing material](keys/README.md) | مفاتيح توقيع للاختبار فقط، ليست للاستخدام الإنتاجي |
| [STATUS.md — حالة المشروع (ملف متتبَّع في git)](scripts/closure/STATUS.md) | ملف حالة المشروع المتتبَّع في git والمستخدم من بوابة القبول المحلية |

## المساهمة والإبلاغ الأمني

المساهمات مرحب بها؛ راجع [CONTRIBUTING.md](CONTRIBUTING.md) لسير العمل
وأسلوب الكود وقواعد الوثائق التي يفرضها `scripts/check-docs.sh`. وللإبلاغ
عن ثغرة أمنية بخصوصية، اتبع [SECURITY.md](SECURITY.md).

## الترخيص والعلامة التجارية

الكود مرخّص بموجب رخصة Apache إصدار 2.0 — راجع [LICENSE](LICENSE) و
[docs/11-licensing.md](docs/11-licensing.md). اسم المشروع "GhostLoom"
وشعاره **غير** مشمولين بالترخيص؛ وتحدد [TRADEMARK.md](TRADEMARK.md) ما
يجوز وما لا يجوز للنسخ المعدلة، وتسرد [NOTICE](NOTICE) حقوق النشر
والنسبة. ونسب المكونات الخارجية في [assets/LICENSES.md](assets/LICENSES.md)
(مثل خط Noto Sans Arabic بترخيص OFL-1.1).

## الاعتمادات

يبني GhostLoom على منظومة Rust (‏`core`/`alloc` فقط في كود البرنامج
الثابت)، ونموذج التسلسل `postcard`/`serde` للـ profiles، وLZ4 لضغط
الحمولة، وQEMU لكل تحقق على المحاكيات.

</div>
