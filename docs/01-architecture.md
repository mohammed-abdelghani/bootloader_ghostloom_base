[English](#en) | [العربية](#ar)

<a id="en"></a>

# 01 — Architecture

## Overview

GhostLoom is a **payload**: an image loaded into memory by a previous
stage (boot ROM, firmware, or the device bootloader). It inherits the
hardware state left by that stage, prepares a guarded session, and jumps
to the guest kernel. It never initializes DRAM, clocks, PMIC, or the
display controller itself.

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

## Architectural principles

| ID | Principle | Consequence |
|---|---|---|
| AP-1 | Inherit, don't init | No DRAM training, no PLL, no PMIC setup. Less code, less risk to hardware |
| AP-2 | Memory-resident payload first | Running GhostLoom itself writes nothing to flash |
| AP-3 | Safe by default | Default posture: guard G0/G1 plus pre/post verify |
| AP-4 | Profile-driven | No board constants in the core crates |
| AP-5 | Host-testable | Core crate logic runs on `std` in tests |
| AP-6 | Safety in the type system | `BlockRead` for everyone; `BlockWrite` confined to the promote path |
| AP-7 | Simplest execution model | Single core, polling, no threads in the payload loop |
| AP-8 | Observable by default | Every stage records an event in the Black Box |

## Deployment modes

| Mode | Description | Status |
|---|---|---|
| D1: payload via an existing bootloader | The stock bootloader loads the image into memory (for example `fastboot boot`, TFTP, or USB mass storage) and jumps to it | Primary mode |
| D2: boot from external media | An SD card or USB drive from which the firmware loads the image directly (boards such as Raspberry Pi) | Supported where the device allows it |

Conditions for D1/D2: the previous stage must initialize memory and
clocks and must permit running unsigned code (an unlocked bootloader or
a development board).

## Boot stages

| Stage | Name | What happens | Owner |
|---|---|---|---|
| S0 | Previous stage | Boot ROM/firmware: DRAM and clock init (and possibly UART), payload load | Outside the project |
| S1 | Arch entry | `boot.S`: exception-level detection, stack setup, BSS clear, jump to Rust | `gl-runtime`, `arch/` |
| S2 | Early init | Console from the profile, DTB read, memory map, allocator, optional MMU | `gl-runtime` |
| S3 | Profile | Load the profile (embedded or via GL-Link) and check version and checksum | `gl-profile` |
| S4 | Link | GL-Link connect, session create, settings received | `gl-link`, `gl-core` |
| S5 | Arm | Open storage read-only, pre-verify, activate guards G0-G3, init Ghost Layer and exposure | `gl-guard`, `gl-ghost` |
| S6 | Load | Receive kernel, DTB, initrd; pre-flight the images | `gl-loader`, `gl-diag` |
| S7 | Handoff prep | Patch DTB, place images, clean caches, disable MMU, hand the kernel over | `gl-loader`, `gl-runtime` |
| S8 | Guest | The kernel runs. GhostLoom is dormant unless the GRM monitor is present | The guest |
| S9 | Return | Crash or reset: payload reload, post-verify, Crash Card | `gl-core`, `gl-diag` |

### Entry assumptions (S0 to S1)

Declared by the profile's `entry` section: expected exception level
(`el`, verified against `CurrentEL`), whether `x0` carries a DTB pointer
(`dtb_in_x0`), masked interrupts, and the payload load address
(`load_addr`). The MMU and cache state on entry are not assumed; GhostLoom
establishes its own state.

### Kernel handoff (Linux ARM64)

Requirements that should be verified against the target kernel version's
documentation:

1. Image: Linux `Image` with magic `ARM\x64` at offset 56, honoring
   `text_offset` and `image_size`.
2. DTB: in system memory, 8-byte aligned, not crossing a 2 MiB boundary,
   non-overlapping with the kernel image.
3. initrd: declared in `/chosen` via `linux,initrd-start`/`linux,initrd-end`.
4. Registers at the jump: `x0` = physical DTB address, `x1`-`x3` = 0.
5. Processor state: MMU off, D-cache off with a maintenance operation to
   the point of coherency, interrupts masked, non-secure, at EL2
   (recommended) or EL1.
6. Reserved memory: the Ghost region is declared `reserved-memory` with
   `no-map`; the payload itself is reserved while still needed.

DTB modifications performed by GhostLoom: `/chosen/bootargs`, initrd
bounds, `reserved-memory` entries for the Ghost region and Black Box,
storage-node disabling per the guard rules, a `ghostloom,session` node
carrying the session id, and optional DT overlays.

## Layers and crates

| Crate | Responsibility | Depends on | unsafe |
|---|---|---|---|
| `gl-hal` | Traits: `Console`, `BlockRead`, `Timer`, `MemoryMap`, `Sensor`, `ByteLink`, watchdog/RNG/clock/IRQ | nothing | no |
| `gl-fdt` | DTB read and patch (disable nodes, reserved-memory, chosen) | nothing | no |
| `gl-profile` | Profile types and `.glp` binary decoding | `gl-fdt` (optional) | no |
| `gl-ghost` | Block Map, Shadow Store, I/O policies, layers, fullness | `gl-hal` | no |
| `gl-guard` | Guard levels, DTB rules, pre/post verify | `gl-hal`, `gl-fdt`, `gl-profile` | no |
| `gl-link` | GL-Link framing and protocol | `gl-hal` | no |
| `gl-fs` | Read-only FAT reader | `gl-hal` | no |
| `gl-loader` | Linux Image, boot images, initrd, handoff prep | `gl-fdt`, `gl-hal` | no |
| `gl-diag` | Black Box, Crash Card, failure patterns, pre-flight | `gl-hal`, `gl-profile` | no |
| `gl-core` | Sessions, manifest, state machine, commands | the crates above | no |
| `gl-drivers` | pl011, ns16550, sdhci, virtio-blk and other controllers | `gl-hal` | yes (MMIO) |
| `gl-runtime` | Entry point, allocator, MMU primitives, panic, main loop | everything | yes |
| `gl-stub` | Boot-key window and transparent pass-through stub | `gl-hal` (no-alloc subset) | yes (small) + asm |
| `gl-ui` | On-device UI: renderer, layout, widgets, theme | `gl-hal` display/input traits | no |
| `gl-bootimg` | Android boot image parse/build (mostly host-side) | `gl-hal` traits | no |
| `boards/*` | Board package per device | `gl-hal`, `gl-drivers` | small |
| `host/gl-cli` | `gl` command-line tool | `gl-link`, `gl-profile`, `gl-core`, ... (std) | no |
| `host/gl-simdev` | Software device model running real device logic on the host | `gl-link`, `gl-core`, `gl-hal`, `gl-profile` | no |
| `host/xtask` | Build images, run QEMU, conformance, assets | workspace crates | no |

Dependency rule: the logic crates (`gl-ghost`, `gl-guard`, `gl-core`,
`gl-diag`, `gl-loader`, `gl-fs`, `gl-link`, `gl-fdt`, `gl-profile`) never
depend on `gl-drivers` or on any board. `boards/*` is the firmware crate
root: its library depends on `gl-hal` and `gl-drivers`, while its
binaries may additionally depend on `gl-runtime`. No `crates/` file names
a device.

## Runtime environment

- Single core (BSP). Other cores stay as the previous stage left them.
- Polling main loop; interrupts are masked and there are no threads in
  the payload.
- Allocator: a bootstrap heap covers early allocations (including DTB
  parsing) before the real heap window above `__stack_top` is installed.
- MMU: the payload runs without an MMU. Identity-map primitives exist in
  `gl-runtime::mmu` for future use (the G3 monitor path); measurements on
  QEMU showed no worthwhile gain, and TCG does not model cache timing, so
  the decision is revisited on real hardware.
- Errors: `panic = abort`; the panic handler writes to the Black Box and
  halts or resets safely per the profile.
- Logging: leveled `log` records go to the console, the Black Box, and
  the GL-Link log channel.

## Memory map (typical)

```
RAM base ------------------------------------------------
  [reserved for previous stage / firmware]
  [GhostLoom payload: text / data / bss]
  [heap + stacks]
  [Kernel Image  @ 2 MiB-aligned address + text_offset]
  [patched DTB    @ 8-byte aligned, under 2 MiB]
  [initrd]
  ...
  [Ghost region: reserved-memory / no-map]   <- near the top
RAM end -------------------------------------------------
```

Actual addresses come from the profile and the previous stage's DTB;
they are not constants in the code.

## The GRM monitor (optional)

An optional resident monitor running at EL2 that stays after the kernel
handoff. It provides guard G3 (stage-2 translation blocking storage
controller MMIO) and exposure M2 (Ghost-blk over an HVC mailbox). It
requires ARM64 with EL2 available to the payload and must pass PSCI
calls through. Details are in
[docs/09-security-model.md](09-security-model.md).

## Session flow (summary)

1. The host (`gl run`) connects over GL-Link and sends the session
   settings and the images (kernel, DTB, initrd).
2. GhostLoom creates the session, takes checksums of protected
   partitions (kept on the host and in the Black Box), arms the guards,
   and initializes the Ghost Layer.
3. It prepares the DTB and images, then hands control to the kernel.
4. On exit or crash: on the next payload start, post-verify runs, a
   Crash Card is generated if needed, and results go to the host.

Details: [docs/09-security-model.md](09-security-model.md) and
[docs/07-gl-link-and-host-tools.md](07-gl-link-and-host-tools.md).

## What GhostLoom does not do

It does not initialize DRAM, clocks, or voltage. It does not write to
protected storage. It does not bypass locks. It does not start extra
cores. It provides no services to the kernel after handoff except through
the optional GRM.

---

<div dir="rtl" lang="ar">

<a id="ar"></a>

## العربية

### النظرة العامة

GhostLoom هو **حمولة (payload)**: صورة تُحمَّل في الذاكرة بواسطة مرحلة
سابقة (BootROM أو firmware أو الـ bootloader الخاص بالجهاز). يرث حالة
العتاد التي تركتها تلك المرحلة، ويجهّز جلسة محروسة، ثم يقفز إلى نواة
الضيف. لا يُهيّئ هو نفسه ذواكر DRAM ولا الساعات ولا PMIC ولا متحكم
العرض.

### مبادئ المعمارية

| ID | المبدأ | الأثر |
|---|---|---|
| AP-1 | ورّث ولا تُهيّئ | لا تدريب DRAM ولا PLL ولا PMIC؛ كود أقل وخطر أقل على العتاد |
| AP-2 | حمولة مقيمة في الذاكرة أولًا | تشغيل GhostLoom نفسه لا يكتب شيئًا على الفلاش |
| AP-3 | آمن افتراضيًا | الوضع الافتراضي: الحراسة G0/G1 مع تحقق قبلي ولاحقي |
| AP-4 | مدفوع بالـ Profile | لا ثوابت لوحات في crates الـ core |
| AP-5 | قابل للاختبار على المضيف | منطق crates الـ core يعمل على `std` في الاختبارات |
| AP-6 | الأمان في نظام الأنواع | `BlockRead` للجميع؛ `BlockWrite` محصور في مسار الترقية |
| AP-7 | أبسط نموذج تنفيذ | نواة واحدة وجدولة polling وبلا threads في حلقة الحمولة |
| AP-8 | قابلية الملاحظة افتراضيًا | كل مرحلة تسجّل حدثًا في الصندوق الأسود |

### أنماط النشر

| النمط | الوصف | الحالة |
|---|---|---|
| D1: حمولة عبر bootloader موجود | الـ bootloader الأصلي يحمّل الصورة في الذاكرة (مثل `fastboot boot` أو TFTP أو تخزين USB) وينقل التحكم إليها | الأساسي |
| D2: إقلاع من وسيط خارجي | بطاقة SD أو USB يحمّل منها البرنامج الثابت الصورة مباشرة (ألواح مثل Raspberry Pi) | مدعوم حيث يسمح الجهاز |

شروط D1/D2: يجب أن تهيّئ المرحلة السابقة الذاكرة والساعات وأن تسمح بتشغيل
كود غير موقّع (bootloader مفتوح أو لوحة تطوير).

### مراحل الإقلاع

| المرحلة | الاسم | ماذا يحدث | المسؤول |
|---|---|---|---|
| S0 | المرحلة السابقة | BootROM/firmware: تهيئة DRAM والساعات (وربما UART) وتحميل الحمولة | خارج المشروع |
| S1 | دخول المعمارية | `boot.S`: كشف مستوى الاستثناء وإعداد المكدس وتصفير BSS والقفز إلى Rust | `gl-runtime` و`arch/` |
| S2 | التهيئة المبكرة | الكونسول من الـ profile وقراءة DTB وخريطة الذاكرة والمخصص وMMU اختياري | `gl-runtime` |
| S3 | الـ Profile | تحميل الـ profile (مضمّن أو عبر GL-Link) وفحص الإصدار والمجموع | `gl-profile` |
| S4 | الرابط | اتصال GL-Link وإنشاء الجلسة واستلام الإعدادات | `gl-link` و`gl-core` |
| S5 | التسليح | فتح التخزين للقراءة فقط والتحقق القبلي وتفعيل الحراس G0-G3 وتهيئة طبقة Ghost والتعريض | `gl-guard` و`gl-ghost` |
| S6 | التحميل | استلام الكيرنال وDTB وinitrd وفحص ما قبل الإقلاع للصور | `gl-loader` و`gl-diag` |
| S7 | تجهيز التسليم | تعديل DTB ووضع الصور وتنظيف الـ caches وإيقاف MMU وتسليم الكيرنال | `gl-loader` و`gl-runtime` |
| S8 | الضيف | الكيرنال يعمل؛ GhostLoom خامل إلا مع مراقب GRM | الضيف |
| S9 | العودة | انهيار أو إعادة ضبط: إعادة تحميل الحمولة والتحقق اللاحق وبطاقة العطل | `gl-core` و`gl-diag` |

### افتراضات الدخول (S0 إلى S1)

يصرّح بها قسم `entry` في الـ profile: مستوى الاستثناء المتوقع (`el`،
ويُتحقق منه مقابل `CurrentEL`)، وهل يحمل `x0` مؤشر DTB‏
(`dtb_in_x0`)، والمقاطعات المقنّعة، وعنوان تحميل الحمولة (`load_addr`).
حالة MMU والـ cache عند الدخول غير مفترضة؛ يفرض GhostLoom حالته بنفسه.

### تسليم الكيرنال (Linux ARM64)

متطلبات ينبغي التحقق منها مقابل وثائق إصدار الكيرنال المستهدف:

1. الصورة: Linux `Image` بسحر `ARM\x64` عند الإزاحة 56 مع احترام
   `text_offset` و`image_size`.
2. DTB: في ذاكرة النظام، محاذاة 8 بايت، لا يعبر حد 2 MiB، ولا يتداخل مع
   صورة الكيرنال.
3. initrd: مُعلَن في `/chosen` عبر `linux,initrd-start` و
   `linux,initrd-end`.
4. السجلات عند القفز: `x0` = عنوان DTB الفيزيائي، و`x1`-`x3` = 0.
5. حالة المعالج: MMU مطفأ، D-cache مطفأ مع عملية صيانة حتى نقطة التماسك،
   مقاطعات مقنّعة، non-secure، عند EL2 (موصى به) أو EL1.
6. الذاكرة المحجوزة: منطقة Ghost تُعلَن `reserved-memory` بـ `no-map`؛
   والحمولة نفسها تُحجز ما دامت مطلوبة.

تعديلات DTB التي يجريها GhostLoom: `/chosen/bootargs`، وحدود initrd،
ومداخل `reserved-memory` لمنطقة Ghost والصندوق الأسود، وتعطيل عقد
التخزين وفق قواعد الحراسة، وعقدة `ghostloom,session` حاملة معرّف
الجلسة، وDT overlays اختيارية.

### الطبقات والـ crates

| الـ crate | المسؤولية | يعتمد على | unsafe |
|---|---|---|---|
| `gl-hal` | Traits: `Console` و`BlockRead` و`Timer` و`MemoryMap` و`Sensor` و`ByteLink` ومراقب/مولد عشواء/ساعة/IRQ | لا شيء | لا |
| `gl-fdt` | قراءة DTB وتعديله (تعطيل عقد، reserved-memory، chosen) | لا شيء | لا |
| `gl-profile` | أنواع الـ Profile وفك الترميز الثنائي `.glp` | `gl-fdt` اختياري | لا |
| `gl-ghost` | Block Map وShadow Store وسياسات I/O والطبقات والامتلاء | `gl-hal` | لا |
| `gl-guard` | مستويات الحراسة وقواعد DTB والتحقق القبلي واللاحق | `gl-hal` و`gl-fdt` و`gl-profile` | لا |
| `gl-link` | تأطير وبروتوكول GL-Link | `gl-hal` | لا |
| `gl-fs` | قارئ FAT للقراءة فقط | `gl-hal` | لا |
| `gl-loader` | Linux Image وصور الإقلاع وinitrd وتجهيز التسليم | `gl-fdt` و`gl-hal` | لا |
| `gl-diag` | الصندوق الأسود وبطاقة العطل وأنماط الأعطال وفحص ما قبل الإقلاع | `gl-hal` و`gl-profile` | لا |
| `gl-core` | الجلسات والـ manifest وآلة الحالات والأوامر | الـ crates أعلاه | لا |
| `gl-drivers` | pl011 وns16550 وsdhci وvirtio-blk ومتحكمات أخرى | `gl-hal` | نعم (MMIO) |
| `gl-runtime` | نقطة الدخول والمخصص وبدائيات MMU والـ panic وحلقة العمل | الكل | نعم |
| `gl-stub` | نافذة مفتاح الإقلاع والتمرير الشفاف | `gl-hal` (مجموعة no-alloc) | نعم (قليل) + asm |
| `gl-ui` | واجهة الجهاز: رندرر وتخطيط وودجات وثيم | traits العرض/الإدخال في `gl-hal` | لا |
| `gl-bootimg` | تحليل وبناء صور إقلاع Android (غالبًا على المضيف) | traits في `gl-hal` | لا |
| `boards/*` | حزمة اللوحة لكل جهاز | `gl-hal` و`gl-drivers` | قليل |
| `host/gl-cli` | أداة سطر الأوامر `gl` | `gl-link` و`gl-profile` و`gl-core` وغيرها (std) | لا |
| `host/gl-simdev` | نموذج جهاز برمجي يشغّل منطق الجهاز الحقيقي على المضيف | `gl-link` و`gl-core` و`gl-hal` و`gl-profile` | لا |
| `host/xtask` | بناء الصور وتشغيل QEMU والمطابقة والأصول | crates الـ workspace | لا |

قاعدة الاعتماد: crates المنطق (`gl-ghost` و`gl-guard` و`gl-core` و
`gl-diag` و`gl-loader` و`gl-fs` و`gl-link` و`gl-fdt` و`gl-profile`)
لا تعتمد على `gl-drivers` ولا على أي board. ‏`boards/*` هو جذر حزمة
الـ firmware: مكتبتها تعتمد على `gl-hal` و`gl-drivers`، بينما ملفاتها
التنفيذية قد تعتمد أيضًا على `gl-runtime`. لا ملف في `crates/` يذكر جهازًا
باسمه.

### بيئة التشغيل

- نواة واحدة (BSP). النوى الأخرى تبقى كما تركتها المرحلة السابقة.
- حلقة عمل رئيسية بـ polling؛ المقاطعات مقنّعة ولا threads في الحمولة.
- المخصص: heap تمهيدي يغطي التخصيصات المبكرة (ومنها تحليل DTB) قبل
  تركيب نافذة الـ heap الحقيقية فوق `__stack_top`.
- MMU: تعمل الحمولة بلا MMU. بدائيات الخريطة المطابقة موجودة في
  `gl-runtime::mmu` لاستخدام مستقبلي (مسار مراقب G3)؛ قياسات QEMU لم
  تُظهر gain مجديًا، وTCG لا يحاكي زمن الـ cache، لذا يُعاد القرار على
  عتاد حقيقي.
- الأخطاء: `panic = abort`؛ معالج الـ panic يكتب في الصندوق الأسود ثم
  يوقف أو يعيد الضبط بأمان وفق الـ profile.
- التسجيل: سجلات `log` بمستويات تذهب إلى الكونسول والصندوق الأسود وقناة
  log في GL-Link.

### خريطة الذاكرة (نموذجية)

```
قاعدة RAM -----------------------------------------------
  [محجوز للمرحلة السابقة / firmware]
  [حمولة GhostLoom: text / data / bss]
  [heap + stacks]
  [Kernel Image  @ عنوان محاذى 2 MiB + text_offset]
  [DTB معدّل     @ محاذاة 8 بايت، تحت 2 MiB]
  [initrd]
  ...
  [منطقة Ghost: reserved-memory / no-map]   <--- قرب الأعلى
نهاية RAM -----------------------------------------------
```

العناوين الفعلية تأتي من الـ profile ومن DTB المرحلة السابقة؛ وليست
ثوابت في الكود.

### مراقب GRM (اختياري)

مراقب اختياري مقيم يعمل عند EL2 ويبقى بعد تسليم الكيرنال. يوفر الحراسة
G3 (ترجمة Stage-2 تمنع الوصول لمتحكم تخزين MMIO) والتعريض M2 (Ghost-blk
عبر صندوق HVC). يتطلب ARM64 مع EL2 متاحًا للحمولة ويجب أن يمرّر نداءات
PSCI. التفاصيل في [docs/09-security-model.md](09-security-model.md).

### تدفق الجلسة (ملخص)

1. يتصل المضيف (`gl run`) عبر GL-Link ويرسل إعدادات الجلسة والصور
   (الكيرنال وDTB وinitrd).
2. ينشئ GhostLoom الجلسة ويأخذ مجاميع تحقق للأقسام المحمية (تُحفظ على
   المضيف وفي الصندوق الأسود) ويسلّح الحراس ويهيّئ طبقة Ghost.
3. يجهّز DTB والصور ثم يسلّم التحكم إلى الكيرنال.
4. عند الخروج أو الانهيار: عند بدء الحمولة التالي يُجرى التحقق اللاحق،
   وتُولَّد بطاقة عطل عند الحاجة، وتُرسل النتائج إلى المضيف.

التفاصيل: [docs/09-security-model.md](09-security-model.md) و
[docs/07-gl-link-and-host-tools.md](07-gl-link-and-host-tools.md).

### ما لا يفعله GhostLoom

لا يُهيّئ DRAM ولا الساعات ولا الجهد. لا يكتب على التخزين المحمي. لا
يتجاوز الأقفال. لا يشغّل نوى إضافية. لا يوفر خدمات للكيرنال بعد التسليم
إلا عبر GRM الاختياري.

</div>
