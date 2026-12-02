# 13 — بنية المستودع (Rust workspace)

تحل محل مسودة البنية السابقة (التي افترضت U-Boot وC). ADR-0001 وADR-0002.

## 1. المبادئ

1. النواة لا تعرف أي جهاز. 2. جهاز واحد = مجلد واحد. 3. التصريح قبل الكود. 4. قاعدة الأمان تُفرض بالبناء والـ CI لا بالاتفاق. 5. أدوات المضيف مستقلة عن الـ firmware. 6. الوثائق والاختبارات بجانب الكود.

## 2. الشجرة

```
ghostloom/
├── Cargo.toml  rust-toolchain.toml  .cargo/config.toml  deny.toml
├── README.md  LICENSE-APACHE  LICENSE-MIT  CONTRIBUTING.md  CODE_OF_CONDUCT.md
├── SECURITY.md  GOVERNANCE.md  CODEOWNERS
├── agent-docs/                   # وثائق AI/الخطط — محلية فقط، غير مرفوعة (gitignored)
├── crates/                       # firmware: no_std
│   ├── gl-hal/                   # traits: Console, BlockRead, Timer, ByteLink...
│   ├── gl-fdt/                   # قراءة وتعديل DTB
│   ├── gl-profile/               # أنواع الـ Profile + فك .glp
│   ├── gl-ghost/                 # Block Map, Shadow Store, طبقات, سياسات
│   ├── gl-guard/                 # G0–G3, dtb_rules, Verify
│   ├── gl-link/                  # تأطير وبروتوكول GL-Link
│   ├── gl-fs/                    # FAT (قراءة فقط)
│   ├── gl-loader/                # Linux Image, boot.img, تجهيز التسليم
│   ├── gl-diag/                  # Black Box, Crash Card, Patterns, Pre-flight
│   ├── gl-core/                  # الجلسات, manifest, آلة الحالات, الأوامر
│   ├── gl-promote/               # الوحيد المسموح له بـ BlockWrite
│   ├── gl-drivers/               # pl011, ns16550, virtio-blk, sdhci ...
│   ├── gl-runtime/               # entry, allocator, mmu, panic, main loop
│   └── gl-grm/                   # مراقب EL2 (ملف تنفيذي منفصل)
├── arch/
│   └── aarch64/                  # boot.S, linker.ld, exception vectors
├── boards/
│   ├── _template/
│   ├── qemu-virt-aarch64/        # لوحة مرجعية للـ CI
│   └── <vendor>-<board>/         # انظر القسم 3
├── host/                         # أدوات المضيف: std
│   ├── gl-cli/  gl-webconsole/   # (gl-webconsole يُترجَم إلى WASM)
│   └── xtask/                    # بناء الصور وتشغيل QEMU
├── guest/                        # وحدة ghost-blk, قوالب initramfs, أمثلة ramoops
├── patterns/                     # مكتبة أنماط الأعطال (YAML)
├── schemas/                      # profile.schema.json, manifest, pattern
├── tests/                        # integration/ conformance/ fuzz/ hil/
├── docs/                         # specs/ guides/ adr/
├── scripts/                      # check-write-paths.sh, check-deps.sh, check-spec-refs.sh
├── vendor/                       # cargo vendor (اعتماديات مثبتة)
└── .github/                      # workflows/ ISSUE_TEMPLATE/ PR template
```

## 3. شجرة جهاز واحد

```
boards/acme-tab-7/
├── profile.yaml        # مطلوب
├── build.prop          # بيانات الجهاز لأدوات المضيف والمحاكي (docs/docs/21، ADR-0020)
├── Cargo.toml  src/lib.rs    # Board Package (يقتصر على ما ينقص)
├── dtb-rules.yaml      # اختياري (G1)
├── patterns.yaml       # اختياري
├── tests/conformance.yaml    # ما يُتخطى ولماذا
├── tests/results/            # نتائج آخر تشغيل على العتاد
├── HARDWARE.md         # مكان UART، أزرار الإقلاع، ملاحظات أمان
├── PASSPORT.md         # يُولَّد آليًا (Board Passport)
└── STATUS              # experimental | tested | verified
```

