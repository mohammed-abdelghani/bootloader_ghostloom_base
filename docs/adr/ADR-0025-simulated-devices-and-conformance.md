# ADR-0025: الأجهزة المحاكاة برمجيًا (`sim-device.yaml`) ومجموعة المطابقة

- **الحالة:** مقبول (بقرار المالك)
- **التاريخ:** 2026-12-02
- **المهمة/السؤال المرتبط:** الأجهزة الوهمية + conformance suite + Porting Proof

## السياق

المتطلب: ≥3 أجهزة وهمية مختلفة جذريًا تُثبت أن الـ base عام، مع سيناريوهات
فشل (timeouts, corrupt images, disconnects, boot loop, storage errors,
partial writes)، ومجموعة conformance واحدة لأي جهاز، وPorting Proof بجهاز
رابع جديد بلا لمس للـ core. بعض الأجهزة لا يمكن محاكاتها على QEMU
(USB-gadget فقط، تخزين مختلف، لا UART) — والمواصفة تسمح بـ «software model»
( docs/14 §1: كل ما يمكن اختباره على المضيف يُختبر على المضيف).

## القرار

1. **sim device** = مجلد `boards/<name>/` عادي + ملف `sim-device.yaml`
   (بيانات فقط) يصف نموذج العتاد: `console` (uart kind/base أو none)،
   `links` (usb/uart over pipes)، `storage` (in-memory block device
   بحجم/أخطاء مُهيأة)، `caps`، و`faults` (timeout, corrupt_sha,
   disconnect_mid_upload, storage_error, partial_write, boot_loop).
2. **`gl-simdev`** (host crate جديد): يقرأ `sim-device.yaml` + `profile.yaml`،
   ويبني خدمات HAL in-memory، ويشغّل **منطق الجهاز الحقيقي** —
   `gl_link::device::DeviceSession` + `gl_core` boot prep — على المضيف،
   ويعرض GL-Link على `tcp:`/`pty` ليعمل `gl run`/`gl console` ضده فعليًا.
   faults تُحقن عبر flags أو مشغّلات في الوصف.
3. **conformance suite** = `cargo xtask conformance --device <name>`:
   يقرأ `boards/<name>/tests/conformance.yaml` (قائمة skips موثّقة) وينفّذ
   C-01…C-11 حيث تسمح القدرات؛ لكل جهاز report `PASS|FAIL|SKIP(reason)`.
   - أجهزة QEMU: تُشغَّل عبر `xtask qemu` markers + `gl run` e2e.
   - أجهزة sim: تُشغَّل داخل `gl-simdev --conformance` في العملية نفسها.
4. **Porting Proof**: `gl device new <name>` يولّد skeleton كامل؛
   جهاز sim جديد = ملفات بيانات فقط تحت `boards/<name>/` (+ سطر تسجيل
   في `gl-simdev` إن لزم — مُصمَّم ليكون data-driven بلا كود).

## البدائل

- محاكاة QEMU لكل جهاز: مرفوض — QEMU لا يقدم USB-gadget/T3 storage
  بسهولة، والمحاكاة البرمجية أصدق للقدرات غير الموجودة.
- conformance لكل جهاز على حدة: مرفوض — المطلوب suite واحدة generic.

## النتائج

**إيجابية:** إثبات التعميم دون عتاد؛ سيناريوهات الفشل حتمية وقابلة للتكرار؛
Porting Proof قابل للقياس (git diff + عدد ملفات + وقت). **سلبية:** sim
لا يختبر firmware الثنائي على المعمارية نفسها — مغطّى بأجهزة QEMU؛
`gl-simdev` crate جديد في `host/` (check-deps يُحدَّث لـ gl-hal/gl-link/
gl-core/gl-profile).
