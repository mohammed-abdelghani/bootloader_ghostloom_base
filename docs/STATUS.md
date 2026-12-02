# STATUS.md — حالة المشروع (ملف متتبَّع في git)

> هذا الملف هو **الحالة المعتمدة** للمشروع — يتحدّث مع كل دفعة عمل كبرى.
> السجل الحيّ التفصيلي للجلسات يبقى في `agent-docs/plans/STATUS.md`
> (محلي، gitignored)؛ هذا الملف يلخّص الحالة القابلة للمراجعة من المستودع.
> آخر تحديث: 2026-12-02 — commit `24a3372`.

## المعمارية الحالية (ADR-0022…0025)

- **Core device-agnostic:** لا ثوابت أجهزة في `crates/` — كل عنوان/قدرة من
  `profile.yaml` → `.glp` (مضمّن في الفيرموير) + `BspFacts` عبر
  `gl_hal::device::DeviceDesc` (`#[repr(C)]`، static layout assertions).
- **الأجهزة = `boards/<name>/`:** `profile.yaml` (بيانات) + `sim-device.yaml`
  (محاكي) + `Cargo.toml`/`src/` (BSP firmware) + `linker.ld` +
  `tests/conformance.yaml`.
- **Firmware bins تعيش في حزم اللوحات** (`boards/*/src/bin/payload.rs`) —
  `crates/` لا يسمّي أي جهاز (commit `0d812c9`).

## الأجهزة الوهمية (كلها conformance PASS)

| الجهاز | النوع | المعمارية | النتيجة |
|---|---|---|---|
| `qemu-virt-aarch64` (A) | QEMU `virt` | aarch64 + PL011 | C-01/02/04 PASS |
| `qemu-riscv64-virt` (B) | QEMU `virt` | riscv64 + ns16550 | C-01/02/04 PASS |
| `sim-usb-cdc` (C) | `gl-simdev` (مضيف) | USB-only، بلا UART | C-02/04 PASS، C-01 SKIP |
| `ghost-port-proof` (D) | QEMU `raspi4b` | aarch64 + PL011 + SDHCI + EL3 stub | C-01/02/04 PASS |

SKIP المتبقية موثّقة في `tests/conformance.yaml` لكل جهاز (harnesses غير
منفّذة: block-device C-03/06، guest image C-05، guard session C-07/08،
panic injection C-11، قدرات غير مُعلنة C-09/10) — **يمكن تحويلها PASS**
عند تنفيذ الـ harnesses المذكورة، لا تتطلب تغييرًا في الأجهزة.

## عدّ الاختبارات

- `cargo test --workspace`: **227 ناجح / 0 فاشل** (قبل المعمارية الجديدة:
  ~216 — قبل/بعد إعادة الهيكلة device-agnostic لم يتغيّر العدد؛ التغطية
  الجديدة خارج cargo test).
- `cargo xtask conformance`: 11 فحصًا (C-01…C-11) × 4 أجهزة — PASS/SKIP.
- `cargo xtask qemu` لكل جهاز QEMU: R0 banner PASS (+ e2e suites في CI:
  grm / ghost / m1 / ghost-kernel).

## Porting Proof (Device D) — `ghost-port-proof`

- أُنشئ بـ `gl device new ghost-port-proof --kind qemu` ثم BSP حقيقي:
  EL3→EL1h boot stub (`SCR_EL3.NS|RW` + `HCR_EL2.RW` — raspi4b مفعّل EL2)،
  FDT مصغّر مُرمَّز في `build.rs`، صورة SD 512MiB، linker `.text.el3boot`.
- `git show --name-only 24a3372`: **صفر ملفات `crates/`** — التغيير محصور
  في `boards/ghost-port-proof/` + سطر workspace في `Cargo.toml`/`Cargo.lock`
  (عضوية أي حزمة لوحة تتطلبه) + `docs/` + إصلاح قالب `gl device new`.
- دليل كامل بالأرقام المقاسة في `boards/ghost-port-proof/HARDWARE.md`
  و`docs/docs/22-porting-guide.md` §5.

## جدول الأدلة — المراحل 1–5 (على الأجهزة الوهمية)

| المرحلة | commits رئيسية | الاختبار/الدليل | CI job |
|---|---|---|---|
| P1 bring-up + GL-Link session | `f12af38`, `4c08f1d`, `0d6eccf`, `1ed27ff`, `f83705a`, `44e6b6a` | `cargo xtask qemu` (BOOT-PLAN/handoff markers)؛ `cargo test -p gl-link`؛ conformance C-04 | `qemu (P0-08/09/13/17)`، `conformance (all devices)` |
| P2 تثبيت/تخصيص (install-plan, patch, gl.toml, --json, replay) | `102ea3c`, `b9ad001`, `a1ce0d6`, `d920ff0` | `cargo test -p gl-cli -p gl-profile`؛ `gl session replay` e2e | `unit (host tests)`، `lint` |
| P3 debug-link (usb transport, PTY, Black Box export, duel/ci) | `b9bdba6`, `60ff547`, `f65f4b4`, `d89f426`, `56c626f` | `cargo test -p gl-link` (transport tests)؛ `gl run --link usb:/dev/pts/N` e2e على QEMU | `qemu`، `unit` |
| P4 GRM/G3/M2 (stage-2, ghost COW, checkpoint, ghost-kernel) | `269e876`, `4a252d4`, `3b97644`, `a38e3ea`, `1c4a7bd`, `d0aaec1`, `3eba946`, `16bbd10`, `d3f161a`, `b19b857`, `74d6c83` | `cargo xtask qemu --el2` + grm/ghost/m1/ghost-kernel e2e steps | `qemu (P0-08/09/13/17)` (4 خطوات e2e) |
| P5 مجتمع/1.0 (device model, conformance, docs, legal prep) | `d920ff0`, `c483fc0`, `194b405`, `0b0aec4`, `0d812c9`, `24a3372`, `54c5742` | `cargo xtask conformance` (11×4)؛ `cargo xtask qemu` ×3 أجهزة | `conformance (all devices)` ×4، `lint`, `unit`, `assets` |

## sim-usb-cdc: QEMU أم PTY mock؟

**ليس QEMU ولا USB حقيقي** — `kind: software`: عملية `gl-simdev` على
المضيف تستضيف `DeviceSession` الحقيقي وتستمع على TCP `127.0.0.1:4748`.
جانب الجهاز 100% برمجيات مضيف (لا فيرموير، لا MMIO). جهة المضيف تتصل
بـ `tcp:` أو `usb:/dev/pts/N`؛ نقل `usb:` في `gl-link` يفتح tty
(`/dev/ttyACM*` على العتاد الحقيقي، `/dev/pts/N` PTY في المحاكاة) —
GL-Link framing (COBS+CRC32C) حقيقي، والناقل byte-stream محاكاة
(pty ≡ usb-serial كهربائيًا — موثق في `crates/gl-link/src/transport.rs`).

## المفتوح

- **O-14 / O-09:** مغلقان بقرار المالك (2026-12-02) — لا سجلات قانونية مفتوحة.
- **Hardware verification:** كل النتائج "verified on simulator" — الجهاز
  الحقيقي سيشغّل نفس conformance suite عند وصوله.
- **STATUS الحيّ:** `agent-docs/plans/STATUS.md` (محلي) للجلسات التفصيلية.
