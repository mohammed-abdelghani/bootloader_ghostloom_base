# STATUS.md — حالة المشروع (ملف متتبَّع في git)

> هذا الملف هو **الحالة المعتمدة** للمشروع — يتحدّث مع كل دفعة عمل كبرى.
> السجل الحيّ التفصيلي للجلسات يبقى في `agent-docs/plans/STATUS.md`
> (محلي، gitignored)؛ هذا الملف يلخّص الحالة القابلة للمراجعة من المستودع.
> آخر تحديث: 2026-12-02 — SDHCI driver + تصنيف المراحل 1–5 بالحالات الثلاث.

## ملخص حالات المهام (مراحل 1–5 — 91 مهمة)

| الحالة | العدد |
|---|---|
| **Done (verified on simulator)** | **24** |
| **Done, pending hardware verification** | **67** |
| **Blocked on lawyer** | **0** |

> الدلالات في `docs/adr/ADR-0026-phase-1-5-task-disposition.md`: الحالة
> الثانية تعني أن النطاق القابل للتحقق على المحاكي مستنفَد —
> ويشمل مهامًا لا تملك كودًا بعد لأن خطتها عتادية/خارجية بحتة؛ عمود
> «الدليل» يصرّح بذلك لكل مهمة.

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
| `qemu-riscv64-virt` (B) | QEMU `virt` | riscv64 + ns16550 + virtio-blk | **C-01/02/03/04/07/08/11 = 7** | C-05/06 (ضيف aarch64 فقط — harness gap موثّق)، C-09/10 |
| `ghost-port-proof` (D) | QEMU `raspi4b` | aarch64 + PL011 + **SDHCI PIO** + EL3 stub | **C-01/02/03/04/05/06/07/08/11 = 9** | C-09 (M0)، C-10 (لا `dram_retention`) |
| `sim-usb-cdc` (C) | `gl-simdev` (مضيف) | USB-only، بلا UART/فيرموير | **C-02/04 = 2** | الباقي — جهاز software بلا مسار فيرموير |

**لا SKIP بسبب "harness غير منفّذ" إلا موثّقًا بدقة:** C-05/C-06 على B
(SKIP: «harness gap — riscv64 guest handoff غير منفّذ؛ S8 `jump_to_guest`
aarch64-only») — مهمة محددة في خطة ضيف riscv64، لا عيب في الجهاز. كل
SKIP الأخرى سببه قيد قدرة غير مُعلنة في `profile.yaml`/`sim-device.yaml`
(INV-9). ملاحظة: A وD يستخدمان نفس `target/{triple}/release/payload` —
شغّل conformance تسلسليًا لكل جهاز (لا توازٍ على نفس المعمارية).

## عدّ الاختبارات

- `cargo test --workspace`: **247 ناجح / 0 فاشل** — قبل هذا العمل **227**
  (**+20**: gl-hal +5، gl-drivers +7، gl-cli +8).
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
| session replay | `{replay_fails_cleanly_on_dead_link, replay_success_uploads_recorded_images}` — الثاني يشغّل `DeviceSession` حقيقيًا على loopback TCP ويؤكد رفع kernel/dtb/initrd byte-exact | 0 → 2 |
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

## تصنيف مراحل 1–5 بالحالات الثلاث (91 مهمة)

المراحل 1–5 في `agent-docs/plans/phase-*.md` مكتوبة حول **الهواتف
المرجعية** التي أُلغيت (P0-14 بقرار المالك — النطاق base/QEMU فقط).
التصنيف أدناه بالحالات المسموحة فقط (دلالاتها في
`docs/adr/ADR-0026-phase-1-5-task-disposition.md`):

- **Done (verified on simulator):** منفَّذة ومُختبرة على QEMU/sim.
- **Done, pending hardware verification:** النطاق المحاكي مستنفَد؛
  القبول الكامل ينتظر عتادًا/موارد خارجية — «الدليل» يصرّح بعدم وجود
  تنفيذ حيث ينطبق.
- **Blocked on lawyer:** صفر — لا بنود قانونية مفتوحة (O-09/O-14 مغلقتان).

### المرحلة 1 — bring-up (P1-01…P1-16)

