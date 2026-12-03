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

## 5. مثال مُنجز: Porting Proof (Device D = `ghost-port-proof`)

الجهاز `boards/ghost-port-proof/` أُنشئ بـ `gl device new ghost-port-proof
--kind qemu` ثم مُلئ بمحتوى حقيقي — **جهاز مختلف جذريًا عن A/B/C**:

| البُعد | A (`qemu-virt-aarch64`) | D (`ghost-port-proof`) |
|---|---|---|
| الجهاز | QEMU `virt` (VM مجرد) | QEMU `raspi4b` (Pi 4B حقيقي: BCM2711) |
| الذاكرة | RAM @ `0x40000000` | RAM @ `0x0..0x7fffffff` |
| UART | PL011 @ `0x9000000` | PL011 @ `0xFE201000` (نفس IP، عنوان مختلف) |
| التخزين | virtio-blk | **SDHCI** @ `0xFE300000` (كارت SD حقيقي) |
| الإقلاع | EL1/EL2h + DTB من QEMU | **EL3h**، x0 = VideoCore params، بلا FDT |

ما احتاجه الـ BSP (كله داخل `boards/ghost-port-proof/` فقط):

- `src/lib.rs`: stub إقلاع `gl_boot_stub` — إسقاط EL3→EL1h
  (`SCR_EL3.NS|RW` + **`HCR_EL2.RW`** إجباري لأن raspi4b مفعّل EL2 — بدونه
  `eret` = illegal return)، ثم `_entry` مع x0 = FDT مضمّن.
- `build.rs`: مُرمّز FDT مصغّر (`/memory` فقط — ما يقرأه `ram_regions`)
  في قسم `.machine_dtb` + إنشاء صورة SD خام 512MiB في `target/`.
- `linker.ld`: `ENTRY(gl_boot_stub)` + `.text.el3boot` أول `.text`
  (raspi4b يدخل عند load base لا `e_entry` — مقاس).

**القياس:** ملفات الجهاز = 10 (scaffold + BSP)؛ أسطر BSP حقيقية ≈ 250؛
زمن التنفيذ بعد الـ scaffold ≈ ساعة تنقيح/قياس؛ تعديلات `crates/` = **صفر**
(`git diff --stat` يُظهر `boards/ghost-port-proof/` + سطر `Cargo.toml`
workspace فقط). conformance على `ghost-port-proof`: **C-01/C-02/C-03/
C-04/C-05/C-06/C-07/C-08/C-11 PASS** (9)؛ الباقي SKIP بقدر مُعلنة
(`dram_retention` غير مُعلنة → C-10؛ M0 → C-09). ملاحظة: C-03/C-07/C-08
تعمل عبر `gl_drivers::sdhci::SdhciBlk` على كارت SD حقيقي — لا حاجة لجهاز
virtio على الجهاز الجديد؛ أي controller `BlockRead` آخر يكفي.
