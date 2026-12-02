# STATUS.md — حالة المشروع (ملف متتبَّع في git)

> هذا الملف هو **الحالة المعتمدة** للمشروع — يتحدّث مع كل دفعة عمل كبرى.
> السجل الحيّ التفصيلي للجلسات يبقى في `agent-docs/plans/STATUS.md`
> (محلي، gitignored)؛ هذا الملف يلخّص الحالة القابلة للمراجعة من المستودع.
> آخر تحديث: 2026-12-02 — conformance harnesses مكتملة.

## المعمارية الحالية (ADR-0022…0025)

- **Core device-agnostic:** لا ثوابت أجهزة في `crates/` — كل عنوان/قدرة من
  `profile.yaml` → `.glp` (مضمّن في الفيرموير) + `BspFacts` عبر
  `gl_hal::device::DeviceDesc` (`#[repr(C)]`، static layout assertions).
- **الأجهزة = `boards/<name>/`:** `profile.yaml` (بيانات) + `sim-device.yaml`
  (محاكي) + `Cargo.toml`/`src/` (BSP firmware) + `linker.ld` +
  `tests/conformance.yaml`. عضوية workspace = glob `boards/*` — إضافة جهاز
  لا تلمس `Cargo.toml` الجذر.
- **Firmware bins تعيش في حزم اللوحات** (`boards/*/src/bin/payload.rs`) —
  `crates/` لا يسمّي أي جهاز (commit `0d812c9`).

## الأجهزة الوهمية — نتائج conformance النهائية

| الجهاز | النوع | المعمارية | PASS | SKIP (كلها قيود قدرة مُعلنة) |
|---|---|---|---|---|
| `qemu-virt-aarch64` (A) | QEMU `virt` | aarch64 + PL011 + virtio-blk | **C-01/02/03/04/05/06/07/08/11 = 9** | C-09 (M0)، C-10 (لا `dram_retention`) |
| `qemu-riscv64-virt` (B) | QEMU `virt` | riscv64 + ns16550 | **C-01/02/04/11 = 4** | C-03/07/08 (لا virtio storage)، C-05/06 (guest handoff aarch64 فقط)، C-09/10 |
| `ghost-port-proof` (D) | QEMU `raspi4b` | aarch64 + PL011 + SDHCI + EL3 stub | **C-01/02/04/05/06/11 = 6** | C-03/07/08 (لا storage virtio)، C-09/10 |
| `sim-usb-cdc` (C) | `gl-simdev` (مضيف) | USB-only، بلا UART/فيرموير | **C-02/04 = 2** | الباقي — جهاز software بلا مسار فيرموير |

**لا SKIP بسبب "harness غير منفّذ" بعد الآن** — كل SKIP الباقية سببه قيد
قدرة غير مُعلنة في `profile.yaml`/`sim-device.yaml` (INV-9). ملاحظة: A وD
يستخدمان نفس `target/{triple}/release/payload` — شغّل conformance تسلسليًا
لكل جهاز (لا توازٍ على نفس المعمارية).

## عدّ الاختبارات

- `cargo test --workspace`: **246 ناجح / 0 فاشل** — قبل هذا العمل **227**
  (**+19**: gl-hal +5، gl-drivers +7، gl-cli +7).
- `cargo xtask conformance`: 11 فحصًا (C-01…C-11) × 4 أجهزة — كلها PASS
  أو SKIP-بقدرة.
- `cargo xtask qemu` لكل جهاز QEMU: R0 banner PASS (+ e2e suites في CI:
  grm / ghost / m1 / ghost-kernel).

## جدول الميزات → الاختبارات (قبل/بعد)

| الميزة | اختبارات cargo الجديدة | عدد قبل → بعد |
|---|---|---|
| ns16550 driver | `ns16550::tests::{write_blocks_until_thre_then_stores_bytes, read_returns_available_bytes_and_stops, read_returns_zero_when_dr_clear, send_partial_when_fifo_not_empty, recv_wouldblock_on_empty_fifo, recv_drains_fifo, mtu_is_link_default}` | 0 → 7 |
| DeviceDesc/GhostFacts (`gl-hal::device`) | `{device_caps_contains_union_empty, device_caps_names_cover_every_bit, ghost_facts_none_is_disabled, bsp_facts_empty_is_neutral, device_desc_new_carries_pointer_len_pairs}` | 0 → 5 |
| gl.toml | `{parses_flat_keys, rejects_invalid_toml}` (موجودة مسبقًا) | 2 → 2 |
| `--json` (`session ls/show`) | `{json_escape_covers_control_chars_and_quotes, rows_json_is_array_of_objects_with_null_error, info_json_carries_manifest_fields}` | 0 → 3 |
| session replay | `{replay_fails_cleanly_on_dead_link}` — مسار الخطأ فقط؛ المسار الناجح e2e عبر conformance C-04 | 0 → 1 |
| usb transport (`gl-link`) | `{tcp_link_loopback, tcp_link_would_block_when_empty, open_link_rejects_unknown, usb_path_explicit}` (موجودة مسبقًا) — تغطي `usb:`/`usb-cdc:` path resolution + TCP loopback؛ لا جهاز USB حقيقي في CI | 4 → 4 |
| `gl device new` | `{rejects_invalid_names, software_scaffold_emits_profile_sim_and_docs, qemu_scaffold_emits_full_bsp_package}` + إصلاح `valid_name` (كان يقبل `trail-`/`a--b`) | 0 → 3 |