قواعد القبول: `profile-lint` ينجح؛ `risk_map.forbidden` مصرَّح؛ لا نطاق T3؛ تغطية `STATUS` كما في `07` قسم 6.

## 4. قواعد الاعتماد (يفرضها `scripts/check-deps.sh`)

- crates المنطق (`ghost`, `guard`, `core`, `diag`, `loader`, `fs`, `link`, `fdt`, `profile`) تعتمد على `gl-hal` فقط (و`gl-fdt`/`gl-profile` حسب الجدول في `03`)، ولا تعتمد على `gl-drivers` أو أي لوحة.
- `boards/*` هي جذر حزمة الـ firmware (ADR-0022): الـ lib يعتمد على `gl-hal` و`gl-drivers` فقط، بينما الـ bins (`payload`، benches) قد تعتمد على `gl-runtime` (و`gl-guard`/`gl-fdt` للقياسات) — هكذا لا يذكر `crates/` أي جهاز إطلاقًا.
- `host/*` لا تستورد crates الـ firmware باستثناء `gl-link` و`gl-profile` و`gl-ghost` و`gl-diag` (بميزة `std`) — إضافات بطلب المالك 2026-11-14 لأدوات العرض والتحليل فقط (أنواع البيانات، لا منطق التشغيل): `gl-ghost` لChaos/Trace (F-080/F-081) و`gl-diag` لعارض Black Box والـ patterns (F-084).
- `gl-grm` مستقل.
- `unsafe` مسموح في: `gl-drivers`, `gl-runtime`, `arch/`, `gl-grm`, وبعض الـ boards. الباقي `#![forbid(unsafe_code)]`.

## 5. فحص مسارات الكتابة (`check-write-paths.sh`)

يفشل الـ CI إذا ظهر استخدام للـ trait `BlockWrite` أو الميزة `write` في `gl-hal` في أي crate عدا `gl-promote` (التنفيذ مسموح في `gl-drivers` والـ boards فقط كـ `impl`). ويفحص أن `PromoteToken` لا يُبنى إلا في `gl-promote`.

## 6. البناء

- Cargo workspace، الهدف `aarch64-unknown-none` للـ firmware (وmuslc/gnu للمضيف).
- `cargo xtask build --board <name>` ينتج صورة الـ payload بـ linker script اللوحة.
- `cargo xtask build-stub --board <name>` يبني الـ stub PIC وضيف اختبار PT-8 ويجمع `glb-stub.bin` عبر bin المضيف `assemble-stub` داخل `gl-stub` — تخطيط الصورة مصدر واحد للحقيقة بين القارئ وقت التشغيل والمجمِّع، دون حافة اعتمادية `xtask → gl-stub`.
- `cargo xtask ui-sim [--board <name>]` يقرأ `boards/<board>/build.prop` (F-090، ADR-0020) ويمرر أبعاد الرسم (`gl.display.width/height`) وهوية الجهاز (`ro.product.*`) إلى المحاكي — أبعاد صريحة `--width/--height` تتقدم على الملف.
- `cargo xtask qemu --board qemu-virt-aarch64` يشغّل QEMU ويجري اختبارات التكامل؛ ومع `--stub` يجري حزمة مكافئة التمرير الشفاف (PT-8)؛ ومع `--mmu-bench` يجري قياس ADR-0016 (bin `mmu-bench` في gl-runtime بميزة `bench` تجلب gl-guard — Verify الحقيقي 32MB + رسم back buffer بنمط P0-16 + تحقق استعادة الحالة PT-2/PT-8؛ QEMU لا يولّد DTB في مسار ELF فيُفرّغه xtask بـ `dumpdtb` ويضعه بالـ loader device في العنوان المقاس للوحة).
- bins الـ firmware محمية بميزة `firmware` عبر `required-features` فلا تُبنى في فحوص المضيف (`check/clippy --all-targets`, `test`) — بناءها يتطلب الميزة مع `--features board-qemu,firmware` عبر xtask.
- `gl-hal` تفرّق الميزات: `alloc` (افتراضية) لخدمات اللوحة بـ Box/Vec، و`default-features = false` للمستهلكين الخاليين من المخصص (gl-stub — PT-1، وgl-drivers واللوحات).
- بناء قابل للإعادة (reproducible) مع تثبيت أداة البناء في `rust-toolchain.toml`.

