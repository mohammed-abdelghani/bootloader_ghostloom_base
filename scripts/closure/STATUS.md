# STATUS.md — حالة المشروع (ملف متتبَّع في git)

> هذا الملف هو **الحالة المعتمدة** للمشروع — يتحدّث مع كل دفعة عمل كبرى.
> السجل الحيّ التفصيلي للجلسات يبقى في `agent-docs/plans/STATUS.md`
> (محلي، gitignored)؛ هذا الملف يلخّص الحالة القابلة للمراجعة من المستودع.
> آخر تحديث: 2026-12-22 — دفعة «سهولة الإثبات»: `make demo` /
> `cargo xtask demo` (سيناريو ghost-kernel كتابة-تراجع-استعادة على QEMU
> مع `--cast` لتسجيل asciinema في `docs/demo.cast` و`make demo-docker`)،
> تفعيل lint `undocumented_unsafe_blocks` على مستوى workspace مع استكمال
> تعليقات `// SAFETY:` في كل الأهداف، وتوضيح أن تحقق البصمات كشف-عبث لا
> إثبات أصالة (secure boot خارج نطاق v1) في docs/09 وSECURITY.md.
> تحديث سابق: 2026-12-03 — riscv64 guest handoff (C-05/06 على B)، أدوات
> المحاكي الجديدة (doctor/bisect/webconsole/advise/passport)، وإعادة
> تصنيف مهام المراحل 1–5: منفَّذ-ومُختبَر على المحاكي مقابل بلا تنفيذ.

## ملخص حالات المهام (مراحل 1–5 — 91 مهمة)

| الحالة | العدد |
|---|---|
| **Done (verified on simulator)** | **34** |
| **Done, pending hardware verification** (منفَّذ ومُختبَر على المحاكي) | **30** |
| **Blocked on lawyer** | **2** (P5-10، P5-11 — O-09/O-14 مراجعة قانونية بشرية) |
| **بلا تنفيذ** (خارج تصنيف Done — أسباب مادية في `docs/STATUS.md` §بلا تنفيذ) | **25** |

> الدلالات في `docs/adr/ADR-0026-phase-1-5-task-disposition.md` (محدَّث):
> «Done, pending hardware verification» تعني **منفَّذة ومُختبرة على
> المحاكي** وينتظر قبولها عتادًا؛ المهام التي لا تملك تنفيذًا إطلاقًا
> **لا تحمل حالة Done** وتُجمَع في قسم «بلا تنفيذ» بسبب مادي محدد لكل
> مهمة.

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
| `qemu-riscv64-virt` (B) | QEMU `virt` | riscv64 + ns16550 + virtio-blk | **C-01/02/03/04/05/06/07/08/11 = 9** | C-09 (M0)، C-10 (لا `dram_retention`) |
| `ghost-port-proof` (D) | QEMU `raspi4b` | aarch64 + PL011 + **SDHCI PIO** + EL3 stub | **C-01/02/03/04/05/06/07/08/11 = 9** | C-09 (M0)، C-10 (لا `dram_retention`) |
| `sim-usb-cdc` (C) | `gl-simdev` (مضيف) | USB-only، بلا UART/فيرموير | **C-02/04 = 2** | الباقي — جهاز software بلا مسار فيرموير |
| `xlnx-versal-virt` | QEMU `xlnx-versal-virt` | aarch64 + PL011@0xff000000 + virtio-mmio + EL3→EL1h stub | **C-01/02/03/04/05/06/07/08/11 = 9** | C-09 (M0)، C-10 (لا `dram_retention`) |

**لا SKIP بسبب "harness غير منفّذ":** C-05/C-06 على B صارا **PASS** بعد
تنفيذ riscv64 guest handoff (`jump_to_guest` عبر OpenSBI S-mode +
`RSC\x05` image magic في `gl-loader` + conf-probe riscv64 في `xtask`).
كل SKIP المتبقية سببها قيد قدرة غير مُعلنة في `profile.yaml`/
`sim-device.yaml` (INV-9). ملاحظة: A وD يستخدمان نفس `target/{triple}/release/payload` —
شغّل conformance تسلسليًا لكل جهاز (لا توازٍ على نفس المعمارية).

## عدّ الاختبارات

