[English](#en) | [العربية](#ar)

<a id="en"></a>

# 12 — Glossary

Technical terms used across the documentation. Arabic terms keep the
English term in parentheses on first use.

| Term | Arabic | Meaning |
|---|---|---|
| Board Package | حزمة لوحة | `boards/<name>/`: profile + BSP + HAL impl + build files |
| BSP | لوحة (BSP) | Board Support Package — the board-specific code implementing `gl-hal` traits |
| Black Box | الصندوق الأسود | Retained RAM region recording session events and the crash timeline |
| COBS | ترميز COBS | Consistent Overhead Byte Stuffing — the GL-Link frame encoding |
| conformance | المطابقة | The test suite a board must pass per `boards/<name>/conformance/` |
| DTB | شجرة الجهاز (DTB) | Device Tree Blob passed to the guest kernel |
| EL1 / EL2 | مستوى الاستثناء | AArch64 exception levels; EL2 enables the stage-2 monitor (G3) |
| firmware | البرنامج الثابت | The payload image produced by `cargo xtask build` |
| frame | إطار | One GL-Link message unit (header + payload + CRC) |
| G0–G3 | مستويات الحراسة | Cumulative guard levels: shadow, DTB rules, write-protect, MMIO monitor |
| ghost-blk | جهاز الشبح | M2 exposure: protected partitions appear as a block device |
| GL-Link | بروتوكول GL-Link | The versioned binary protocol between host and device |
| glp | ملف glp | The compiled binary device profile (`profile.glp`) |
| guard | حارس | A protection stage activated per session |
| HAL | طبقة تجريد العتاد | `gl-hal`: hardware abstraction traits and device descriptors |
| handoff | التسليم | Stage S8: jump to the guest kernel after session close |
| lint | فحص lint | `gl profile-lint` validation against rules L-001…L-020 |
| maturity | النضج | `experimental` / `tested` / `verified` profile state |
| M0 / M1 / M2 | مستويات الكشف | Ghost Layer exposure levels: hidden / materialized / block device |
| MMIO | مدخل/إخراج ذاكرة | Memory-mapped I/O register access |
| no_std | بلا بيئة تشغيل | Rust code without the standard library |
| on_full | عند الامتلاء | Policy when the Ghost region fills |
| passthrough | تمرير مباشر | Raw guest console after `S8.handoff` |
| payload | الحمولة | The GhostLoom image loaded by the previous boot stage |
| profile | ملف التعريف | `profile.yaml` compiled to `profile.glp` |
| PTY | طرفية زائفة | Pseudo-terminal; `usb:/dev/pts/N` simulates a USB-serial link |
| risk_map | خريطة المخاطر | `forbidden` / `watch` / `safe` register classification |
| session | الجلسة | One boot controlled over GL-Link, ending in a `.ghost` package |
| shadow | نسخة شبحية | Ghost Layer's copy-on-write shadow of protected partitions |
| T0 / T1 / T2 | أصناف اللمس | Hardware-touch classes: read / owned write / allowlisted write |
| TAMPERED | مُعبَث به | Verify result when an image hash mismatches |
| transport | وسيط النقل | UART, USB-CDC, or TCP carrying GL-Link |
| UNVERIFIED | غير متحقق | Tag on a hardware fact not yet confirmed on real hardware |
| verify_scope | نطاق التحقق | Partitions hash-verified before/after boot |
| `.ghost` package | حزمة ghost. | Session directory: manifest + images + events |

---

<div dir="rtl" lang="ar">

<a id="ar"></a>

## العربية

مصطلحات تقنية مستخدمة عبر الوثائق. المصطلحات العربية تحتفظ بالمصطلح
الإنجليزي بين قوسين عند أول ذكر.

| المصطلح | العربية | المعنى |
|---|---|---|
| Board Package | حزمة لوحة | `boards/<name>/`: profile + BSP + تطبيق HAL + ملفات بناء |
| BSP | لوحة (BSP) | Board Support Package — كود اللوحة الخاص الذي يطبّق سمات `gl-hal` |
| Black Box | الصندوق الأسود | منطقة RAM محتفظ بها تسجّل أحداث الجلسة وtimeline العطل |
| COBS | ترميز COBS | Consistent Overhead Byte Stuffing — ترميز إطارات GL-Link |
| conformance | المطابقة | مجموعة الاختبارات التي يجب أن تجتازها كل لوحة في `boards/<name>/conformance/` |
| DTB | شجرة الجهاز (DTB) | Device Tree Blob الممرّر إلى كيرنال الضيف |
| EL1 / EL2 | مستوى الاستثناء | مستويات استثناء AArch64؛ EL2 يفعّل مراقب Stage-2 ‏(G3) |
| firmware | البرنامج الثابت | صورة الحمولة المنتجة بـ `cargo xtask build` |
| frame | إطار | وحدة رسالة GL-Link واحدة (ترويسة + حمولة + CRC) |
| G0–G3 | مستويات الحراسة | مستويات حراسة تراكمية: شادو وقواعد DTB وحماية كتابة ومراقب MMIO |
| ghost-blk | جهاز الشبح | كشف M2: تظهر الأقسام المحمية كجهاز كتل |
| GL-Link | بروتوكول GL-Link | البروتوكول الثنائي المُصدَّر بين المضيف والجهاز |
| glp | ملف glp | الـ profile الثنائي المُصرَّف (`profile.glp`) |
| guard | حارس | مرحلة حماية تُفعَّل لكل جلسة |
| HAL | طبقة تجريد العتاد | `gl-hal`: سمات تجريد العتاد وأوصاف الأجهزة |
| handoff | التسليم | المرحلة S8: القفز إلى كيرنال الضيف بعد إغلاق الجلسة |
| lint | فحص lint | تحقق `gl profile-lint` مقابل القواعد L-001…L-020 |
| maturity | النضج | حالة الـ profile‏ `experimental` / `tested` / `verified` |
| M0 / M1 / M2 | مستويات الكشف | مستويات كشف Ghost Layer: مخفي / مُجسَّد / جهاز كتل |
| MMIO | مدخل/إخراج ذاكرة | وصول سجلات عبر الذاكرة المُعيَّنة |
| no_std | بلا بيئة تشغيل | كود Rust بلا المكتبة القياسية |
| on_full | عند الامتلاء | سياسة امتلاء منطقة Ghost |
| passthrough | تمرير مباشر | كونسول الضيف الخام بعد `S8.handoff` |
| payload | الحمولة | صورة GhostLoom التي يحمّلها مرحلة الإقلاع السابقة |
| profile | ملف التعريف | `profile.yaml` المُصرَّف إلى `profile.glp` |
| PTY | طرفية زائفة | Pseudo-terminal؛ `usb:/dev/pts/N` يحاكي رابط USB-serial |
| risk_map | خريطة المخاطر | تصنيف `forbidden` / `watch` / `safe` للسجلات |
| session | الجلسة | إقلاع واحد مضبوط عبر GL-Link ينتهي بحزمة `.ghost` |
| shadow | نسخة شبحية | نسخة copy-on-write شبحية لطبقة Ghost للأقسام المحمية |
| T0 / T1 / T2 | أصناف اللمس | أصناف لمس العتاد: قراءة / كتابة مملوكة / كتابة مدرجة |
| TAMPERED | مُعبَث به | نتيجة تحقق عند عدم تطابق بصمة صورة |
| transport | وسيط النقل | UART أو USB-CDC أو TCP حامل GL-Link |
| UNVERIFIED | غير متحقق | وسم على حقيقة عتاد لم تُؤكَّد على جهاز حقيقي بعد |
| verify_scope | نطاق التحقق | الأقسام المُبصَمة قبل/بعد الإقلاع |
| `.ghost` package | حزمة ghost. | مجلد جلسة: manifest + صور + أحداث |

</div>
