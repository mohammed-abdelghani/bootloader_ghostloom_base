[English](#en) | [العربية](#ar)

<a id="en"></a>

# GhostLoom

GhostLoom is an open-source **bootloader payload** written in Rust
(`no_std`). It is loaded into memory by a previous boot stage — boot ROM,
device firmware, or the stock bootloader — inherits the hardware state it
finds, prepares a guarded session, and hands control to a guest kernel.
It does not initialize DRAM, clocks, the PMIC, or the display controller.

The repository also contains the host-side toolchain: the `gl` command
line tool, the `gl-simdev` device simulator, and the `xtask` build
orchestrator, plus a device-profile system that describes a board as
data.

## Status

Verified on simulators only: QEMU (`qemu-virt-aarch64`,
`qemu-riscv64-virt`), the Xilinx Versal virtual model
(`xlnx-versal-virt`), and host-side software models. **No physical
device has been tested.** Hardware facts in the board packages are marked
`UNVERIFIED` until measured on real silicon; see
[docs/08-hardware-bring-up.md](docs/08-hardware-bring-up.md).

## Features

- Session core with bounded waits, diagnostics, and a heartbeat
  dead-man switch.
- Ghost layer: RAM-only checkpoint/rollback and I/O trace & replay.
- Guard layer: Device Tree blob (DTB) filtering and pre/post-verify of
  declared storage regions.
- Device profiles: a board is described by `profile.yaml` and compiled
  to a binary `.glp` consumed by the firmware.
- GL-Link protocol: COBS-framed, CRC32C-protected messages over UART,
  USB CDC, or TCP, with `gl` host commands (`run`, `console`, `session`,
  `replay`, `doctor`, `bisect`, `webconsole`, `advise`, `passport`).
- Conformance suite (`cargo xtask conformance`): the same C-01…C-11
  checks run against every simulated device.

## Architecture

```
Host                                     Device
+-------------------+   GL-Link      +-------------------------------+
| gl (CLI)          | <------------> | GhostLoom payload (in RAM)    |
| gl-simdev         |  UART/USB/TCP  |  core: session, diag          |
| xtask             |                |  ghost + guard                |
+-------------------+                |  loader: Image / boot.img     |
                                     |  HAL traits                   |
                                     |  drivers + board package      |
                                     |  runtime: arch, mmu, alloc    |
                                     +---------------+---------------+
                                                     | handoff (x0 = DTB)
                                                     v
                                               Guest (kernel / OS)
```

Details: [docs/01-architecture.md](docs/01-architecture.md).

## Quick start

Requirements: a Rust toolchain matching `rust-toolchain.toml`, Python 3
(for the font-atlas asset script), and QEMU (`qemu-system-arm`,
`qemu-system-misc`, `qemu-system-riscv`) for the simulator suites.

```sh
cargo xtask build --board qemu-virt-aarch64   # build the payload image
cargo xtask qemu --board qemu-virt-aarch64    # run the QEMU suite
cargo xtask qemu --board qemu-virt-aarch64 --stub       # pass-through suite
cargo xtask qemu --board qemu-virt-aarch64 --mmu-bench  # MMU measurement
cargo xtask conformance --device qemu-virt-aarch64      # conformance checks
cargo test --workspace                       # unit + integration tests
```

The `gl` host tool drives a running device over GL-Link:

```sh
cargo run -p gl-cli --bin gl -- --help
```

Full build and run instructions, including troubleshooting:
[docs/03-building.md](docs/03-building.md).

## Documentation

| Document | Contents |
|---|---|
| [docs/01-architecture.md](docs/01-architecture.md) | Boot stages, layer boundaries, payload model |
| [docs/02-components.md](docs/02-components.md) | Every crate, board package, and host tool |
| [docs/03-building.md](docs/03-building.md) | Requirements, per-board builds, simulators |
| [docs/04-development.md](docs/04-development.md) | Repo layout, workflow, tests, CI, code style |
| [docs/05-device-porting.md](docs/05-device-porting.md) | Porting to a new device, step by step |
| [docs/06-device-profile-reference.md](docs/06-device-profile-reference.md) | Profile fields and validation rules |
| [docs/07-gl-link-and-host-tools.md](docs/07-gl-link-and-host-tools.md) | GL-Link protocol and `gl` command reference |
| [docs/08-hardware-bring-up.md](docs/08-hardware-bring-up.md) | Verifying unverified assumptions on real hardware |
| [docs/09-security-model.md](docs/09-security-model.md) | Threat model, verification, guarantee limits |
| [docs/10-design-decisions.md](docs/10-design-decisions.md) | Design decisions: context, choice, consequences |
| [docs/11-licensing.md](docs/11-licensing.md) | Apache-2.0 and trademark policy in plain terms |
| [docs/12-glossary.md](docs/12-glossary.md) | Bilingual glossary |
| [CONTRIBUTING.md](CONTRIBUTING.md) | How to contribute |
| [SECURITY.md](SECURITY.md) | How to report a security issue |
| [TRADEMARK.md](TRADEMARK.md) | Project name and logo policy |
| [NOTICE](NOTICE) | Copyright and attribution notices |

## License and trademark

Code is licensed under the Apache License, Version 2.0
([LICENSE](LICENSE), [docs/11-licensing.md](docs/11-licensing.md)).
The project name "GhostLoom" and its logo are **not** covered by the
license; see [TRADEMARK.md](TRADEMARK.md) for what modified versions may
and may not do.

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md). Documentation is bilingual
(English + Arabic); `scripts/check-docs.sh` enforces the format and runs
in CI.