- `cargo test --workspace`: **266 ناجح / 0 فاشل** — قبل هذه الدفعة **247**
  (+19: gl-cli doctor/bisect/webconsole/advise/passport + تغطية riscv64
  + gl-ghost dedup/branch-compare).
- `cargo xtask conformance`: 11 فحصًا (C-01…C-11) × 5 أجهزة — كلها PASS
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

## تصنيف مراحل 1–5 (91 مهمة)

المراحل 1–5 في `agent-docs/plans/phase-*.md` مكتوبة حول **الهواتف
المرجعية** التي أُلغيت (P0-14 بقرار المالك — النطاق base/QEMU فقط).
التصنيف أدناه بالحالات المسموحة فقط (دلالاتها في
`docs/adr/ADR-0026-phase-1-5-task-disposition.md` — **محدَّث**):

- **Done (verified on simulator):** منفَّذة ومُختبرة على QEMU/sim ولا
  يتبقى لها قبول على عتاد.
- **Done, pending hardware verification:** **منفَّذة ومُختبرة على
  المحاكي**؛ القبول الكامل ينتظر عتادًا/موارد خارجية.
- **Blocked on lawyer:** محجوبة على مراجعة قانونية/ترخيص بشرية —
  العدد **1** (P5-10؛ O-09/O-14 مفتوحتان بانتظار محامٍ).
- **بلا تنفيذ:** لا تحمل حالة Done إطلاقًا — لكل مهمة سبب مادي محدد في
  قسم «بلا تنفيذ» أدناه.

### المرحلة 1 — bring-up (P1-01…P1-16)

| ID | الحالة | الدليل |
|---|---|---|
| P1-01 هاتفان + `gl learn` | بلا تنفيذ | يحتاج هاتفين فعليين و`gl learn` غير منفَّذ |
| P1-02 GLB boot + fastboot | Done, pending hardware verification | `gl-bootimg`/`gl patch` منفَّذان ومُختبران؛ fastboot على هاتف ⏸ |
| P1-03 كشف EL/MMU/DTB/ذاكرة | Done (verified on simulator) | `xtask qemu` + C-02 على 4 أجهزة |
| P1-04 framebuffer/mIU | Done, pending hardware verification | gl-ui renderer مُختبَر على sim؛ شاشة هاتف ⏸ |
| P1-05 تسليم Linux/Android | Done (verified on simulator) | S8 handoff + C-05 (conf-probe على A وB وD) |
| P1-06 display.flush | بلا تنفيذ | مهمة شاشة هاتف — لا overlay/flush hook على جهاز حقيقي |
| P1-07 مفاتيح صوت/طاقة | Done, pending hardware verification | allowlist مفروضة ومختبَرة؛ GPIO هاتف ⏸ |
| P1-08 نافذة المفتاح + تمرير | Done (verified on simulator) | stub key-window + fail-open، PT-1…PT-8 على QEMU |
| P1-09 كونسول الشاشة | Done, pending hardware verification | gl-ui sim PNG؛ عرض على شاشة هاتف ⏸ |
| P1-10 GLB main menu | Done, pending hardware verification | widgets gl-ui؛ تنقّل على هاتف ⏸ |
| P1-11 Safe Test M0+G1 | Done (verified on simulator) | `gl run` + C-06 (G1 disable) على A وB وD |
| P1-12 Black Box v1 | Done (verified on simulator) | blackbox.bin export + C-10/C-11 |
| P1-13 سياسة اللمس T0–T2 | Done, pending hardware verification | MMIO allowlist مفروضة (INV-5)؛ لمسات هاتف ⏸ |
| P1-14 fail-open injection | Done (verified on simulator) | PT-1…PT-8 على QEMU stub |
| P1-15 C-01…C-07 على الهاتف | Done, pending hardware verification | conformance كاملة على QEMU (A=B=D=9)؛ تكرارها على هاتف ⏸ |
| P1-16 إثبات عدم الكتابة | Done (verified on simulator) | `check-write-paths` CI + C-03/C-08 (verify فعلي على virtio+SDHCI) |

### المرحلة 2 — التخصيص (P2-01…P2-14)

