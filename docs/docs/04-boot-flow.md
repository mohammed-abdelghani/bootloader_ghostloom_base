# 04 — مراحل الإقلاع وتسليم الكيرنال (ARM64)

> معلومات بروتوكول إقلاع Linux لـ ARM64 مأخوذة من وثائق الكيرنال العامة كما نعرفها، **وتحتاج مراجعة مقابل إصدار الكيرنال المستهدف** (مهمة P1-05).

## 1. المراحل

| المرحلة | الاسم | ماذا يحدث | المسؤول |
|---|---|---|---|
| S0 | Previous Stage | BootROM/firmware: تهيئة DRAM والساعات (وربما UART)، وتحميل الـ payload | خارج المشروع |
| S1 | Arch entry | `boot.S`: كشف مستوى الاستثناء (EL)، إعداد stack، تصفير BSS، قفز إلى Rust | `gl-runtime`/`arch` |
| S2 | Early init | كونسول من الـ Profile، قراءة DTB، خريطة الذاكرة، المخصص، (اختياري) MMU | `gl-runtime` |
| S3 | Profile | تحميل الـ Profile (مضمّن أو من GL-Link) والتحقق من الإصدار والـ checksum | `gl-profile` |
| S4 | Link | اتصال GL-Link، إنشاء الجلسة، استلام الإعدادات | `gl-link`, `gl-core` |
| S5 | Arm | فتح التخزين للقراءة فقط، Pre Verify، تفعيل G0–G3، تهيئة Ghost Layer وExposure | `gl-guard`, `gl-ghost` |
| S6 | Load | استلام الكيرنال وDTB وinitrd، وPre-flight للصور | `gl-loader`, `gl-diag` |
| S7 | Handoff prep | تعديل DTB، وضع الصور، تنظيف الـ cache، إيقاف الـ MMU، تسليم الكيرنال | `gl-loader`, `gl-runtime` |
| S8 | Guest | الكيرنال يعمل. GhostLoom خامل (إلا مع GRM) | الـ Guest |
| S9 | Return | انهيار/إعادة ضبط، إعادة تشغيل الـ payload، Post Verify وCrash Card | `gl-core`, `gl-diag` |

## 2. افتراضات الدخول (S0 إلى S1)

يعلنها الـ Profile في قسم `entry`:

- مستوى الاستثناء عند الدخول (EL2 أو EL1) يُكتشف من `CurrentEL` ويُتحقق منه مقابل الـ Profile.
- هل يحمل `x0` مؤشر DTB؟ (`entry.dtb_in_x0`). هذه اتفاقية خاصة بكل منصة.
- المقاطعات مقنّعة، والنوى الأخرى متوقفة أو منتظِرة.
- حالة الـ MMU والـ cache غير مضمونة: GhostLoom يهيّئ حالته بنفسه ولا يفترض شيئًا.
- عنوان تحميل الـ payload (`entry.load_addr`) معلوم من الـ Profile أو الـ linker script.

## 3. كشف الذاكرة

المصدر الأساسي: DTB الذي سلّمته المرحلة السابقة (عقدة `memory` و`reserved-memory` و`/memreserve/`). الـ Profile يمكنه إضافة مناطق ممنوعة. المناطق المحجوزة دائمًا: الـ payload نفسه، DTB الأصلي، مناطق الـ firmware، منطقة Ghost.

## 4. تسليم الكيرنال (Linux ARM64)

متطلبات ينبغي التحقق منها من وثائق إصدار الكيرنال المستهدف:

1. **الصورة:** Linux `Image` برأس يحمل magic في الإزاحة 56 (`ARM\x64`)، مع `text_offset` و`image_size` و`flags`. تُوضع في ذاكرة محاذاة 2 MiB مع احترام `text_offset` والـ flags.
2. **DTB:** في ذاكرة النظام، محاذاة 8 بايت، لا يعبر حد 2 MiB، ولا يتداخل مع صورة الكيرنال.
3. **initrd:** يُعلن في عقدة `/chosen` عبر `linux,initrd-start` و`linux,initrd-end` (عناوين فيزيائية).
4. **السجلات عند القفز:** `x0` = عنوان DTB الفيزيائي، و`x1` و`x2` و`x3` = 0.
5. **حالة المعالج:** MMU مطفأ، D-cache مطفأ (وبيانات الصور منظَّفة حتى نقطة التماسك PoC)، I-cache حسب الاتفاقية، مقاطعات مقنّعة، وضع non-secure، في EL2 (موصى به) أو EL1.
6. **الذاكرة المحجوزة:** منطقة Ghost تُعلن في `reserved-memory` بـ `no-map`، والـ payload يُحجز كذلك إن بقي مطلوبًا.
7. **PSCI:** الكيرنال يستخدم عقدة `psci` لبقية النوى؛ مع GRM مقيم يجب تمرير النداءات (O-05).

### تعديلات DTB التي يجريها GhostLoom

