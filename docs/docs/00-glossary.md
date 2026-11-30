# 00 — قاموس المصطلحات

استخدم هذه المصطلحات كما هي في الكود والوثائق والمحادثات. لا تخترع مرادفات.

| المصطلح | المعنى |
|---|---|
| **GhostLoom** | اسم المشروع. Ghost: تجربة بلا أثر. Loom: نول ينسج أجهزة مختلفة من قاعدة واحدة |
| **Payload** | صورة GhostLoom التي تُحمَّل في الذاكرة وتعمل كمرحلة أخيرة قبل الكيرنال |
| **Previous Stage** | البرنامج الثابت أو الـ bootloader الذي حمّل GhostLoom (BootROM أو firmware أو bootloader الجهاز) |
| **Inherit, don't init** | مبدأ: GhostLoom يرث حالة العتاد المشتركة (DRAM، ساعات، جهد) ولا يعيد تهيئتها (ADR-0003) |
| **Hardware Touch Policy (T0–T3)** | تصنيف لما يُسمح لـ GhostLoom بلمسه من العتاد (القسم 3 في `06`) |
| **Guest** | النظام قيد التجربة: كيرنال + userspace + initramfs |
| **Session** | تجربة واحدة بمعرّف UUID وملف وصف (manifest) وسجل ونتيجة |
| **Backing Device** | جهاز التخزين الحقيقي (eMMC/SD/Flash/NVMe) الذي يُقرأ فقط |
| **Ghost Layer** | طبقة copy-on-write في الذاكرة أمام Backing Device |
| **Shadow Store** | منطقة الذاكرة التي تخزن الكتل المكتوبة |
| **Block Map** | جدول يربط رقم الكتلة (LBA) بمكانها في Shadow Store |
| **Exposure (M0/M1/M2)** | كيف يرى الـ Guest التخزين: Hidden / Materialized / Ghost-blk |
| **Guard Levels (G0–G3)** | مستويات حراسة تراكمية لمنع تجاوز الكيرنال للطبقة |
| **GRM** | GhostLoom Resident Monitor: مراقب EL2 اختياري يبقى مقيمًا بعد تسليم الكيرنال |
| **Ghost-blk** | جهاز كتل افتراضي (driver داخل الـ Guest) يتواصل مع GRM |
| **Promote** | ترقية تجربة ناجحة إلى كتابة فعلية على الجهاز (المستوى 2 فقط) |
| **Level 0/1/2 (Sandbox)** | قراءة فقط / RAM Shadow / كتابة مضبوطة بإذن |
| **Device Profile** | ملف وصف الجهاز (`profile.yaml` يُترجم إلى `.glp`) |
| **Board Package** | كود Rust صغير ينفذ ما ينقص الـ HAL لجهاز معين |
| **HAL** | طبقة تجريد العتاد: مجموعة traits في `gl-hal` |
| **Bring-up Ladder** | سلم درجات (R0–R7) لتشغيل جهاز جديد خطوة بخطوة |
| **risk_map** | تصنيف مناطق العتاد: safe / watch / forbidden |
| **GL-Link** | بروتوكول الاتصال بين المضيف والجهاز عبر UART/USB/شبكة |
| **WebConsole** | واجهة متصفح (WebUSB/WebSerial) لـ GL-Link |
| **Black Box** | سجل حلقي في ذاكرة محجوزة ينجو من إعادة الضبط الدافئة حيث يمكن |
| **Crash Card** | ملخص من صفحة واحدة عند فشل الجلسة |
| **Failure Pattern** | قاعدة تشخيص تربط توقيع سجل بسبب محتمل |
| **Pre-flight** | فحوصات قبل الإقلاع (صور، DTB، Profile) |
| **Pre/Post Verify** | حساب checksum للأقسام المحمية قبل الجلسة وبعدها لاكتشاف أي تجاوز |
| **Checkpoint / Branch** | نقطة حفظ للطبقة / تفريع جلسة منها |
| **Maturity** | نضج دعم الجهاز: experimental / tested / verified |
| **UNVERIFIED** | وسم لمعلومة عتادية لم تُؤكَّد من مصدر موثوق |
| **ADR** | سجل قرار معماري في `adr/` |
| **HIL** | Hardware-in-the-Loop: اختبار آلي على عتاد حقيقي متصل |
| **GLB** | GhostLoom bootloader: وضع الواجهة والجلسات الذي يدخله المستخدم بضغط المفتاح |
| **GLB Stub** | مقطع صغير مستقل الموضع يعمل كـ«كيرنال» في الصورة المحقونة وينفذ نافذة المفتاح والتمرير |
| **GLB Main** | الجزء الكامل (واجهة، جلسات، Ghost Layer) الذي يُفعَّل عند ضغط المفتاح |
| **Boot-key window** | فترة قصيرة بعد شعار المصنّع تعرض الرسالة وتنتظر مفتاح الصوت |
| **Normal Boot / Pass-through** | تمرير شفاف إلى الكيرنال الأصلي إن لم يُضغط المفتاح (PT-1…PT-8) |
| **Install modes T/I/S/R** | مؤقت / حقن / standalone / recovery (`18`) |
| **Stock image** | صورة الإقلاع الأصلية من المصنّع، يقدمها المستخدم ولا يوزعها المشروع |
| **Slot (A/B)** | خانة النظام النشطة وغير النشطة في أندرويد |
| **AVB / vbmeta** | تحقق الإقلاع في أندرويد وبيانات التوقيع |
| **Boot Entry** | مدخل إقلاع (كيرنال/نظام) في قائمة GLB |
| **On-screen console** | كونسول يُعرض على الشاشة (الأساس على الهواتف) |
| **Framebuffer handoff** | وراثة الـ framebuffer من الـ bootloader الأصلي |
| **display.flush** | آلية تحديث لوحات الوضع الأمري بعد الكتابة في الـ framebuffer |
| **gl-ui** | مكتبة الواجهة الحديثة (`19`) |
| **Reference phone** | الهاتف المرجعي (هاتفان من عائلتي SoC مختلفتين) |
