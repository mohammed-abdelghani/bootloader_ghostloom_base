# ADR-0023: قدرات الجهاز في `gl-hal` وواجهة Profile

- **الحالة:** مقبول (بقرار المالك)
- **التاريخ:** 2026-12-02
- **المهمة/السؤال المرتبط:** تعميم قاعدة الإقلاع — capability flags + graceful degradation

## السياق

`BoardServices` يعبّر عن الغياب بـ `Option<…>` ضمنيًا، لكن لا يوجد تعريف موحّد
لـ «قدرات الجهاز» يستخدمه الـ core ليتأقلم (console غائب؟ لا تخزين؟ لا USB؟).
كما أن قائمة الـ traits في `gl-hal` لا تغطي watchdog/RNG/clock/IRQ controller
التي تتطلبها الأجهزة الحقيقية. أي تغيير في `gl-hal` يحتاج ADR (docs/08 §2).

## القرار

1. **`DeviceCaps`** (`gl_hal::device`): bitflags على `u32` تغطي خدمات HAL:
   `CONSOLE`, `LINK_UART`, `LINK_USB`, `STORAGE`, `FRAMEBUFFER`, `KEYS`,
   `TOUCH`, `SENSOR`, `WATCHDOG`, `RNG`, `CLOCK`, `IRQ`, `RESET`, `TIMER`,
   `MEMORY_MAP`. تُشتق من `Profile` (`capabilities` + وجود الأقسام الاختيارية)
   عبر `Profile::device_caps()` في `gl-profile`، وتُحمَل في `DeviceInfo.caps`
   على GL-Link (بتات `CAP_*` القائمة تبقى للـ wire؛ `DeviceCaps` للـ firmware).
2. **traits جديدة في `gl-hal::hal`** (عقد فقط — لا breakage، الإضافات غير
   كاسرة): `Watchdog { pet, enable(timeout_ms) }`, `Rng { fill }`,
   `Clock { cpu_hz }` (قراءة فقط — لا تغيير تردد إطلاقًا، INV-2)،
   `IrqController { enable, disable, ack }`. كلها T0/T1 monitoring، لا T3.
3. **`profile.capabilities`** يكسب حقولًا جديدة (`watchdog`, `rng`, `clock`,
   `irq`) — إضافة غير كاسرة للـ schema (`profile_version` يبقى 1، الحقول
   اختيارية بقيمة افتراضية `false`)؛ schema JSON و`types.rs` و`yaml.rs` و`glp`
   تُحدَّث في نفس التغيير (INV-10).
4. **Graceful degradation**: الـ core يفحص `DeviceCaps`/وجود القسم قبل استخدام
   أي خدمة؛ القدرة الغائبة = الميزة تُتخطى مع سطر log (`CAP.*`)، لا panic
   ولا «silent downgrade» للقدرات الأمنية (docs/04 §7 تبقى: نقص قدرة *مطلوبة*
   للـ Guard = abort).

## البدائل

- الاكتفاء بـ `Option` في `BoardServices`: لا يعبّر عن «مُعلَن لكنه غائب» ولا
  يصلح للـ wire capabilities.
- بتات جديدة في `DeviceInfo.caps` على السلك: مرفوض الآن — الحمولات مثبتة في
  ADR-0021؛ unused bits تبقى محجوزة لمرحلة USB.

## النتائج

**إيجابية:** الـ core يعامل الأجهزة بقدراتها المُعلنة؛ الأجهزة الوهمية تثبت
التدهور الرشيق (جهاز بلا UART، بلا تخزين، بلا display). **سلبية:** اتساع
`gl-hal` (ABI addition — موثّق هنا)؛ حقول `capabilities` الجديدة تتطلب
تحديث schema/examples/lint.