## 7. سياسة الاعتماديات

- مرخّصة بحرية (Apache-2.0/MIT/BSD)، مثبتة بإصدار دقيق، ومُوزَّعة في `vendor/`.
- فحص `cargo-deny` (تراخيص، ثغرات) و`cargo-vet` أو مراجعة بشرية موثّقة.
- لا اعتماد على إصدار منشور منذ أقل من 14 يومًا.
- مرشحة تحتاج **تقييم جودة وترخيص وحالة صيانة** قبل الاعتماد (UNVERIFIED): مكتبات تعريف سجلات MMIO (مثل tock-registers)، سجلات معالج AArch64 (aarch64-cpu)، قارئ FDT، حزمة TCP/IP لـ no_std (مثل smoltcp)، مكتبة virtio (مثل virtio-drivers)، LZ4 بلا std (مثل lz4_flex)، حساب CRC.
- أي اعتماد جديد يمر بـ PR مستقل مع تبرير.

## 8. الإصدارات والتوافق

SemVer منفصل للـ crates العامة، ولواجهة `gl-hal` (ABI)، ولبروتوكول GL-Link، وللـ Profile (`profile_version`). كل جهاز يصرّح `requires: ghostloom >=0.3 <0.4`. سياسة الإهمال: إصداران فرعيان قبل الحذف.

## 9. الـ CI

| المهمة | ما تفعله | متى |
|---|---|---|
| lint | rustfmt، clippy، profile-lint لكل اللوحات، check-deps، check-write-paths، check-spec-refs | كل PR |
| unit | اختبارات crates المنطق على المضيف (بما فيها property tests) | كل PR |
| qemu | بناء `qemu-virt-aarch64` وتشغيل المطابقة | كل PR |
| build-all | بناء كل اللوحات | كل PR |
| fuzz | محلل الـ Profile، محملات الصور، Block Map، GL-Link framing | ليليًا |
| hil | اختبار على لوحات حقيقية (`agent-docs/plans/hardware-lab.md`) | ليليًا وعند الطلب |
| repro | التأكد أن البناء يعطي نفس الـ hash | أسبوعيًا وعند الإصدار |

## 10. التراخيص (انظر `15`)

الكود: Apache-2.0 OR MIT. الوثائق: CC-BY-4.0. `schemas/` و`patterns/`: CC0-1.0. رؤوس SPDX في كل ملف والتزام REUSE.

## 11. ملحق v0.4: crates وأصول إضافية

```
crates/
├── gl-stub/          # نافذة المفتاح + التمرير الشفاف (PIC، صغير) + asm
├── gl-ui/            # الواجهة (renderer, layout, widgets, theme, animation)
└── gl-bootimg/       # تحليل وبناء صور Android boot (مضيف أساسًا)
assets/
├── fonts/
│   ├── msg-glyphs.txt         # مقاطع رسالة النافذة من صنعنا (CC0)
│   └── noto/                  # Noto Sans Arabic + OFL.txt (OFL-1.1 — ADR-0018 مقبول)
├── icons/  strings/           # مصادر الأصول
└── LICENSES.md                # ترخيص كل أصل
host/
└── xtask/            # أوامر: assets، build-stub، ui-sim
```

- `gl-stub` يعتمد على نسخة خفيفة من `gl-hal` (`no_alloc`) ولا يعتمد على `gl-ui` ولا `gl-core`.
- `gl-ui` يعتمد على `Framebuffer` و`KeyInput` وعلى الأصول فقط.
- `gl-bootimg` يعمل على المضيف (و`no_std` اختياريًا لقراءة الصور على الجهاز لاحقًا).
- فحص جديد في CI: `check-assets` (ترخيص كل أصل، الميزانية، قابلية الإعادة).
- `scripts/build_font_atlas.py` + `scripts/requirements-assets.txt`: باني atlas الواجهة (HarfBuzz/FreeType وقت البناء فقط — ADR-0018 مقبول).