| ID | الحالة | الدليل |
|---|---|---|
| P2-01 Profile v1 + schema + `profile-build` | Done (verified on simulator) | gl-profile + `.glp` + profile-lint |
| P2-02 `gl-bootimg` كامل | Done, pending hardware verification | v0–v4 منفَّذ ومُختبر؛ صور هواتف حقيقية ⏸ |
| P2-03 `gl patch` حتمي + manifest | Done (verified on simulator) | `gl patch` + install-plan + sha256 |
| P2-04 `gl install` خانات + backup/restore | بلا تنفيذ | `install-plan` فقط؛ الكتابة على خانات A/B تحتاج fastboot/وصول تخزين جهاز فعلي |
| P2-05 vbmeta flags | بلا تنفيذ | يتطلب صور Android/avb حقيقية على جهاز فعلي |
| P2-06 تقوية stub (PT) | Done (verified on simulator) | PT-1…PT-8 خضراء على QEMU |
| P2-07 `gl new-board`/`learn`/`dry-run`/PF | بلا تنفيذ | `gl device new`+`gl dry-run` منفَّذان؛ `learn` وPF-001…010 يحتاجان حقائق جهاز فعلي |
| P2-08 الواجهة v1 (قوائم/ثيمات/عربي RTL) | Done (verified on simulator) | gl-ui renderer + themes + RTL + خط CC0 (O-17 محسوم) |
| P2-09 Checkpoints/`.ghost`/Replay | Done (verified on simulator) | `gl session replay`/`export`/`duel` + checkpoint في gl-ghost + اختبار replay الناجح |
| P2-10 هاتف ثانٍ SoC مختلف | Done (verified on simulator) | `qemu-riscv64-virt` + `ghost-port-proof` (raspi4b) — بلا تعديل crates |
| P2-11 سلم إقلاع + `gl doctor` | Done, pending hardware verification | `gl doctor` منفَّذ (lint + conformance forecast + اقتراحات)؛ bring-up ladder على جهاز ⏸ |
| P2-12 `gl config push` + cmdline presets | Done, pending hardware verification | cmdline presets تعمل عبر `gl run`/SESSION_OPEN؛ `config push` ⏸ |
| P2-13 دليل «يوم واحد» + مطور خارجي | بلا تنفيذ | docs/22 موجود؛ إكمالها يحتاج تجربة مطور بشري خارجي |
| P2-14 حزمة مطابقة PASSPORT | Done, pending hardware verification | `gl passport` يولّد PASSPORT.md (lint + conformance forecast)؛ مطابقة على عتاد ⏸ |

### المرحلة 3 — debug-link (P3-01…P3-24)