| التعديل | السبب |
|---|---|
| إضافة/تحديث `/chosen/bootargs` | cmdline الجلسة |
| `linux,initrd-start/end` | initrd |
| `reserved-memory` لمنطقة Ghost والـ Black Box | منع الكيرنال من استخدامها |
| تعطيل عقد التخزين (`status = disabled`) أو استبدالها | Guard G1 |
| عقدة `ghostloom,session` | تمرير معرّف الجلسة ومعلوماتها للـ Guest |
| DT overlays من الـ Profile أو `gl run --dtb-overlay` | تجارب «ماذا لو» دون إعادة بناء DTB |

## 5. مسار العودة (S9)

بعد انهيار الـ Guest أو إعادة ضبط:

1. المرحلة السابقة تعيد تحميل الـ payload. حسب النمط: في D2 يعود تلقائيًا من الوسيط، وفي D1 يعيد المضيف إرساله (`gl run --loop`).
2. عند S2 يفحص GhostLoom ترويسة Black Box؛ إن صحّت (magic وCRC) يقرأ السجل ويولّد Crash Card.
3. **Post Verify:** تُقارَن checksums الأقسام المحمية بقيم Pre Verify. القيم المرجعية **محفوظة على المضيف** (المصدر الموثوق) ونسخة منها في Black Box إن نجت.
4. النتيجة CLEAN أو TAMPERED تُرسل للمضيف وتُسجَّل في الجلسة.

## 6. أحداث الـ Boot Timeline

كل حدث يحمل زمنًا ورقم مرحلة: `S1.entry`, `S2.console_up`, `S2.mem_ready`, `S3.profile_ok`, `S4.link_up`, `S5.guard_armed`, `S5.pre_verify_done`, `S6.images_loaded`, `S6.preflight_ok`, `S7.dtb_patched`, `S7.handoff`, `S9.black_box_found`, `S9.post_verify_done`. تُستخدم في Duel Mode والتحليل.

## 7. معالجة الإخفاقات

| الإخفاق | الإجراء |
|---|---|
| فشل Pre-flight (صورة/DTB/Profile غير صالحة) | لا إقلاع، رسالة واضحة، حالة ABORT |
| تعذّر فتح Backing للقراءة | لا إقلاع في الأنماط التي تعتمد عليه، أو إقلاع M0 بدون تخزين إن سمح الـ Profile |
| فشل تفعيل Guard مطلوب بالـ Profile | ABORT (لا يُخفَّض المستوى بصمت) |
| امتلاء Ghost Layer | حسب `on_full` (`05` قسم 10) |
| panic داخل GhostLoom | تسجيل في Black Box ثم halt أو reset آمن |
| انقطاع GL-Link أثناء الجلسة | الجلسة تستمر؛ إن فعّلنا Heartbeat تنتهي بعد المهلة |

## 8. RISC-V (ملاحظة مستقبلية)

التسليم المتوقع: `a0` = معرّف الـ hart، و`a1` = عنوان DTB، مع SBI من المرحلة السابقة (UNVERIFIED). نفس مراحل S0–S9 تنطبق مع اختلاف S1 وS7.

## 9. تدفق الصورة المحقونة ونافذة المفتاح (v0.4)

عند التثبيت بنمط I يُشغِّل الـ bootloader الأصلي الـ **stub** كأنه كيرنال. المراحل:

| المرحلة | ماذا يحدث | قيود |
|---|---|---|
| **S0i.entry** | دخول الـ stub بـ `x0` = DTB كما يمرره الـ bootloader | بلا MMU ولا مخصص ولا drivers (PT-1) |
| **S0i.window** | رسم رسالة النافذة (صورة جاهزة) في الـ framebuffer، وتفعيل `display.flush` إن لزم | كتابة في ذاكرة الـ framebuffer فقط |
| **S0i.key** | قراءة المفتاح (T0) حتى `timeout_ms` | مهلة محدودة (PT-6) |
| **قرار** | ضُغط؟ ← GLB main. لم يُضغط ← تمرير شفاف | أي خطأ ← تمرير (PT-5) |
| **تمرير** | نسخ الكيرنال الأصلي لعنوانه (محاذاة 2 MiB + `text_offset`)، تنظيف الـ cache، قفز بنفس الحالة | PT-2…PT-4 |
| **GLB main** | يبدأ من S1 (`arch entry` للجزء الرئيسي)، ثم S2…S7 كما في القسم 1 | الواجهة تُبنى هنا |

**أحداث Timeline جديدة:** `S0i.stub_entry`، `S0i.window_start`، `S0i.key_detected`، `S0i.passthrough`.

**الفرق بين المسارين:**

- **Normal Boot:** DTB وcmdline يمرّان بلا تعديل، ولا حراس ولا Ghost Layer (الإقلاع حقيقي).
- **Safe Test:** GLB main يعدّل DTB (القسم 4)، ويفعّل الحراس وExposure المختار.

على الهواتف قد تأتي DTB وcmdline وخصائص `androidboot.*` من الـ bootloader، فيجب ألا يفقدها المسار الطبيعي. تجربة أندرويد كاملًا تحت Ghost Layer تحتاج M2/G3 (المرحلة 4)؛ المراحل المبكرة تخدم تجارب الكيرنال مع initramfs (M0).