<div dir="rtl" lang="ar">

# GhostLoom

GhostLoom هو **حمل إقلاع** (bootloader payload) مكتوب بلغة Rust
(`no_std`). يُحمَّل في الذاكرة بواسطة مرحلة إقلاع سابقة — ROM الإقلاع أو
برنامج الجهاز الثابت أو محمّل الإقلاع الأصلي — فيرث حالة العتاد التي
يجِدها، ويُعدّ جلسة محروسة، ثم يسلّم التحكم إلى نواة الضيف. لا يقوم بتهيئة
الذاكرة العشوائية (DRAM) أو الساعات أو وحدة إدارة الطاقة (PMIC) أو
متحكم الشاشة.

يحتوي المستودع أيضًا على سلسلة أدوات المضيف: أداة سطر الأوامر `gl`،
ومحاكي الجهاز `gl-simdev`، ومنسّق البناء `xtask`، إضافة إلى نظام ملفات
تعريف الجهاز (device profile) الذي يصف اللوحة على شكل بيانات.

## الحالة

تم التحقق على المحاكيات فقط: QEMU (‏`qemu-virt-aarch64`‏ و
‏`qemu-riscv64-virt`‏)، والنموذج الافتراضي لإكسيلينكس Versal
(‏`xlnx-versal-virt`‏)، ونماذج برمجية على المضيف. **لم يُختبر أي جهاز
فعلي بعد.** حقائق العتاد في حزم اللوحات موسومة `UNVERIFIED` حتى تُقاس على
السيليكون الحقيقي؛ راجع
[docs/08-hardware-bring-up.md](docs/08-hardware-bring-up.md).

## المزايا

- نواة جلسة بمهل محدودة (bounded waits) وتشخيصات ومفتاح إنذار ميت
  (heartbeat dead-man switch).
- طبقة Ghost: نقاط حفظ واسترجاع وارتداد (checkpoint/rollback) وتسجيل
  وإعادة تشغيل الإدخال والإخراج، ولا تعمل إلا في الذاكرة العشوائية.
- طبقة Guard: ترشيح شجرة الأجهزة (DTB) والتحقق المسبق واللاحق من مناطق
  التخزين المعلنة.
- ملفات تعريف الجهاز: تُوصف اللوحة بملف `profile.yaml` وتُترجم إلى ملف
  `.glp` ثنائي تستهلكه البرنامج الثابت.
- بروتوكول GL-Link: رسائل مؤطّرة بـ COBS ومحمية بـ CRC32C عبر UART أو
  USB CDC أو TCP، مع أوامر `gl` على المضيف (`run` و`console` و`session`
  و`replay` و`doctor` و`bisect` و`webconsole` و`advise` و`passport`).
- حزمة التوافقية (conformance): المجموعة نفسها C-01…C-11 تعمل على كل جهاز
  محاكى عبر `cargo xtask conformance`.

## المعمارية

