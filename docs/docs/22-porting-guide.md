# 22 — دليل تخصيص جهاز جديد (Porting Guide)

هذا الدليل يضيف جهاز GhostLoom جديدًا بدءًا من الصفر. المعمارية (ADR-0022):
**الـ core لا يُلمس أبدًا** — الجهاز الجديد = `boards/<name>/` فقط.

## 0. المفاهيم

| المكوّن | الدور |
|---|---|
| `profile.yaml` | بيانات فقط: arch، ذاكرة، entry، console، transports، capabilities |
| `sim-device.yaml` | وصف المحاكي: `kind: qemu` (فيرموير حقيقي على QEMU) أو `kind: software` (gl-simdev على المضيف) |
| `tests/conformance.yaml` | تخطيات موثّقة لمجموعة C-01…C-11 |
| `Cargo.toml` + `src/lib.rs` | Board Package — فقط لأجهزة QEMU/firmware (BSP facts) |
| `linker.ld` | فقط لأجهزة firmware |

## 1. التهيئة الآلية

```bash
gl device new <vendor>-<name>                 # جهاز software (بيانات فقط)
gl device new <vendor>-<name> --kind qemu     # + هيكل firmware (BSP stubs)
```

ينتج: `profile.yaml` + `sim-device.yaml` + `tests/conformance.yaml` +
`HARDWARE.md` (+ `Cargo.toml`/`src/lib.rs`/`linker.ld` لـ qemu).

## 2. ملء الـ profile

1. استبدل كل `ASSUMED`/`UNVERIFIED` بقيمة موثّقة — كل رقم يحتاج مصدرًا (INV-9).
   القيم غير المؤكدة تبقى موسومة `UNVERIFIED` حتى أول قياس.
2. `console.primary.type`: `pl011` / `ns16550` / `none` (headless —
   link-order بدون uart). نوع غير معروف ⇒ لا console، degraduation نظيف.
3. `link.order`: `[uart]` أو `[usb-cdc]` أو `[net]` — core يختار أول
   transport متاح ويتخطى الباقي.
4. `capabilities`: أعلِن فقط ما هو صحيح؛ الـ core يتأقلم مع النواقص.

## 3. التحقق

```bash
gl profile-lint boards/<name>/profile.yaml     # يجب أن يصفر
cargo xtask conformance --device <name>        # C-01…C-11
```

- `kind: software`: شغّل `gl-simdev --device <name>` ثم
  `gl run <name> --link tcp:127.0.0.1:<port> ...` أو دع conformance يديرها.
- `kind: qemu`: `cargo xtask qemu --board <name>` ثم
  `cargo xtask conformance --device <name>`.

## 4. قواعد عدم الرجوع للـ core

- لا ثوابت أجهزة في `crates/` — العناوين من profile/BspFacts فقط (INV-6).
- إن احتجت تعديل core لإضافة الجهاز ⇒ التجريد ناقص: أضف ADR-0022/0023
  primitive (trait/capability) بدل خاصية الجهاز.
- Driver جديد للـ HAL يعيش في `gl-drivers` ويُختار من `console.primary.type`
  أو BSP — ليس في `boards/<name>` إلا BSP facts.

## 5. مثال مُنجز: Porting Proof

الجهاز `boards/ghost-port-proof/` أُنشئ بـ `gl device new` فقط (4 ملفات
بيانات) ومرّت عليه conformance (C-02/C-04 PASS، الباقي SKIP بسبب موثّق).
زمن التنفيذ: دقائق؛ الملفات: 4؛ تعديلات core: **صفر**.