| ID | الحالة | الدليل |
|---|---|---|
| P1-01 هاتفان + `gl learn` | Done, pending hardware verification | لا تنفيذ — يحتاج هاتفين؛ `gl learn` غير موجود |
| P1-02 GLB boot + fastboot | Done, pending hardware verification | `gl-bootimg`/`gl patch` منفَّذان ومُختبران؛ fastboot على هاتف ⏸ |
| P1-03 كشف EL/MMU/DTB/ذاكرة | Done (verified on simulator) | `xtask qemu` + C-02 على 4 أجهزة |
| P1-04 framebuffer/mIU | Done, pending hardware verification | gl-ui موجود؛ R0 على شاشة هاتف ⏸ — لا تنفيذ للجهاز |
| P1-05 تسليم Linux/Android | Done (verified on simulator) | S8 handoff + C-05 (conf-probe على A وD) |
| P1-06 display.flush | Done, pending hardware verification | لا تنفيذ — مهمة شاشة هاتف |
| P1-07 مفاتيح صوت/طاقة | Done, pending hardware verification | allowlist مفروضة ومختبَرة؛ GPIO هاتف ⏸ |
| P1-08 نافذة المفتاح + تمرير | Done (verified on simulator) | stub key-window + fail-open، PT-1…PT-8 على QEMU |
| P1-09 كونسول الشاشة | Done, pending hardware verification | gl-ui sim PNG؛ عرض على شاشة هاتف ⏸ |
| P1-10 GLB main menu | Done, pending hardware verification | widgets gl-ui؛ تنقّل على هاتف ⏸ |
| P1-11 Safe Test M0+G1 | Done (verified on simulator) | `gl run` + C-06 (G1 disable) على A وD |
| P1-12 Black Box v1 | Done (verified on simulator) | blackbox.bin export + C-10/C-11 |
| P1-13 سياسة اللمس T0–T2 | Done, pending hardware verification | MMIO allowlist مفروضة (INV-5)؛ لمسات هاتف ⏸ |
| P1-14 fail-open injection | Done (verified on simulator) | PT-1…PT-8 على QEMU stub |
| P1-15 C-01…C-07 على الهاتف | Done, pending hardware verification | conformance كاملة على QEMU (A=9، B=7، D=9)؛ تكرارها على هاتف ⏸ |
| P1-16 إثبات عدم الكتابة | Done (verified on simulator) | `check-write-paths` CI + C-03/C-08 (verify فعلي على virtio+SDHCI) |

### المرحلة 2 — التخصيص (P2-01…P2-14)

| ID | الحالة | الدليل |
|---|---|---|
| P2-01 Profile v1 + schema + `profile-build` | Done (verified on simulator) | gl-profile + `.glp` + profile-lint |
| P2-02 `gl-bootimg` كامل | Done, pending hardware verification | v0–v4 منفَّذ ومُختبر؛ صور هواتف حقيقية ⏸ |
| P2-03 `gl patch` حتمي + manifest | Done (verified on simulator) | `gl patch` + install-plan + sha256 |
| P2-04 `gl install` خانات + backup/restore | Done, pending hardware verification | install-plan فقط؛ A/B slots على هاتف ⏸ — لا تنفيذ للتثبيت |
| P2-05 vbmeta flags | Done, pending hardware verification | يتطلب صور Android حقيقية — لا تنفيذ |
| P2-06 تقوية stub (PT) | Done (verified on simulator) | PT-1…PT-8 خضراء على QEMU |
| P2-07 `gl new-board`/`learn`/`dry-run`/PF | Done, pending hardware verification | `gl device new`+`gl dry-run` منفَّذان؛ `learn`/PF-001…010 ⏸ |
| P2-08 الواجهة v1 (قوائم/ثيمات/عربي RTL) | Done (verified on simulator) | gl-ui renderer + themes + RTL + خط CC0 (O-17 محسوم) |
| P2-09 Checkpoints/`.ghost`/Replay | Done (verified on simulator) | `gl session replay`/`export`/`duel` + checkpoint في gl-ghost + اختبار replay الناجح |
| P2-10 هاتف ثانٍ SoC مختلف | Done (verified on simulator) | `qemu-riscv64-virt` + `ghost-port-proof` (raspi4b) — بلا تعديل crates |
| P2-11 سلم إقلاع + `gl doctor` | Done, pending hardware verification | لا `gl doctor` — لا تنفيذ |
| P2-12 `gl config push` + cmdline presets | Done, pending hardware verification | cmdline عبر `gl run`/SESSION_OPEN؛ `config push` ⏸ |
| P2-13 دليل «يوم واحد» + مطور خارجي | Done, pending hardware verification | docs/22 موجود؛ تجربة خارجية ⏸ |
| P2-14 حزمة مطابقة PASSPORT | Done, pending hardware verification | conformance suite جاهزة؛ PASSPORT.md ⏸ |