## Porting Proof (Device D) — `ghost-port-proof`

- أُنشئ بـ `gl device new ghost-port-proof --kind qemu` ثم BSP حقيقي:
  EL3→EL1h boot stub (`SCR_EL3.NS|RW` + `HCR_EL2.RW` — raspi4b مفعّل EL2)،
  FDT مصغّر مُرمَّز في `build.rs`، صورة SD 512MiB، linker `.text.el3boot`.
- `git show --name-only 24a3372`: **صفر ملفات `crates/`** — التغيير محصور
  في `boards/ghost-port-proof/` + سطر workspace + `docs/` + إصلاح قالب.
- دليل كامل بالأرقام المقاسة في `boards/ghost-port-proof/HARDWARE.md`
  و`docs/docs/22-porting-guide.md` §5.

## تصنيف مراحل 1–5 بالحالة الحقيقية

المراحل 1–5 في `agent-docs/plans/phase-*.md` مكتوبة حول **الهواتف
المرجعية** التي أُلغيت (P0-14 بقرار المالك — النطاق base/QEMU فقط).
التصنيف أدناه بالحالة الفعلية على الأجهزة الوهمية:

**المفتاح:** ✅ منفَّذ ومُختبَر على QEMU/sim · ◐ جوهر موجود، الجزء
الخاص بالعتاد معلّق · ⏸ معلّق — يحتاج هاتفًا/عتادًا أو قرار مالك.

### المرحلة 1 — bring-up (P1-01…P1-16)

| ID | الحالة | الدليل |
|---|---|---|
| P1-01 هاتفان + `gl learn` | ⏸ | P0-14 ملغاة؛ لا `gl learn` |
| P1-02 GLB boot + fastboot | ◐ | `gl-bootimg`/`gl patch` منفَّذان؛ fastboot على هاتف ⏸ |
| P1-03 كشف EL/MMU/DTB/ذاكرة | ✅ | `xtask qemu` + C-02 على 4 أجهزة |
| P1-04 framebuffer/mIU | ⏸ | gl-ui موجود؛ R0 على شاشة هاتف ⏸ |
| P1-05 تسليم Linux/Android | ✅ | S8 handoff + C-05 (conf-probe على A وD) |
| P1-06 display.flush | ⏸ | — |
| P1-07 مفاتيح صوت/طاقة | ⏸ | allowlist مفروضة ومختبَرة؛ GPIO هاتف ⏸ |
| P1-08 نافذة المفتاح + تمرير | ✅ | stub key-window + fail-open، PT-1…PT-8 على QEMU |
| P1-09 كونسول الشاشة | ◐ | gl-ui sim PNG؛ عرض على شاشة هاتف ⏸ |
| P1-10 GLB main menu | ◐ | widgets gl-ui؛ تنقّل على هاتف ⏸ |
| P1-11 Safe Test M0+G1 | ✅ | `gl run` + C-06 (G1 disable) على A |
| P1-12 Black Box v1 | ✅ | blackbox.bin export + C-10/C-11 |
| P1-13 سياسة اللمس T0–T2 | ◐ | MMIO allowlist مفروضة (INV-5)؛ لمسات هاتف ⏸ |
| P1-14 fail-open injection | ✅ | PT-1…PT-8 على QEMU stub |
| P1-15 C-01…C-07 على الهاتف | ◐ | conformance كاملة على QEMU؛ تكرارها على هاتف ⏸ |
| P1-16 إثبات عدم الكتابة | ✅ | `check-write-paths` CI + C-03/C-08 (verify فعلي) |

### المرحلة 2 — التخصيص (P2-01…P2-14)

