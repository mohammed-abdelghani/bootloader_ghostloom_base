# ADR-0022: نموذج الجهاز — `boards/<name>/` هو الجهاز، والبروفايل يُقرأ من `.glp` داخل الفيرموير

- **الحالة:** مقبول (بقرار المالك — توسيع base ليكون device-agnostic)
- **التاريخ:** 2026-12-02
- **المهمة/السؤال المرتبط:** تعميم قاعدة الإقلاع على أي جهاز + Porting Proof

## السياق

كان ربط الجهاز بالفيرموير مبنيًا على ثوابت مُكرّرة يدويًا في `boards/<name>/src/lib.rs`
(`EARLY_CONSOLE_BASE`, `IMAGE_*_ADDR`, `GHOST_*`…) يستهلكها `gl-runtime` عبر وحدات
`*_qemu` مقيّدة بميزة `board-qemu`. هذا يعني أن إضافة جهاز كانت تتطلب لمس
`gl-runtime` نفسه — وهو ما تمنعه متطلبات المالك الجديدة (INV-6 بروحها: لا افتراض
جهاز في الـ core). المواصفة الأصلية كانت تنص أن الفيرموير «لا يحلل YAML أبدًا؛
يقرأ `.glp` فقط عبر `gl-profile`» (docs/07 §1) — الترميز الثنائي `.glp` موجود
ومُختبَر (`glp::encode`/`decode`، `no_std`) لكن لم يُستخدم بعد في الفيرموير.

## القرار

1. **الجهاز = مجلد `boards/<name>/` واحد** يحتوي: `profile.yaml` (وصف بياناتي
   فقط — arch/ذاكرة/توقيتات/قدرات/أقسام)، `linker.ld` + سكربتات ربط،
   `BspFacts` (ثوابت للحقائق التي لا يوجد لها حقل في الـ schema بعد)،
   `src/` فقط عند الحاجة لتعريف driver مخصص، `tests/conformance.yaml`،
   `HARDWARE.md`, `build.prop`, `STATUS`. لا يوجد `devices/<name>.toml`:
   الـ schema وlint و`.glp` مبنية على YAML، وملف TOML موازٍ يعني مصدرَي حقيقة.
2. **الفيرموير يقرأ `profile.glp` مضمّنًا في الصورة** (`include_bytes!` عبر
   `env!("GL_PROFILE_GLB")` يضبطه `xtask` بعد `gl profile-build`). كل منطق
   الإقلاع/اللینك/التسليم في `gl-runtime` يعمل على `&gl_profile::Profile`
   مباشرة: نوع الكونسول من `console.primary.kind`، الذاكرة من `memory`،
   الصورة من `memory.image_addrs`، قواعد G1 من `guard.dtb_rules`، القدرات من
   `capabilities`. لا ثوابت جهاز في `gl-runtime` — فقط `cfg(target_arch)`
   للمعمارية و`cfg(feature = "board-<name>")` لاختيار حزمة الـ BSP.
3. **`BspFacts`** (`gl_hal::device`): بنية بيانات const للب pretending حقائق
   العتاد التي لا حقل لها في الـ schema (مثل عنوان DTB المُجهَّز في QEMU،
   ونوافذ ghost-blk التجريبية). كل لوحة تُصدّر `pub const FACTS: BspFacts`.
   إضافة حقل للبروفايل تتطلب تحديث schema+types+yaml+glp — موثّق في دليل النقل.
4. **محاكاة برمجية**: جهاز بلا عتاد حقيقي يمكن أن يكون «sim device» — نفس
   مجلد `boards/<name>/` يضيف `sim-device.yaml` يصف نموذج العتاد للمحاكي
   `gl-simdev` (UART/storage/link/capabilities/faults). المحاكي يشغّل منطق
   الجهاز الفعلي (`DeviceSession` في `gl-link` + `gl-core`) على المضيف.
5. **التوافق**: `profile_version` و`.glp` لا يتغيران؛ `gl-hal` يكسب إضافات
   غير كاسرة (capabilities + traits جديدة — راجع ADR-0023).

## البدائل

- `devices/<name>.toml`: مرفوض — يكرر schema الموجود ويكسر خط YAML→lint→`.glp`.
- الإبقاء على ثوابت مُكرّرة في BSP: مرفوض — هو بالضبط ما جعل إضافة جهاز تتطلب
  لمس الـ core.
- firmware يقرأ YAML مباشرة: مرفوض صراحة في docs/07 §1 (حجم/تعقيد على no_std).

## النتائج

**إيجابية:** جهاز جديد = `boards/<name>/` فقط؛ الـ core يعمل على `Profile`
حقيقي؛ الأجهزة الوهمية (QEMU architectures مختلفة + sim devices) تثبت التعميم؛
نفس الـ conformance suite تعمل على firmware حقيقي ومحاكاة. **سلبية:**
`gl-runtime` يخضع لإعادة هيكلة؛ كل جهاز يحتاج `profile.glp` مولّدًا قبل بناء
الـ payload (خطوة `xtask` جديدة)؛ حقائق بلا حقل schema تبقى في `BspFacts`
(مؤقتًا حتى توسعة الـ schema بـ ADRs).
