[English](#en) | [العربية](#ar)

<a id="en"></a>

# 05 — Device porting

This guide adds a new GhostLoom device from scratch. The architecture
rule: **the core is never touched** — a new device is a
`boards/<name>/` folder only.

## Concepts

| Component | Role |
|---|---|
| `profile.yaml` | Data only: arch, memory, entry, console, transports, capabilities, guards, risk map |
| `sim-device.yaml` | Simulator description: `kind: qemu` (real firmware on QEMU) or `kind: software` (gl-simdev on the host) |
| `tests/conformance.yaml` | Documented skips for the C-01…C-11 suite |
| `Cargo.toml` + `src/lib.rs` | Board package — only for QEMU/firmware devices (BSP facts) |
| `linker.ld` | Only for firmware devices |
| `build.prop` | Host-side display geometry and product identity |
| `HARDWARE.md` | Measured hardware facts and their provenance |

## Scaffolding

```
gl device new <vendor>-<name>                 # software device (data only)
gl device new <vendor>-<name> --kind qemu     # + firmware skeleton (BSP stubs)
gl new-board <vendor>-<board>                 # board-package scaffold variant
```

`gl device new` produces `profile.yaml` + `sim-device.yaml` +
`tests/conformance.yaml` + `HARDWARE.md`
(+ `Cargo.toml`/`src/lib.rs`/`linker.ld` for `--kind qemu`). It also
prints a suggested repository name of the form
`bootloader_ghostloom_<manufacturer>_<codename>` derived from the
generated `build.prop`.

## Filling in the profile

1. Replace every `ASSUMED`/`UNVERIFIED` marker with a documented value —
   every number needs a source (datasheet, DTB, or measurement). Values
   that cannot be confirmed yet stay tagged `UNVERIFIED` until the first
   measurement.
2. `console.primary.type`: `pl011` / `ns16550` / `none` (headless — link
   order without uart). An unknown type means no console; degradation is
   clean.
3. `link.order`: `[uart]` or `[usb-cdc]` or `[net]` — the core picks the
   first available transport and skips the rest.
4. `capabilities`: declare only what is true; the core adapts to
   declared gaps (see
   [docs/09-security-model.md](09-security-model.md)).
5. `risk_map` and `hw_touch_allowlist`: classify every register range and
   partition; `forbidden` must cover fuses/OTP/RPMB/bootloader and
   calibration partitions (or carry `forbidden_none_reason`).

The full field reference and the lint rules L-001…L-020 are in
[docs/06-device-profile-reference.md](06-device-profile-reference.md).

## Verification

```
gl profile-lint boards/<name>/profile.yaml     # must be clean
cargo xtask conformance --device <name>        # C-01…C-11
```

- `kind: software`: run `gl-simdev --device <name>` and then
  `gl run <name> --link tcp:127.0.0.1:<port> ...`, or let conformance
  manage it.
- `kind: qemu`: `cargo xtask qemu --board <name>` then
  `cargo xtask conformance --device <name>`.

## Rules for not touching the core

- No device constants in `crates/` — addresses come from the profile or
  `BspFacts` only.
- If a core change seems required to add the device, the abstraction is
  incomplete: add a capability/trait primitive instead of a device
  special-case.
- A new HAL driver lives in `gl-drivers` and is selected via
  `console.primary.type` or the BSP — not inside `boards/<name>/`
  except for BSP facts.

## Worked example: the porting proof (`ghost-port-proof`)

`boards/ghost-port-proof/` was created with `gl device new
ghost-port-proof --kind qemu` and then filled with real content — a
device **radically different** from the reference boards:

| Dimension | `qemu-virt-aarch64` | `ghost-port-proof` |
|---|---|---|
| Machine | QEMU `virt` (generic VM) | QEMU `raspi4b` (real Pi 4B: BCM2711) |
| Memory | RAM @ `0x40000000` | RAM @ `0x0..0x7fffffff` |
| UART | PL011 @ `0x09000000` | PL011 @ `0xFE201000` (same IP, different address) |
| Storage | virtio-blk | SDHCI @ `0xFE300000` (a real SD card) |
| Boot | EL1/EL2h + DTB from QEMU | EL3h, x0 = VideoCore params, no FDT |

What the BSP needed (all inside `boards/ghost-port-proof/` only):

- `src/lib.rs`: `gl_boot_stub` — drops EL3 to EL1h
  (`SCR_EL3.NS|RW` + mandatory `HCR_EL2.RW` because raspi4b enables EL2;
  without it `eret` is an illegal exception return), then `_entry` with
  x0 = embedded FDT.
- `build.rs`: emits a minimal machine FDT (`/memory` node only — what
  `ram_regions` reads) into the `.machine_dtb` section and creates a
  raw 512 MiB SD image under `target/`.
- `linker.ld`: `ENTRY(gl_boot_stub)` + `.text.el3boot` first in `.text`
  (raspi4b enters at the load base, not `e_entry`).

Measured result: 10 device files (scaffold + BSP), about 250 lines of
real BSP code, roughly one hour of adjustment after scaffolding, and
**zero** `crates/` changes (`git diff --stat` shows only
`boards/ghost-port-proof/` plus one workspace `Cargo.toml` line).
Conformance on `ghost-port-proof`: C-01/C-02/C-03/C-04/C-05/C-06/C-07/
C-08/C-11 pass (9); the rest skip for declared capability reasons
(`dram_retention` not declared, so C-10; M0, so C-09). C-03/C-07/C-08 run
through `gl_drivers::sdhci::SdhciBlk` on a real SD card — no virtio
device is needed on the new board; any other `BlockRead` controller
works.

## Bring-up ladder

Port a device step by step, recording each rung:

| Rung | Goal | Success criterion |
|---|---|---|
| R0 | Payload runs and prints | Boot message appears on the console |
| R1 | Memory discovery | Memory map from DTB matches the profile |
| R2 | Memory usable | Allocator works; a quick heap memtest passes |
| R3 | Storage read | Partition table read and a section checksum, with no writes |
| R4 | GL-Link | Host connects, a file transfers, integrity verified |
| R5 | Kernel boots in memory (M0) | Kernel reaches first log (earlycon), then initramfs shell |
| R6 | Guard and verify | G1 disables storage nodes in the guest; post-verify CLEAN |
| R7 | tested maturity | Conformance suite passes on hardware; security checklist complete |

First-time ports may need a temporary UART to see rungs R0-R2 before an
alternative link (USB/network) works.

---

<div dir="rtl" lang="ar">

<a id="ar"></a>

## العربية

يضيف هذا الدليل جهاز GhostLoom جديدًا من الصفر. قاعدة المعمارية:
**لا يُلمس الـ core أبدًا** — الجهاز الجديد هو مجلد `boards/<name>/`
فقط.

### المفاهيم

| المكوّن | الدور |
|---|---|
| `profile.yaml` | بيانات فقط: المعمارية والذاكرة والدخول والكونسول ووسائل النقل والقدرات والحراس وخريطة المخاطر |
| `sim-device.yaml` | وصف المحاكي: `kind: qemu` (فيرموير حقيقي على QEMU) أو `kind: software` (gl-simdev على المضيف) |
| `tests/conformance.yaml` | تخطيات موثّقة لمجموعة C-01…C-11 |
| `Cargo.toml` + `src/lib.rs` | حزمة اللوحة — فقط لأجهزة QEMU/firmware‏ (حقائق BSP) |
| `linker.ld` | فقط لأجهزة firmware |
| `build.prop` | أبعاد العرض وهوية المنتج لأدوات المضيف |
| `HARDWARE.md` | حقائق العتاد المقيسة ومصدرها |

### الهيكلة الآلية

```
gl device new <vendor>-<name>                 # جهاز software (بيانات فقط)
gl device new <vendor>-<name> --kind qemu     # + هيكل firmware (BSP stubs)
gl new-board <vendor>-<board>                 # نسخة هيكلة حزمة اللوحة
```

ينتج `gl device new` الملفات `profile.yaml` و`sim-device.yaml` و
`tests/conformance.yaml` و`HARDWARE.md`
(مع `Cargo.toml`/`src/lib.rs`/`linker.ld` لـ `--kind qemu`). ويطبع أيضًا
اسم مستودع مقترحًا بالصيغة
`bootloader_ghostloom_<manufacturer>_<codename>` المشتق من `build.prop`
المولّد.

### ملء الـ profile

1. استبدل كل علامة `ASSUMED`/`UNVERIFIED` بقيمة موثّقة — كل رقم يحتاج
   مصدرًا (ورقة بيانات أو DTB أو قياس). القيم التي لا يمكن تأكيدها بعد
   تبقى موسومة `UNVERIFIED` حتى أول قياس.
2. `console.primary.type`: `pl011` / `ns16550` / `none` (بلا شاشة — ترتيب
   روابط بلا uart). النوع غير المعروف يعني لا كونسول؛ التدهور نظيف.
3. `link.order`: `[uart]` أو `[usb-cdc]` أو `[net]` — يختار الـ core أول
   وسيطة متاحة ويتخطى الباقي.
4. `capabilities`: أعلِن فقط ما هو صحيح؛ يتأقلم الـ core مع النواقص
   المُعلنة (راجع [docs/09-security-model.md](09-security-model.md)).
5. `risk_map` و`hw_touch_allowlist`: صنّف كل نطاق سجلات وكل قسم؛ يجب أن
   يغطي `forbidden` الفيوزات/OTP/RPMB/الـ bootloader وأقسام المعايرة
   (أو يحمل `forbidden_none_reason`).

مرجع الحقول الكامل وقواعد lint‏ L-001…L-020 في
[docs/06-device-profile-reference.md](06-device-profile-reference.md).

### التحقق

```
gl profile-lint boards/<name>/profile.yaml     # يجب أن يكون نظيفًا
cargo xtask conformance --device <name>        # C-01…C-11
```

- `kind: software`: شغّل `gl-simdev --device <name>` ثم
  `gl run <name> --link tcp:127.0.0.1:<port> ...`، أو دع المطابقة تديرها.
- `kind: qemu`: `cargo xtask qemu --board <name>` ثم
  `cargo xtask conformance --device <name>`.

### قواعد عدم الرجوع للـ core

- لا ثوابت أجهزة في `crates/` — العناوين تأتي من الـ profile أو
  `BspFacts` فقط.
- إن بدا أن تعديل الـ core مطلوب لإضافة الجهاز، فالتجريد ناقص: أضف
  primitive قدرة/trait بدل حالة خاصة بالجهاز.
- الـ driver الجديد للـ HAL يعيش في `gl-drivers` ويُختار عبر
  `console.primary.type` أو الـ BSP — لا داخل `boards/<name>/` إلا
  لحقائق BSP.

### مثال مُنجز: برهان النقل (`ghost-port-proof`)

أُنشئ `boards/ghost-port-proof/` بالأمر `gl device new
ghost-port-proof --kind qemu` ثم مُلئ بمحتوى حقيقي — جهاز **مختلف جذريًا**
عن الألواح المرجعية:

| البُعد | `qemu-virt-aarch64` | `ghost-port-proof` |
|---|---|---|
| الجهاز | QEMU `virt` (آلة افتراضية مجردة) | QEMU `raspi4b` (Pi 4B حقيقي: BCM2711) |
| الذاكرة | RAM @ `0x40000000` | RAM @ `0x0..0x7fffffff` |
| UART | PL011 @ `0x09000000` | PL011 @ `0xFE201000` (نفس IP بعنوان مختلف) |
| التخزين | virtio-blk | SDHCI @ `0xFE300000` (بطاقة SD حقيقية) |
| الإقلاع | EL1/EL2h + DTB من QEMU | EL3h وx0 = VideoCore params وبلا FDT |

ما احتاجه الـ BSP (كله داخل `boards/ghost-port-proof/` فقط):

- `src/lib.rs`: `gl_boot_stub` — ينزل من EL3 إلى EL1h
  (`SCR_EL3.NS|RW` + ‏`HCR_EL2.RW` إلزامي لأن raspi4b مفعّل EL2؛ بدونه
  يكون `eret` إرجاع استثناء غير قانوني)، ثم `_entry` مع x0 = FDT مضمّن.
- `build.rs`: يُصدر FDT مصغّرًا للجهاز (عقدة `/memory` فقط — ما يقرأه
  `ram_regions`) في قسم `.machine_dtb` وينشئ صورة SD خامًا بحجم 512 MiB
  تحت `target/`.
- `linker.ld`: `ENTRY(gl_boot_stub)` + `.text.el3boot` أول `.text`
  (يدخل raspi4b عند قاعدة التحميل لا `e_entry`).

النتيجة المقيسة: 10 ملفات جهاز (الهيكلة + BSP)، ونحو 250 سطرًا من كود
BSP حقيقي، ونحو ساعة تنقيح بعد الهيكلة، و**صفر** تغييرات في `crates/`
(`git diff --stat` يُظهر `boards/ghost-port-proof/` فقط مع سطر واحد في
`Cargo.toml` الخاص بالـ workspace). المطابقة على `ghost-port-proof`:
تنجح C-01/C-02/C-03/C-04/C-05/C-06/C-07/C-08/C-11‏ (9)؛ والباقي يُتخطى
لأسباب قدرات مُعلنة (`dram_retention` غير مُعلنة فيُتخطّى C-10؛ وM0 فيُتخطّى C-09).
تعمل C-03/C-07/C-08 عبر `gl_drivers::sdhci::SdhciBlk` على بطاقة SD
حقيقية — لا حاجة لجهاز virtio على الجهاز الجديد؛ أي متحكم `BlockRead`
آخر يكفي.

### سلم الإحضار

انقل جهازًا خطوة بخطوة مع تسجيل كل درجة:

| الدرجة | الهدف | معيار النجاح |
|---|---|---|
| R0 | الحمولة تعمل وتطبع | رسالة الإقلاع تظهر على الكونسول |
| R1 | كشف الذاكرة | خريطة الذاكرة من DTB تطابق الـ profile |
| R2 | الذاكرة قابلة للاستخدام | المخصص يعمل واختبار ذاكرة سريع على الـ heap ينجح |
| R3 | قراءة التخزين | قراءة جدول الأقسام ومجموع قسم، بلا أي كتابة |
| R4 | GL-Link | المضيف يتصل وملف يُنقل وسلامته تُتحقق |
| R5 | الكيرنال يقلع في الذاكرة (M0) | يصل الكيرنال لأول لوج (earlycon) ثم صدفة initramfs |
| R6 | الحراسة والتحقق | G1 يعطّل عقد التخزين في الضيف؛ والتحقق اللاحق CLEAN |
| R7 | نضج tested | مجموعة المطابقة تنجح على العتاد؛ وقائمة مراجعة الأمان مكتملة |

قد تحتاج النقل الأول إلى UART مؤقت لرؤية الدرجات R0-R2 قبل أن تعمل
وسيطة بديلة (USB/شبكة).

</div>
