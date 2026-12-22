[English](#en) | [العربية](#ar)

<a id="en"></a>

# 04 — Development

## Repository layout

```
GoostLoom/
├── Cargo.toml  rust-toolchain.toml  deny.toml
├── README.md  LICENSE  NOTICE  TRADEMARK.md
├── CONTRIBUTING.md  SECURITY.md
├── crates/            # firmware: no_std logic crates
├── arch/              # aarch64 and riscv64 entry/vectors/linker scripts
├── boards/            # one folder per device (+ _shared/ for cross-board sources)
├── host/              # gl-cli (gl), gl-simdev, xtask
├── guest/             # ghost-kernel test guest
├── patterns/          # failure-pattern rules (data)
├── policies/          # policy packs for `gl policy`
├── schemas/           # profile.schema.json
├── examples/          # annotated example files
├── assets/            # fonts, icons, strings, LICENSES.md
├── keys/              # throwaway CI test keys
├── scripts/           # check scripts, accept.sh, font atlas build
│   └── closure/       # internal task/status tracking for accept.sh
└── .github/workflows/ # ci.yml
```

## Making a change

1. Keep logic crates device-agnostic: no board constants in `crates/`
   (device facts live in `boards/<name>/profile.yaml`, `sim-device.yaml`,
   and the board package's `BspFacts`).
2. Keep the write path closed: only the promote path may use
   `BlockWrite`; `scripts/check-write-paths.sh` enforces it.
3. Keep dependencies inside the workspace; `scripts/check-deps.sh`
   enforces the crate dependency rules.
4. Mark hardware facts that are not measured `UNVERIFIED` (or `ASSUMED`
   for simulator-derived behavior) with the source needed to verify
   them.
5. Update the documentation that describes the behavior you changed.

## Tests

The test pyramid, in execution order:

| Layer | Tool | Covers | Runs |
|---|---|---|---|
| Unit | `cargo test --workspace` | Logic crates on the host | every PR and locally |
| Property | property tests inside crates | Ghost Layer vs. reference model, GL-Link framing, profile parser | `cargo test --workspace` |
| QEMU integration | `cargo xtask qemu --board <b>` | Full boot, handoff, pass-through, GRM suites | locally and in CI |
| Conformance | `cargo xtask conformance --device <b>` | The C-01…C-11 suite per device | locally and in CI |
| Demo | `make demo` (`cargo xtask demo`) | ghost-kernel write -> rollback -> restore on QEMU | locally; recording at `docs/demo.cast` |
| Assets | `cargo xtask assets` + `cargo xtask ui-sim` | Binary assets within budgets, UI screenshots | in CI |

The Ghost Layer is tested against an in-memory reference model with
randomized operation sequences (read/write/discard/checkpoint/rollback)
asserting identical results and an untouched backing image.

## Conformance suite (C-01 … C-11)

`cargo xtask conformance --device <name>` runs the same suite against
every device — QEMU boards and `gl-simdev` software models:

| ID | Check |
|---|---|
| C-01 | Console prints the boot banner (R0) |
| C-02 | Memory map matches the profile (R1) |
| C-03 | Read a partition and checksum it with no writes (R3) |
| C-04 | Transfer a file over GL-Link and verify sha256 (R4) |
| C-05 | Boot a kernel to earlycon and initramfs (R5) |
| C-06 | G1: storage nodes appear disabled in the guest (R6) |
| C-07 | Post-verify reports CLEAN after a normal session |
| C-08 | Negative: a deliberate write on a test copy produces TAMPERED |
| C-09 | Layer fullness follows `on_full` |
| C-10 | If claimed: `dram_retention` — the Black Box survives a reset |
| C-11 | Panic produces a Black Box entry and a safe halt |

Implementation notes: C-03/C-07/C-08 run through `SessionVerify` in
`gl-runtime::verify` (block reads over `BlockRead` only, CRC32C per
block, results reported as `LOG_EVENT` and `SessionState`); C-05/C-06
run via the `conf-probe` guest; C-11 uses a `DEBUG_PACKET` panic
injection opcode. A check may be skipped only for a capability the
device does not declare (for example no `storage` or no
`dram_retention`); `boards/<name>/tests/conformance.yaml` documents
per-device skip reasons.

Current results: `qemu-virt-aarch64`, `qemu-riscv64-virt`,
`ghost-port-proof`, and `xlnx-versal-virt` each pass 9 checks with 2
capability skips; `sim-usb-cdc` passes 2 checks (it declares no storage
or console).

## CI

`.github/workflows/ci.yml` runs these jobs on every push and pull
request:

| Job | What it does |
|---|---|
| `lint` | `cargo fmt --check`, `cargo clippy --workspace --all-targets -D warnings` (including `undocumented_unsafe_blocks`), the `scripts/check-*.sh` scripts including `check-docs.sh`, and `gl profile-lint` on every board profile |
| `unit` | `cargo test --workspace --locked` |
| `assets` | `cargo xtask assets` and `cargo xtask ui-sim` (Python asset deps installed first) |
| `qemu` | `cargo xtask qemu` for `qemu-virt-aarch64` and `qemu-riscv64-virt`, plus `--stub`, `--mmu-bench`, and `--el2` suites including the GRM and ghost guest end-to-end probes |
| `conformance` | Matrix over all five devices: `cargo xtask conformance --device <name>` |
| `accept` | `scripts/accept.sh`: workspace tests at the recorded floor, conformance clean for every device, internal task/status consistency, and no undocumented blocked-hardware tasks |

## Repository check scripts

| Script | Enforces |
|---|---|
| `scripts/check-deps.sh` | Crate dependency rules (logic crates never depend on drivers or boards) |
| `scripts/check-write-paths.sh` | `BlockWrite`/`write` feature confined to the promote path; `PromoteToken` construction confined to `gl-promote`-equivalent code |
| `scripts/check-spec-refs.sh` | Every `// spec:` comment reference resolves to an existing document |
| `scripts/check-assets.sh` | Asset licenses recorded, size budgets enforced, reproducible builds |
| `scripts/check-docs.sh` | Documentation rules: bilingual structure, banned patterns, working internal links, README coverage |
| `scripts/accept.sh` | The closure gate described above |

## Code style

- Rust 2024 edition idioms, `cargo fmt` clean, `clippy -D warnings`.
- `#![forbid(unsafe_code)]` in logic crates; `unsafe` only in
  `gl-drivers`, `gl-runtime`, `arch/`, `gl-stub`, `gl-grm`-equivalent
  monitor code, and small board glue — always behind reviewed MMIO
  helpers.
- Typed errors per crate (`thiserror`-style enums); no `unwrap`/`expect`
  in library code paths that can fail on device input.
- Spec traceability: logic carries `// spec: docs/<file>.md` comments
  pointing at the document that defines the rule.
- Comments explain why, not what; no commented-out code.
- Arabic documentation uses formal Modern Standard Arabic; technical
  terms stay in English on first mention with an Arabic gloss, and each
  term keeps one fixed translation across all documents.

## Adding a feature

1. Decide which crate owns it; if it is device-specific, it belongs in
   `boards/<name>/` or the profile, not in a logic crate.
2. Write or extend tests first where the logic is host-testable.
3. Keep `cargo test --workspace`, `cargo xtask qemu`, and
   `cargo xtask conformance` green.
4. Update the matching document in `docs/` in the same change.
5. For a new device, follow
   [docs/05-device-porting.md](05-device-porting.md) — the core must
   not change.

## Hardware-in-the-loop

There is no automated HIL rig in the repository. When real hardware is
available, the procedure in
[docs/08-hardware-bring-up.md](08-hardware-bring-up.md) applies:
measure first without GhostLoom, build, boot, run the same conformance
suite, and record results in `boards/<name>/tests/results/`.

---

<div dir="rtl" lang="ar">

<a id="ar"></a>

## العربية

### بنية المستودع

```
GoostLoom/
├── Cargo.toml  rust-toolchain.toml  deny.toml
├── README.md  LICENSE  NOTICE  TRADEMARK.md
├── CONTRIBUTING.md  SECURITY.md
├── crates/            # crates الـ firmware المنطقية no_std
├── arch/              # دخول ومتجهات وسكربتات ربط aarch64 وriscv64
├── boards/            # مجلد واحد لكل جهاز (ومجلد _shared/ للمصادر المشتركة)
├── host/              # gl-cli (gl) وgl-simdev وxtask
├── guest/             # ضيف ghost-kernel للاختبار
├── patterns/          # قواعد أنماط أعطال (بيانات)
├── policies/          # حزم سياسات لـ `gl policy`
├── schemas/           # profile.schema.json
├── examples/          # ملفات أمثلة مشروحة
├── assets/            # خطوط وأيقونات ونصوص وLICENSES.md
├── keys/              # مفاتيح اختبار CI تُرمى
├── scripts/           # سكربتات الفحص وaccept.sh وبناء الأطلس
│   └── closure/       # تتبع داخلي للمهام والحالة لـ accept.sh
└── .github/workflows/ # ci.yml
```

### إجراء التعديل

1. أبقِ crates المنطق محايدة للجهاز: لا ثوابت لوحات في `crates/`
   (حقائق الأجهزة تعيش في `boards/<name>/profile.yaml` و
   `sim-device.yaml` و`BspFacts` في حزمة اللوحة).
2. أبقِ مسار الكتابة مغلقًا: لا يستخدم `BlockWrite` إلا مسار الترقية؛
   ويفرض `scripts/check-write-paths.sh` ذلك.
3. أبقِ الاعتماديات داخل الـ workspace؛ ويفرض `scripts/check-deps.sh`
   قواعد اعتماد crates.
4. وسِم حقائق العتاد غير المقيسة `UNVERIFIED` (أو `ASSUMED` للسلوكيات
   المشتقة من المحاكي) مع المصدر المطلوب للتحقق منها.
5. حدّث الوثيقة التي تصف السلوك الذي غيّرته.

### الاختبارات

هرم الاختبار بترتيب التنفيذ:

| الطبقة | الأداة | تغطي | التشغيل |
|---|---|---|---|
| الوحدة | `cargo test --workspace` | crates المنطق على المضيف | كل PR ومحليًا |
| الخصائص | اختبارات property داخل crates | طبقة Ghost مقابل نموذج مرجعي وتأطير GL-Link ومحلل الـ profile | `cargo test --workspace` |
| تكامل QEMU | `cargo xtask qemu --board <b>` | الإقلاع الكامل والتسليم وحزم التمرير وGRM | محليًا وفي CI |
| المطابقة | `cargo xtask conformance --device <b>` | مجموعة C-01…C-11 لكل جهاز | محليًا وفي CI |
| العرض التجريبي | `make demo` (`cargo xtask demo`) | كتابة الضيف -> تراجع -> استعادة على QEMU | محليًا؛ التسجيل في `docs/demo.cast` |
| الأصول | `cargo xtask assets` + `cargo xtask ui-sim` | الأصول الثنائية ضمن الميزانيات ولقطات الواجهة | في CI |

تُختبر طبقة Ghost مقابل نموذج مرجعي في الذاكرة بتسلسلات عمليات عشوائية
(read/write/discard/checkpoint/rollback) تؤكد نتائج متطابقة وصورة
backing لم تتغير.

### مجموعة المطابقة (C-01 … C-11)

يشغّل `cargo xtask conformance --device <name>` المجموعة نفسها على كل
جهاز — ألواح QEMU ونماذج `gl-simdev` البرمجية:

| ID | الفحص |
|---|---|
| C-01 | الكونسول يطبع لافتة الإقلاع (R0) |
| C-02 | خريطة الذاكرة تطابق الـ profile (R1) |
| C-03 | قراءة قسم وحساب مجموعه بلا كتابات (R3) |
| C-04 | نقل ملف عبر GL-Link والتحقق من sha256 (R4) |
| C-05 | إقلاع كيرنال إلى earlycon وinitramfs (R5) |
| C-06 | G1: عقد التخزين تظهر معطّلة في الضيف (R6) |
| C-07 | التحقق اللاحق يبلغ CLEAN بعد جلسة عادية |
| C-08 | سلبي: كتابة متعمدة على نسخة اختبار تُنتج TAMPERED |
| C-09 | امتلاء الطبقة يتبع `on_full` |
| C-10 | إن ادُّعي: `dram_retention` — الصندوق الأسود ينجو من إعادة الضبط |
| C-11 | الـ panic يُنتج سجلًا في الصندوق الأسود وإيقافًا آمنًا |

ملاحظات التنفيذ: تعمل C-03/C-07/C-08 عبر `SessionVerify` في
`gl-runtime::verify` (قراءات كتل عبر `BlockRead` فقط، CRC32C لكل كتلة،
وتُبلَّغ النتائج كـ `LOG_EVENT` و`SessionState`)؛ وتعمل C-05/C-06 عبر
ضيف `conf-probe`؛ وتستخدم C-11 عملية panic injection في `DEBUG_PACKET`.
لا يجوز تخطي فحص إلا لقدرة لا يصرّح بها الجهاز (مثل غياب `storage` أو
`dram_retention`)؛ ويوثّق `boards/<name>/tests/conformance.yaml` أسباب
التخطي لكل جهاز.

النتائج الحالية: `qemu-virt-aarch64` و`qemu-riscv64-virt` و
`ghost-port-proof` و`xlnx-versal-virt` ينجح كل منها في 9 فحوص مع تخطيين
لقدرات غير مُعلنة؛ و`sim-usb-cdc` ينجح في فحصين (لا يصرّح بتخزين أو
كونسول).

### CI

يشغّل `.github/workflows/ci.yml` هذه الوظائف على كل push وكل pull
request:

| الوظيفة | ما تفعله |
|---|---|
| `lint` | `cargo fmt --check` و`cargo clippy --workspace --all-targets -D warnings` (بما فيها `undocumented_unsafe_blocks`) وسكربتات `scripts/check-*.sh` بما فيها `check-docs.sh` و`gl profile-lint` على كل profile لوحة |
| `unit` | `cargo test --workspace --locked` |
| `assets` | `cargo xtask assets` و`cargo xtask ui-sim` (بعد تثبيت اعتماديات Python للأصول) |
| `qemu` | `cargo xtask qemu` لـ `qemu-virt-aarch64` و`qemu-riscv64-virt` إضافة إلى حزم `--stub` و`--mmu-bench` و`--el2` بما فيها مجسات GRM وضيف ghost من طرف إلى طرف |
| `conformance` | مصفوفة على الأجهزة الخمسة: `cargo xtask conformance --device <name>` |
| `accept` | `scripts/accept.sh`: اختبارات workspace عند الحد المسجل، ومطابقة نظيفة لكل جهاز، واتساق التتبع الداخلي، ولا مهام محجوبة على عتاد بلا سبب موثق |

### سكربتات فحص المستودع

| السكربت | يفرض |
|---|---|
| `scripts/check-deps.sh` | قواعد اعتماد crates (crates المنطق لا تعتمد على drivers أو boards) |
| `scripts/check-write-paths.sh` | حصر `BlockWrite`/ميزة `write` في مسار الترقية؛ وحصر بناء `PromoteToken` |
| `scripts/check-spec-refs.sh` | كل مرجع `// spec:` في التعليقات يحلّ إلى وثيقة موجودة |
| `scripts/check-assets.sh` | تسجيل تراخيص الأصول وفرض ميزانيات الحجم وقابلية إعادة البناء |
| `scripts/check-docs.sh` | قواعد التوثيق: البنية الثنائية والأنماط الممنوعة والروابط الداخلية العاملة وتغطية README |
| `scripts/accept.sh` | بوابة الإقفال الموصوفة أعلاه |

### أسلوب الكود

- أسلوب Rust‏ الحديث، نظيف تحت `cargo fmt`، و`clippy -D warnings`.
- `#![forbid(unsafe_code)]` في crates المنطق؛ و`unsafe` فقط في
  `gl-drivers` و`gl-runtime` و`arch/` و`gl-stub` وكود المراقب وكمية
  صغيرة من غراء اللوحات — ودائمًا خلف مساعدي MMIO مراجَعين.
- أخطاء مُنمَّطة لكل crate (Enums بنمط thiserror)؛ لا `unwrap`/`expect`
  في مسارات المكتبات التي قد تفشل على مدخلات الجهاز.
- قابلية تتبع المواصفة: يحمل المنطق تعليقات `// spec: docs/<file>.md`
  تشير إلى الوثيقة التي تعرّف القاعدة.
- التعليقات تشرح لماذا لا ماذا؛ لا كود معلّق.
- التوثيق العربي يستخدم فصحى رسمية؛ المصطلحات التقنية تبقى بالإنجليزية
  عند أول ذكر مع شرح عربي، ولكل مصطلح ترجمة ثابتة واحدة عبر كل
  الوثائق.

### إضافة ميزة

1. قرر أي crate يملكها؛ إن كانت خاصة بجهاز فهي في `boards/<name>/` أو
   الـ profile، لا في crate منطقي.
2. اكتب أو وسّع الاختبارات أولًا حيث يكون المنطق قابلًا للاختبار على
   المضيف.
3. أبقِ `cargo test --workspace` و`cargo xtask qemu` و
   `cargo xtask conformance` خضراء.
4. حدّث الوثيقة المطابقة في `docs/` في التغيير نفسه.
5. لجهاز جديد، اتبع [docs/05-device-porting.md](05-device-porting.md)
   — يجب ألا يتغير الـ core.

### العتاد في الحلقة (HIL)

لا يوجد في المستودع منصة HIL آلية. عندما يتوفر عتاد حقيقي يُطبَّق
الإجراء في [docs/08-hardware-bring-up.md](08-hardware-bring-up.md):
القياس أولًا دون GhostLoom، ثم البناء، ثم الإقلاع، ثم مجموعة المطابقة
نفسها، وتسجيل النتائج في `boards/<name>/tests/results/`.

</div>