| ID | الحالة | الدليل |
|---|---|---|
| P2-01 Profile v1 + schema + `profile-build` | ✅ | gl-profile + `.glp` + profile-lint |
| P2-02 `gl-bootimg` كامل | ◐ | v0–v4 منفَّذ؛ صور هواتف حقيقية ⏸ |
| P2-03 `gl patch` حتمي + manifest | ✅ | `gl patch` + install-plan + sha256 |
| P2-04 `gl install` خانات + backup/restore | ⏸ | install-plan فقط؛ A/B slots على هاتف ⏸ |
| P2-05 vbmeta flags | ⏸ | يتطلب صور Android حقيقية |
| P2-06 تقوية stub (PT) | ✅ | PT-1…PT-8 خضراء على QEMU |
| P2-07 `gl new-board`/`learn`/`dry-run`/PF | ◐ | `gl device new`+`gl dry-run` منفَّذان؛ `learn`/PF-001…010 ⏸ |
| P2-08 الواجهة v1 (قوائم/ثيمات/عربي RTL) | ✅ | gl-ui renderer + themes + RTL + خط CC0 (O-17 محسوم) |
| P2-09 Checkpoints/`.ghost`/Replay | ✅ | `gl session replay`/`export`/`duel` + checkpoint في gl-ghost |
| P2-10 هاتف ثانٍ SoC مختلف | ✅ | `qemu-riscv64-virt` + `ghost-port-proof` (raspi4b) — بلا تعديل crates |
| P2-11 سلم إقلاع + `gl doctor` | ⏸ | لا `gl doctor` |
| P2-12 `gl config push` + cmdline presets | ◐ | cmdline عبر `gl run`/SESSION_OPEN؛ `config push` ⏸ |
| P2-13 دليل «يوم واحد» + مطور خارجي | ⏸ | docs/22 موجود؛ تجربة خارجية ⏸ |
| P2-14 حزمة مطابقة PASSPORT | ◐ | conformance suite جاهزة؛ PASSPORT.md ⏸ |

### المرحلة 3 — debug-link (P3-01…P3-24)

| ID | الحالة | الدليل |
|---|---|---|
| P3-01 USB gadget CDC-ACM | ◐ | **Done, pending hardware verification** — `usb:`/`usb-cdc:` transport + sim-usb-cdc e2e؛ gadget على هاتف ⏸ |
| P3-02 WebConsole | ⏸ | لا webconsole في المستودع |
| P3-03 Crash Card + Failure Patterns | ◐ | gl-diag + Black Box export؛ بطاقة UI ⏸ |
| P3-04 Kernel Config Advisor | ⏸ | — |
| P3-05 Exposure M1 Materialized | ✅ | EXP_M1 + on_full + qemu e2e (m1 step) |
| P3-06 Guard G2 Write-Protect | ⏸ | يحتاج عتادًا يدعم الحماية |
| P3-07 Hardware Guard | ⏸ | مستشعرات حرارة/جهد على هاتف ⏸ |
| P3-08 `gl duel` + Timeline | ✅ | `gl duel` + `timeline_ms` في manifest |
| P3-09 ramoops guest logs | ⏸ | UNVERIFIED على عتاد |
| P3-10 Chaos Mode | ✅ | `gl chaos-check` + chaos_cmd |
| P3-11 I/O Trace & Replay | ✅ | session replay + events.log + duel diff |
| P3-12 `gl ci` + JUnit | ✅ | `gl ci` + `--json` + junit + exit codes |
| P3-13 Board Passport آلي | ◐ | conformance يولّد التقرير؛ PASSPORT.md ⏸ |
| P3-14 نقل مضغوط + hash skip | ⏸ | — |
| P3-15 DT overlays «ماذا لو» | ◐ | `dtb_rules` G1 منفَّذة؛ overlays تفاعلية ⏸ |
| P3-16 Page Elision | ⏸ | — |
| P3-17 Heartbeat Dead-man | ⏸ | — |
| P3-18 gdb-remote debug | ◐ | قناة debug موجودة؛ DEBUG_OP_PANIC فقط (C-11)؛ gdb-remote ⏸ |
| P3-19 Android boot.img | ⏸ | O-11 |
| P3-20 `gl doctor` + Bring-up Ladder | ⏸ | — |
| P3-21 UFS/eMMC read + Verify على الجهاز | ◐ | verify يعمل على virtio-blk (C-03/07/08)؛ eMMC/UFS هاتف ⏸ |
| P3-22 مدخلات إقلاع من التخزين | ◐ | `install-plan`/`image-info`؛ قسم مختار على جهاز ⏸ |
| P3-23 USB gadget هاتف ثانٍ | ⏸ | يتبع P3-01 |
| P3-24 ثيمات/شعارات مجتمع | ⏸ | ثيمات أساسية موجودة |

### المرحلة 4 — GRM/متقدم (P4-01…P4-20)