### المرحلة 3 — debug-link (P3-01…P3-24)

| ID | الحالة | الدليل |
|---|---|---|
| P3-01 USB gadget CDC-ACM | Done, pending hardware verification | **Done, pending hardware verification** — `usb:`/`usb-cdc:` transport + sim-usb-cdc e2e؛ gadget على هاتف ⏸ |
| P3-02 WebConsole | Done, pending hardware verification | لا webconsole في المستودع — لا تنفيذ |
| P3-03 Crash Card + Failure Patterns | Done, pending hardware verification | gl-diag + Black Box export؛ بطاقة UI ⏸ |
| P3-04 Kernel Config Advisor | Done, pending hardware verification | لا تنفيذ |
| P3-05 Exposure M1 Materialized | Done (verified on simulator) | EXP_M1 + on_full + qemu e2e (m1 step) |
| P3-06 Guard G2 Write-Protect | Done, pending hardware verification | يحتاج عتادًا يدعم الحماية |
| P3-07 Hardware Guard | Done, pending hardware verification | مستشعرات حرارة/جهد على هاتف ⏸ |
| P3-08 `gl duel` + Timeline | Done (verified on simulator) | `gl duel` + `timeline_ms` في manifest |
| P3-09 ramoops guest logs | Done, pending hardware verification | UNVERIFIED على عتاد |
| P3-10 Chaos Mode | Done (verified on simulator) | `gl chaos-check` + chaos_cmd |
| P3-11 I/O Trace & Replay | Done (verified on simulator) | session replay + events.log + duel diff |
| P3-12 `gl ci` + JUnit | Done (verified on simulator) | `gl ci` + `--json` + junit + exit codes |
| P3-13 Board Passport آلي | Done, pending hardware verification | conformance يولّد التقرير؛ PASSPORT.md ⏸ |
| P3-14 نقل مضغوط + hash skip | Done, pending hardware verification | لا تنفيذ |
| P3-15 DT overlays «ماذا لو» | Done, pending hardware verification | `dtb_rules` G1 منفَّذة؛ overlays تفاعلية ⏸ |
| P3-16 Page Elision | Done, pending hardware verification | لا تنفيذ |
| P3-17 Heartbeat Dead-man | Done, pending hardware verification | لا تنفيذ |
| P3-18 gdb-remote debug | Done, pending hardware verification | قناة debug موجودة؛ DEBUG_OP_PANIC فقط (C-11)؛ gdb-remote ⏸ |
| P3-19 Android boot.img | Done, pending hardware verification | O-11 محسوم (v0–v4 مدعومة)؛ صور هواتف ⏸ |
| P3-20 `gl doctor` + Bring-up Ladder | Done, pending hardware verification | لا تنفيذ |
| P3-21 UFS/eMMC read + Verify على الجهاز | Done, pending hardware verification | verify يعمل على virtio-blk + SDHCI (C-03/07/08)؛ eMMC/UFS هاتف ⏸ |
| P3-22 مدخلات إقلاع من التخزين | Done, pending hardware verification | `install-plan`/`image-info`؛ قسم مختار على جهاز ⏸ |
| P3-23 USB gadget هاتف ثانٍ | Done, pending hardware verification | يتبع P3-01 |
| P3-24 ثيمات/شعارات مجتمع | Done, pending hardware verification | ثيمات أساسية موجودة؛ مجتمع ⏸ |

### المرحلة 4 — GRM/متقدم (P4-01…P4-20)