```
Host                                     Device
+-------------------+   GL-Link      +-------------------------------+
| gl (CLI)          | <------------> | GhostLoom payload (in RAM)    |
| gl-simdev         |  UART/USB/TCP  |  core: session, diag          |
| xtask             |                |  ghost + guard                |
+-------------------+                |  loader: Image / boot.img     |
                                     |  HAL traits                   |
                                     |  drivers + board package      |
                                     |  runtime: arch, mmu, alloc    |
                                     +---------------+---------------+
                                                     | handoff (x0 = DTB)
                                                     v
                                               Guest (kernel / OS)
```

التفاصيل: [docs/01-architecture.md](docs/01-architecture.md).

## البدء السريع

المتطلبات: سلسلة أدوات Rust المطابقة لـ `rust-toolchain.toml`، وPython 3
(لسكربت توليد خط النص)، وQEMU (‏`qemu-system-arm`‏ و
‏`qemu-system-misc`‏ و`qemu-system-riscv`) لمجموعات المحاكاة.

```sh
cargo xtask build --board qemu-virt-aarch64   # بناء صورة الحمولة
cargo xtask qemu --board qemu-virt-aarch64    # تشغيل مجموعة QEMU
cargo xtask qemu --board qemu-virt-aarch64 --stub       # مجموعة pass-through
cargo xtask qemu --board qemu-virt-aarch64 --mmu-bench  # قياس MMU
cargo xtask conformance --device qemu-virt-aarch64      # فحوص التوافقية
cargo test --workspace                       # اختبارات الوحدة والتكامل
```

تقود أداة `gl` الجهازَ العامل عبر GL-Link:

```sh
cargo run -p gl-cli --bin gl -- --help
```

تعليمات البناء والتشغيل الكاملة، بما فيها استكشاف الأخطاء:
[docs/03-building.md](docs/03-building.md).

## الوثائق

| الوثيقة | المحتوى |
|---|---|
| [docs/01-architecture.md](docs/01-architecture.md) | مراحل الإقلاع وحدود الطبقات ونموذج الحمولة |
| [docs/02-components.md](docs/02-components.md) | كل حزمة وكل لوحة وكل أداة مضيف |
| [docs/03-building.md](docs/03-building.md) | المتطلبات والبناء لكل لوحة والمحاكيات |
| [docs/04-development.md](docs/04-development.md) | بنية المستودع وسير العمل والاختبارات وCI وأسلوب الكود |
| [docs/05-device-porting.md](docs/05-device-porting.md) | النقل إلى جهاز جديد خطوة بخطوة |
| [docs/06-device-profile-reference.md](docs/06-device-profile-reference.md) | حقول ملف التعريف وقواعد التحقق |
| [docs/07-gl-link-and-host-tools.md](docs/07-gl-link-and-host-tools.md) | بروتوكول GL-Link ومرجع أوامر `gl` |
| [docs/08-hardware-bring-up.md](docs/08-hardware-bring-up.md) | التحقق من الافتراضات غير المتحقق منها على عتاد حقيقي |
| [docs/09-security-model.md](docs/09-security-model.md) | نموذج التهديد والتحقق وحدود الضمانات |
| [docs/10-design-decisions.md](docs/10-design-decisions.md) | القرارات التصميمية: السياق والاختيار والعواقب |
| [docs/11-licensing.md](docs/11-licensing.md) | شرح Apache-2.0 وسياسة العلامة التجارية بلغة بسيطة |
| [docs/12-glossary.md](docs/12-glossary.md) | مسرد المصطلحات ثنائي اللغة |
| [CONTRIBUTING.md](CONTRIBUTING.md) | كيفية المساهمة |
| [SECURITY.md](SECURITY.md) | كيفية الإبلاغ عن ثغرة أمنية |
| [TRADEMARK.md](TRADEMARK.md) | سياسة اسم المشروع والشعار |
| [NOTICE](NOTICE) | إشعارات حقوق النشر والنسبة |

## الترخيص والعلامة التجارية

الكود مرخّص بموجب رخصة Apache إصدار 2.0
(‏[LICENSE](LICENSE)‏ و[docs/11-licensing.md](docs/11-licensing.md)‏).
اسم المشروع "GhostLoom" وشعاره **غير** مشمولين بالترخيص؛ راجع
[TRADEMARK.md](TRADEMARK.md) لمعرفة ما يجوز وما لا يجوز للنسخ المعدلة.

## المساهمة

راجع [CONTRIBUTING.md](CONTRIBUTING.md). الوثائق ثنائية اللغة (الإنجليزية
والعربية)؛ ويفرض `scripts/check-docs.sh` التنسيق ويعمل ضمن CI.

</div>