| ID | الحالة | الدليل |
|---|---|---|
| P3-01 USB gadget CDC-ACM | Done, pending hardware verification | `usb:`/`usb-cdc:` transport + sim-usb-cdc e2e؛ gadget على هاتف ⏸ |
| P3-02 WebConsole | Done, pending hardware verification | `gl webconsole` منفَّذ (HTTP + SSE على localhost + إدخال للضيف)؛ WebUSB/WASM في المتصفح يحتاج عتادًا |
| P3-03 Crash Card + Failure Patterns | Done, pending hardware verification | gl-diag + Black Box export؛ بطاقة UI ⏸ |
| P3-04 Kernel Config Advisor | Done, pending hardware verification | `gl advise` منفَّذ (قواعد cmdline/DTB + كشف IKCONFIG)؛ تحقق على كيرنالات هواتف ⏸ |
| P3-05 Exposure M1 Materialized | Done (verified on simulator) | EXP_M1 + on_full + qemu e2e (m1 step) |
| P3-06 Guard G2 Write-Protect | بلا تنفيذ | يحتاج متحكم تخزين يدعم حماية كتابة على عتاد حقيقي |
| P3-07 Hardware Guard | بلا تنفيذ | مستشعرات حرارة/جهد/بطارية غير موجودة على الأجهزة الوهمية |
| P3-08 `gl duel` + Timeline | Done (verified on simulator) | `gl duel` + `timeline_ms` في manifest |
| P3-09 ramoops guest logs | Done, pending hardware verification | ramoops/pstore منفَّذ؛ UNVERIFIED على عتاد |
| P3-10 Chaos Mode | Done (verified on simulator) | `gl chaos-check` + chaos_cmd |
| P3-11 I/O Trace & Replay | Done (verified on simulator) | session replay + events.log + duel diff |
| P3-12 `gl ci` + JUnit | Done (verified on simulator) | `gl ci` + `--json` + junit + exit codes |
| P3-13 Board Passport آلي | Done, pending hardware verification | `gl passport` يولّد PASSPORT.md من lint + forecast؛ اعتماد على عتاد ⏸ |
| P3-14 نقل مضغوط + hash skip | Done (verified on simulator) | GL-Link: `FILE_CHUNK_Z` (LZ4 block/chunk) + `FILE_SKIP` hash dedup في gl-link+gl-cli؛ device+host tests |
| P3-15 DT overlays «ماذا لو» | Done, pending hardware verification | `dtb_rules` G1 منفَّذة؛ overlays تفاعلية على جهاز ⏸ |
| P3-16 Page Elision | Done (verified on simulator) | ZERO-flag elision + content-hash dedup pool في gl-ghost (docs/05 §13)؛ property tests |
| P3-17 Heartbeat Dead-man | Done, pending hardware verification | heartbeat dead-man nucleus في gl-diag (F-086)؛ watchdog keep-alive على عتاد ⏸ |
| P3-18 gdb-remote debug | Done (verified on simulator) | `gl gdb` عميل RSP (read/write/regs/step/break/status) + fake-stub tests |
| P3-19 Android boot.img | Done, pending hardware verification | O-11 محسوم (v0–v4 مدعومة)؛ صور هواتف ⏸ |
| P3-20 `gl doctor` + Bring-up Ladder | Done, pending hardware verification | `gl doctor` منفَّذ ومُختبَر؛ ladder على جهاز ⏸ |
| P3-21 UFS/eMMC read + Verify على الجهاز | Done, pending hardware verification | verify يعمل على virtio-blk + SDHCI (C-03/07/08)؛ eMMC/UFS هاتف ⏸ |
| P3-22 مدخلات إقلاع من التخزين | بلا تنفيذ | `install-plan`/`image-info` موجودان؛ اختيار قسم الإقلاع الفعلي يحتاج تخطيط تخزين جهاز حقيقي |
| P3-23 USB gadget هاتف ثانٍ | بلا تنفيذ | يتبع P3-01 — يحتاج هاتفًا ثانيًا بـ USB gadget |
| P3-24 ثيمات/شعارات مجتمع | بلا تنفيذ | ثيمات أساسية موجودة؛ مساهمات المجتمع تحتاج فاعلين خارجيين |

### المرحلة 4 — GRM/متقدم (P4-01…P4-20)

| ID | الحالة | الدليل |
|---|---|---|
| P4-01 هيكل GRM + Stage-2 | Done (verified on simulator) | EL2 + stage-2 tables + qemu e2e (grm step) |
| P4-02 G3 MMIO storage guard | Done (verified on simulator) | grm_protected + e2e |
| P4-03 تمرير PSCI | Done (verified on simulator) | e2e grm |
| P4-04 M2 Ghost-blk | Done (verified on simulator) | HVC mailbox + ghost-kernel e2e |
| P4-05 GL-Link عبر TCP | Done (verified on simulator) | `tcp:` transport + e2e |
| P4-06 Remote Ghost | بلا تنفيذ | O-04 محسوم (قنوات GL-Link)؛ جهاز بعيد فعلي ⏸ |
| P4-07 Ghost Branches | Done (verified on simulator) | `branch()` لقطة مجمّدة + مقارنة لقطات الفروع — property test في gl-ghost |
| P4-08 `gl bisect` | Done, pending hardware verification | `gl bisect` منفَّذ (git-bisect يقود `gl ci`)؛ استخدام على انحدارات حقيقية ⏸ |
| P4-09 Wear Estimator | Done, pending hardware verification | `gl wear` estimator + 4 unit tests؛معاملات datasheet الفلاش ⏸ (O-06) |
| P4-10 Tethered Persistence | بلا تنفيذ | يحتاج USB gadget على هاتف فعلي |
| P4-11 `gl-promote` كامل | بلا تنفيذ | لا أداة promote — تحتاج خانات/تخزين جهاز فعلي |
| P4-12 اختبارات سلبية Guards/Promote | Done, pending hardware verification | C-08 TAMPERED + guard e2e؛ اختبارات promote ⏸ |
| P4-13 IOMMU/SMMU | بلا تنفيذ | تحقيق عتاد — لا SMMU على الأجهزة الوهمية |
| P4-14 مراجعة أمان | بلا تنفيذ | تدقيق أمني خارجي — مورد بشري خارجي |
| P4-15 إدخال اللمس هاتف | بلا تنفيذ | يحتاج هاتفًا بلمس فعلي |
| P4-16 نمط Standalone | Done, pending hardware verification | `install-plan --mode S` (Standalone→boot manager)؛ إقلاع فعلي على جهاز ⏸ |
| P4-17 نمط Recovery | Done, pending hardware verification | `install-plan --mode R` → قسم recovery؛ دخول recovery حقيقي ⏸ |
| P4-18 Remote UI | Done, pending hardware verification | webconsole `--bind` + `--token` auth (cookie/query/header)؛ جهاز بعيد فعلي ⏸ |
| P4-19 Android تحت G3+Ghost | بلا تنفيذ | يحتاج جهاز Android فعليًا |
| P4-20 أداء الواجهة هاتف | بلا تنفيذ | يحتاج قياس على هاتف فعلي |