| ID | الحالة | الدليل |
|---|---|---|
| P4-01 هيكل GRM + Stage-2 | ✅ | EL2 + stage-2 tables + qemu e2e (grm step) |
| P4-02 G3 MMIO storage guard | ✅ | grm_protected + e2e |
| P4-03 تمرير PSCI | ✅ | e2e grm |
| P4-04 M2 Ghost-blk | ✅ | HVC mailbox + ghost-kernel e2e |
| P4-05 GL-Link عبر TCP | ✅ | `tcp:` transport + e2e |
| P4-06 Remote Ghost | ⏸ | O-04 |
| P4-07 Ghost Branches | ◐ | checkpoint موجود في gl-ghost؛ تفريع/مقارنة ⏸ |
| P4-08 `gl bisect` | ⏸ | — |
| P4-09 Wear Estimator | ⏸ | O-06 |
| P4-10 Tethered Persistence | ⏸ | USB gadget على هاتف ⏸ |
| P4-11 `gl-promote` كامل | ⏸ | لا أداة promote |
| P4-12 اختبارات سلبية Guards/Promote | ◐ | C-08 TAMPERED + guard e2e؛ promote ⏸ |
| P4-13 IOMMU/SMMU | ⏸ | تحقيق عتاد |
| P4-14 مراجعة أمان | ⏸ | — |
| P4-15 إدخال اللمس هاتف | ⏸ | — |
| P4-16 نمط Standalone | ⏸ | — |
| P4-17 نمط Recovery | ⏸ | — |
| P4-18 Remote UI | ⏸ | P3-02 |
| P4-19 Android تحت G3+Ghost | ⏸ | — |
| P4-20 أداء الواجهة هاتف | ⏸ | — |

### المرحلة 5 — المجتمع/1.0 (P5-01…P5-17)

| ID | الحالة | الدليل |
|---|---|---|
| P5-01 تثبيت ABI (gl-hal/GL-Link/Profile v1) | ◐ | الواجهات مستقرة ومختبَرة؛ سياسة توافق منشورة ⏸ |
| P5-02 موقع وثائق + إنجليزية | ⏸ | الوثائق عربية |
| P5-03 Board Zoo ≥5 أجهزة | ◐ | 4 أجهزة وهمية بـ PASSPORT- Grade conformance؛ خامس ⏸ |
| P5-04 HIL ليلي | ⏸ | — |
| P5-05 تدقيق أمني | ⏸ | — |
| P5-06 بناء قابل للإعادة + توقيع + SBOM | ◐ | CI builds؛ توقيع/SBOM ⏸ |
| P5-07 حوكمة | ⏸ | — |
| P5-08 Policy Packs | ⏸ | — |
| P5-09 Shared Bench | ⏸ | — |
| P5-10 مراجعة ترخيص نهائية | ✅ | O-09 مغلقة بقرار المالك |
| P5-11 الإطلاق | ⏸ | — |
| P5-12 خطة صيانة | ⏸ | — |
| P5-13 فصل boards/ (O-10) | ◐ | بنية `boards/*` منفصلة فعلًا؛ قرار موثّق ⏸ |
| P5-14 تطبيق مصاحب | ⏸ | — |
| P5-15 إعادة حقن بعد OTA | ⏸ | — |
| P5-16 ADR-0014 منطقة GLB | ⏸ | — |
| P5-17 حزم ثيمات مجتمع | ⏸ | — |

**خلاصة:** لا مهمة ✅ تعتمد على harness ناقص — كل ما كان معلّقًا على
conformance (C-03/05/06/07/08/11) تحوّل PASS على A (وC-05/06/11 على D،
C-11 على B) أو SKIP-بقدرة موثّقة. المتبقي ⏸ علّته عتاد/هواتف/قرارات مالك،
لا نواقص harness.

## sim-usb-cdc: QEMU أم PTY mock؟

**ليس QEMU ولا USB حقيقي** — `kind: software`: عملية `gl-simdev` على
المضيف تستضيف `DeviceSession` الحقيقي وتستمع على TCP `127.0.0.1:4748`.
جانب الجهاز 100% برمجيات مضيف (لا فيرموير، لا MMIO). جهة المضيف تتصل
بـ `tcp:` أو `usb:/dev/pts/N`؛ نقل `usb:` في `gl-link` يفتح tty
(`/dev/ttyACM*` على العتاد الحقيقي، `/dev/pts/N` PTY في المحاكاة) —
GL-Link framing (COBS+CRC32C) حقيقي، والناقل byte-stream محاكاة.

## المفتوح

- **O-14 / O-09:** مغلقان بقرار المالك (2026-12-02) — لا سجلات قانونية مفتوحة.
- **Hardware verification:** كل النتائج "verified on simulator" — الجهاز
  الحقيقي سيشغّل نفس conformance suite عند وصوله. USB enumeration/CDC-ACM
  الحقيقي: **Done, pending hardware verification** (docs/24 §3.5).
- **STATUS الحيّ:** `agent-docs/plans/STATUS.md` (محلي) للجلسات التفصيلية.