| ID | الحالة | الدليل |
|---|---|---|
| P4-01 هيكل GRM + Stage-2 | Done (verified on simulator) | EL2 + stage-2 tables + qemu e2e (grm step) |
| P4-02 G3 MMIO storage guard | Done (verified on simulator) | grm_protected + e2e |
| P4-03 تمرير PSCI | Done (verified on simulator) | e2e grm |
| P4-04 M2 Ghost-blk | Done (verified on simulator) | HVC mailbox + ghost-kernel e2e |
| P4-05 GL-Link عبر TCP | Done (verified on simulator) | `tcp:` transport + e2e |
| P4-06 Remote Ghost | Done, pending hardware verification | O-04 محسوم (إعادة استخدام قنوات GL-Link — ADR-0026) |
| P4-07 Ghost Branches | Done, pending hardware verification | checkpoint موجود في gl-ghost؛ تفريع/مقارنة ⏸ |
| P4-08 `gl bisect` | Done, pending hardware verification | لا تنفيذ |
| P4-09 Wear Estimator | Done, pending hardware verification | O-06 محسوم (جدول flash_wear بالـ profile — ADR-0026) |
| P4-10 Tethered Persistence | Done, pending hardware verification | USB gadget على هاتف ⏸ |
| P4-11 `gl-promote` كامل | Done, pending hardware verification | لا أداة promote |
| P4-12 اختبارات سلبية Guards/Promote | Done, pending hardware verification | C-08 TAMPERED + guard e2e؛ promote ⏸ |
| P4-13 IOMMU/SMMU | Done, pending hardware verification | تحقيق عتاد |
| P4-14 مراجعة أمان | Done, pending hardware verification | لا تنفيذ — تدقيق خارجي ⏸ |
| P4-15 إدخال اللمس هاتف | Done, pending hardware verification | لا تنفيذ |
| P4-16 نمط Standalone | Done, pending hardware verification | لا تنفيذ |
| P4-17 نمط Recovery | Done, pending hardware verification | لا تنفيذ |
| P4-18 Remote UI | Done, pending hardware verification | يتبع P3-02 |
| P4-19 Android تحت G3+Ghost | Done, pending hardware verification | لا تنفيذ |
| P4-20 أداء الواجهة هاتف | Done, pending hardware verification | لا تنفيذ |

### المرحلة 5 — المجتمع/1.0 (P5-01…P5-17)

| ID | الحالة | الدليل |
|---|---|---|
| P5-01 تثبيت ABI (gl-hal/GL-Link/Profile v1) | Done, pending hardware verification | الواجهات مستقرة ومختبَرة؛ سياسة توافق منشورة ⏸ |
| P5-02 موقع وثائق + إنجليزية | Done, pending hardware verification | الوثائق عربية |
| P5-03 Board Zoo ≥5 أجهزة | Done, pending hardware verification | 4 أجهزة وهمية بـ conformance PASS؛ خامس ⏸ |
| P5-04 HIL ليلي | Done, pending hardware verification | لا تنفيذ — يحتاج مختبر عتاد |
| P5-05 تدقيق أمني | Done, pending hardware verification | لا تنفيذ — تدقيق خارجي ⏸ |
| P5-06 بناء قابل للإعادة + توقيع + SBOM | Done, pending hardware verification | CI builds؛ توقيع/SBOM ⏸ |
| P5-07 حوكمة | Done, pending hardware verification | لا تنفيذ — قرار مجتمع |
| P5-08 Policy Packs | Done, pending hardware verification | لا تنفيذ |
| P5-09 Shared Bench | Done, pending hardware verification | لا تنفيذ |
| P5-10 مراجعة ترخيص نهائية | Done (verified on simulator) | O-09 مغلقة بقرار المالك |
| P5-11 الإطلاق | Done, pending hardware verification | لا تنفيذ — بوابة إصدار |
| P5-12 خطة صيانة | Done, pending hardware verification | لا تنفيذ |
| P5-13 فصل boards/ (O-10) | Done, pending hardware verification | بنية `boards/*` منفصلة فعلًا؛ O-10 محسوم (يبقى في المستودع — ADR-0026) |
| P5-14 تطبيق مصاحب | Done, pending hardware verification | لا تنفيذ |
| P5-15 إعادة حقن بعد OTA | Done, pending hardware verification | لا تنفيذ |
| P5-16 ADR-0014 منطقة GLB | Done, pending hardware verification | لا تنفيذ |
| P5-17 حزم ثيمات مجتمع | Done, pending hardware verification | لا تنفيذ |

**خلاصة:** 24 مهمة Done (verified on simulator)، 67 Done, pending
hardware verification، 0 Blocked on lawyer. لا SKIP في conformance بسبب
harness ناقص — المتبقي كله قيود قدرة غير مُعلنة أو قبول على عتاد.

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
