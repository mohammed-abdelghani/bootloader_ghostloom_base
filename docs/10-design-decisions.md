[English](#en) | [العربية](#ar)

<a id="en"></a>

# 10 — Design decisions

This document records the technical decisions behind GhostLoom, stated as
context / decision / consequence. It contains no work-plan identifiers;
decisions are described as properties of the system.

## D-01 — Rust `no_std` core with a thin HAL

**Context:** The payload must run on bare-metal AArch64 and RISC-V with
no allocator runtime, no OS, and minimal attack surface.
**Decision:** The core crates (`gl-core`, `gl-link`, `gl-fdt`,
`gl-profile`, `gl-diag`) are `no_std`. All hardware access goes through
`gl-hal` traits (`Console`, `Timer`, `BlockRead`/`BlockWrite`,
`Framebuffer`, `Keys`, `Watchdog`, `Rng`, `Clock`, `IrqController`,
`MemoryMap`). Board packages (`boards/`) implement the traits.
**Consequence:** The same protocol and session logic run on QEMU, the
software simulator, and real silicon; adding a board means writing HAL
impls plus a profile, not porting the core.

## D-02 — Declarative device profile (`profile.yaml` compiled to `profile.glp`)

**Context:** Device differences are mostly data (addresses, partitions,
keys, transport order), not code.
**Decision:** A YAML profile is linted (`gl profile-lint`, rules
L-001…L-020) and compiled to a binary `.glp` (schema version + CRC32C).
The firmware never parses YAML; it reads `.glp` through `gl-profile`.
**Consequence:** Profiles are reviewable, diffable, and lintable;
invalid hardware facts are caught before flash. See
[docs/06-device-profile-reference.md](06-device-profile-reference.md).

## D-03 — COBS framing over a versioned binary protocol

**Context:** UART links corrupt; resynchronization must be cheap.
**Decision:** Every GL-Link frame is COBS-encoded, `0x00`-terminated,
CRC32C-protected, and carries `ver`, `type`, `chan`, `flags`, `seq`,
`len`. Message layouts are little-endian and versioned.
**Consequence:** After corruption the link resyncs at the next `0x00`;
incompatible layout changes bump the version (v1 to v2 added
`session_id` to `SESSION_OPEN`). See
[docs/07-gl-link-and-host-tools.md](07-gl-link-and-host-tools.md).

## D-04 — Ghost Layer shadow copies (M0/M1/M2)

**Context:** Operators need to boot custom kernels without losing the
stock boot path.
**Decision:** The Ghost Layer maintains shadow copies of protected
partitions at three exposure levels: `M0` hidden, `M1` materialized,
`M2` ghost-block device. `on_full` policies (`snapshot-abort`,
`enospc`, `compress`, `spill-remote`) decide behavior when the shadow
region fills.
**Consequence:** Stock boot remains the default; a session can expose a
custom kernel without touching protected partitions.

## D-05 — Guard levels G0–G3 as cumulative opt-in stages

**Context:** Not every device supports every protection mechanism.
**Decision:** Guards are cumulative levels. `G0` is the always-on
shadow; `G1` applies declarative DTB rules; `G2` adds temporary
write-protect (no permanent type exists); `G3` adds a stage-2 MMIO
monitor requiring EL2. A requested level whose capability is missing
aborts the session rather than downgrading silently.
**Consequence:** Security posture is explicit per session; the failure
mode is safe (abort) rather than permissive.

## D-06 — T-touch classification with no T3

**Context:** "Write to anything" is the dangerous case; the type system
should make it inexpressible.
**Decision:** Hardware touches are classified `T0` (read), `T1`
(GhostLoom-owned writes), `T2` (allowlisted writes). `hw_touch_allowlist`
enumerates the permitted ranges; `touch_class` has no `T3` variant.
**Consequence:** A profile cannot express an unbounded write; lint L-003
rejects attempts.

## D-07 — Fail-closed verification and `UNVERIFIED` gating

**Context:** Docs and profiles must not claim hardware facts that were
never tested.
**Decision:** `ghost.verify_scope` defines which partitions are hashed
before/after boot. Profiles carry a `maturity` field
(`experimental`/`tested`/`verified`); lint L-013 blocks `tested` while
`UNVERIFIED` tags remain.
**Consequence:** Documentation and profile state reflect verified
reality; the current tree is honest that only simulators have been
exercised.

## D-08 — `.ghost` session packages as the interchange format

**Context:** Sessions need to be shareable, replayable, and auditable.
**Decision:** A session produces a directory package: `manifest.yaml`,
`images/` (with sha256), `events.log`. `gl session replay` re-runs it;
`gl companion`/`gl duel`/`gl blackbox` inspect it.
**Consequence:** Reproduction does not depend on the original device or
link state.

## D-09 — Host CLI as a thin client over GL-Link

**Context:** Operators need boot, console, install planning, debugging,
and CI from one tool.
**Decision:** `gl` (`gl-cli`) is a single binary that opens a GL-Link
transport (`tcp:`, `uart:`, `usb:`) and exposes subcommands (`run`,
`console`, `session`, `doctor`, `bisect`, `webconsole`, `advise`,
`passport`, `install-plan`, `patch`, `ci`, ...). Session packages and
`gl.toml` provide defaults; `--json` provides machine-readable output.
**Consequence:** One tool covers the whole workflow; adding a transport
or command does not change the wire protocol.

## D-10 — Simulated transports before hardware

**Context:** Real devices are scarce; correctness must be provable
without them.
**Decision:** `gl-simdev` implements the device side in software; QEMU
boards (`qemu-virt-aarch64`, `qemu-riscv64-virt`) exercise the same
payload path. `usb:` over a PTY is electrically identical to a
USB-serial cable, so the full link path is testable today.
**Consequence:** The protocol, session flow, and guards are tested on
simulators; hardware bring-up is a checklist of `UNVERIFIED` items rather
than unknowns. See
[docs/08-hardware-bring-up.md](08-hardware-bring-up.md).

## D-11 — Bilingual documentation in-repo

**Context:** The project documentation must serve both English and
Arabic readers without a separate site build.
**Decision:** Every document under `docs/` carries an English section
followed by an Arabic section inside `<div dir="rtl" lang="ar">`.
`scripts/check-docs.sh` enforces the pairing, bans plan identifiers and
marketing language, and checks internal links.
**Consequence:** Docs stay in sync with code in one file; CI fails on a
missing translation or a banned reference.

## D-12 — Apache-2.0 license with a trademark policy

**Context:** The project needs a permissive license plus protection for
the name.
**Decision:** Code is Apache-2.0 (`LICENSE`, `NOTICE`,
`TRADEMARK.md`). The name "GhostLoom" and its logo are not licensed;
modified versions may not use the name or imply official status.
**Consequence:** Anyone may use, modify, and redistribute; the project
name stays unambiguous. See
[docs/11-licensing.md](11-licensing.md).

## D-13 — CRC-32C provider trait with software and hardware backends

**Context:** CRC-32C guards the GL-Link wire format, `.glp`/`.ghost`
trailer integrity, the black box, and the G0 verify path. The
table-driven implementation was deliberately duplicated across crates to
keep logic crates independent (docs/04-development.md), and the verify
path hashed 512-byte blocks one step at a time — tens of millions of
iterations for a 32 MiB snapshot.
**Decision:** `gl-hal` defines a `Crc32c` trait plus `SoftCrc32c`, the
single canonical slice-by-8 reference (8×256 tables). `gl-drivers`
provides `ArmCrc32c`, which uses the AArch64 `crc32c*` instructions
(FEAT_CRC32, mandatory from Armv8.1) when `ID_AA64ISAR0_EL1.CRC32`
reports support; `platform_crc32c()` selects hardware or software at
runtime. `gl-guard`'s `Verifier` and `gl-runtime`'s `SessionVerify` take
the provider as a parameter, so every verify-path CRC runs through one
implementation. `gl-stub` keeps its table-free bitwise CRC: it covers
only the small config block and must stay the smallest boot image
(R-21).
**Consequence:** One algorithm definition to audit, and firmware gains
the hardware fast path without an ABI bump (the trait is additive). Any
new `Crc32c` implementation must reproduce the standard check value
(`"123456789"` gives `0xE306_9283`) and the streaming/one-shot equivalence
pinned by tests.

---

<div dir="rtl" lang="ar">

<a id="ar"></a>

## العربية

تسجّل هذه الوثيقة القرارات التقنية وراء GhostLoom، بصيغة سياق / قرار /
أثر. لا تحوي معرّفات خطط عمل؛ توصف القرارات كخصائص للنظام.

### D-01 — نواة Rust‏ `no_std` مع HAL رقيق

**السياق:** يجب أن تعمل الحمولة على AArch64 وRISC-V عاريين بلا
مخصص ولا نظام تشغيل وبأصغر سطح هجوم.
**القرار:** الـ crates الأساسية (`gl-core` و`gl-link` و`gl-fdt` و
`gl-profile` و`gl-diag`) هي `no_std`. كل وصول للعتاد عبر سمات `gl-hal`
(`Console` و`Timer` و`BlockRead`/`BlockWrite` و`Framebuffer` و`Keys` و
`Watchdog` و`Rng` و`Clock` و`IrqController` و`MemoryMap`). تطبّق حزم
الألواح (`boards/`) هذه السمات.
**الأثر:** نفس منطق البروتوكول والجلسة يعمل على QEMU والمحاكي البرمجي
والسيليكون الحقيقي؛ إضافة لوحة تعني كتابة تطبيقات HAL إضافة إلى
profile، لا نقل الـ core.

### D-02 — Profile جهاز تصريحي (`profile.yaml` compiled to `profile.glp`)

**السياق:** فروق الأجهزة غالبًا بيانات (عناوين وأقسام ومفاتيح وترتيب
نقل) لا كود.
**القرار:** ملف YAML يُفحص بـ lint (`gl profile-lint`، القواعد
L-001…L-020) ويُصرَّف إلى ثنائي `.glp` (إصدار schema + CRC32C). الـ
firmware لا يحلّل YAML أبدًا؛ يقرأ `.glp` عبر `gl-profile`.
**الأثر:** الـ profiles قابلة للمراجعة والمقارنة وفحص lint؛ وتُلتقط
حقائق العتاد الخاطئة قبل الفلاش. راجع
[docs/06-device-profile-reference.md](06-device-profile-reference.md).

### D-03 — تأطير COBS فوق بروتوكول ثنائي مُصدَّر

**السياق:** روابط UART تتلف؛ يجب أن تكون استعادة التزامن رخيصة.
**القرار:** كل إطار GL-Link مُرمَّز بـ COBS ومنتهٍ بـ `0x00` ومحمي
بـ CRC32C ويحمل `ver` و`type` و`chan` و`flags` و`seq` و`len`. تخطيطات
الرسائل little-endian ومُصدَّرة.
**الأثر:** بعد الفساد يستعيد الرابط التزامنه عند `0x00` التالي؛ وتغييرات
التخطيط غير المتوافقة ترفع الإصدار (v1 إلى v2 أضاف `session_id` إلى
`SESSION_OPEN`). راجع
[docs/07-gl-link-and-host-tools.md](07-gl-link-and-host-tools.md).

### D-04 — نسخ Ghost Layer الشبحية (M0/M1/M2)

**السياق:** يحتاج المشغّلون إقلاع كيرنلات مخصصة دون فقدان مسار الإقلاع
الأصلي.
**القرار:** تحافظ طبقة Ghost على نسخ شبحية للأقسام المحمية عند ثلاثة
مستويات كشف: `M0` مخفي و`M1` مُجسَّد و`M2` جهاز ghost-block. سياسات
`on_full` (`snapshot-abort` و`enospc` و`compress` و`spill-remote`)
تقرر سلوك امتلاء منطقة الشادو.
**الأثر:** الإقلاع الأصلي يبقى الافتراضي؛ ويمكن للجلسة كشف كيرنال مخصص
دون لمس الأقسام المحمية.

### D-05 — مستويات الحراسة G0–G3 كمراحل تراكمية اختيارية

**السياق:** ليس كل جهاز يدعم كل آلية حماية.
**القرار:** الحراس مراحل تراكمية. `G0` هو الشادو الدائم؛ `G1` يطبق قواعد
DTB التصريحية؛ `G2` يضيف حماية كتابة مؤقتة (لا نوع دائم)؛ `G3` يضيف مراقب
MMIO في Stage-2 يتطلب EL2. مستوى مطلوب تفتقر قدرته يُجهض الجلسة بدل
التخفيض الصامت.
**الأثر:** وضعية الأمان صريحة لكل جلسة؛ وضع الفشل آمن (إجهاض) لا متساهل.

### D-06 — تصنيف لمس T بلا T3

**السياق:** «الكتابة إلى أي شيء» هي الحالة الخطرة؛ يجب أن يجعلها نظام
الأنواع غير قابلة للتعبير.
**القرار:** لمسات العتاد مصنفة `T0` (قراءة) و`T1` (كتابات طرفيات
GhostLoom) و`T2` (كتابات مدرجة). يعدّد `hw_touch_allowlist` النطاقات
المسموحة؛ و`touch_class` لا يملك variant لـ `T3`.
**الأثر:** لا يستطيع profile التعبير عن كتابة غير محدودة؛ والقاعدة
L-003 ترفض المحاولات.

### D-07 — تحقق يُغلق عند الفشل وبوابة `UNVERIFIED`

**السياق:** يجب ألا تدّعي الوثائق والـ profiles حقائق عتاد لم تُختبر.
**القرار:** `ghost.verify_scope` يحدد الأقسام المُبصَمة قبل/بعد الإقلاع.
تحمل الـ profiles حقل `maturity`
(`experimental`/`tested`/`verified`)؛ وتمنع L-013 `tested` ما دامت وسوم
`UNVERIFIED` قائمة.
**الأثر:** تعكس الوثائق وحالة الـ profile الواقع المتحقق؛ والشجرة الحالية
صادقة بأن المحاكيات فقط مُمارَسة.

### D-08 — حزم جلسات `.ghost` كصيغة تبادل

**السياق:** يجب أن تكون الجلسات قابلة للمشاركة وإعادة التشغيل والتدقيق.
**القرار:** تنتج الجلسة حزمة مجلد: `manifest.yaml` و`images/` (ببصمات
sha256) و`events.log`. يعيد `gl session replay` تشغيلها؛ ويفحصها `gl
companion`/`gl duel`/`gl blackbox`.
**الأثر:** إعادة الإنتاج لا تعتمد على الجهاز أو حالة الرابط الأصليين.

### D-09 — CLI المضيف كعميل رقيق فوق GL-Link

**السياق:** يحتاج المشغّلون الإقلاع والكونسول وتخطيط التثبيت والتصحيح
وCI من أداة واحدة.
**القرار:** `gl`‏ (`gl-cli`) ملف تنفيذي واحد يفتح وسيط GL-Link
(`tcp:` أو `uart:` أو `usb:`) ويعرض أوامر فرعية (`run` و`console` و
`session` و`doctor` و`bisect` و`webconsole` و`advise` و`passport` و
`install-plan` و`patch` و`ci` وغيرها). توفر حزم الجلسات و`gl.toml`
الافتراضيات؛ و`--json` يوفر مخرجات قابلة للقراءة الآلية.
**الأثر:** أداة واحدة تغطي سير العمل كاملًا؛ إضافة وسيط أو أمر لا يغير
بروتوكول السلك.

### D-10 — وسائط محاكاة قبل العتاد

**السياق:** الأجهزة الحقيقية نادرة؛ يجب إثبات الصحة دونها.
**القرار:** ينفّذ `gl-simdev` جانب الجهاز برمجيًا؛ وتُمارس ألواح QEMU
(`qemu-virt-aarch64` و`qemu-riscv64-virt`) مسار الحمولة نفسه. `usb:`
فوق PTY مطابق كهربائيًا لكابل USB-serial فيُختبر مسار الرابط كاملًا اليوم.
**الأثر:** البروتوكول وتدفق الجلسة والحراس مختبرة على المحاكيات؛ وإحضار
العتاد قائمة `UNVERIFIED` لا مجهولات. راجع
[docs/08-hardware-bring-up.md](08-hardware-bring-up.md).

### D-11 — توثيق ثنائي اللغة داخل المستودع

**السياق:** يجب أن تخدم وثائق المشروع قراءً إنجليزيين وعربيين دون بناء
موقع منفصل.
**القرار:** كل وثيقة تحت `docs/` تحمل قسمًا إنجليزيًا يتبعه قسم عربي
داخل `<div dir="rtl" lang="ar">`. يفرض `scripts/check-docs.sh` الاقتران
ويمنع معرّفات الخطط واللغة التسويقية ويفحص الروابط الداخلية.
**الأثر:** تبقى الوثائق متزامنة مع الكود في ملف واحد؛ ويفشل CI عند غياب
ترجمة أو مرجع محظور.

### D-12 — ترخيص Apache-2.0 مع سياسة علامة تجارية

**السياق:** يحتاج المشروع ترخيصًا متساهلًا إضافة إلى حماية للاسم.
**القرار:** الكود Apache-2.0 (`LICENSE` و`NOTICE` و`TRADEMARK.md`). الاسم
«GhostLoom» وشعاره غير مرخّصين؛ ولا يجوز للنسخ المعدلة استخدام الاسم أو
الإيحاء بأنها رسمية.
**الأثر:** يجوز لأي كان الاستخدام والتعديل وإعادة التوزيع؛ ويبقى اسم
المشروع غير ملتبس. راجع
[docs/11-licensing.md](11-licensing.md).

### D-13 — trait مزوّد CRC-32C مع خلفية برمجية وأخرى عتادية

**السياق:** يحرس CRC-32C صيغة GL-Link السلكية وسلامة لاحقات `.glp`/`.ghost`
والصندوق الأسود ومسار تحقق G0. كان التنفيذ الجدولي مكررًا عمدًا عبر
الـ crates لإبقاء crates المنطق مستقلة (docs/04-development.md)، وكان
مسار التحقق يهشّم بلوكات 512 بايت خطوة واحدة في كل مرة — عشرات الملايين
من التكرارات لقطعة 32 MiB.
**القرار:** يعرّف `gl-hal` trait باسم `Crc32c` إضافة إلى `SoftCrc32c`،
وهو المرجع الوحيد الشريحة-بثمانية (8 جداول × 256). ويقدّم `gl-drivers`
مزود `ArmCrc32c` الذي يستخدم تعليمات AArch64 `crc32c*` (ميزة FEAT_CRC32،
إلزامية منذ Armv8.1) عندما يبلغ `ID_AA64ISAR0_EL1.CRC32` عن الدعم؛ وتختار
`platform_crc32c()` العتادي أو البرمجي وقت التشغيل. تأخذ `Verifier` في
`gl-guard` و`SessionVerify` في `gl-runtime` المزوّد معاملًا، فتمر كل CRC
في مسار التحقق عبر تنفيذ واحد. ويحتفظ `gl-stub` بتنفيذه Bitwise بلا
جداول: فهو يغطي بلوك config صغيرًا فقط ويجب أن يبقى أصغر صورة إقلاع
(R-21).
**الأثر:** تعريف خوارزمية واحد للتدقيق، ويحصل الـ firmware على المسار
العتادي السريع دون bump في ABI (الـ trait إضافي). وأي تنفيذ `Crc32c`
جديد يجب أن يطابق قيمة الفحص القياسية (`"123456789"` تعطي `0xE306_9283`)
ومكافأة البث/اللقطة الواحدة المثبّتة بالاختبارات.

</div>