### المرحلة 5 — المجتمع/1.0 (P5-01…P5-17)

| ID | الحالة | الدليل |
|---|---|---|
| P5-01 تثبيت ABI (gl-hal/GL-Link/Profile v1) | Done, pending hardware verification | الواجهات مستقرة ومختبَرة؛ سياسة توافق منشورة ⏸ |
| P5-02 موقع وثائق + إنجليزية | Done (verified on simulator) | `docs-site/` mdbook + صفحات إنجليزية + `scripts/check-docs-site.sh` |
| P5-03 Board Zoo ≥5 أجهزة | Done (verified on simulator) | 5 أجهزة وهمية: `xlnx-versal-virt` (aarch64، EL3→EL1h stub) conformance 9PASS/2SKIP |
| P5-04 HIL ليلي | بلا تنفيذ | يحتاج مختبر عتاد |
| P5-05 تدقيق أمني | بلا تنفيذ | تدقيق خارجي — مورد بشري خارجي |
| P5-06 بناء قابل للإعادة + توقيع + SBOM | Done, pending hardware verification | `scripts/sbom.py` (CycloneDX) + sign/verify.test key + `check-sbom-sign.sh`؛ مفاتيح إنتاج ⏸ |
| P5-07 حوكمة | بلا تنفيذ | قرار مجتمع — مورد بشري خارجي |
| P5-08 Policy Packs | Done (verified on simulator) | `policies/` + `gl policy list|show|check` + unit tests |
| P5-09 Shared Bench | بلا تنفيذ | بنية مختبر مشتركة — مورد خارجي |
| P5-10 مراجعة ترخيص نهائية | **Blocked on lawyer** | O-09/O-14 مفتوحتان — مراجعة قانونية بشرية مطلوبة قبل الإصدار |
| P5-11 الإطلاق | Blocked on lawyer | بوابة إصدار — تتبع P5-10 (O-09/O-14 مراجعة قانونية أولًا) |
| P5-12 خطة صيانة | Done (verified on simulator) | `docs/MAINTENANCE.md` — إصدارات مدعومة/إبلاغ/دورة صيانة/EOL |
| P5-13 فصل boards/ (O-10) | Done (verified on simulator) | بنية `boards/*` منفصلة فعلًا (workspace glob، صفر تعديل crates — `0d812c9`)؛ O-10 محسوم (يبقى في المستودع — ADR-0026) |
| P5-14 تطبيق مصاحب | Done (verified on simulator) | `gl companion <dir> [--watch]` عرض manifest+events + tests |
| P5-15 إعادة حقن بعد OTA | بلا تنفيذ | يحتاج جهازًا يمرّ بـ OTA حقيقي |
| P5-16 ADR-0014 منطقة GLB | Done (verified on simulator) | ADR-0027 مقبول + رفض `owned_regions` غير الفارغة في gl-profile + test |
| P5-17 حزم ثيمات مجتمع | بلا تنفيذ | يحتاج مساهمات مجتمع |

### بلا تنفيذ — الأسباب المادية (25 مهمة)

المهام أدناه **لا تملك حالة Done** — إما تحتاج عتادًا/موردًا بشريًا
خارجيًا لا يمكن محاكاته، أو لم تُنفَّذ بعد في هذه الدفعة. لا يجوز
قراءة أيٍّ منها كإنجاز.

| ID | السبب المادي المحدد |
|---|---|
| P1-01 | هاتفان مرجعيان فعليان + `gl learn` غير منفَّذ |
| P1-06 | display.flush على لوحة/وضع أمري لهاتف فعلي |
| P2-04 | كتابة خانات A/B وbackup/restore على تخزين جهاز فعلي |
| P2-05 | صور vbmeta/Android AVB حقيقية على جهاز فعلي |
| P2-07 | `gl learn` + PF-001…010 تحتاج حقائق مقاسة من جهاز فعلي |
| P2-13 | إكمال «يوم واحد» يحتاج مطورًا بشريًا خارجيًا يجرب الدليل |
| P3-06 | تحكم تخزين بحماية كتابة على عتاد حقيقي |
| P3-07 | مستشعرات حرارة/جهد/بطارية على هاتف فعلي |
| P3-22 | اختيار قسم الإقلاع يحتاج تخطيط تخزين جهاز فعلي |
| P3-23 | USB gadget على هاتف ثانٍ فعلي |
| P3-24 | ثيمات مجتمع — مساهمات بشرية خارجية |
| P4-06 | جهاز بعيد فعلي لـ Remote Ghost |
| P4-10 | USB gadget على هاتف فعلي |
| P4-11 | `gl-promote` — كتابة ترقية على تخزين جهاز فعلي |
| P4-13 | IOMMU/SMMU — لا محاكاة متاحة، تحقيق عتاد |
| P4-14 | تدقيق أمني خارجي — مورد بشري |
| P4-15 | إدخال لمس على هاتف فعلي |
| P4-19 | Android تحت G3+Ghost على جهاز فعلي |
| P4-20 | قياس أداء الواجهة على هاتف فعلي |
| P5-04 | HIL ليلي — مختبر عتاد |
| P5-05 | تدقيق أمني خارجي — مورد بشري |
| P5-07 | حوكمة — قرار مجتمع بشري |
| P5-09 | Shared Bench — بنية مختبر مشتركة خارجية |
| P5-15 | إعادة حقن بعد OTA — جهاز فعلي بـ OTA |
| P5-17 | حزم ثيمات مجتمع — مساهمات بشرية |

**خلاصة:** 34 مهمة Done (verified on simulator)، 30 منفَّذة ومُختبرة
على المحاكي تنتظر عتادًا (Done, pending hardware verification)،
2 Blocked on lawyer (P5-10، P5-11)، و25 بلا تنفيذ بسبب مادي محدد. لا SKIP في
conformance بسبب harness ناقص — C-05/C-06 على B صارا PASS بعد
riscv64 guest handoff.

## sim-usb-cdc: QEMU أم PTY mock؟

**ليس QEMU ولا USB حقيقي** — `kind: software`: عملية `gl-simdev` على
المضيف تستضيف `DeviceSession` الحقيقي وتستمع على TCP `127.0.0.1:4748`.
جانب الجهاز 100% برمجيات مضيف (لا فيرموير، لا MMIO). جهة المضيف تتصل
بـ `tcp:` أو `usb:/dev/pts/N`؛ نقل `usb:` في `gl-link` يفتح tty
(`/dev/ttyACM*` على العتاد الحقيقي، `/dev/pts/N` PTY في المحاكاة) —
GL-Link framing (COBS+CRC32C) حقيقي، والناقل byte-stream محاكاة.

## المفتوح

- **O-09 / O-14:** **Blocked on lawyer** — مراجعة قانونية بشرية مطلوبة
  (ترخيص + علامة تجارية) قبل أول إصدار علني/تسجيل. اعتماد المالك
  لإعدادات المراجعة (2026-12-02) قرار داخلي لا يغني عن المحامي.
- **Hardware verification:** كل النتائج "verified on simulator" — الجهاز
  الحقيقي سيشغّل نفس conformance suite عند وصوله. USB enumeration/CDC-ACM
  الحقيقي: **Done, pending hardware verification** (docs/24 §3.5).
- **STATUS الحيّ:** `agent-docs/plans/STATUS.md` (محلي) للجلسات التفصيلية.
